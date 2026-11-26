//! The commits, `*delta*`: the layout and faces at 80 and 100 columns, the keys that move, the
//! filter and git's search when it finds nothing loaded, loading more, `gp`, the yanks, `r`, an
//! empty repo, a directory outside a repo, and `delta` again on another repo.

use die_test_cap as _;

mod common;
use common::*;
use die_core::{Ctx, LineNumbers, RegKind, Register, Wrap};
use die_delta::{DIFF_BUFFER, Delta, FILES_BUFFER, LOG_BUFFER, Options};

const KEYS: &str = "/ find   y yank   r refresh";
const COLUMNS: &str = "    HASH      DATE              SUBJECT";

/// The commits' screen, `w` wide, above its rows.
fn chrome(branch: &str, w: usize) -> Vec<String> {
    vec![
        rule("delta · shop", w),
        lr(branch, KEYS, w),
        rule("", w),
        " /".into(),
        rule("", w),
        COLUMNS.into(),
        rule("", w),
    ]
}

/// A commit's row, `w` wide.
fn row(glyph: &str, hash: &str, date: &str, subject: &str, refs: &str, w: usize) -> String {
    fit(
        &format!(" {glyph}  {}  {date}  {subject}", short(hash)),
        refs,
        w,
    )
}

#[test]
fn the_commits_at_80_and_100_columns_with_their_faces() {
    let (repo, [root, _, merge, fix]) = history("layout");
    let (mut h, _) = harness(&repo, "src/lib.rs");
    let log = delta(&mut h);
    assert_eq!(h.focused_buffer(), Some(log), "in this window");
    assert_eq!(h.window_list().len(), 1, "never a split");

    for w in [80, 100] {
        h.set_window_size(w, 24);
        let rows = [
            row("●", &fix, "2026-11-23 08:15", FIX, "‹main› ‹v1›", w),
            row(
                "◆",
                &merge,
                "2026-11-22 14:02",
                "Merge 'topic': notes become usage",
                "",
                w,
            ),
            row(
                "●",
                &root,
                "2026-11-20 09:00",
                "first: notes and the answer",
                "",
                w,
            ),
        ];
        let mut want = chrome(" main · first-parent (gp) · 3 commits", w);
        want.extend(rows.iter().cloned());
        want.push(String::new());
        let screen = lines(&mut h);
        assert_eq!(screen[..want.len()], want, "at {w}:\n{}", screen.join("\n"));
        if w == 80 {
            assert!(rows[0].ends_with("cut short… ‹main› ‹v1›"), "cut at 80");
        } else {
            assert!(rows[0].contains(FIX), "whole at 100");
        }

        let (left, right) = (w / 2 - 7, w - w / 2 - 7);
        let want: Vec<(String, &str)> = vec![
            ("─".repeat(left), "shadow"),
            (" delta · shop".into(), "bold"),
            ("─".repeat(right), "shadow"),
            ("main".into(), "bold"),
            (" ·".into(), "shadow"),
            (KEYS.into(), "shadow"),
            (rule("", w), "shadow"),
            (rule("", w), "shadow"),
            (COLUMNS.into(), "shadow"),
            (rule("", w), "shadow"),
            (rows[0].clone(), "highlight"),
            ("●".into(), "delta-commit"),
            (short(&fix).into(), "delta-hash"),
            ("2026-11-23 08:15".into(), "delta-date"),
            ("‹main›".into(), "delta-ref"),
            ("‹v1›".into(), "delta-ref"),
            ("◆".into(), "delta-merge"),
            (short(&merge).into(), "delta-hash"),
            ("2026-11-22 14:02".into(), "delta-date"),
            ("●".into(), "delta-commit"),
            (short(&root).into(), "delta-hash"),
            ("2026-11-20 09:00".into(), "delta-date"),
        ];
        let styled = styled(&mut h, log);
        let styled: Vec<(String, &str)> = styled.into_iter().collect();
        assert_eq!(styled, want, "at {w}");
        // The selected row is padded to the window's width.
        let faces = die_delta::faces(&mut h, log).unwrap();
        let (padded, _) = faces.iter().find(|(_, f)| *f == "highlight").unwrap();
        assert_eq!(die_delta::page::width(padded), w, "{padded:?}");
    }

    let session = h.session_json();
    assert!(
        !session.contains("*delta"),
        "kept out of the session: {session}"
    );
    let t = h.text(log).unwrap();
    let s = t.settings();
    assert!(s.read_only && !s.cursor_visible);
    assert_eq!(
        (s.wrap, s.line_numbers, s.undo_steps),
        (Wrap::Off, LineNumbers::Off, 0)
    );
    assert!(!h.text(log).unwrap().modified());
}

#[test]
fn j_k_and_pages_move_the_selection_and_the_rows_scroll_to_it() {
    let repo = Repo::new("move");
    repo.steps(30);
    let (mut h, _) = harness(&repo, "x");
    let log = delta(&mut h);
    let sel = |h: &mut die_core::Harness| {
        let s = selected(h, log);
        s[s.find("step ").expect(&s)..][..7].to_string()
    };
    let top = |h: &mut die_core::Harness| {
        let line = lines(h)[7].clone();
        line[line.find("step ").expect(&line)..][..7].to_string()
    };
    assert_eq!(
        lines(&mut h)[1],
        lr(" main · first-parent (gp) · 30 commits", KEYS, 80)
    );
    assert_eq!(sel(&mut h), "step 30");
    // 24 rows, less 7 of chrome: 17 a page.
    assert_eq!(rows_from(&mut h, 7).len(), 17, "{}", all(&mut h));
    keys(&mut h, "j<Down><C-n>");
    assert_eq!(sel(&mut h), "step 27");
    keys(&mut h, "k<Up>");
    assert_eq!(sel(&mut h), "step 29");
    keys(&mut h, "<C-p>k");
    assert_eq!(sel(&mut h), "step 30", "the first stays the first");
    assert_eq!(
        h.text(log).unwrap().cursor(h.focused().unwrap()),
        Some(h.text(log).unwrap().line_start(7))
    );

    keys(&mut h, "J");
    assert_eq!(sel(&mut h), "step 13", "a page down");
    assert_eq!(top(&mut h), "step 29", "scrolled to show it at the bottom");
    assert!(lines(&mut h)[23].trim_end().ends_with("step 13"));
    keys(&mut h, "J");
    assert_eq!(sel(&mut h), "step 01", "the last");
    keys(&mut h, "j");
    assert_eq!(sel(&mut h), "step 01", "the last stays the last");
    assert_eq!(top(&mut h), "step 17");
    keys(&mut h, "K");
    assert_eq!(sel(&mut h), "step 18");
    assert_eq!(top(&mut h), "step 18", "scrolled to show it at the top");
    keys(&mut h, "K");
    assert_eq!(sel(&mut h), "step 30");
    assert_eq!(top(&mut h), "step 30");

    // A taller window shows 20 rows at most, and a page is 20.
    h.set_window_size(100, 40);
    assert_eq!(rows_from(&mut h, 7).len(), 20, "{}", all(&mut h));
    keys(&mut h, "J");
    assert_eq!(sel(&mut h), "step 10");
}

#[test]
fn typing_filters_by_every_word_of_the_subject_or_author_or_the_hash_s_start() {
    let (repo, [root, _, merge, fix]) = history("filter");
    let (mut h, _) = harness(&repo, "src/lib.rs");
    let log = delta(&mut h);
    let subjects = |h: &mut die_core::Harness| -> Vec<String> {
        rows_from(h, 7)
            .iter()
            .map(|r| {
                r.chars()
                    .skip(32)
                    .collect::<String>()
                    .trim_end()
                    .to_string()
            })
            .collect()
    };
    let search_line = |h: &mut die_core::Harness| lines(h)[3].clone();
    let searching =
        |h: &mut die_core::Harness| styled(h, log).iter().any(|(_, f)| *f == "delta-search");

    // `/` types a query: the line in the search face, a bar for the cursor.
    keys(&mut h, "/NOTES first");
    assert_eq!(search_line(&mut h), " /NOTES first▏");
    assert_face(&mut h, log, " /NOTES first▏", "delta-search");
    assert_eq!(
        subjects(&mut h),
        ["first: notes and the answer"],
        "every word, any case"
    );
    keys(&mut h, "<BS><BS><BS><BS><BS><BS>");
    assert_eq!(search_line(&mut h), " /NOTES▏");
    assert_eq!(
        subjects(&mut h),
        [
            "Merge 'topic': notes become usage",
            "first: notes and the answer"
        ]
    );
    // j and k are the query's while typing; <Down> and <Up> move.
    keys(&mut h, "<Down>");
    assert!(selected(&mut h, log).contains(short(&root)));
    keys(&mut h, "<Up>");
    assert!(selected(&mut h, log).contains(short(&merge)));
    // <Esc> stops typing and keeps the query; then j moves.
    keys(&mut h, "<Esc>");
    assert_eq!(search_line(&mut h), " /NOTES");
    assert!(!searching(&mut h));
    keys(&mut h, "j");
    assert!(selected(&mut h, log).contains(short(&root)));
    // `d` clears it.
    keys(&mut h, "d");
    assert_eq!(search_line(&mut h), " /");
    assert_eq!(subjects(&mut h).len(), 3);

    // The author's name: Grace made the fix.
    keys(&mut h, "agrace<C-g>");
    assert!(!searching(&mut h), "C-g stops too");
    assert_eq!(subjects(&mut h).len(), 1);
    assert!(subjects(&mut h)[0].starts_with("fix: a | b"));
    // The start of a hash.
    keys(&mut h, "d/");
    keys(&mut h, &merge[..6]);
    assert_eq!(subjects(&mut h), ["Merge 'topic': notes become usage"]);
    // A `|` is a word like any other.
    keys(&mut h, "<Esc>d/| 100%");
    assert_eq!(subjects(&mut h).len(), 1);
    assert!(selected(&mut h, log).contains(short(&fix)));
    // RET stops typing and opens the commit.
    keys(&mut h, "<CR>");
    let files = h.find_buffer(FILES_BUFFER).expect("the fix's files");
    assert_eq!(h.focused_buffer(), Some(files));
    keys(&mut h, "b");
    assert_eq!(
        search_line(&mut h),
        " /| 100%",
        "the query kept, not typing"
    );
}

#[test]
fn a_query_nothing_loaded_matches_is_git_s_to_find() {
    let repo = Repo::new("search");
    repo.write("a.txt", "a\n");
    let first = repo.commit("first: the start", D1);
    repo.write("a.txt", "b\n");
    let second = repo.commit_as("second: more", D2, "Grace Hopper <grace@example.com>");
    // Commits whose words have no hex digit and nothing of the queries below, so typing them
    // never selects the last loaded and loads the ones they're after.
    for (i, date) in [D3, D4, D5].iter().enumerate() {
        repo.write("a.txt", format!("{i}\n"));
        repo.commit_as("hymn", date, "Tom Lyn <tom@example.com>");
    }
    let options = Options {
        page: 1,
        ..options(&repo)
    };
    let (mut h, _) = harness_with(Delta::new(options), &repo, "a.txt");
    let log = delta(&mut h);
    // The first row is the last loaded, so a second page came at once.
    assert_eq!(
        lines(&mut h)[1],
        lr(" main · first-parent (gp) · 2+ commits", KEYS, 80)
    );
    assert_eq!(rows_from(&mut h, 7).len(), 2);

    // A word in an older commit's message.
    keys(&mut h, "/start");
    let screen = lines(&mut h);
    assert_eq!(
        screen[7..10],
        [
            " No loaded commit matches; git found 1".to_string(),
            row("●", &first, "2026-11-20 09:00", "first: the start", "", 80),
            String::new(),
        ],
        "{}",
        screen.join("\n")
    );
    assert_face(
        &mut h,
        log,
        " No loaded commit matches; git found 1",
        "shadow",
    );
    assert!(selected(&mut h, log).contains(short(&first)));
    // An author.
    keys(&mut h, "<C-g>d/GRACE");
    assert_eq!(lines(&mut h)[7], " No loaded commit matches; git found 1");
    assert!(lines(&mut h)[8].contains("second: more"), "{}", all(&mut h));
    // A hash.
    keys(&mut h, "<Esc>d/");
    keys(&mut h, &second[..7]);
    assert_eq!(lines(&mut h)[7], " No loaded commit matches; git found 1");
    assert!(lines(&mut h)[8].contains(short(&second)), "{}", all(&mut h));
    // Nothing at all.
    keys(&mut h, "<Esc>d/zebra");
    assert_eq!(
        rows_from(&mut h, 7),
        [" No loaded commit matches; git found 0"]
    );
    assert_eq!(selected(&mut h, log), "");
    keys(&mut h, "<CR>");
    assert_eq!(said(&h), Some("No commit selected"));
    assert_eq!(h.focused_buffer(), Some(log));
    // What's loaded matches again: the loaded rows, not git's.
    keys(&mut h, "d/hymn");
    assert!(lines(&mut h)[7].contains("  hymn  "), "{}", all(&mut h));
    // RET on what git found opens it, and `b` comes back to the query.
    keys(&mut h, "<Esc>d/start<CR>");
    assert_eq!(
        lines(&mut h)[0],
        rule(&format!("delta · shop · {}", short(&first)), 80)
    );
    keys(&mut h, "b");
    assert_eq!(lines(&mut h)[3], " /start");
    assert!(lines(&mut h)[8].contains(short(&first)), "{}", all(&mut h));
}

#[test]
fn reaching_the_last_loaded_commit_loads_the_next_page() {
    let repo = Repo::new("more");
    repo.steps(5);
    let options = Options {
        page: 2,
        ..options(&repo)
    };
    let (mut h, _) = harness_with(Delta::new(options), &repo, "x");
    let log = delta(&mut h);
    let branch = |h: &mut die_core::Harness| lines(h)[1].clone();
    let count = |n: &str| lr(&format!(" main · first-parent (gp) · {n}"), KEYS, 80);
    assert_eq!(branch(&mut h), count("2+ commits"));
    assert_eq!(rows_from(&mut h, 7).len(), 2);
    keys(&mut h, "j");
    assert_eq!(branch(&mut h), count("4+ commits"));
    assert_eq!(rows_from(&mut h, 7).len(), 4);
    assert!(
        selected(&mut h, log).ends_with("step 04"),
        "the selection stays"
    );
    keys(&mut h, "j");
    assert_eq!(branch(&mut h), count("4+ commits"), "not the last yet");
    keys(&mut h, "j");
    assert_eq!(branch(&mut h), count("5 commits"), "git has no more");
    keys(&mut h, "jj");
    assert!(selected(&mut h, log).ends_with("step 01"));
    assert_eq!(rows_from(&mut h, 7).len(), 5);
    // `r` asks for as many as are loaded.
    keys(&mut h, "r");
    assert_eq!(branch(&mut h), count("5 commits"));
    assert!(selected(&mut h, log).ends_with("step 01"));
}

#[test]
fn a_query_s_last_row_loads_the_next_pages_until_one_has_a_match() {
    let repo = Repo::new("more-query");
    // Newest first: two matches and a hymn, three hymns, a match and two hymns, a hymn.
    let oldest_first = [
        "hymn g", "hymn f", "hymn e", "vim: old", "hymn d", "hymn c", "hymn b", "hymn a",
        "vim: mid", "vim: new",
    ];
    for (i, subject) in oldest_first.iter().enumerate() {
        let date = format!("2026-11-20T09:{i:02}:00+11:00");
        repo.git(&["commit", "-q", "--allow-empty", "-m", subject], &date);
    }
    let options = Options {
        page: 3,
        ..options(&repo)
    };
    let (mut h, _) = harness_with(Delta::new(options), &repo, "x");
    let log = delta(&mut h);
    let branch = |n: &str| lr(&format!(" main · first-parent (gp) · {n}"), KEYS, 80);
    let subjects = |h: &mut die_core::Harness| -> Vec<String> {
        let rows = rows_from(h, 7);
        rows.iter()
            .map(|r| r[33..].replace("‹main›", "").trim().to_string())
            .collect()
    };
    // A query that keeps one row, as a hash's start does, asks for nothing till a key moves.
    keys(&mut h, "/new<Esc>");
    assert_eq!(subjects(&mut h), ["vim: new"]);
    assert_eq!(lines(&mut h)[1], branch("3+ commits"));
    keys(&mut h, "d/vim<Esc>");
    assert_eq!(subjects(&mut h), ["vim: new", "vim: mid"]);
    assert_eq!(lines(&mut h)[1], branch("3+ commits"));
    // The last loaded commit is a hymn the query hides: the last row it keeps is the end.
    keys(&mut h, "j");
    assert_eq!(
        subjects(&mut h),
        ["vim: new", "vim: mid", "vim: old"],
        "a page with no match, then one with"
    );
    assert_eq!(lines(&mut h)[1], branch("9+ commits"));
    assert!(
        selected(&mut h, log).ends_with("vim: mid"),
        "the selection stays"
    );
    keys(&mut h, "j");
    assert_eq!(lines(&mut h)[1], branch("10 commits"), "git has no more");
    assert!(selected(&mut h, log).ends_with("vim: old"));
}

#[test]
fn gp_lists_every_commit_or_the_first_parent_line() {
    let (repo, [root, topic, merge]) = merged("gp");
    let (mut h, _) = harness(&repo, "src/lib.rs");
    let log = delta(&mut h);
    keys(&mut h, "gp");
    let screen = lines(&mut h);
    let mut want = chrome(" main · every commit (gp) · 3 commits", 80);
    want.extend([
        row(
            "◆",
            &merge,
            "2026-11-22 14:02",
            "Merge 'topic': notes become usage",
            "‹main›",
            80,
        ),
        row(
            "●",
            &topic,
            "2026-11-21 10:30",
            "topic: notes become usage",
            "‹topic›",
            80,
        ),
        row(
            "●",
            &root,
            "2026-11-20 09:00",
            "first: notes and the answer",
            "",
            80,
        ),
        String::new(),
    ]);
    assert_eq!(screen[..want.len()], want, "{}", screen.join("\n"));
    assert_face(&mut h, log, "‹topic›", "delta-ref");
    keys(&mut h, "gp");
    assert_eq!(
        lines(&mut h)[1],
        lr(" main · first-parent (gp) · 2 commits", KEYS, 80)
    );
    assert_eq!(rows_from(&mut h, 7).len(), 2);

    // The selection stays on its commit across the toggle, though the rows move.
    keys(&mut h, "j");
    assert!(selected(&mut h, log).contains(short(&root)));
    keys(&mut h, "gp");
    assert_eq!(rows_from(&mut h, 7).len(), 3);
    assert!(
        selected(&mut h, log).contains(short(&root)),
        "{}",
        all(&mut h)
    );
    keys(&mut h, "kgp");
    assert_eq!(rows_from(&mut h, 7).len(), 2);
    assert!(
        selected(&mut h, log).contains(short(&merge)),
        "topic isn't listed: the first"
    );

    // Every commit from the start, as your options say.
    let options = Options {
        first_parent: false,
        ..options(&repo)
    };
    let (mut h, _) = harness_with(Delta::new(options), &repo, "src/lib.rs");
    delta(&mut h);
    assert_eq!(
        lines(&mut h)[1],
        lr(" main · every commit (gp) · 3 commits", KEYS, 80)
    );
}

#[test]
fn y_and_shift_y_copy_the_hash_and_the_subject() {
    let (repo, [_, _, merge, fix]) = history("yank");
    repo.write("new.txt", "new\n");
    let (mut h, _) = harness(&repo, "src/lib.rs");
    let log = delta(&mut h);
    assert!(lines(&mut h)[7].contains("Uncommitted changes (1 file)"));
    keys(&mut h, "y");
    assert_eq!(said(&h), Some("Nothing to copy: uncommitted changes"));
    assert!(h.fake_clipboard().take_writes().is_empty());

    keys(&mut h, "j");
    keys(&mut h, "y");
    let copied = h.fake_clipboard().take_writes();
    assert_eq!(copied.len(), 1);
    assert_eq!(
        (copied[0].kind, copied[0].text.as_str()),
        (RegKind::Char, fix.as_str())
    );
    assert_eq!(h.register('"').map(|r| r.text.as_str()), Some(fix.as_str()));
    assert_eq!(said(&h), Some(format!("Copied {fix}").as_str()));

    keys(&mut h, "jY");
    let want = format!("{} (\"Merge 'topic': notes become usage\")", short(&merge));
    let copied = h.fake_clipboard().take_writes();
    assert_eq!(copied.last().map(|r| r.text.as_str()), Some(want.as_str()));
    assert_eq!(said(&h), Some(format!("Copied {want}").as_str()));
    assert_eq!(h.focused_buffer(), Some(log));
}

/// A copy that goes to register `k` alone, with a mark to show it came this way.
fn into_k(ctx: &mut Ctx, r: Register) {
    let text = format!("k: {}", r.text);
    ctx.set_register('k', Register { kind: r.kind, text });
}

#[test]
fn copying_with_sends_a_copy_through_your_fn() {
    let (repo, [_, _, merge]) = merged("copying");
    let delta_ext = Delta::new(options(&repo)).copying_with(into_k);
    let (mut h, _) = harness_with(delta_ext, &repo, "src/lib.rs");
    delta(&mut h);
    keys(&mut h, "y");
    assert_eq!(
        h.register('k').map(|r| r.text.clone()),
        Some(format!("k: {merge}"))
    );
    assert!(
        h.fake_clipboard().take_writes().is_empty(),
        "the fn's alone"
    );
    assert_eq!(h.register('"'), None);
    assert_eq!(said(&h), Some(format!("Copied {merge}").as_str()));

    // die-vim's kill_new, as your config gives it: the clipboard and the kill ring.
    let delta_ext = Delta::new(options(&repo)).copying_with(die_vim::kill_new);
    let (mut h, _) = harness_with(delta_ext, &repo, "src/lib.rs");
    delta(&mut h);
    keys(&mut h, "jY");
    let copied = h.fake_clipboard().take_writes();
    let want = "first: notes and the answer";
    assert!(
        copied[0].text.ends_with(&format!("(\"{want}\")")),
        "{copied:?}"
    );
    assert_eq!(
        h.register('1').map(|r| r.text.clone()),
        Some(copied[0].text.clone())
    );
}

#[test]
fn r_runs_git_again_and_keeps_the_selection_on_its_commit() {
    let (repo, [root, _, merge]) = merged("refresh");
    let (mut h, _) = harness(&repo, "src/lib.rs");
    let log = delta(&mut h);
    keys(&mut h, "j");
    assert!(selected(&mut h, log).contains(short(&root)));
    repo.write("src/lib.rs", "changed\n");
    let newer = repo.commit("later: a new commit", D4);
    keys(&mut h, "r");
    let rows = rows_from(&mut h, 7);
    assert_eq!(rows.len(), 3, "{rows:?}");
    assert!(rows[0].contains(short(&newer)));
    assert!(rows[1].contains(short(&merge)));
    assert!(
        selected(&mut h, log).contains(short(&root)),
        "still on its commit"
    );
    assert_eq!(
        lines(&mut h)[1],
        lr(" main · first-parent (gp) · 3 commits", KEYS, 80)
    );
}

#[test]
fn an_empty_repo_has_no_commits_yet() {
    let repo = Repo::new("empty");
    let (mut h, _) = harness(&repo, "x");
    let log = delta(&mut h);
    let mut want = chrome(" main · first-parent (gp) · 0 commits", 80);
    want.extend([" No commits yet".to_string(), String::new()]);
    let screen = lines(&mut h);
    assert_eq!(screen[..want.len()], want, "{}", screen.join("\n"));
    assert_face(&mut h, log, " No commits yet", "shadow");
    keys(&mut h, "<CR>");
    assert_eq!(said(&h), Some("No commit selected"));
    keys(&mut h, "y");
    assert_eq!(said(&h), Some("No commit selected"));

    // A new file: the uncommitted changes, against nothing yet.
    repo.write("first.txt", "one\ntwo\n");
    keys(&mut h, "r");
    let work = lr(
        " ◌  ········  now               Uncommitted changes (1 file)",
        "+2 −0",
        80,
    );
    assert_eq!(lines(&mut h)[7], work, "{}", all(&mut h));
    keys(&mut h, "<CR>");
    let screen = lines(&mut h);
    assert_eq!(screen[0], rule("delta · shop · uncommitted", 80));
    assert_eq!(screen[1], " uncommitted changes before the first commit");
    assert_eq!(screen[8], lr(" ?   first.txt", "2      0  ▰▰▰▰▰▰▰▰▰▰", 80));
    keys(&mut h, "<CR>");
    let screen = lines(&mut h);
    assert_eq!(screen[0], lr(" Uncommitted changes", "1 file  +2 −0", 80));
    assert_eq!(screen[1], lr(" before the first commit", "1 of 1", 80));
    assert_eq!(screen[3], lr(" ?  first.txt", "+2  −0", 80));
    assert_eq!(
        screen[4..8],
        ["  @@ -0,0 +1,2 @@", "  +one", "  +two", ""],
        "{}",
        screen.join("\n")
    );
}

#[test]
fn a_directory_outside_a_repo_says_so_and_makes_no_buffer() {
    let repo = Repo::bare("outside");
    repo.write("x.txt", "x\n");
    let (mut h, file) = harness(&repo, "x.txt");
    h.run("delta", &die_core::Args::default()).unwrap();
    h.run_until_idle();
    for name in [LOG_BUFFER, FILES_BUFFER, DIFF_BUFFER] {
        assert_eq!(h.find_buffer(name), None, "{name}");
    }
    assert_eq!(
        said(&h),
        Some("Not in a git repository"),
        "{:?}",
        h.messages
    );
    assert_eq!(h.focused_buffer(), Some(file));
}

#[test]
fn delta_again_starts_afresh_on_the_repo_it_s_run_in() {
    let (repo, _) = merged("again");
    let other = Repo::new_named("again-other", "works");
    other.write("deep/down/here.txt", "here\n");
    let theirs = other.commit("other: its only commit", D5);
    let (mut h, _) = harness(&repo, "src/lib.rs");
    let first = delta(&mut h);
    keys(&mut h, "/notes<Esc><CR><CR>");
    assert!(h.find_buffer(DIFF_BUFFER).is_some());

    // From a file deep in another repo.
    let there = h.open_file(&other.dir.join("deep/down/here.txt")).unwrap();
    h.show(there, die_core::ShowIn::Current).unwrap();
    let log = delta(&mut h);
    assert_ne!(log, first);
    assert_eq!(h.find_buffer(FILES_BUFFER), None);
    assert_eq!(h.find_buffer(DIFF_BUFFER), None);
    let screen = lines(&mut h);
    assert_eq!(screen[0], rule("delta · works", 80));
    assert_eq!(screen[3], " /", "no query");
    assert_eq!(
        screen[7..9],
        [
            row(
                "●",
                &theirs,
                "2026-11-24 16:45",
                "other: its only commit",
                "‹main›",
                80
            ),
            String::new()
        ]
    );
    // Its buffers work from that repo's top.
    let dir = h.directory(log).unwrap().to_path_buf();
    assert_eq!(dir, other.dir);
    keys(&mut h, "q");
    assert_eq!(h.focused_buffer(), Some(there));
}

#[test]
fn delta_takes_the_window_it_s_run_in_however_long_git_takes() {
    let (repo, _) = merged("window");
    let (mut h, file) = harness(&repo, "src/lib.rs");
    let first = h.focused().unwrap();
    let second = h.split_window(first, die_core::Side::Below).unwrap();
    h.focus(first);
    let args = die_core::Args {
        window: Some(first),
        buffer: Some(file),
        ..die_core::Args::default()
    };
    h.run("delta", &args).unwrap();
    // Another window has the focus by the time git answers.
    h.focus(second);
    h.run_until_idle();
    let log = h.find_buffer(LOG_BUFFER).unwrap();
    assert_eq!(h.window_buffer(first), Some(log));
    assert_eq!(
        h.window_buffer(second),
        Some(file),
        "the other window keeps its buffer"
    );
    assert_eq!(h.focused(), Some(first));
}

#[test]
fn wide_characters_are_cut_and_padded_by_their_cells() {
    let repo = Repo::new("wide");
    repo.write("docs/naïve 日本.txt", "一\n");
    let subject = "日本語: a wide 🦀 subject that runs on past the edge of the row";
    let commit = repo.commit(subject, D1);
    let (mut h, _) = harness(&repo, "docs/naïve 日本.txt");
    let log = delta(&mut h);
    let row = row("●", &commit, "2026-11-20 09:00", subject, "‹main›", 80);
    assert!(row.ends_with("… ‹main›"), "{row}");
    assert_eq!(lines(&mut h)[7], row);
    let faces = die_delta::faces(&mut h, log).unwrap();
    let (padded, _) = faces.iter().find(|(_, f)| *f == "highlight").unwrap();
    assert_eq!(die_delta::page::width(padded), 80, "{padded:?}");

    // The path as it is, never quoted.
    keys(&mut h, "<CR>");
    let path = "docs/naïve 日本.txt";
    assert_eq!(
        lines(&mut h)[9],
        file_row("A", path, 1, 0, "▰▰▰▰▰▰▰▰▰▰", 80)
    );
    keys(&mut h, "<CR>");
    assert_eq!(lines(&mut h)[3], lr(&format!(" A  {path}"), "+1  −0", 80));
    assert_eq!(lines(&mut h)[4..6], ["  @@ -0,0 +1 @@", "  +一"]);
}

#[test]
fn a_clean_tree_has_no_uncommitted_row_but_a_bisect_has_one() {
    let (repo, [_, _, merge]) = merged("bisect");
    let (mut h, _) = harness(&repo, "src/lib.rs");
    let log = delta(&mut h);
    assert!(lines(&mut h)[7].contains(short(&merge)), "clean: no row");
    keys(&mut h, "q");
    repo.git(&["bisect", "start"], D4);
    let log2 = delta(&mut h);
    assert_ne!(log, log2);
    let work = lr(
        " ◌  ········  now               Uncommitted changes (0 files) · bisect",
        "+0 −0",
        80,
    );
    assert_eq!(lines(&mut h)[7], work, "{}", all(&mut h));
    assert_face(&mut h, log2, " · bisect", "delta-banner");
    assert_face(&mut h, log2, "+0", "delta-added");
    assert_face(&mut h, log2, "−0", "delta-removed");
}

#[test]
fn a_new_file_in_a_directory_not_made_yet_finds_its_repo() {
    let (repo, [_, _, merge]) = merged("unmade");
    let (mut h, _) = harness(&repo, "src/later/new.rs");
    assert!(!repo.dir.join("src/later").exists());
    delta(&mut h);
    assert!(lines(&mut h)[7].contains(short(&merge)), "{}", all(&mut h));
}

#[test]
fn a_tab_or_a_control_character_in_a_subject_keeps_the_row_in_its_width() {
    let repo = Repo::new("tab");
    repo.write("a.txt", "a\n");
    let commit = repo.commit("tab\there and \u{1b}esc", D1);
    repo.git(&["tag", "v9"], D1);
    let (mut h, _) = harness(&repo, "a.txt");
    let log = delta(&mut h);
    let subject = "tab     here and \u{FFFD}esc";
    let row = row("●", &commit, "2026-11-20 09:00", subject, "‹main› ‹v9›", 80);
    assert_eq!(lines(&mut h)[7], row);
    let faces = die_delta::faces(&mut h, log).unwrap();
    let (padded, _) = faces.iter().find(|(_, f)| *f == "highlight").unwrap();
    assert_eq!(die_delta::page::width(padded), 80, "{padded:?}");
    keys(&mut h, "<CR>");
    assert_eq!(lines(&mut h)[3], format!(" {subject}"));
}
