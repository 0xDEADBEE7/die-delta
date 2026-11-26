//! Git's unified diff, parsed: a file's hunks, each line numbered on the sides it belongs to.
//!
//! A hunk is read by counting its lines against its header, so a content line that starts with
//! `--` or `++` (an SQL comment, a C `++i`) stays content and never reads as a `---` or `+++`
//! header.

/// What a line of a hunk is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Unchanged: on both sides.
    Context,
    /// On the new side only.
    Added,
    /// On the old side only.
    Removed,
    /// Git's `\ No newline at end of file`, about the line before it.
    NoNewline,
}

/// One line of a hunk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// What it is.
    pub kind: Kind,
    /// Its text, without git's marker or the newline. A CRLF file's lines keep their `\r`.
    pub text: String,
    /// Its number in the old file, for context and removed lines.
    pub old_no: Option<u32>,
    /// Its number in the new file, for context and added lines.
    pub new_no: Option<u32>,
}

/// One `@@` hunk.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hunk {
    /// The first old line it covers, or the line before it when `old_len` is 0.
    pub old_start: u32,
    /// How many old lines it covers.
    pub old_len: u32,
    /// The first new line it covers, or the line before it when `new_len` is 0.
    pub new_start: u32,
    /// How many new lines it covers.
    pub new_len: u32,
    /// The function context git puts after the second `@@`, or empty.
    pub function: String,
    /// Its lines, in order.
    pub lines: Vec<Line>,
}

/// One file's section of a patch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileDiff {
    /// The path before, or None for a new file.
    pub old_path: Option<String>,
    /// The path after, or None for a deleted file.
    pub new_path: Option<String>,
    /// Git said `Binary files … differ`, so there are no hunks.
    pub binary: bool,
    /// Its hunks, in order.
    pub hunks: Vec<Hunk>,
}

/// Parse `git show` or `git diff` output: one [`FileDiff`] per `diff --git` section, in order.
/// One path usually gives one section; a type change (a file becoming a symlink) gives two.
pub fn parse(text: &str) -> Vec<FileDiff> {
    let mut files: Vec<FileDiff> = Vec::new();
    // The current hunk's lines still to come on each side, and the next line numbers.
    let (mut old_left, mut new_left, mut old_no, mut new_no) = (0u32, 0u32, 0u32, 0u32);
    for raw in text.split_terminator('\n') {
        let hunk = files.last_mut().and_then(|f| f.hunks.last_mut());
        if let (Some(rest), Some(hunk)) = (raw.strip_prefix('\\'), hunk) {
            hunk.lines
                .push(line(Kind::NoNewline, rest.trim_start(), None, None));
            continue;
        }
        if old_left + new_left > 0
            && let Some(hunk) = files.last_mut().and_then(|f| f.hunks.last_mut())
            && let Some((kind, text)) = content(raw)
        {
            let old = (kind != Kind::Added).then_some(old_no);
            let new = (kind != Kind::Removed).then_some(new_no);
            hunk.lines.push(line(kind, text, old, new));
            if old.is_some() {
                (old_no, old_left) = (old_no.saturating_add(1), old_left.saturating_sub(1));
            }
            if new.is_some() {
                (new_no, new_left) = (new_no.saturating_add(1), new_left.saturating_sub(1));
            }
            continue;
        }
        (old_left, new_left) = (0, 0);
        if let Some(rest) = raw.strip_prefix("diff --git ") {
            let path = same_paths(rest);
            files.push(FileDiff {
                old_path: path.clone(),
                new_path: path,
                ..FileDiff::default()
            });
        } else if let Some(hunk) = header(raw) {
            (old_left, new_left) = (hunk.old_len, hunk.new_len);
            (old_no, new_no) = (hunk.old_start, hunk.new_start);
            match files.last_mut() {
                Some(file) => file.hunks.push(hunk),
                None => files.push(FileDiff {
                    hunks: vec![hunk],
                    ..FileDiff::default()
                }),
            }
        } else if let Some(file) = files.last_mut() {
            file_header(file, raw);
        }
    }
    files
}

/// The unchanged lines between each hunk and the next, counted on the new side: one number for
/// each pair of neighbouring hunks.
pub fn gaps(diff: &FileDiff) -> Vec<u32> {
    // A hunk with no new lines sits after its `new_start`; others begin at it.
    let first = |h: &Hunk| h.new_start.saturating_add(u32::from(h.new_len == 0));
    let gap = |w: &[Hunk]| first(&w[1]).saturating_sub(first(&w[0]).saturating_add(w[0].new_len));
    diff.hunks.windows(2).map(gap).collect()
}

fn line(kind: Kind, text: &str, old_no: Option<u32>, new_no: Option<u32>) -> Line {
    let text = text.to_string();
    Line {
        kind,
        text,
        old_no,
        new_no,
    }
}

/// A hunk's content line, split into its kind and text. Some tools strip the lone space of a
/// blank context line, so an empty line is context too.
fn content(raw: &str) -> Option<(Kind, &str)> {
    let kind = match raw.bytes().next() {
        None => return Some((Kind::Context, "")),
        Some(b' ') => Kind::Context,
        Some(b'-') => Kind::Removed,
        Some(b'+') => Kind::Added,
        _ => return None,
    };
    Some((kind, &raw[1..]))
}

/// `@@ -a,b +c,d @@ function` as an empty hunk. A length git leaves out is 1.
fn header(raw: &str) -> Option<Hunk> {
    let (ranges, function) = raw.strip_prefix("@@ -")?.split_once(" @@")?;
    let (old, new) = ranges.split_once(" +")?;
    let range = |r: &str| -> Option<(u32, u32)> {
        match r.split_once(',') {
            Some((start, len)) => Some((start.parse().ok()?, len.parse().ok()?)),
            None => Some((r.parse().ok()?, 1)),
        }
    };
    let ((old_start, old_len), (new_start, new_len)) = (range(old)?, range(new)?);
    Some(Hunk {
        old_start,
        old_len,
        new_start,
        new_len,
        function: function.trim().to_string(),
        lines: Vec::new(),
    })
}

/// What a header line between `diff --git` and the first hunk says about the file.
fn file_header(file: &mut FileDiff, raw: &str) {
    let after = |prefixes: &[&str]| prefixes.iter().find_map(|p| raw.strip_prefix(p));
    if let Some(p) = raw.strip_prefix("--- ") {
        file.old_path = path(p, "a/");
    } else if let Some(p) = raw.strip_prefix("+++ ") {
        file.new_path = path(p, "b/");
    } else if let Some(p) = after(&["rename from ", "copy from "]) {
        file.old_path = Some(unquote(p));
    } else if let Some(p) = after(&["rename to ", "copy to "]) {
        file.new_path = Some(unquote(p));
    } else if raw.starts_with("new file mode ") {
        file.old_path = None;
    } else if raw.starts_with("deleted file mode ") {
        file.new_path = None;
    } else if raw.starts_with("Binary files ") && raw.ends_with(" differ") {
        file.binary = true;
    }
}

/// The path of a `diff --git a/x b/x` line whose two paths are the same. When they differ (a
/// rename), the `rename`, `---` and `+++` lines say what they are.
fn same_paths(rest: &str) -> Option<String> {
    let half = rest.len() / 2;
    if rest.len().is_multiple_of(2) || rest.as_bytes()[half] != b' ' {
        return None;
    }
    let (old, new) = (
        path(rest.get(..half)?, "a/")?,
        path(rest.get(half + 1..)?, "b/")?,
    );
    (old == new).then_some(old)
}

/// A path as git writes it in a header: maybe quoted, with its `a/` or `b/` prefix, and a tab
/// after it when it has a space in it. None for `/dev/null`.
fn path(raw: &str, prefix: &str) -> Option<String> {
    let raw = raw.strip_suffix('\t').unwrap_or(raw);
    if raw == "/dev/null" {
        return None;
    }
    let path = unquote(raw);
    Some(match path.strip_prefix(prefix) {
        Some(p) => p.to_string(),
        None => path,
    })
}

/// Git's C-style quoting undone: a path with a tab, newline, quote or backslash in it comes
/// quoted, with escapes.
fn unquote(raw: &str) -> String {
    let Some(inner) = raw.strip_prefix('"').and_then(|r| r.strip_suffix('"')) else {
        return raw.to_string();
    };
    let (bytes, mut out, mut i) = (inner.as_bytes(), Vec::new(), 0);
    while let Some(&b) = bytes.get(i) {
        i += 1;
        if b != b'\\' {
            out.push(b);
            continue;
        }
        // A byte as three octal digits, or one letter.
        let octal = bytes
            .get(i..i + 3)
            .filter(|d| d.iter().all(|c| matches!(c, b'0'..=b'7')));
        if let Some(digits) = octal {
            out.push(
                digits
                    .iter()
                    .fold(0u8, |n, d| n.wrapping_mul(8).wrapping_add(d - b'0')),
            );
            i += 3;
            continue;
        }
        let e = bytes.get(i).copied().unwrap_or(b'\\');
        i += 1;
        out.push(match e {
            b'a' => 7,
            b'b' => 8,
            b't' => b'\t',
            b'n' => b'\n',
            b'v' => 11,
            b'f' => 12,
            b'r' => b'\r',
            other => other,
        });
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    // Captured from git 2.54: `show --format= --no-ext-diff --no-color -M
    // --diff-merges=first-parent <h> -- <path>`, and `diff --no-index -- /dev/null <file>`.
    const EDIT: &str = r#"diff --git a/code.rs b/code.rs
index fee504a..841e328 100644
--- a/code.rs
+++ b/code.rs
@@ -1,5 +1,5 @@
 fn alpha() {
-    let a = 1;
+    let a = 100;
     let b = 2;
     println!("{}", a + b);
 }
@@ -11,7 +11,8 @@ fn beta() {
     let w = 40;
     let v = 50;
     let u = 60;
-    let t = 70;
+    let t = 7;
+    let s = 8;
     println!("{}", x + y + z + w + v + u + t);
 }

@@ -22,7 +23,6 @@ fn gamma() {
     let s = 3;
     let t = 4;
     let u = 5;
-    let v = 6;
-    let w = 7;
+        let w = 7;
     println!("{p}");
 }
"#;
    const NEW: &str = r#"diff --git a/fresh.txt b/fresh.txt
new file mode 100644
index 0000000..5786b13
--- /dev/null
+++ b/fresh.txt
@@ -0,0 +1,2 @@
+brand
+new
"#;
    const DELETED: &str = r#"diff --git a/gone.txt b/gone.txt
deleted file mode 100644
index a85183a..0000000
--- a/gone.txt
+++ /dev/null
@@ -1,2 +0,0 @@
-gone 1
-gone 2
"#;
    const RENAME: &str = r#"diff --git a/notes.md b/usage.md
similarity index 84%
rename from notes.md
rename to usage.md
index c4352f8..31086c6 100644
--- a/notes.md
+++ b/usage.md
@@ -1,6 +1,6 @@
 line 1
 line 2
-line 3
+line three
 line 4
 line 5
 line 6
@@ -15,6 +15,6 @@ line 14
 line 15
 line 16
 line 17
-line 18
+line eighteen
 line 19
 line 20
"#;
    const BINARY: &str = r#"diff --git a/blob.bin b/blob.bin
index 6772730..4e0e1df 100644
Binary files a/blob.bin and b/blob.bin differ
"#;
    const NONL: &str = r#"diff --git a/nonl.txt b/nonl.txt
index 1c943a9..985cad8 100644
--- a/nonl.txt
+++ b/nonl.txt
@@ -1,3 +1,3 @@
 a
 b
-c
\ No newline at end of file
+C
\ No newline at end of file
"#;
    const DASHES: &str = r#"diff --git a/q.sql b/q.sql
index 0c461f3..455c8fe 100644
--- a/q.sql
+++ b/q.sql
@@ -1,4 +1,4 @@
-SELECT 1;
--- old comment
-i++;
+SELECT 2;
+-- new comment
+++i;
 end
"#;
    const ONELINE: &str = r#"diff --git a/one.txt b/one.txt
index 5626abf..a2628c1 100644
--- a/one.txt
+++ b/one.txt
@@ -1 +1 @@
-one
+ONE
"#;
    const CRLF: &str = concat!(
        "diff --git a/crlf.txt b/crlf.txt\n",
        "index 2e11fe5..577f794 100644\n",
        "--- a/crlf.txt\n",
        "+++ b/crlf.txt\n",
        "@@ -1,3 +1,3 @@\n",
        " first\r\n",
        "-second\r\n",
        "+SECOND\r\n",
        " third\r\n",
    );
    // A merge's first-parent diff: the side branch's file, new.
    const MERGE: &str = r#"diff --git a/side.txt b/side.txt
new file mode 100644
index 0000000..bfe2583
--- /dev/null
+++ b/side.txt
@@ -0,0 +1 @@
+side work
"#;
    const UNTRACKED: &str = concat!(
        "diff --git a/new file.txt b/new file.txt\n",
        "new file mode 100644\n",
        "index 0000000..3f661cd\n",
        "--- /dev/null\n",
        "+++ b/new file.txt\t\n",
        "@@ -0,0 +1,2 @@\n",
        "+untracked a\n",
        "+untracked b\n",
    );
    const QUOTED: &str = r#"diff --git "a/tab\tname.txt" "b/quo\"te.txt"
similarity index 100%
rename from "tab\tname.txt"
rename to "quo\"te.txt"
"#;

    fn one(text: &str) -> FileDiff {
        let mut files = parse(text);
        assert_eq!(files.len(), 1, "{files:?}");
        files.remove(0)
    }

    /// Each line as (marker, text, old_no, new_no).
    fn rows(h: &Hunk) -> Vec<(char, &str, Option<u32>, Option<u32>)> {
        let mark = |k| match k {
            Kind::Context => ' ',
            Kind::Added => '+',
            Kind::Removed => '-',
            Kind::NoNewline => '\\',
        };
        let lines = h.lines.iter();
        lines
            .map(|l| (mark(l.kind), l.text.as_str(), l.old_no, l.new_no))
            .collect()
    }

    /// Each hunk's header as (old_start, old_len, new_start, new_len, function).
    fn ranges(d: &FileDiff) -> Vec<(u32, u32, u32, u32, &str)> {
        let hunks = d.hunks.iter();
        hunks
            .map(|h| (h.old_start, h.old_len, h.new_start, h.new_len, &*h.function))
            .collect()
    }

    fn paths(d: &FileDiff) -> (Option<&str>, Option<&str>) {
        (d.old_path.as_deref(), d.new_path.as_deref())
    }

    #[test]
    fn an_edit_with_three_hunks_and_function_context() {
        let d = one(EDIT);
        assert_eq!(paths(&d), (Some("code.rs"), Some("code.rs")));
        assert!(!d.binary);
        let expected = vec![
            (1, 5, 1, 5, ""),
            (11, 7, 11, 8, "fn beta() {"),
            (22, 7, 23, 6, "fn gamma() {"),
        ];
        assert_eq!(ranges(&d), expected);
        assert_eq!(
            rows(&d.hunks[0])[..4],
            [
                (' ', "fn alpha() {", Some(1), Some(1)),
                ('-', "    let a = 1;", Some(2), None),
                ('+', "    let a = 100;", None, Some(2)),
                (' ', "    let b = 2;", Some(3), Some(3)),
            ]
        );
        let second = rows(&d.hunks[1]);
        assert_eq!(second.len(), 9);
        assert_eq!(second[3], ('-', "    let t = 70;", Some(14), None));
        assert_eq!(second[5], ('+', "    let s = 8;", None, Some(15)));
        // The blank context line: git's lone space.
        assert_eq!(second[8], (' ', "", Some(17), Some(18)));
        assert_eq!(
            rows(&d.hunks[2])[3..],
            [
                ('-', "    let v = 6;", Some(25), None),
                ('-', "    let w = 7;", Some(26), None),
                ('+', "        let w = 7;", None, Some(26)),
                (' ', "    println!(\"{p}\");", Some(27), Some(27)),
                (' ', "}", Some(28), Some(28)),
            ]
        );
        assert_eq!(gaps(&d), vec![5, 4]);
    }

    #[test]
    fn a_new_file_and_a_deleted_file() {
        let d = one(NEW);
        assert_eq!(paths(&d), (None, Some("fresh.txt")));
        assert_eq!(ranges(&d), vec![(0, 0, 1, 2, "")]);
        let expected = [('+', "brand", None, Some(1)), ('+', "new", None, Some(2))];
        assert_eq!(rows(&d.hunks[0]), expected);
        assert!(gaps(&d).is_empty());

        let d = one(DELETED);
        assert_eq!(paths(&d), (Some("gone.txt"), None));
        assert_eq!(ranges(&d), vec![(1, 2, 0, 0, "")]);
        let expected = [
            ('-', "gone 1", Some(1), None),
            ('-', "gone 2", Some(2), None),
        ];
        assert_eq!(rows(&d.hunks[0]), expected);
    }

    #[test]
    fn a_rename_with_edits() {
        let d = one(RENAME);
        assert_eq!(paths(&d), (Some("notes.md"), Some("usage.md")));
        assert_eq!(
            ranges(&d),
            vec![(1, 6, 1, 6, ""), (15, 6, 15, 6, "line 14")]
        );
        assert_eq!(rows(&d.hunks[1])[3], ('-', "line 18", Some(18), None));
        assert_eq!(rows(&d.hunks[1])[4], ('+', "line eighteen", None, Some(18)));
        assert_eq!(gaps(&d), vec![8]);
    }

    #[test]
    fn a_pure_rename_of_quoted_paths() {
        let d = one(QUOTED);
        assert_eq!(paths(&d), (Some("tab\tname.txt"), Some("quo\"te.txt")));
        assert!(d.hunks.is_empty() && !d.binary);
        assert_eq!(unquote(r#""caf\303\251 \\ x""#), "café \\ x");
    }

    #[test]
    fn a_binary_change() {
        let d = one(BINARY);
        assert_eq!(paths(&d), (Some("blob.bin"), Some("blob.bin")));
        assert!(d.binary);
        assert!(d.hunks.is_empty());
        assert!(gaps(&d).is_empty());
    }

    #[test]
    fn no_newline_at_end_of_file() {
        let d = one(NONL);
        let expected = [
            (' ', "a", Some(1), Some(1)),
            (' ', "b", Some(2), Some(2)),
            ('-', "c", Some(3), None),
            ('\\', "No newline at end of file", None, None),
            ('+', "C", None, Some(3)),
            ('\\', "No newline at end of file", None, None),
        ];
        assert_eq!(rows(&d.hunks[0]), expected);
    }

    #[test]
    fn dashes_and_pluses_at_the_start_of_content_are_content() {
        let d = one(DASHES);
        assert_eq!(paths(&d), (Some("q.sql"), Some("q.sql")));
        let expected = [
            ('-', "SELECT 1;", Some(1), None),
            ('-', "-- old comment", Some(2), None),
            ('-', "i++;", Some(3), None),
            ('+', "SELECT 2;", None, Some(1)),
            ('+', "-- new comment", None, Some(2)),
            ('+', "++i;", None, Some(3)),
            (' ', "end", Some(4), Some(4)),
        ];
        assert_eq!(rows(&d.hunks[0]), expected);
        // A removed `-- a/x` reads `--- a/x`, and the next file still starts cleanly.
        let tricky = "@@ -1,2 +1 @@\n--- a/x\n+++ b/y\n-z\n";
        let d = one(tricky);
        let expected = [
            ('-', "-- a/x", Some(1), None),
            ('+', "++ b/y", None, Some(1)),
            ('-', "z", Some(2), None),
        ];
        assert_eq!(rows(&d.hunks[0]), expected);
        assert_eq!(paths(&d), (None, None));
    }

    #[test]
    fn hunk_lengths_left_out_are_one() {
        let d = one(ONELINE);
        assert_eq!(ranges(&d), vec![(1, 1, 1, 1, "")]);
        let expected = [('-', "one", Some(1), None), ('+', "ONE", None, Some(1))];
        assert_eq!(rows(&d.hunks[0]), expected);
        let d = one(MERGE);
        assert_eq!(paths(&d), (None, Some("side.txt")));
        assert_eq!(ranges(&d), vec![(0, 0, 1, 1, "")]);
        assert_eq!(rows(&d.hunks[0]), [('+', "side work", None, Some(1))]);
    }

    #[test]
    fn crlf_lines_keep_their_carriage_returns() {
        let d = one(CRLF);
        let expected = [
            (' ', "first\r", Some(1), Some(1)),
            ('-', "second\r", Some(2), None),
            ('+', "SECOND\r", None, Some(2)),
            (' ', "third\r", Some(3), Some(3)),
        ];
        assert_eq!(rows(&d.hunks[0]), expected);
    }

    #[test]
    fn an_untracked_file_with_a_space_in_its_name() {
        let d = one(UNTRACKED);
        assert_eq!(paths(&d), (None, Some("new file.txt")));
        assert_eq!(rows(&d.hunks[0])[1], ('+', "untracked b", None, Some(2)));
    }

    #[test]
    fn sections_follow_one_another_and_empty_output_is_none() {
        let files = parse(&format!("{NEW}{DELETED}{NONL}"));
        let names: Vec<_> = files.iter().map(paths).collect();
        let expected = [
            (None, Some("fresh.txt")),
            (Some("gone.txt"), None),
            (Some("nonl.txt"), Some("nonl.txt")),
        ];
        assert_eq!(names, expected);
        assert_eq!(files[2].hunks[0].lines.len(), 6);
        assert!(parse("").is_empty());
    }

    #[test]
    fn gaps_count_around_hunks_with_no_new_lines() {
        let hunk = |new_start, new_len| Hunk {
            new_start,
            new_len,
            ..Hunk::default()
        };
        // Lines 1-3, then a removal after line 10, then lines 20-21.
        let d = FileDiff {
            hunks: vec![hunk(1, 3), hunk(10, 0), hunk(20, 2)],
            ..FileDiff::default()
        };
        assert_eq!(gaps(&d), vec![7, 9]);
    }
}
