//! A page of text with faces on byte ranges of it, and the width-aware pieces its rows are made
//! of: cut, padded and wrapped text, rules with a centred title, rows with a part flush right,
//! stat bars and short dates.
//!
//! Widths are display cells, as unicode-width counts them: a CJK character or an emoji takes two.

use std::ops::Range;

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// A piece of a row: its text, and the face it's drawn in (None for the default).
pub type Piece = (String, Option<&'static str>);

/// Lines of text, and faces on byte ranges of them.
#[derive(Clone, Debug, Default)]
pub struct Page {
    /// The text, each line ending in a newline.
    pub text: String,
    /// The faces, on byte ranges of `text`, in the order they were added.
    pub spans: Vec<(Range<usize>, &'static str)>,
    rows: usize,
}

impl Page {
    /// Add `line`, all of it in `face` when one is given.
    pub fn line(&mut self, line: &str, face: Option<&'static str>) {
        self.pieces(&[(line, face)]);
    }

    /// Add a line made of pieces, each in its own face or none.
    pub fn pieces<S: AsRef<str>>(&mut self, pieces: &[(S, Option<&'static str>)]) {
        for (piece, face) in pieces {
            let (piece, at) = (piece.as_ref(), self.text.len());
            self.text.push_str(piece);
            if let Some(face) = face.filter(|_| !piece.is_empty()) {
                self.spans.push((at..self.text.len(), face));
            }
        }
        self.text.push('\n');
        self.rows += 1;
    }

    /// How many lines [`line`](Self::line) and [`pieces`](Self::pieces) have added: the row the
    /// next one lands on.
    pub fn rows(&self) -> usize {
        self.rows
    }
}

/// How many cells `s` takes.
pub fn width(s: &str) -> usize {
    s.width()
}

/// `s` as a row can lay it out: a tab as spaces to its next stop of 8, and any other control
/// character as `�`, so each character takes the cells [`width`] counts.
pub fn clean(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\t' => out.push_str(&" ".repeat(8 - width(&out) % 8)),
            c if c.is_control() => out.push('\u{FFFD}'),
            c => out.push(c),
        }
    }
    out
}

/// `s`, cut to at most `w` cells with `…` at the end when it doesn't fit.
pub fn trunc(s: &str, w: usize) -> String {
    match w {
        _ if width(s) <= w => s.to_string(),
        0 => String::new(),
        _ => format!("{}…", fit(s, w - 1)),
    }
}

/// `s` with spaces after it to fill `w` cells. A wider `s` comes back whole.
pub fn pad(s: &str, w: usize) -> String {
    format!("{s}{}", " ".repeat(w.saturating_sub(width(s))))
}

/// A rule `w` cells wide in `shadow`, with `title` in `bold` at its centre and a space each side
/// of it (an odd cell left over goes to the right). An empty title gives a plain rule.
pub fn rule(w: usize, title: &str) -> Vec<Piece> {
    let title = trunc(title, w.saturating_sub(2));
    if title.is_empty() {
        return vec![("─".repeat(w), Some("shadow"))];
    }
    let title = format!(" {title} ");
    let left = w.saturating_sub(width(&title)) / 2;
    let right = w.saturating_sub(width(&title) + left);
    vec![
        ("─".repeat(left), Some("shadow")),
        (title, Some("bold")),
        ("─".repeat(right), Some("shadow")),
    ]
}

/// A row `w` cells wide: the `left` pieces, spaces, then the `right` pieces flush right, at
/// least a space after the left. When they don't fit, `left` is cut (with `…`); `right` is cut
/// only when it alone is wider than the row.
pub fn left_right<L, R>(
    left: &[(L, Option<&'static str>)],
    right: &[(R, Option<&'static str>)],
    w: usize,
) -> Vec<Piece>
where
    L: AsRef<str>,
    R: AsRef<str>,
{
    let right = cut(right, w);
    let room = w - total(&right);
    // The left keeps a space before the right, so the two never touch.
    let space = usize::from(total(&right) > 0 || total(left) > room);
    let mut row = cut(left, room.saturating_sub(space));
    let gap = room - total(&row);
    row.push((" ".repeat(gap), None));
    row.extend(right);
    row.retain(|(s, _)| !s.is_empty());
    row
}

/// A stat bar's cells for a file with `added` and `removed` lines, when the largest file's total
/// is `max_total`: as `(green, red)`, together at most `cells`, split by share, and at least one
/// for each side that changed, so a balanced change never looks all green. Nothing changed gives
/// no cells.
pub fn bar(added: u64, removed: u64, max_total: u64, cells: usize) -> (usize, usize) {
    let total = added.saturating_add(removed);
    if total == 0 || max_total == 0 || cells == 0 {
        return (0, 0);
    }
    // `x` as a share of `of`, in `n` cells.
    let share = |x: u64, of: u64, n: usize| (x as f64 * n as f64 / of as f64).round() as usize;
    let (a, r) = (usize::from(added > 0), usize::from(removed > 0));
    let n = share(total, max_total, cells).max(a + r).min(cells);
    let green = share(added, total, n).max(a).min(n - r);
    (green, n - green)
}

/// `s` broken into lines of at most `w` cells, between words where it can and inside a word
/// wider than a line. Empty, it's one empty line.
pub fn wrap(s: &str, w: usize) -> Vec<String> {
    let (mut lines, mut rest) = (vec![], s);
    while width(rest) > w {
        let head = fit(rest, w);
        // After the last word that fits, unless the line ends where a word does.
        let space = head.rfind(' ').filter(|&i| !head[..i].trim().is_empty());
        let space = space.filter(|_| !rest[head.len()..].starts_with(' '));
        // At least a character, even one wider than the line.
        let end = space.unwrap_or(head.len()).max(rest.ceil_char_boundary(1));
        lines.push(rest[..end].trim_end().to_string());
        rest = rest[end..].trim_start();
    }
    lines.push(rest.to_string());
    lines
}

/// Git's `%aI` date, `2026-11-25T14:02:11+11:00`, as `2026-11-25 14:02`: the author's own clock,
/// with no zone maths. Anything else comes back as it is.
pub fn short_date(iso: &str) -> String {
    match (iso.get(..10), iso.get(10..11), iso.get(11..16)) {
        (Some(day), Some("T"), Some(time)) => format!("{day} {time}"),
        _ => iso.to_string(),
    }
}

/// The longest start of `s` that fits in `w` cells.
fn fit(s: &str, w: usize) -> &str {
    let (mut end, mut used) = (0, 0);
    for (i, c) in s.char_indices() {
        used += c.width().unwrap_or(1);
        if used > w {
            break;
        }
        end = i + c.len_utf8();
    }
    // A sequence (an emoji and its variation selector) can be wider than its characters.
    while width(&s[..end]) > w {
        end = s[..end].char_indices().next_back().map_or(0, |(i, _)| i);
    }
    &s[..end]
}

fn total<S: AsRef<str>>(pieces: &[(S, Option<&'static str>)]) -> usize {
    pieces.iter().map(|(s, _)| width(s.as_ref())).sum()
}

/// The pieces cut to `w` cells: when they don't fit, the one that crosses the edge is cut and
/// ends in `…`, and those after it are dropped.
fn cut<S: AsRef<str>>(pieces: &[(S, Option<&'static str>)], w: usize) -> Vec<Piece> {
    // Leave a cell for the `…` when they don't fit.
    let mut room = w.saturating_sub(usize::from(total(pieces) > w));
    let mut out = Vec::new();
    for (piece, face) in pieces {
        let piece = piece.as_ref();
        if width(piece) <= room {
            room -= width(piece);
            out.push((piece.to_string(), *face));
        } else {
            if w > 0 {
                out.push((format!("{}…", fit(piece, room)), *face));
            }
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(pieces: &[Piece]) -> String {
        pieces.iter().map(|(s, _)| s.as_str()).collect()
    }

    #[test]
    fn a_page_of_lines_and_pieces() {
        let mut page = Page::default();
        page.line("title", Some("bold"));
        page.line("", Some("shadow"));
        assert_eq!(page.rows(), 2);
        page.pieces(&[("●", None), (" ab", Some("delta-hash")), ("", Some("x"))]);
        page.pieces(&rule(5, ""));
        assert_eq!(page.text, "title\n\n● ab\n─────\n");
        let spans = vec![(0..5, "bold"), (10..13, "delta-hash"), (14..29, "shadow")];
        assert_eq!(page.spans, spans);
        assert_eq!(page.rows(), 4);
    }

    #[test]
    fn widths_count_wide_characters_and_emoji_as_two() {
        assert_eq!(width("abc"), 3);
        assert_eq!(width("日本"), 4);
        assert_eq!(width("🦀x"), 3);
        assert_eq!(width("‹main› · −3 ▰"), 13);
        assert_eq!(width("e\u{301}"), 1);
        assert_eq!(width("❤\u{fe0f}"), 2);
    }

    #[test]
    fn trunc_cuts_with_an_ellipsis_and_never_exceeds_the_width() {
        assert_eq!(trunc("hello", 5), "hello");
        assert_eq!(trunc("hello", 4), "hel…");
        assert_eq!(trunc("hello", 1), "…");
        assert_eq!(trunc("hello", 0), "");
        assert_eq!(trunc("日本語", 4), "日…");
        assert_eq!(trunc("日本語", 5), "日本…");
        assert_eq!(trunc("a🦀🦀", 4), "a🦀…");
        assert_eq!(trunc("❤\u{fe0f}❤\u{fe0f}", 3), "❤\u{fe0f}…");
        let samples = [
            "hello world",
            "日本語のテキスト",
            "a🦀b🎉c",
            "❤\u{fe0f}x",
            "e\u{301}e\u{301}",
        ];
        for s in samples {
            for w in 0..=width(s) + 1 {
                let t = trunc(s, w);
                assert!(width(&t) <= w, "{s:?} at {w}: {t:?}");
                assert_eq!(t == s, width(s) <= w);
            }
        }
    }

    #[test]
    fn clean_puts_tabs_at_their_stops_and_marks_control_characters() {
        assert_eq!(
            clean("tab\there and \u{1b}esc"),
            "tab     here and \u{FFFD}esc"
        );
        assert_eq!(clean("\t日本\tx"), "        日本    x");
        assert_eq!(clean("plain"), "plain");
    }

    #[test]
    fn pad_fills_to_the_width() {
        assert_eq!(pad("ab", 4), "ab  ");
        assert_eq!(pad("日", 4), "日  ");
        assert_eq!(pad("abcdef", 4), "abcdef");
    }

    #[test]
    fn rules_centre_their_title() {
        let even = rule(10, "ab");
        assert_eq!(text(&even), "─── ab ───");
        let faces: Vec<_> = even.iter().map(|p| p.1).collect();
        assert_eq!(faces, [Some("shadow"), Some("bold"), Some("shadow")]);
        assert_eq!(text(&rule(11, "ab")), "─── ab ────");
        assert_eq!(text(&rule(10, "abc")), "── abc ───");
        assert_eq!(text(&rule(9, "abc")), "── abc ──");
        assert_eq!(text(&rule(8, "delta · die")), " delta… ");
        assert_eq!(text(&rule(4, "")), "────");
        for w in 0..20 {
            assert_eq!(width(&text(&rule(w, "delta · 日本"))), w);
        }
    }

    #[test]
    fn left_right_fills_the_row_and_cuts_left_first() {
        let left = [(" main", None), (" · 74 commits", Some("shadow"))];
        let right = [("/ find", Some("bold"))];
        let row = left_right(&left, &right, 30);
        assert_eq!(text(&row), " main · 74 commits      / find");
        assert_eq!(row.last(), Some(&("/ find".to_string(), Some("bold"))));
        // Too narrow: the left is cut, a space kept, the right whole.
        assert_eq!(text(&left_right(&left, &right, 16)), " main · … / find");
        let row = left_right(&left, &right, 12);
        assert_eq!(text(&row), " mai… / find");
        assert_eq!(row[0], (" mai…".to_string(), None));
        assert_eq!(text(&left_right(&left, &right, 7)), " / find");
        assert_eq!(text(&left_right(&left, &right, 6)), "/ find");
        assert_eq!(text(&left_right(&left, &right, 4)), "/ f…");
        for w in 0..30 {
            assert_eq!(width(&text(&left_right(&left, &right, w))), w);
        }
        let none: [(&str, Option<&'static str>); 0] = [];
        assert_eq!(text(&left_right(&none, &[("‹main›", None)], 8)), "  ‹main›");
        // A left that would just fit is cut, so a space stays before the right.
        assert_eq!(
            text(&left_right(&left, &right, 25)),
            " main · 74 commits / find"
        );
        assert_eq!(
            text(&left_right(&left, &right, 24)),
            " main · 74 commi… / find"
        );
        assert_eq!(text(&left_right(&left, &none, 18)), " main · 74 commits");
    }

    #[test]
    fn bars_split_by_share_and_scale_to_the_largest() {
        assert_eq!(bar(64, 12, 118, 10), (5, 1));
        assert_eq!(bar(118, 0, 118, 10), (10, 0));
        assert_eq!(bar(4, 4, 8, 10), (5, 5));
        assert_eq!(bar(0, 0, 118, 10), (0, 0));
        assert_eq!(bar(5, 0, 0, 10), (0, 0));
        assert_eq!(bar(500, 500, 10, 6), (3, 3));
        assert_eq!(bar(1, 0, 118, 10), (1, 0));
        assert_eq!(bar(0, 1, 118, 10), (0, 1));
    }

    #[test]
    fn bars_give_each_side_that_changed_a_cell() {
        // A balanced change among bigger ones: one green and one red, never all green.
        assert_eq!(bar(1, 1, 118, 10), (1, 1));
        assert_eq!(bar(2, 5, 118, 10), (1, 1));
        assert_eq!(bar(1, 1, 2, 1), (0, 1), "one cell can't hold both");
        // A side's share too small to round to a cell still gets one, within the 10.
        assert_eq!(bar(500, 1, 501, 10), (9, 1));
        assert_eq!(bar(1, 500, 501, 10), (1, 9));
        for (a, r, max) in [
            (1, 1, 1000),
            (3, 997, 1000),
            (999, 1, 1000),
            (7, 0, 9),
            (0, 2, 3),
        ] {
            let (green, red) = bar(a, r, max, 10);
            assert!(green + red <= 10, "{a} {r}: {green} {red}");
            assert_eq!(
                (green > 0, red > 0),
                (a > 0, r > 0),
                "{a} {r}: {green} {red}"
            );
        }
    }

    #[test]
    fn wrap_breaks_between_words_and_inside_long_ones() {
        assert_eq!(wrap("ab cd ef", 5), ["ab cd", "ef"]);
        assert_eq!(wrap("ab cd ef", 4), ["ab", "cd", "ef"]);
        assert_eq!(wrap("ab  cd", 3), ["ab", "cd"]);
        assert_eq!(wrap("abcdefg hi", 3), ["abc", "def", "g", "hi"]);
        assert_eq!(wrap("short", 10), ["short"]);
        assert_eq!(wrap("", 10), [""]);
        assert_eq!(wrap("日本語 テキスト", 6), ["日本語", "テキス", "ト"]);
        assert_eq!(
            wrap("    indented words here", 12),
            ["    indented", "words here"]
        );
        assert_eq!(
            wrap("日x", 1),
            ["日", "x"],
            "a character wider than the line"
        );
        let s = "Merge branch 'topic/long-subjects': a subject past the window's edge, 日本語 too";
        for w in 2..40 {
            let lines = wrap(s, w);
            assert!(lines.iter().all(|l| width(l) <= w), "{w}: {lines:?}");
            let words = |t: &str| t.split_whitespace().collect::<String>();
            assert_eq!(words(&lines.concat()), words(s), "{w}: nothing lost");
        }
    }

    #[test]
    fn short_dates_keep_the_authors_clock() {
        assert_eq!(short_date("2026-11-25T14:02:11+11:00"), "2026-11-25 14:02");
        assert_eq!(short_date("2026-01-02T03:04:05Z"), "2026-01-02 03:04");
        assert_eq!(short_date("yesterday"), "yesterday");
        assert_eq!(short_date(""), "");
    }
}
