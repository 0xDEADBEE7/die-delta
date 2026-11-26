//! The files, `*delta files*`: a merge's, a root commit's and an ordinary commit's header and
//! rows at 80 and 100 columns with their faces, a rename, a binary file and a path with spaces,
//! which branches have the commit, the message, a cut subject and `M`, the keys that move and the
//! path filter, `b`, `r` and the yanks, and the uncommitted changes with an untracked file, an
//! unmerged conflict and a rebase in progress.

use die_test_cap as _;

mod common;
use common::*;
use die_core::{Harness, LineNumbers, Wrap};
use die_delta::{FILES_BUFFER, LOG_BUFFER};

const MERGE_WHAT: &str = "merge · listing the diff against its first parent";

/// Open the selected commit's files: their buffer.
fn open(h: &mut Harness) -> die_core::BufferId {
    keys(h, "<CR>");
    let files = h.find_buffer(FILES_BUFFER).expect("*delta files*");
    assert_eq!(h.focused_buffer(), Some(files));
    files
}

#[test]
fn a_merge_s_files_at_80_and_100_columns_with_their_faces() {
    let (repo, [_, _, merge]) = merged("merge");
    let (mut h, _) = harness(&repo, "src/lib.rs");
    delta(&mut h);
    let files = open(&mut h);
    let m8 = short(&merge);
    let subject = "Merge 'topic': notes become usage";
    for w in [80, 100] {
        h.set_window_size(w, 24);
        let header = format!(" {m8}  2026-11-22 14:02  {MERGE_WHAT}");
        let want = [
            rule(&format!("delta · shop · {m8}"), w),
            fit(&header, "‹main›", w),
            " on main · in 0 other branches".into(),
            format!(" {subject}"),
            rule("", w),
            lr(" /", "2 files  +2 −1   1 of 2", w),
            rule("", w),
            file_columns(w),
            rule("", w),
            file_row("A", "src/new.rs", 1, 0, "▰▰▰▰▰", w),
            file_row("R", "notes.md → usage.md  53%", 1, 1, "▰▰▰▰▰▰▰▰▰▰", w),
            String::new(),
        ];
        let screen = lines(&mut h);
        assert_eq!(screen[..want.len()], want, "at {w}:\n{}", screen.join("\n"));
        if w == 80 {
            assert!(
                want[1].ends_with("its first… ‹main›"),
                "cut at 80: {}",
                want[1]
            );
        } else {
            assert!(want[1].contains(MERGE_WHAT), "whole at 100");
        }
    }

    h.set_window_size(80, 24);
    let title = format!(" delta · shop · {m8}");
    let what = format!("{}…", MERGE_WHAT.chars().take(42).collect::<String>());
    let want: Vec<(String, &str)> = vec![
        ("─".repeat(27), "shadow"),
        (title, "bold"),
        ("─".repeat(28), "shadow"),
        (m8.into(), "delta-hash"),
        ("2026-11-22 14:02".into(), "delta-date"),
        (what, "shadow"),
        ("‹main›".into(), "delta-ref"),
        (" on main · in 0 other branches".into(), "shadow"),
        (subject.into(), "bold"),
        (rule("", 80), "shadow"),
        ("2 files".into(), "shadow"),
        ("+2".into(), "delta-added"),
        ("−1".into(), "delta-removed"),
        ("   1 of 2".into(), "shadow"),
        (rule("", 80), "shadow"),
        (file_columns(80), "shadow"),
        (rule("", 80), "shadow"),
        (file_row("A", "src/new.rs", 1, 0, "▰▰▰▰▰", 80), "highlight"),
        ("A".into(), "delta-added"),
        ("1".into(), "delta-added"),
        ("0".into(), "delta-removed"),
        ("▰▰▰▰▰".into(), "delta-added"),
        ("R".into(), "delta-ref"),
        ("  53%".into(), "shadow"),
        ("1".into(), "delta-added"),
        ("1".into(), "delta-removed"),
        ("▰▰▰▰▰".into(), "delta-added"),
        ("▰▰▰▰▰".into(), "delta-removed"),
    ];
    assert_eq!(styled(&mut h, files), want);

    let t = h.text(files).unwrap();
    let s = t.settings();
    assert!(s.read_only && !s.cursor_visible);
    assert_eq!(
        (s.wrap, s.line_numbers, s.undo_steps),
        (Wrap::Off, LineNumbers::Off, 0)
    );
}

#[test]
fn a_root_commit_a_binary_file_and_a_path_with_spaces() {
    let repo = Repo::new("root");
    repo.write("docs/my notes.md", "one\ntwo\nthree\n");
    repo.write(
        "logo.png",
        b"\x89PNG\r\n\x1a\n\x00\x00\x00binary".as_slice(),
    );
    repo.write("src/lib.rs", "a\nb\nc\nd\n");
    let root = repo.commit("root: a | b and 100% of it", D1);
    repo.write("docs/my notes.md", "one\n2\nthree\nfour\n");
    repo.write("logo.png", b"\x89PNG\r\n\x1a\n\x00\x00\x00other".as_slice());
    std::fs::remove_file(repo.dir.join("src/lib.rs")).unwrap();
    repo.write("src/new place.rs", "x\n");
    let next = repo.commit("next: every kind of change", D2);
    let (mut h, _) = harness(&repo, "docs/my notes.md");
    delta(&mut h);

    // The newest: a change, a binary change, a delete and an add.
    let files = open(&mut h);
    let screen = lines(&mut h);
    let want = [
        rule(&format!("delta · shop · {}", short(&next)), 80),
        lr(
            &format!(" {}  2026-11-21 10:30", short(&next)),
            "‹main›",
            80,
        ),
        " on main · in 0 other branches".into(),
        " next: every kind of change".into(),
        rule("", 80),
        lr(" /", "4 files  +3 −5   1 of 4", 80),
        rule("", 80),
        file_columns(80),
        rule("", 80),
        file_row("M", "docs/my notes.md", 2, 1, "▰▰▰▰▰▰▰▰", 80),
        binary_row("M", "logo.png", 80),
        file_row("D", "src/lib.rs", 0, 4, "▰▰▰▰▰▰▰▰▰▰", 80),
        file_row("A", "src/new place.rs", 1, 0, "▰▰▰", 80),
        String::new(),
    ];
    assert_eq!(screen[..want.len()], want, "{}", screen.join("\n"));
    // The counts' and `binary`'s faces are on them, not on the spaces before them.
    let styled = styled(&mut h, files);
    let faces: Vec<(&str, &str)> = styled
        .iter()
        .filter(|(t, _)| t.len() == 1 || t.trim() == "binary")
        .map(|(t, f)| (t.as_str(), *f))
        .collect();
    assert_eq!(
        faces,
        [
            ("M", "shadow"),
            ("2", "delta-added"),
            ("1", "delta-removed"),
            ("M", "shadow"),
            ("binary", "shadow"),
            ("D", "delta-removed"),
            ("0", "delta-added"),
            ("4", "delta-removed"),
            ("A", "delta-added"),
            ("1", "delta-added"),
            ("0", "delta-removed"),
        ]
    );

    // The root: every file added, the binary one too, and a `|` and a `%` in its subject.
    keys(&mut h, "bj");
    open(&mut h);
    let screen = lines(&mut h);
    let header = format!(" {}  2026-11-20 09:00  root commit", short(&root));
    let want = [
        rule(&format!("delta · shop · {}", short(&root)), 80),
        header,
        " on main · in 0 other branches".into(),
        " root: a | b and 100% of it".into(),
        rule("", 80),
        lr(" /", "3 files  +7 −0   1 of 3", 80),
        rule("", 80),
        file_columns(80),
        rule("", 80),
        file_row("A", "docs/my notes.md", 3, 0, "▰▰▰▰▰▰▰▰", 80),
        binary_row("A", "logo.png", 80),
        file_row("A", "src/lib.rs", 4, 0, "▰▰▰▰▰▰▰▰▰▰", 80),
        String::new(),
    ];
    assert_eq!(screen[..want.len()], want, "{}", screen.join("\n"));
}

#[test]
fn the_branches_line_says_which_branches_have_the_commit() {
    let (repo, [root, topic, merge]) = merged("branches");
    repo.git(&["branch", "keep", &root], D3);
    repo.git(&["checkout", "-q", "-b", "side", &root], D4);
    repo.write("side.txt", "side\n");
    let side = repo.commit("side: not on main", D4);
    repo.git(&["checkout", "-q", "main"], D4);
    let (mut h, _) = harness(&repo, "src/lib.rs");
    delta(&mut h);
    let e9 = |h: &mut Harness| lines(h)[2].clone();

    // The root: on main, and on topic, keep and side.
    keys(&mut h, "j");
    open(&mut h);
    assert_eq!(e9(&mut h), " on main · in 3 other branches");
    // The merge: on main alone.
    keys(&mut h, "bk");
    open(&mut h);
    assert_eq!(
        lines(&mut h)[0],
        rule(&format!("delta · shop · {}", short(&merge)), 80)
    );
    assert_eq!(e9(&mut h), " on main · in 0 other branches");
    // A commit main hasn't got, which git's search finds by its hash.
    keys(&mut h, "b/");
    keys(&mut h, short(&side));
    keys(&mut h, "<CR>");
    assert_eq!(lines(&mut h)[3], " side: not on main", "{}", all(&mut h));
    assert_eq!(e9(&mut h), " not on main · in 1 branch");

    // With HEAD detached, only how many.
    keys(&mut h, "q");
    repo.git(&["checkout", "-q", "--detach", &topic], D5);
    let log = delta(&mut h);
    let branch = lines(&mut h)[1].clone();
    assert!(
        branch.starts_with(&format!(" detached at {} · ", short(&topic))),
        "{branch}"
    );
    assert!(selected(&mut h, log).contains(short(&topic)));
    open(&mut h);
    assert_eq!(e9(&mut h), " in 2 branches", "main and topic");
}

#[test]
fn the_message_shows_two_lines_and_m_toggles_the_rest() {
    let repo = Repo::new("message");
    repo.write("a.txt", "a\n");
    repo.commit("short: two lines\n\nLine one.\nLine two.\n", D1);
    repo.write("a.txt", "b\n");
    let message = "long: five lines\n\nLine one.\nLine two.\n\nLine four.\nLine five.\n";
    let long = repo.commit(message, D2);
    let (mut h, _) = harness(&repo, "a.txt");
    delta(&mut h);
    let files = open(&mut h);
    let screen = lines(&mut h);
    let head = [
        rule(&format!("delta · shop · {}", short(&long)), 80),
        lr(
            &format!(" {}  2026-11-21 10:30", short(&long)),
            "‹main›",
            80,
        ),
        " on main · in 0 other branches".into(),
        " long: five lines".into(),
        String::new(),
        " Line one.".into(),
        lr(" Line two.", "… 3 more lines  M", 80),
        rule("", 80),
        lr(" /", "1 file  +1 −1   1 of 1", 80),
    ];
    assert_eq!(screen[..head.len()], head, "{}", screen.join("\n"));
    assert_face(&mut h, files, "… 3 more lines  M", "shadow");
    assert_face(&mut h, files, "long: five lines", "bold");

    // M: all of it, blank lines kept, and the rows move down.
    keys(&mut h, "M");
    let screen = lines(&mut h);
    let all = [
        " long: five lines",
        "",
        " Line one.",
        " Line two.",
        "",
        " Line four.",
        " Line five.",
    ];
    assert_eq!(screen[3..10], all, "{}", screen.join("\n"));
    assert_eq!(screen[10], rule("", 80));
    assert_eq!(screen[15], file_row("M", "a.txt", 1, 1, "▰▰▰▰▰▰▰▰▰▰", 80));
    keys(&mut h, "M");
    assert_eq!(lines(&mut h)[..head.len()], head);

    // Two lines of body are shown whole, with nothing more to say.
    keys(&mut h, "bj");
    open(&mut h);
    let screen = lines(&mut h);
    assert_eq!(
        screen[3..8],
        [
            " short: two lines",
            "",
            " Line one.",
            " Line two.",
            &rule("", 80)
        ],
        "{}",
        screen.join("\n")
    );
}

#[test]
fn a_cut_subject_shows_the_hint_and_m_wraps_the_whole_message() {
    let repo = Repo::new("subject");
    let subject = "Merge branch 'topic/long-subjects': a subject past the edge of the window \
                   shows its end when M wraps it";
    let body = "A body line as long as the subject, which the window cuts as well, and which M \
                wraps at its edge too.";
    repo.write("a.txt", "a\n");
    repo.commit(&format!("{subject}\n\n{body}\n"), D1);
    repo.write("a.txt", "b\n");
    repo.commit(subject, D2);
    let (mut h, _) = harness(&repo, "a.txt");
    delta(&mut h);

    // No body: the subject is cut, which is a cut message all the same.
    let files = open(&mut h);
    let cut = [fit(&format!(" {subject}"), "… more  M", 80), rule("", 80)];
    assert_eq!(lines(&mut h)[3..5], cut, "{}", all(&mut h));
    assert_face(&mut h, files, "… more  M", "shadow");

    // M: the whole subject, wrapped at the window's width, each line in bold.
    keys(&mut h, "M");
    let wrapped = [
        " Merge branch 'topic/long-subjects': a subject past the edge of the window",
        " shows its end when M wraps it",
        &rule("", 80),
    ];
    assert_eq!(lines(&mut h)[3..6], wrapped, "{}", all(&mut h));
    for line in &wrapped[..2] {
        assert_face(&mut h, files, line.trim_start(), "bold");
    }
    h.set_window_size(50, 24);
    let narrow = [
        " Merge branch 'topic/long-subjects': a subject",
        " past the edge of the window shows its end when M",
        " wraps it",
        &rule("", 50),
    ];
    assert_eq!(lines(&mut h)[3..7], narrow, "{}", all(&mut h));
    keys(&mut h, "M");
    let cut = [fit(&format!(" {subject}"), "… more  M", 50), rule("", 50)];
    assert_eq!(lines(&mut h)[3..5], cut);

    // With a body, the hint ends its last line, and M shows the body, wrapped too, after the
    // whole subject.
    h.set_window_size(80, 24);
    keys(&mut h, "bj");
    open(&mut h);
    let cut = [
        fit(&format!(" {subject}"), "", 80),
        String::new(),
        fit(&format!(" {body}"), "… more  M", 80),
        rule("", 80),
    ];
    assert_eq!(lines(&mut h)[3..7], cut, "{}", all(&mut h));
    keys(&mut h, "M");
    let whole = [
        wrapped[0],
        wrapped[1],
        "",
        " A body line as long as the subject, which the window cuts as well, and which M",
        " wraps at its edge too.",
        &rule("", 80),
    ];
    assert_eq!(lines(&mut h)[3..9], whole, "{}", all(&mut h));
}

#[test]
fn j_k_pages_and_the_path_filter_move_through_the_files() {
    let repo = Repo::new("many");
    repo.write("seed.txt", "seed\n");
    repo.commit("seed", D1);
    for i in 1..=25 {
        repo.write(&format!("src/f{i:02}.rs"), "x\n".repeat(i));
    }
    repo.write("docs/guide.md", "guide\n");
    repo.commit("many: twenty-six files", D2);
    let (mut h, _) = harness(&repo, "seed.txt");
    delta(&mut h);
    let files = open(&mut h);
    let sel = |h: &mut Harness| {
        let s = selected(h, files);
        s.split_whitespace().nth(1).unwrap_or_default().to_string()
    };
    let counter = |h: &mut Harness| {
        let line = lines(h)[5].clone();
        line[line.rfind("   ").unwrap() + 3..].to_string()
    };
    // Four lines of header and five of chrome: 15 rows of 24.
    assert_eq!(rows_from(&mut h, 9).len(), 15, "{}", all(&mut h));
    assert_eq!(
        (sel(&mut h), counter(&mut h)),
        ("docs/guide.md".into(), "1 of 26".into())
    );
    keys(&mut h, "j<Down><C-n>");
    assert_eq!(
        (sel(&mut h), counter(&mut h)),
        ("src/f03.rs".into(), "4 of 26".into())
    );
    keys(&mut h, "k<Up><C-p>");
    assert_eq!(sel(&mut h), "docs/guide.md");
    keys(&mut h, "J");
    assert_eq!(
        (sel(&mut h), counter(&mut h)),
        ("src/f15.rs".into(), "16 of 26".into())
    );
    assert!(lines(&mut h)[9].contains("src/f01.rs"), "scrolled by one");
    keys(&mut h, "JJ");
    assert_eq!(sel(&mut h), "src/f25.rs", "the last");
    keys(&mut h, "K");
    assert_eq!(sel(&mut h), "src/f10.rs");

    // `/` filters by path; the counter counts what's kept.
    keys(&mut h, "/f2");
    assert_eq!(
        lines(&mut h)[5],
        lr(" /f2▏", "26 files  +326 −0   1 of 6", 80)
    );
    assert_face(&mut h, files, " /f2▏", "delta-search");
    assert_eq!(rows_from(&mut h, 9).len(), 6);
    assert_eq!(sel(&mut h), "src/f20.rs");
    keys(&mut h, "<Down><Down>");
    assert_eq!(counter(&mut h), "3 of 6");
    keys(&mut h, "9");
    assert_eq!(lines(&mut h)[9], " No file matches", "{}", all(&mut h));
    keys(&mut h, "<BS>");
    assert_eq!(rows_from(&mut h, 9).len(), 6);
    keys(&mut h, "9<Esc>");
    assert_eq!(
        lines(&mut h)[5],
        lr(" /f29", "26 files  +326 −0   0 of 0", 80)
    );
    assert_eq!(lines(&mut h)[9], " No file matches");
    keys(&mut h, "<CR>");
    assert_eq!(said(&h), Some("No file selected"));
    keys(&mut h, "d");
    assert_eq!(rows_from(&mut h, 9).len(), 15);
    assert_eq!(counter(&mut h), "1 of 26");
    // `a` searches too, as delta had it.
    keys(&mut h, "aguide<CR>");
    let diff = h.find_buffer(die_delta::DIFF_BUFFER).expect("its diff");
    assert_eq!(h.focused_buffer(), Some(diff));
    assert!(lines(&mut h)[3].contains("docs/guide.md"));
}

#[test]
fn b_goes_back_to_the_commits_on_the_same_commit_and_runs_git_again() {
    let (repo, [root, _, merge]) = merged("back");
    let (mut h, _) = harness(&repo, "src/lib.rs");
    let log = delta(&mut h);
    keys(&mut h, "j");
    open(&mut h);
    repo.write("src/lib.rs", "later\n");
    let later = repo.commit("later: made while looking", D4);
    keys(&mut h, "b");
    assert_eq!(h.focused_buffer(), Some(log));
    let rows = rows_from(&mut h, 7);
    assert_eq!(rows.len(), 3, "the new commit too: {rows:?}");
    assert!(rows[0].contains(short(&later)) && rows[1].contains(short(&merge)));
    assert!(
        selected(&mut h, log).contains(short(&root)),
        "still on the root"
    );
    // `b` in the commits has nowhere to go.
    let log_keys = h.type_keys("b").unwrap();
    assert!(log_keys[0].errors.is_empty());
    assert!(
        h.find_buffer(FILES_BUFFER).is_some(),
        "the files stay till the next RET"
    );
    assert_eq!(h.focused_buffer(), Some(log));
}

#[test]
fn y_shift_y_and_r_in_the_files() {
    let (repo, [root, _, _]) = merged("files-yank");
    let (mut h, _) = harness(&repo, "src/lib.rs");
    delta(&mut h);
    keys(&mut h, "j");
    open(&mut h);
    keys(&mut h, "y");
    let copied = h.fake_clipboard().take_writes();
    assert_eq!(copied.last().map(|r| r.text.as_str()), Some(root.as_str()));
    assert_eq!(said(&h), Some(format!("Copied {root}").as_str()));
    keys(&mut h, "Y");
    let want = format!("{} (\"first: notes and the answer\")", short(&root));
    let copied = h.fake_clipboard().take_writes();
    assert_eq!(copied.last().map(|r| r.text.as_str()), Some(want.as_str()));

    // r: git again, for the branches too.
    assert_eq!(lines(&mut h)[2], " on main · in 1 other branch");
    repo.git(&["branch", "more", &root], D4);
    keys(&mut h, "r");
    assert_eq!(lines(&mut h)[2], " on main · in 2 other branches");
}

#[test]
fn uncommitted_changes_with_an_untracked_file_and_an_unmerged_conflict() {
    let repo = Repo::new("conflict");
    repo.write("both.txt", "base\n");
    repo.write("notes.md", "one\ntwo\n");
    repo.commit("base", D1);
    repo.git(&["checkout", "-q", "-b", "other"], D2);
    repo.write("both.txt", "theirs\n");
    repo.commit("other: theirs", D2);
    repo.git(&["checkout", "-q", "main"], D3);
    repo.write("both.txt", "ours\n");
    repo.commit("main: ours", D3);
    let (merged, _) = repo.try_git(&["merge", "-q", "other"], D4);
    assert!(!merged, "a conflict");
    repo.write("notes.md", "one\n2\nthree\n");
    repo.write("todo.txt", "milk\n");
    let (mut h, _) = harness(&repo, "notes.md");
    let log = delta(&mut h);

    // The row: how many files and how many unmerged, then the merge, then the counts.
    let row = lr(
        " ◌  ········  now               Uncommitted changes (3 files, 1 … · merge",
        "+7 −1",
        80,
    );
    assert_eq!(lines(&mut h)[7], row, "{}", all(&mut h));
    assert_face(&mut h, log, " · merge", "delta-banner");
    assert_face(&mut h, log, "◌", "shadow");
    assert_face(&mut h, log, "········", "shadow");
    h.set_window_size(100, 24);
    let row = lr(
        " ◌  ········  now               Uncommitted changes (3 files, 1 unmerged) · merge",
        "+7 −1",
        100,
    );
    assert_eq!(lines(&mut h)[7], row, "{}", all(&mut h));
    h.set_window_size(80, 24);

    let files = open(&mut h);
    let want = [
        rule("delta · shop · uncommitted", 80),
        " uncommitted changes against HEAD · merge".into(),
        " Uncommitted changes (3 files, 1 unmerged)".into(),
        rule("", 80),
        lr(" /", "3 files  +7 −1   1 of 3", 80),
        rule("", 80),
        file_columns(80),
        rule("", 80),
        file_row("U", "both.txt", 4, 0, "▰▰▰▰▰▰▰▰▰▰", 80),
        file_row("M", "notes.md", 2, 1, "▰▰▰▰▰▰▰▰", 80),
        file_row("?", "todo.txt", 1, 0, "▰▰▰", 80),
        String::new(),
    ];
    let screen = lines(&mut h);
    assert_eq!(screen[..want.len()], want, "{}", screen.join("\n"));
    assert_face(&mut h, files, " · merge", "delta-banner");
    assert_face(&mut h, files, "U", "delta-banner");
    assert_face(&mut h, files, "?", "delta-added");
    keys(&mut h, "y");
    assert_eq!(said(&h), Some("Nothing to copy: uncommitted changes"));

    // The conflict's diff: the markers, against HEAD.
    keys(&mut h, "<CR>");
    let screen = lines(&mut h);
    let want = [
        lr(" Uncommitted changes", "3 files  +7 −1", 80),
        lr(" against HEAD · merge", "1 of 3", 80),
        rule("", 80),
        lr(" U  both.txt", "+4  −0", 80),
        "  @@ -1 +1,5 @@".into(),
        "  +<<<<<<< HEAD".into(),
        "   ours".into(),
        "  +=======".into(),
        "  +theirs".into(),
        "  +>>>>>>> other".into(),
        String::new(),
    ];
    assert_eq!(screen[..want.len()], want, "{}", screen.join("\n"));

    // r in the files runs git for the work tree again.
    keys(&mut h, "b");
    std::fs::remove_file(repo.dir.join("todo.txt")).unwrap();
    keys(&mut h, "r");
    assert_eq!(
        lines(&mut h)[2],
        " Uncommitted changes (2 files, 1 unmerged)"
    );
    assert_eq!(rows_from(&mut h, 8).len(), 2);
    keys(&mut h, "b");
    let row = lr(
        " ◌  ········  now               Uncommitted changes (2 files, 1 … · merge",
        "+6 −1",
        80,
    );
    assert_eq!(lines(&mut h)[7], row);
}

#[test]
fn a_rebase_in_progress_shows_its_step() {
    let repo = Repo::new("rebase");
    repo.write("f.txt", "1\n");
    repo.commit("base", D1);
    repo.git(&["checkout", "-q", "-b", "feature"], D2);
    repo.write("g1.txt", "g1\n");
    repo.commit("feature: one", D2);
    repo.write("f.txt", "feature\n");
    repo.commit("feature: two", D2);
    repo.write("g3.txt", "g3\n");
    repo.commit("feature: three", D2);
    repo.git(&["checkout", "-q", "main"], D3);
    repo.write("f.txt", "main\n");
    repo.commit("main: change", D3);
    repo.git(&["checkout", "-q", "feature"], D4);
    let (rebased, _) = repo.try_git(&["rebase", "main"], D4);
    assert!(!rebased, "stopped at the second step");
    let head = repo.rev("HEAD");
    let (mut h, _) = harness(&repo, "f.txt");
    let log = delta(&mut h);
    let screen = lines(&mut h);
    // Too long for the keys' hints beside it, which give way.
    let branch = format!(
        " detached at {} · first-parent (gp) · 3 commits",
        short(&head)
    );
    assert_eq!(screen[1], branch);
    let row = lr(
        " ◌  ········  now               Uncommitted changes (1 file… · rebase 2/3",
        "+4 −0",
        80,
    );
    assert_eq!(screen[7], row, "{}", screen.join("\n"));
    assert_face(&mut h, log, " · rebase 2/3", "delta-banner");

    let files = open(&mut h);
    let screen = lines(&mut h);
    assert_eq!(screen[0], rule("delta · shop · uncommitted", 80));
    assert_eq!(screen[1], " uncommitted changes against HEAD · rebase 2/3");
    assert_eq!(screen[2], " Uncommitted changes (1 file, 1 unmerged)");
    assert_eq!(screen[8], file_row("U", "f.txt", 4, 0, "▰▰▰▰▰▰▰▰▰▰", 80));
    assert_face(&mut h, files, " · rebase 2/3", "delta-banner");

    // The commit the rebase made: on no branch yet.
    keys(&mut h, "bj");
    assert_eq!(h.focused_buffer(), Some(log));
    open(&mut h);
    assert_eq!(lines(&mut h)[2], " in 0 branches");
    assert_eq!(lines(&mut h)[3], " feature: one");
    keys(&mut h, "q");
    assert_eq!(h.find_buffer(LOG_BUFFER), None);
}

#[test]
fn a_commit_with_no_files_says_so() {
    let repo = Repo::new("nofiles");
    repo.write("a.txt", "a\n");
    repo.commit("first", D1);
    repo.git(
        &[
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "empty: nothing in it",
        ],
        D2,
    );
    let (mut h, _) = harness(&repo, "a.txt");
    delta(&mut h);
    let files = open(&mut h);
    let screen = lines(&mut h);
    assert_eq!(screen[5], lr(" /", "0 files  +0 −0   0 of 0", 80));
    assert_eq!(screen[9..11], [" No files", ""], "{}", screen.join("\n"));
    assert_face(&mut h, files, " No files", "shadow");
    keys(&mut h, "<CR>");
    assert_eq!(said(&h), Some("No file selected"));
    assert_eq!(h.focused_buffer(), Some(files));
}

#[test]
fn b_with_the_commits_gone_says_so_and_q_still_quits() {
    let (repo, _) = merged("nolog");
    let (mut h, file) = harness(&repo, "src/lib.rs");
    let log = delta(&mut h);
    let files = open(&mut h);
    h.kill(log);
    h.run_until_idle();
    keys(&mut h, "b");
    assert_eq!(said(&h), Some("No *delta* to go back to"));
    assert_eq!(h.focused_buffer(), Some(files));
    keys(&mut h, "q");
    assert_eq!(h.find_buffer(FILES_BUFFER), None);
    assert_eq!(h.focused_buffer(), Some(file));
}

#[test]
fn uncommitted_renames_and_deletes_staged_or_not() {
    let repo = Repo::new("work");
    repo.write("old name.txt", "one\ntwo\nthree\nfour\n");
    repo.write("doomed.txt", "a\nb\n");
    repo.commit("first", D1);
    repo.git(&["mv", "old name.txt", "new name.txt"], D2);
    repo.write("new name.txt", "one\ntwo\nthree\nfour!\n");
    std::fs::remove_file(repo.dir.join("doomed.txt")).unwrap();
    let (mut h, _) = harness(&repo, "new name.txt");
    delta(&mut h);
    let work = lr(
        " ◌  ········  now               Uncommitted changes (2 files)",
        "+1 −3",
        80,
    );
    assert_eq!(lines(&mut h)[7], work, "{}", all(&mut h));
    open(&mut h);
    let rows = rows_from(&mut h, 8);
    assert_eq!(
        rows,
        [
            file_row("D", "doomed.txt", 0, 2, "▰▰▰▰▰▰▰▰▰▰", 80),
            file_row(
                "R",
                "old name.txt → new name.txt  70%",
                1,
                1,
                "▰▰▰▰▰▰▰▰▰▰",
                80
            ),
        ],
        "{}",
        all(&mut h)
    );
    keys(&mut h, "<CR>");
    assert_eq!(lines(&mut h)[4..7], ["  @@ -1,2 +0,0 @@", "  -a", "  -b"]);
    keys(&mut h, "n");
    let screen = lines(&mut h);
    let file = lr(" R  old name.txt → new name.txt  70% similar", "+1  −1", 80);
    assert_eq!(screen[3], file);
    assert_eq!(
        screen[4..10],
        [
            "  @@ -1,4 +1,4 @@",
            "   one",
            "   two",
            "   three",
            "  -four",
            "  +four!"
        ],
        "{}",
        screen.join("\n")
    );
}

#[test]
fn a_path_in_two_rows_opens_the_row_selected() {
    let repo = Repo::new("twice");
    repo.write("a.txt", "a\n");
    repo.write("secret.env", "TOKEN=1\nB=2\n");
    repo.commit("first", D1);
    // Out of the index but still on disk: deleted, and untracked.
    repo.git(&["rm", "--cached", "-q", "secret.env"], D2);
    let (mut h, _) = harness(&repo, "a.txt");
    delta(&mut h);
    let files = open(&mut h);
    let rows = [
        file_row("D", "secret.env", 0, 2, "▰▰▰▰▰▰▰▰▰▰", 80),
        file_row("?", "secret.env", 2, 0, "▰▰▰▰▰▰▰▰▰▰", 80),
    ];
    assert_eq!(rows_from(&mut h, 8), rows, "{}", all(&mut h));
    keys(&mut h, "j<CR>");
    let screen = lines(&mut h);
    assert_eq!(screen[1], lr(" against HEAD", "2 of 2", 80));
    assert_eq!(screen[3], lr(" ?  secret.env", "+2  −0", 80));
    assert_eq!(screen[5], "  +TOKEN=1", "{}", screen.join("\n"));
    keys(&mut h, "b");
    assert_eq!(
        selected(&mut h, files),
        rows[1],
        "still on the untracked row"
    );
    // `f` tells the two apart by their status.
    keys(&mut h, "<CR>f");
    assert_eq!(h.prompt_candidates(), ["secret.env (D)", "secret.env (?)"]);
    keys(&mut h, "(D)<CR>");
    let screen = lines(&mut h);
    assert_eq!(screen[1], lr(" against HEAD", "1 of 2", 80));
    assert_eq!(screen[5], "  -TOKEN=1", "{}", screen.join("\n"));
}

#[test]
fn files_touched_but_not_changed_leave_the_index_alone() {
    let (repo, _) = history("index");
    // Their stat changes but not their text, which a diff that refreshes the index would write.
    let then = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    for path in ["usage.md", "src/new.rs"] {
        let file = std::fs::File::options()
            .write(true)
            .open(repo.dir.join(path));
        file.unwrap().set_modified(then).unwrap();
    }
    repo.write("src/lib.rs", "pub fn answer() -> u32 {\n    44\n}\n");
    let index = repo.dir.join(".git/index");
    let state = || {
        let modified = std::fs::metadata(&index).unwrap().modified().unwrap();
        (modified, std::fs::read(&index).unwrap())
    };
    let before = state();
    let (mut h, _) = harness(&repo, "usage.md");
    delta(&mut h);
    let work = lr(
        " ◌  ········  now               Uncommitted changes (1 file)",
        "+1 −1",
        80,
    );
    assert_eq!(lines(&mut h)[7], work, "{}", all(&mut h));
    open(&mut h);
    let row = file_row("M", "src/lib.rs", 1, 1, "▰▰▰▰▰▰▰▰▰▰", 80);
    assert_eq!(rows_from(&mut h, 8), [row], "{}", all(&mut h));
    keys(&mut h, "<CR>");
    assert_eq!(lines(&mut h)[3], lr(" M  src/lib.rs", "+1  −1", 80));
    assert!(state() == before, "the index is as it was");
}
