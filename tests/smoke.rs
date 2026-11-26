//! delta in a harness with die-vim, on a small repo made in a temporary directory: the commits,
//! `RET` to a merge's files, `RET` to a file's diff, `n` to the next file and `J` to its hunk, `b`
//! back to the files, and `q` out of all three. And a directory that isn't in a repo.

use die_test_cap as _;

mod common;
use common::*;
use die_core::Args;
use die_delta::{DIFF_BUFFER, Delta, FILES_BUFFER, LOG_BUFFER, Options, faces};

#[test]
fn the_commits_then_a_merge_s_files_then_their_diffs_and_q_leaves_them_all() {
    let (repo, [first, _, merge]) = merged("smoke");
    let (mut h, file) = harness(&repo, "src/lib.rs");
    h.run("delta", &Args::default()).unwrap();
    h.run_until_idle();
    let log = h.find_buffer(LOG_BUFFER).expect("*delta*");
    assert_eq!(h.focused_buffer(), Some(log), "in this window");
    assert_eq!(h.window_list().len(), 1, "never a split");

    // The commits: the first-parent line, the merge selected.
    let screen = lines(&mut h);
    let all = screen.join("\n");
    let (m8, f8) = (&merge[..8], &first[..8]);
    let subject = "Merge 'topic': notes become usage";
    let rows = [
        lr(
            &format!(" ◆  {m8}  2026-11-22 14:02  {subject}"),
            "‹main›",
            80,
        ),
        format!(" ●  {f8}  2026-11-20 09:00  first: notes and the answer"),
    ];
    assert_eq!(screen[0], rule("delta · shop", 80), "{all}");
    let branch = " main · first-parent (gp) · 2 commits";
    assert_eq!(
        screen[1],
        lr(branch, "/ find   y yank   r refresh", 80),
        "{all}"
    );
    assert_eq!(screen[3], " /", "{all}");
    assert_eq!(
        screen[5], "    HASH      DATE              SUBJECT",
        "{all}"
    );
    assert_eq!(screen[7..10], [&rows[0], &rows[1], ""], "{all}");
    let styled = faces(&mut h, log).unwrap();
    for (text, face) in [
        ("◆", "delta-merge"),
        ("●", "delta-commit"),
        (m8, "delta-hash"),
        ("2026-11-22 14:02", "delta-date"),
        ("‹main›", "delta-ref"),
    ] {
        let found = styled
            .iter()
            .any(|(t, f)| t.trim_end() == text && *f == face);
        assert!(found, "{text} in {face}: {styled:?}");
    }
    let selected = styled.iter().find(|(_, f)| *f == "highlight").unwrap();
    assert_eq!(selected.0.trim_end(), rows[0], "the merge selected");
    let t = h.text(log).unwrap();
    assert!(t.settings().read_only && !t.settings().cursor_visible);

    // RET: the merge's files, against its first parent.
    keys(&mut h, "<CR>");
    let files = h.find_buffer(FILES_BUFFER).expect("*delta files*");
    assert_eq!(h.focused_buffer(), Some(files));
    let screen = lines(&mut h);
    let all = screen.join("\n");
    assert_eq!(
        screen[0],
        rule(&format!("delta · shop · {m8}"), 80),
        "{all}"
    );
    let what = "merge · listing the diff against its first parent";
    let header = format!(" {m8}  2026-11-22 14:02  {what}");
    let cut: String = header.chars().take(71).collect();
    assert_eq!(screen[1], format!("{cut}… ‹main›"), "cut to fit: {all}");
    assert_eq!(screen[2], " on main · in 0 other branches", "{all}");
    assert_eq!(screen[3], format!(" {subject}"), "{all}");
    assert_eq!(screen[5], lr(" /", "2 files  +2 −1   1 of 2", 80), "{all}");
    assert!(screen[7].starts_with(" ST  FILE"), "{all}");
    assert!(screen[9].starts_with(" A   src/new.rs  "), "{all}");
    assert!(
        screen[10].starts_with(" R   notes.md → usage.md  "),
        "{all}"
    );
    assert!(screen[9].ends_with("      1      0  ▰▰▰▰▰"), "{all}");

    // RET: the first file's diff, the cursor on its line.
    keys(&mut h, "<CR>");
    let diff = h.find_buffer(DIFF_BUFFER).expect("*delta diff*");
    assert_eq!(h.focused_buffer(), Some(diff));
    let screen = lines(&mut h);
    let all = screen.join("\n");
    let head = [
        lr(&format!(" {m8}  {subject}"), "2 files  +2 −1", 80),
        lr(
            &format!(" 2026-11-22 14:02 · first parent {f8}"),
            "1 of 2",
            80,
        ),
        "─".repeat(80),
        lr(" A  src/new.rs", "+1  −0", 80),
        "  @@ -0,0 +1 @@".into(),
        "  +pub fn new() {}".into(),
    ];
    assert_eq!(screen[..6], head, "{all}");
    assert_eq!(cursor_line(&h, diff), 3);
    let t = h.text(diff).unwrap();
    assert!(t.settings().read_only && t.settings().cursor_visible);

    // n: the next file, the rename, with its changed words.
    keys(&mut h, "n");
    let screen = lines(&mut h);
    let all = screen.join("\n");
    assert_eq!(
        screen[1],
        lr(
            &format!(" 2026-11-22 14:02 · first parent {f8}"),
            "2 of 2",
            80
        )
    );
    assert!(screen[3].starts_with(" R  notes.md → usage.md  "), "{all}");
    assert!(screen[3].ends_with("+1  −1"), "{all}");
    let hunk = [
        "  @@ -1,4 +1,4 @@",
        "   # Notes",
        "",
        "  -Keep the list short.",
        "  +Keep the usage short.",
        "   One line a day.",
    ];
    assert_eq!(screen[4..10], hunk, "{all}");
    assert_eq!(cursor_line(&h, diff), 3);
    let styled = faces(&mut h, diff).unwrap();
    for (text, face) in [
        ("@@ -1,4 +1,4 @@", "delta-hunk"),
        ("notes.md → usage.md", "delta-file"),
        ("-Keep the list short.", "delta-removed"),
        ("list", "delta-removed-word"),
        ("+Keep the usage short.", "delta-added"),
        ("usage", "delta-added-word"),
    ] {
        let found = styled.iter().any(|(t, f)| t == text && *f == face);
        assert!(found, "{text} in {face}: {styled:?}");
    }

    // J: the hunk; J again: no more; Vim's own j still moves.
    keys(&mut h, "J");
    assert_eq!(cursor_line(&h, diff), 4);
    keys(&mut h, "J");
    assert_eq!(h.messages.last().map(String::as_str), Some("No more hunks"));
    keys(&mut h, "jj");
    assert_eq!(cursor_line(&h, diff), 6);

    // b: back to the files, as they were; q: all three go, and the file is back.
    keys(&mut h, "b");
    assert_eq!(h.focused_buffer(), Some(files));
    assert!(lines(&mut h)[9].starts_with(" A   src/new.rs"));
    keys(&mut h, "q");
    for name in [LOG_BUFFER, FILES_BUFFER, DIFF_BUFFER] {
        assert_eq!(h.find_buffer(name), None, "{name} is gone");
    }
    assert_eq!(h.focused_buffer(), Some(file), "{}", h.screen());
}

#[test]
fn a_directory_outside_a_repo_says_so() {
    let repo = Repo::bare("outside");
    let (mut h, _) = harness(&repo, "src/lib.rs");
    h.run("delta", &Args::default()).unwrap();
    h.run_until_idle();
    assert_eq!(h.find_buffer(LOG_BUFFER), None, "{}", h.screen());
    let said = h.messages.last().map(String::as_str);
    assert_eq!(said, Some("Not in a git repository"), "{:?}", h.messages);
}

#[test]
fn uncommitted_changes_more_commits_git_s_search_the_message_and_yank() {
    let repo = Repo::new("work");
    repo.write("notes.md", "one\ntwo\n");
    repo.git(&["add", "."], D1);
    repo.git(&["commit", "-q", "-m", "first: notes"], D1);
    repo.write("notes.md", "one\ntwo\nthree\n");
    let message = "lib: the answer\n\nLine one.\nLine two.\nLine three.\nLine four.\n";
    repo.git(&["commit", "-q", "-am", message], D2);
    let (first, second) = (
        repo.git(&["rev-parse", "HEAD^"], D3),
        repo.git(&["rev-parse", "HEAD"], D3),
    );
    // A change to a tracked file, and a new one.
    repo.write("notes.md", "one\n2\nthree\n");
    repo.write("todo.txt", "milk\neggs\n");
    let options = Options {
        page: 1,
        ..options(&repo)
    };
    let (mut h, _) = harness_with(Delta::new(options), &repo, "notes.md");
    h.run("delta", &Args::default()).unwrap();
    h.run_until_idle();
    let log = h.find_buffer(LOG_BUFFER).unwrap();
    let screen = lines(&mut h);
    let all = screen.join("\n");
    assert_eq!(
        screen[1],
        lr(
            " main · first-parent (gp) · 1+ commits",
            "/ find   y yank   r refresh",
            80
        ),
        "{all}"
    );
    let work = lr(
        " ◌  ········  now               Uncommitted changes (2 files)",
        "+3 −1",
        80,
    );
    assert_eq!(screen[7], work, "{all}");
    assert_eq!(selected(&mut h, log), work);

    // Nothing loaded matches `first`: git finds it.
    keys(&mut h, "/first");
    let screen = lines(&mut h);
    let all = screen.join("\n");
    assert_eq!(screen[3], " /first▏", "{all}");
    assert_eq!(screen[7], " No loaded commit matches; git found 1", "{all}");
    let (f8, s8) = (&first[..8], &second[..8]);
    assert_eq!(
        screen[8],
        format!(" ●  {f8}  2026-11-20 09:00  first: notes"),
        "{all}"
    );
    // RET opens it, a root commit; b goes back with the query, and d clears it.
    keys(&mut h, "<CR>");
    let screen = lines(&mut h);
    let all = screen.join("\n");
    assert!(
        screen[1].starts_with(&format!(" {f8}  2026-11-20 09:00  root commit")),
        "{all}"
    );
    assert!(screen[9].starts_with(" A   notes.md"), "{all}");
    keys(&mut h, "y");
    let copied = h.fake_clipboard().take_writes();
    assert_eq!(copied.last().map(|r| r.text.as_str()), Some(first.as_str()));
    assert_eq!(h.messages.last(), Some(&format!("Copied {first}")));
    keys(&mut h, "b");
    assert_eq!(h.focused_buffer(), Some(log));
    assert_eq!(lines(&mut h)[3], " /first", "kept, not typing");
    keys(&mut h, "d");
    assert_eq!(lines(&mut h)[7], work);

    // j reaches the last loaded commit, and the next page comes.
    keys(&mut h, "j");
    let screen = lines(&mut h);
    assert!(screen[1].contains(" · 2+ commits"), "{}", screen.join("\n"));
    assert!(
        screen[9].starts_with(&format!(" ●  {f8}")),
        "{}",
        screen.join("\n")
    );
    keys(&mut h, "j");
    assert!(lines(&mut h)[1].contains(" · 2 commits"), "{}", h.screen());
    assert!(selected(&mut h, log).starts_with(&format!(" ●  {f8}")));

    // The second commit's message: two lines, and M for the rest.
    keys(&mut h, "k<CR>");
    let screen = lines(&mut h);
    let all = screen.join("\n");
    assert_eq!(screen[3], " lib: the answer", "{all}");
    assert_eq!(screen[4], "", "{all}");
    assert_eq!(screen[5], " Line one.", "{all}");
    assert_eq!(
        screen[6],
        lr(" Line two.", "… 2 more lines  M", 80),
        "{all}"
    );
    keys(&mut h, "M");
    assert_eq!(lines(&mut h)[8], " Line four.");
    keys(&mut h, "Y");
    let copied = h.fake_clipboard().take_writes();
    let want = format!("{s8} (\"lib: the answer\")");
    assert_eq!(copied.last().map(|r| r.text.as_str()), Some(want.as_str()));

    // The uncommitted changes: the tracked file, then the new one, whose diff is all added.
    keys(&mut h, "b");
    keys(&mut h, "gg");
    keys(&mut h, "kk<CR>");
    let screen = lines(&mut h);
    let all = screen.join("\n");
    assert_eq!(screen[0], rule("delta · shop · uncommitted", 80), "{all}");
    assert!(screen[8].starts_with(" M   notes.md"), "{all}");
    assert!(screen[9].starts_with(" ?   todo.txt"), "{all}");
    keys(&mut h, "j<CR>");
    let screen = lines(&mut h);
    let all = screen.join("\n");
    assert_eq!(screen[1], lr(" against HEAD", "2 of 2", 80), "{all}");
    assert_eq!(
        screen[4..7],
        ["  @@ -0,0 +1,2 @@", "  +milk", "  +eggs"],
        "{all}"
    );
    keys(&mut h, "N");
    let screen = lines(&mut h);
    let all = screen.join("\n");
    assert_eq!(
        screen[5..9],
        ["   one", "  -two", "  +2", "   three"],
        "{all}"
    );
    // RET on the added line visits it in the file.
    keys(&mut h, "jjjj<CR>");
    let notes = h.focused_buffer().unwrap();
    assert_eq!(
        h.file(notes).unwrap().path,
        repo.dir.join("notes.md").canonicalize().unwrap()
    );
    assert_eq!(cursor_line(&h, notes), 1);
}
