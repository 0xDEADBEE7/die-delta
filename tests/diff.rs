//! The diff, `*delta diff*`: the layout and faces at 80 and 100 columns, the changed words of
//! paired lines and the unchanged lines between hunks, `n N <Right> <Left>` round the files,
//! `J` and `K` through the hunks, `f` to pick a file, `RET` to visit the line in the working
//! file, `gy`, `b` and `q`, Vim's own keys, and a rename, a pure rename, a binary file and a
//! deleted one.

use die_test_cap as _;

mod common;
use common::*;
use die_core::{BufferId, Harness, LineNumbers, ShowIn, Wrap};
use die_delta::{DIFF_BUFFER, FILES_BUFFER, LOG_BUFFER};

/// A file with two functions, `shown` in the first and `call` at the end of the second, 13 lines
/// apart.
fn code(shown: &str, call: &str) -> String {
    let mut s = String::from("fn first() {\n    let a = 1;\n    let b = 2;\n    let c = 3;\n");
    s.push_str(&format!("    let shown = self.rows.min({shown});\n"));
    s.push_str("    let d = 4;\n    let e = 5;\n    let f = 6;\n}\n\nfn second() {\n");
    for i in 1..=13 {
        s.push_str(&format!("    step({i});\n"));
    }
    s.push_str(&format!("    {call};\n}}\n"));
    s
}

/// A commit that changes four files: README.md, `docs/my notes.md`, gone.txt (deleted) and
/// src/lib.rs (two hunks). Its parent's hash and its own.
fn four_files(tag: &str) -> (Repo, String, String) {
    let repo = Repo::new(tag);
    repo.write("src/lib.rs", code("20", "old_call(1)"));
    repo.write("README.md", "# Shop\n\nSells things.\n");
    repo.write("gone.txt", "bye\n");
    repo.write("docs/my notes.md", "one\ntwo\n");
    let parent = repo.commit("first", D1);
    repo.write(
        "src/lib.rs",
        code("rows.saturating_sub(CHROME)", "new_call(1, 2)"),
    );
    repo.write("README.md", "# Shop\n\nSells good things.\nCheap.\n");
    std::fs::remove_file(repo.dir.join("gone.txt")).unwrap();
    repo.write("docs/my notes.md", "one\n2\n");
    let commit = repo.commit("second: the diff", D2);
    (repo, parent, commit)
}

/// delta on `repo`, the newest commit's files open and file `index` of them in the diff.
fn diff_of(repo: &Repo, index: usize) -> (Harness, BufferId) {
    let (mut h, _) = harness(repo, "README.md");
    delta(&mut h);
    keys(&mut h, "<CR>");
    keys(&mut h, &"j".repeat(index));
    keys(&mut h, "<CR>");
    let diff = h.find_buffer(DIFF_BUFFER).expect("*delta diff*");
    assert_eq!(h.focused_buffer(), Some(diff));
    (h, diff)
}

/// The diff's header, `w` wide, for file `at` of 4.
fn header(commit: &str, parent: &str, at: usize, w: usize) -> [String; 3] {
    [
        lr(
            &format!(" {}  second: the diff", short(commit)),
            "4 files  +5 −5",
            w,
        ),
        lr(
            &format!(" 2026-11-21 10:30 · parent {}", short(parent)),
            &format!("{at} of 4"),
            w,
        ),
        rule("", w),
    ]
}

#[test]
fn a_diff_at_80_and_100_columns_with_its_changed_words_and_faces() {
    let (repo, parent, commit) = four_files("layout");
    let (mut h, diff) = diff_of(&repo, 3);
    for w in [80, 100] {
        h.set_window_size(w, 24);
        let mut want = header(&commit, &parent, 4, w).to_vec();
        want.extend(
            [
                &lr(" M  src/lib.rs", "+2  −2", w),
                "  @@ -2,7 +2,7 @@ fn first() {",
                "       let a = 1;",
                "       let b = 2;",
                "       let c = 3;",
                "  -    let shown = self.rows.min(20);",
                "  +    let shown = self.rows.min(rows.saturating_sub(CHROME));",
                "       let d = 4;",
                "       let e = 5;",
                "       let f = 6;",
                "  ┄┄┄ 13 unchanged lines ┄┄┄",
                "  @@ -22,5 +22,5 @@ fn second() {",
                "       step(11);",
                "       step(12);",
                "       step(13);",
                "  -    old_call(1);",
                "  +    new_call(1, 2);",
                "   }",
                "",
            ]
            .map(String::from),
        );
        let screen = lines(&mut h);
        assert_eq!(screen[..want.len()], want, "at {w}:\n{}", screen.join("\n"));
        assert_eq!(cursor(&h, diff), (3, 1), "on the file's line");
    }

    let want: Vec<(String, &str)> = vec![
        (short(&commit).into(), "delta-hash"),
        ("second: the diff".into(), "bold"),
        ("4 files".into(), "shadow"),
        ("+5".into(), "delta-added"),
        ("−5".into(), "delta-removed"),
        (
            format!(" 2026-11-21 10:30 · parent {}", short(&parent)),
            "shadow",
        ),
        ("4 of 4".into(), "shadow"),
        (rule("", 100), "shadow"),
        ("M".into(), "shadow"),
        ("src/lib.rs".into(), "delta-file"),
        ("+2".into(), "delta-added"),
        ("−2".into(), "delta-removed"),
        ("@@ -2,7 +2,7 @@".into(), "delta-hunk"),
        (" fn first() {".into(), "shadow"),
        (
            "-    let shown = self.rows.min(20);".into(),
            "delta-removed",
        ),
        ("20".into(), "delta-removed-word"),
        (
            "+    let shown = self.rows.min(rows.saturating_sub(CHROME));".into(),
            "delta-added",
        ),
        ("rows.saturating_sub(CHROME)".into(), "delta-added-word"),
        ("┄┄┄ 13 unchanged lines ┄┄┄".into(), "shadow"),
        ("@@ -22,5 +22,5 @@".into(), "delta-hunk"),
        (" fn second() {".into(), "shadow"),
        ("-    old_call(1);".into(), "delta-removed"),
        ("old_call".into(), "delta-removed-word"),
        ("+    new_call(1, 2);".into(), "delta-added"),
        ("new_call".into(), "delta-added-word"),
        (", 2".into(), "delta-added-word"),
    ];
    assert_eq!(styled(&mut h, diff), want);

    let t = h.text(diff).unwrap();
    let s = t.settings();
    assert!(s.read_only && s.cursor_visible, "read-only, with a cursor");
    assert_eq!(
        (s.wrap, s.line_numbers, s.undo_steps),
        (Wrap::Word, LineNumbers::Off, 0)
    );
}

#[test]
fn unequal_runs_of_removed_and_added_lines_have_no_changed_words() {
    let (repo, parent, commit) = four_files("unequal");
    let (mut h, diff) = diff_of(&repo, 0);
    let mut want = header(&commit, &parent, 1, 80).to_vec();
    want.extend(
        [
            &lr(" M  README.md", "+2  −1", 80),
            "  @@ -1,3 +1,4 @@",
            "   # Shop",
            "",
            "  -Sells things.",
            "  +Sells good things.",
            "  +Cheap.",
            "",
        ]
        .map(String::from),
    );
    let screen = lines(&mut h);
    assert_eq!(screen[..want.len()], want, "{}", screen.join("\n"));
    let words = styled(&mut h, diff);
    let words = words.iter().filter(|(_, f)| f.ends_with("-word"));
    assert_eq!(words.count(), 0, "one removed line against two added");
}

#[test]
fn n_and_shift_n_and_the_arrows_go_round_the_files_and_keep_the_cursor_on_the_file() {
    let (repo, parent, commit) = four_files("files");
    let (mut h, diff) = diff_of(&repo, 0);
    let at = |h: &mut Harness| {
        let screen = lines(h);
        let line = screen[1].clone();
        (line[line.len() - 6..].to_string(), screen[3].clone())
    };
    let file =
        |status: &str, path: &str, counts: &str| lr(&format!(" {status}  {path}"), counts, 80);
    keys(&mut h, "jjj");
    keys(&mut h, "n");
    assert_eq!(
        at(&mut h),
        ("2 of 4".into(), file("M", "docs/my notes.md", "+1  −1"))
    );
    assert_eq!(cursor(&h, diff), (3, 1));
    assert_eq!(
        lines(&mut h)[4..8],
        ["  @@ -1,2 +1,2 @@", "   one", "  -two", "  +2"]
    );
    keys(&mut h, "<Right>");
    assert_eq!(
        at(&mut h),
        ("3 of 4".into(), file("D", "gone.txt", "+0  −1"))
    );
    assert_eq!(lines(&mut h)[4..6], ["  @@ -1 +0,0 @@", "  -bye"]);
    assert_face(&mut h, diff, "D", "delta-removed");
    keys(&mut h, "n");
    assert_eq!(at(&mut h).0, "4 of 4");
    keys(&mut h, "jjjjj");
    keys(&mut h, "n");
    assert_eq!(
        at(&mut h),
        ("1 of 4".into(), file("M", "README.md", "+2  −1")),
        "round"
    );
    assert_eq!(cursor(&h, diff), (3, 1), "back on the file's line");
    keys(&mut h, "N");
    assert_eq!(at(&mut h).0, "4 of 4", "round the other way");
    keys(&mut h, "<Left><Left>");
    assert_eq!(at(&mut h).0, "2 of 4");
    assert_eq!(lines(&mut h)[..3], header(&commit, &parent, 2, 80));
}

#[test]
fn shift_j_and_shift_k_go_through_the_hunks() {
    let (repo, _, _) = four_files("hunks");
    let (mut h, diff) = diff_of(&repo, 3);
    keys(&mut h, "K");
    assert_eq!(said(&h), Some("No more hunks"));
    assert_eq!(cursor(&h, diff), (3, 1));
    keys(&mut h, "J");
    assert_eq!(cursor(&h, diff), (4, 2), "on the first hunk's @@");
    keys(&mut h, "J");
    assert_eq!(cursor(&h, diff), (14, 2), "the second");
    h.messages.clear();
    keys(&mut h, "J");
    assert_eq!(said(&h), Some("No more hunks"));
    assert_eq!(cursor(&h, diff), (14, 2), "it stays");
    keys(&mut h, "jjj");
    keys(&mut h, "K");
    assert_eq!(cursor(&h, diff), (14, 2), "back to its own hunk's top");
    keys(&mut h, "K");
    assert_eq!(cursor(&h, diff), (4, 2));
    // Vim's own motions stay.
    keys(&mut h, "G");
    assert_eq!(cursor(&h, diff).0, 20, "Vim's G");
    keys(&mut h, "gg");
    assert_eq!(cursor(&h, diff).0, 0, "Vim's gg");
}

#[test]
fn f_picks_one_of_the_commit_s_files() {
    let (repo, _, _) = four_files("pick");
    let (mut h, diff) = diff_of(&repo, 0);
    keys(&mut h, "f");
    assert_eq!(h.prompt_text(), Some(""));
    assert_eq!(
        h.prompt_candidates(),
        ["README.md", "docs/my notes.md", "gone.txt", "src/lib.rs"]
    );
    keys(&mut h, "lib");
    assert_eq!(h.prompt_candidates(), ["src/lib.rs"]);
    keys(&mut h, "<CR>");
    assert_eq!(h.prompt_text(), None);
    assert!(lines(&mut h)[1].ends_with("4 of 4"));
    assert!(lines(&mut h)[3].starts_with(" M  src/lib.rs"));
    assert_eq!(cursor(&h, diff), (3, 1), "on the file's line");

    // Only a file of the commit's will do.
    keys(&mut h, "fnowhere<CR>");
    assert_eq!(h.prompt_text(), Some("nowhere"), "refused");
    keys(&mut h, "<Esc>");
    assert_eq!(h.prompt_text(), None);
    assert!(lines(&mut h)[1].ends_with("4 of 4"), "still on it");
    // And a path with a space.
    keys(&mut h, "fmy notes<CR>");
    assert!(lines(&mut h)[3].starts_with(" M  docs/my notes.md"));
}

#[test]
fn ret_visits_the_line_in_the_working_file() {
    let (repo, _, _) = four_files("visit");
    let (mut h, diff) = diff_of(&repo, 0);
    let readme = repo.dir.join("README.md");
    // From line `line` of the diff: the file and the line RET goes to.
    let visit = |h: &mut Harness, line: usize| {
        h.show(diff, ShowIn::Current).unwrap();
        let w = h.focused().unwrap();
        let t = h.text_mut(diff).unwrap();
        let at = t.line_start(line);
        t.set_cursor(w, at);
        keys(h, "<CR>");
        let buf = h.focused_buffer().unwrap();
        let path = h.file(buf).map(|f| f.path.clone());
        (path, cursor_line(h, buf) + 1)
    };
    // The @@ line goes to the hunk's first line, a context line to itself, a removed line to
    // the line that stands where it was, and an added line to itself.
    for (line, want) in [(3, 1), (4, 1), (5, 1), (6, 2), (7, 3), (8, 3), (9, 4)] {
        assert_eq!(
            visit(&mut h, line),
            (Some(readme.clone()), want),
            "diff line {line}"
        );
    }
    assert_eq!(h.window_list().len(), 1, "in this window");

    // In the second hunk of src/lib.rs.
    h.show(diff, ShowIn::Current).unwrap();
    keys(&mut h, "nnn");
    let lib = repo.dir.join("src/lib.rs");
    for (line, want) in [
        (12, 8),
        (13, 22),
        (14, 22),
        (17, 24),
        (18, 25),
        (19, 25),
        (20, 26),
    ] {
        assert_eq!(
            visit(&mut h, line),
            (Some(lib.clone()), want),
            "diff line {line}"
        );
    }

    // A file the commit deleted isn't there to visit.
    h.show(diff, ShowIn::Current).unwrap();
    keys(&mut h, "N");
    assert!(lines(&mut h)[3].contains("gone.txt"));
    keys(&mut h, "j<CR>");
    assert_eq!(said(&h), Some("gone.txt isn't in the work tree"));
    assert_eq!(h.focused_buffer(), Some(diff));
}

#[test]
fn gy_copies_the_hash_b_goes_back_to_the_files_and_q_leaves_them_all() {
    let (repo, _, commit) = four_files("back");
    let (mut h, before) = harness(&repo, "README.md");
    delta(&mut h);
    keys(&mut h, "<CR>jj<CR>");
    let diff = h.find_buffer(DIFF_BUFFER).unwrap();
    keys(&mut h, "gy");
    let copied = h.fake_clipboard().take_writes();
    assert_eq!(
        copied.last().map(|r| r.text.as_str()),
        Some(commit.as_str())
    );
    assert_eq!(said(&h), Some(format!("Copied {commit}").as_str()));

    // Vim's y is still Vim's: yy copies the line.
    keys(&mut h, "jyy");
    assert_eq!(
        h.register('"').map(|r| r.text.as_str()),
        Some("  @@ -1 +0,0 @@\n")
    );
    // And its / search, whose n is delta's here.
    keys(&mut h, "gg/bye<CR>");
    assert_eq!(cursor(&h, diff), (5, 3));
    keys(&mut h, "v");
    assert_eq!(h.state(), die_core::State::Visual);
    keys(&mut h, "<Esc>");

    // b: the files, on the file the diff was of.
    keys(&mut h, "b");
    let files = h.find_buffer(FILES_BUFFER).unwrap();
    assert_eq!(h.focused_buffer(), Some(files));
    assert!(selected(&mut h, files).starts_with(" D   gone.txt"));
    // b again: the commits.
    keys(&mut h, "b");
    assert_eq!(h.focused_buffer(), h.find_buffer(LOG_BUFFER));
    // RET RET: a new diff in place of the old.
    keys(&mut h, "<CR><CR>");
    let again = h.find_buffer(DIFF_BUFFER).unwrap();
    assert_ne!(again, diff);
    assert!(!h.buffer_list().contains(&diff), "the old diff went");
    assert!(
        lines(&mut h)[3].contains("README.md"),
        "new files, on the first"
    );

    keys(&mut h, "q");
    for name in [LOG_BUFFER, FILES_BUFFER, DIFF_BUFFER] {
        assert_eq!(h.find_buffer(name), None, "{name} is gone");
    }
    assert_eq!(h.focused_buffer(), Some(before));
}

#[test]
fn a_rename_a_pure_rename_and_a_binary_file() {
    let repo = Repo::new("kinds");
    repo.write(
        "notes.md",
        "# Notes\n\nKeep the list short.\nOne line a day.\n",
    );
    repo.write("same.txt", "the same\ntext\nhere\n");
    repo.write("logo.png", b"\x89PNG\r\n\x1a\n\x00\x00\x00one".as_slice());
    let parent = repo.commit("first", D1);
    repo.git(&["mv", "notes.md", "usage.md"], D2);
    repo.write(
        "usage.md",
        "# Notes\n\nKeep the usage short.\nOne line a day.\n",
    );
    repo.git(&["mv", "same.txt", "kept.txt"], D2);
    repo.write("logo.png", b"\x89PNG\r\n\x1a\n\x00\x00\x00two".as_slice());
    let commit = repo.commit("second: moves", D2);
    let (mut h, _) = harness(&repo, "usage.md");
    delta(&mut h);
    keys(&mut h, "<CR>");
    let rows = rows_from(&mut h, 9);
    assert_eq!(
        rows,
        [
            file_row("R", "same.txt → kept.txt  100%", 0, 0, "", 80),
            binary_row("M", "logo.png", 80),
            file_row("R", "notes.md → usage.md  53%", 1, 1, "▰▰▰▰▰▰▰▰▰▰", 80),
        ],
        "{}",
        all(&mut h)
    );
    keys(&mut h, "<CR>");
    let diff = h.find_buffer(DIFF_BUFFER).unwrap();
    let screen = lines(&mut h);
    let head = [
        lr(
            &format!(" {}  second: moves", short(&commit)),
            "3 files  +1 −1",
            80,
        ),
        lr(
            &format!(" 2026-11-21 10:30 · parent {}", short(&parent)),
            "1 of 3",
            80,
        ),
        rule("", 80),
        lr(" R  same.txt → kept.txt  100% similar", "+0  −0", 80),
        "  No lines to show".into(),
        String::new(),
    ];
    assert_eq!(screen[..head.len()], head, "{}", screen.join("\n"));
    keys(&mut h, "n");
    let screen = lines(&mut h);
    assert_eq!(screen[3], lr(" M  logo.png", "binary", 80));
    assert_eq!(screen[4..6], ["  Binary file: nothing to show", ""]);
    assert_face(&mut h, diff, "binary", "shadow");
    keys(&mut h, "n");
    let screen = lines(&mut h);
    assert_eq!(
        screen[3],
        lr(" R  notes.md → usage.md  53% similar", "+1  −1", 80)
    );
    assert_eq!(
        screen[4..10],
        [
            "  @@ -1,4 +1,4 @@",
            "   # Notes",
            "",
            "  -Keep the list short.",
            "  +Keep the usage short.",
            "   One line a day."
        ]
    );
    assert_face(&mut h, diff, "R", "delta-ref");
    assert_face(&mut h, diff, "notes.md → usage.md", "delta-file");
    assert_face(&mut h, diff, "  53% similar", "shadow");
    assert_face(&mut h, diff, "list", "delta-removed-word");
    assert_face(&mut h, diff, "usage", "delta-added-word");
}

#[test]
fn a_merge_s_diff_is_against_its_first_parent_and_a_root_s_against_nothing() {
    let (repo, [root, _, merge]) = merged("parents");
    let (mut h, _) = harness(&repo, "src/lib.rs");
    delta(&mut h);
    keys(&mut h, "<CR><CR>");
    assert!(lines(&mut h)[0].starts_with(&format!(" {}  Merge 'topic'", short(&merge))));
    let line = lines(&mut h)[1].clone();
    assert_eq!(
        line,
        lr(
            &format!(" 2026-11-22 14:02 · first parent {}", short(&root)),
            "1 of 2",
            80
        )
    );
    keys(&mut h, "bbj<CR><CR>");
    let screen = lines(&mut h);
    let head = [
        lr(
            &format!(" {}  first: notes and the answer", short(&root)),
            "2 files  +7 −0",
            80,
        ),
        lr(" 2026-11-20 09:00 · root commit", "1 of 2", 80),
        rule("", 80),
        lr(" A  notes.md", "+4  −0", 80),
        "  @@ -0,0 +1,4 @@".into(),
        "  +# Notes".into(),
        "  +".into(),
    ];
    assert_eq!(screen[..head.len()], head, "{}", screen.join("\n"));
}

#[test]
fn a_file_without_a_last_newline_says_so() {
    let repo = Repo::new("newline");
    repo.write("a.txt", "keep\nold end");
    repo.commit("first", D1);
    repo.write("a.txt", "keep\nnew end");
    repo.commit("second: still no newline", D2);
    let (mut h, diff) = diff_of(&repo, 0);
    let screen = lines(&mut h);
    assert_eq!(
        screen[4..10],
        [
            "  @@ -1,2 +1,2 @@",
            "   keep",
            "  -old end",
            "  \\ No newline at end of file",
            "  +new end",
            "  \\ No newline at end of file",
        ],
        "{}",
        screen.join("\n")
    );
    assert_face(&mut h, diff, "\\ No newline at end of file", "shadow");
    assert_face(&mut h, diff, "old", "delta-removed-word");
    assert_face(&mut h, diff, "new", "delta-added-word");
}
