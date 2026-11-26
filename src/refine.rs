//! Word refinement: on a removed line paired with an added line, the words that changed.
//!
//! A run of removed lines followed at once by a run of added lines of the same length pairs up
//! line by line. Each pair is split into Unicode word-bound tokens, and the tokens outside their
//! longest common subsequence are the changed words.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::patch::{Hunk, Kind, Line};

/// Lines longer than this, in bytes, aren't refined.
const MAX_LINE: usize = 1024;
/// Hunks with more lines than this aren't refined.
const MAX_HUNK: usize = 400;

/// For each of the hunk's lines, in order, the byte ranges of its text that changed. Only paired
/// lines get ranges, and only when the pair shares a token other than whitespace: with nothing in
/// common the whole line already shows as changed. Neighbouring changed tokens, and whitespace
/// between them, make one range.
pub fn refine(hunk: &Hunk) -> Vec<Vec<Range<usize>>> {
    let lines = &hunk.lines;
    let mut out = vec![Vec::new(); lines.len()];
    if lines.len() > MAX_HUNK {
        return out;
    }
    let mut i = 0;
    while i < lines.len() {
        let removed = run(lines, &mut i, Kind::Removed);
        let added = run(lines, &mut i, Kind::Added);
        if removed.is_empty() && added.is_empty() {
            i += 1;
        } else if removed.len() == added.len() {
            for (&r, &a) in removed.iter().zip(&added) {
                if let Some((old, new)) = pair(&lines[r].text, &lines[a].text) {
                    (out[r], out[a]) = (old, new);
                }
            }
        }
    }
    out
}

/// The indices of the run of `kind` lines at `*i`, moving `*i` past it. A `\ No newline` line
/// inside the run is skipped over.
fn run(lines: &[Line], i: &mut usize, kind: Kind) -> Vec<usize> {
    let mut run = Vec::new();
    while let Some(line) = lines.get(*i) {
        if line.kind == kind {
            run.push(*i);
        } else if line.kind != Kind::NoNewline || run.is_empty() {
            break;
        }
        *i += 1;
    }
    run
}

/// An old line's changed ranges, and a new line's.
type Pair = (Vec<Range<usize>>, Vec<Range<usize>>);

/// The changed ranges of an old line and a new one, or None when either is too long or they
/// share nothing but whitespace.
fn pair(old: &str, new: &str) -> Option<Pair> {
    if old.len() > MAX_LINE || new.len() > MAX_LINE {
        return None;
    }
    let a: Vec<(usize, &str)> = old.split_word_bound_indices().collect();
    let b: Vec<(usize, &str)> = new.split_word_bound_indices().collect();
    // The same start and end need no table.
    let same = |(x, y): &(&(usize, &str), &(usize, &str))| x.1 == y.1;
    let head = a.iter().zip(&b).take_while(same).count();
    let tail = a[head..].iter().rev().zip(b[head..].iter().rev());
    let tail = tail.take_while(same).count();
    let (mid_a, mid_b) = lcs(&a[head..a.len() - tail], &b[head..b.len() - tail]);
    let keep = |mid: Vec<bool>| [vec![true; head], mid, vec![true; tail]].concat();
    let (keep_a, keep_b) = (keep(mid_a), keep(mid_b));
    let word = |(t, kept): (&(usize, &str), &bool)| *kept && !t.1.trim().is_empty();
    let shared = a.iter().zip(&keep_a).any(word);
    shared.then(|| (ranges(old, &a, &keep_a), ranges(new, &b, &keep_b)))
}

/// Which tokens of `a` and of `b` a longest common subsequence keeps.
fn lcs(a: &[(usize, &str)], b: &[(usize, &str)]) -> (Vec<bool>, Vec<bool>) {
    let (n, m) = (a.len(), b.len());
    let w = m + 1;
    // `len[i * w + j]`: the subsequence's length for `a[i..]` and `b[j..]`.
    let mut len = vec![0u16; (n + 1) * w];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            len[i * w + j] = if a[i].1 == b[j].1 {
                len[(i + 1) * w + j + 1] + 1
            } else {
                len[(i + 1) * w + j].max(len[i * w + j + 1])
            };
        }
    }
    let (mut keep_a, mut keep_b) = (vec![false; n], vec![false; m]);
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if a[i].1 == b[j].1 {
            (keep_a[i], keep_b[j]) = (true, true);
            (i, j) = (i + 1, j + 1);
        } else if len[(i + 1) * w + j] >= len[i * w + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    (keep_a, keep_b)
}

/// The byte ranges of the tokens not kept, neighbours merged across any whitespace between them.
fn ranges(line: &str, tokens: &[(usize, &str)], keep: &[bool]) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    for (&(at, token), _) in tokens.iter().zip(keep).filter(|(_, kept)| !**kept) {
        match out.last_mut() {
            Some(last) if line[last.end..at].trim().is_empty() => last.end = at + token.len(),
            _ => out.push(at..at + token.len()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::patch::Line;

    /// A hunk from lines marked as git marks them.
    fn hunk(lines: &[&str]) -> Hunk {
        let line = |l: &&str| {
            let (mark, text) = l.split_at(1);
            let kind = match mark {
                "-" => Kind::Removed,
                "+" => Kind::Added,
                "\\" => Kind::NoNewline,
                _ => Kind::Context,
            };
            let text = text.to_string();
            Line {
                kind,
                text,
                old_no: None,
                new_no: None,
            }
        };
        let lines = lines.iter().map(line).collect();
        Hunk {
            lines,
            ..Hunk::default()
        }
    }

    /// Each line's changed text, as slices.
    fn words(h: &Hunk) -> Vec<Vec<&str>> {
        let out = refine(h);
        assert_eq!(out.len(), h.lines.len());
        let lines = h.lines.iter().zip(&out);
        lines
            .map(|(l, r)| r.iter().map(|r| &l.text[r.clone()]).collect())
            .collect()
    }

    fn none(n: usize) -> Vec<Vec<&'static str>> {
        vec![Vec::new(); n]
    }

    #[test]
    fn runs_of_the_same_length_pair_line_by_line() {
        let h = hunk(&[
            " ctx",
            "-let shown = self.rows.min(20);",
            "-let page = build(x, y);",
            "+let shown = self.rows.min(rows - CHROME);",
            "+let page = build(x, z);",
            " ctx",
        ]);
        let expected = vec![
            vec![],
            vec!["20"],
            vec!["y"],
            vec!["rows - CHROME"],
            vec!["z"],
            vec![],
        ];
        assert_eq!(words(&h), expected);
        assert_eq!(refine(&h)[3], vec![26..39]);
    }

    #[test]
    fn runs_of_different_lengths_get_nothing() {
        let h = hunk(&["-let a = 1;", "-let b = 2;", "+let a = 3;"]);
        assert_eq!(words(&h), none(3));
        let h = hunk(&["-let a = 1;", "+let a = 3;", "+let b = 4;"]);
        assert_eq!(words(&h), none(3));
    }

    #[test]
    fn lone_removed_or_added_runs_get_nothing() {
        let h = hunk(&[" a", "-gone one", "-gone two", " b", "+new one", " c"]);
        assert_eq!(words(&h), none(6));
        // An added run before a removed one doesn't pair either.
        let h = hunk(&["+x = 1", "-x = 2"]);
        assert_eq!(words(&h), none(2));
    }

    #[test]
    fn a_pair_sharing_no_token_gets_nothing() {
        let h = hunk(&["-alpha", "+beta"]);
        assert_eq!(words(&h), none(2));
        // Sharing only whitespace is sharing nothing.
        let h = hunk(&["-    one two", "+    three four"]);
        assert_eq!(words(&h), none(2));
    }

    #[test]
    fn a_whitespace_only_change() {
        let h = hunk(&["-a b", "+a  b", "-x", "+x "]);
        assert_eq!(words(&h), vec![vec![" "], vec!["  "], vec![], vec![" "]]);
    }

    #[test]
    fn neighbouring_changed_tokens_and_whitespace_between_merge() {
        let h = hunk(&["-call(one two three, x)", "+call(four five six, x)"]);
        assert_eq!(
            words(&h),
            vec![vec!["one two three"], vec!["four five six"]]
        );
        // Kept punctuation between changed words keeps them apart.
        let h = hunk(&["-f(a, b)", "+f(c, d)"]);
        assert_eq!(words(&h), vec![vec!["a", "b"], vec!["c", "d"]]);
        assert_eq!(refine(&h)[0], vec![2..3, 5..6]);
    }

    #[test]
    fn multi_byte_text_and_emoji_cut_on_char_boundaries() {
        let h = hunk(&["-café 🦀 naïve 日本", "+café 🎉 naïve 日本語"]);
        let out = refine(&h);
        for (line, ranges) in h.lines.iter().zip(&out) {
            for r in ranges {
                assert!(line.text.is_char_boundary(r.start) && line.text.is_char_boundary(r.end));
            }
        }
        // Each ideograph is a word of its own.
        assert_eq!(words(&h), vec![vec!["🦀"], vec!["🎉", "語"]]);
    }

    #[test]
    fn a_no_newline_marker_inside_the_runs_is_skipped() {
        let h = hunk(&[
            " a",
            "-c 1",
            "\\ No newline at end of file",
            "+c 2",
            "\\ No newline",
        ]);
        assert_eq!(
            words(&h),
            vec![vec![], vec!["1"], vec![], vec!["2"], vec![]]
        );
    }

    #[test]
    fn long_lines_and_huge_hunks_are_skipped() {
        let long = format!("x {}", "a".repeat(MAX_LINE));
        let (old, new) = (format!("-{long}"), format!("+{long} y"));
        let h = hunk(&[old.as_str(), new.as_str(), "-p 1", "+p 2"]);
        assert_eq!(words(&h), vec![vec![], vec![], vec!["1"], vec!["2"]]);

        let mut lines = vec![" ctx"; MAX_HUNK - 1];
        lines.extend(["-p 1", "+p 2"]);
        assert!(refine(&hunk(&lines)).iter().all(Vec::is_empty));
        lines.remove(0);
        assert_eq!(refine(&hunk(&lines))[MAX_HUNK - 2], vec![2..3]);
    }
}
