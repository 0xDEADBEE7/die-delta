//! What's round the edges: every key resolves to its `delta-` command in its mode and the diff
//! shadows only its own few of die-vim's keys; killing a screen while git works kills git; a
//! `Loading…` row and `checking branches…` while git works; git failing, timing out and missing.

use die_test_cap as _;

mod common;
use common::*;
use die_core::{Args, Harness, KeyAction, ShowIn, State, parse_keys};
use die_delta::{DIFF_BUFFER, Delta, FILES_BUFFER, LOG_BUFFER, Options};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::time::{Duration, Instant};

/// Every key of each mode, as the brief has them (with `a` in the files too, as delta had it):
/// the mode's letter (`l` the commits, `f` the files, `d` the diff, `s` searching), the keys,
/// and the command.
const BINDINGS: &[(&str, &str, &str)] = &[
    ("lf", "j <Down> <C-n>", "delta-next"),
    ("lf", "k <Up> <C-p>", "delta-previous"),
    ("lf", "J", "delta-page-down"),
    ("lf", "K", "delta-page-up"),
    ("lf", "<CR>", "delta-open"),
    ("lf", "/ a", "delta-search"),
    ("s", "<Esc> <C-g>", "delta-search-exit"),
    ("s", "<char>", "delta-search-insert"),
    ("s", "<BS>", "delta-search-backspace"),
    ("lf", "d", "delta-clear"),
    ("l", "gp", "delta-first-parent"),
    ("lf", "y", "delta-yank"),
    ("d", "gy", "delta-yank"),
    ("lf", "Y", "delta-yank-subject"),
    ("lf", "r", "delta-refresh"),
    ("f", "M", "delta-message"),
    ("fd", "b", "delta-back"),
    ("lfd", "q", "delta-quit"),
    ("d", "n <Right>", "delta-next-file"),
    ("d", "N <Left>", "delta-previous-file"),
    ("d", "J", "delta-next-hunk"),
    ("d", "K", "delta-previous-hunk"),
    ("d", "f", "delta-pick-file"),
    ("d", "<CR>", "delta-visit"),
];

/// The diff's keys over die-vim's, and nothing else.
const DIFF_KEYS: &[&str] = &[
    "n", "N", "J", "K", "f", "b", "q", "<CR>", "<Left>", "<Right>", "gy",
];

fn mode(letter: char) -> &'static str {
    match letter {
        'l' => "mode delta-log",
        'f' => "mode delta-files",
        'd' => "mode delta-diff",
        _ => "mode delta-search",
    }
}

/// What `keys` does in the focused buffer: the command and the keymap it's in, a prefix, or
/// something else.
fn does(h: &Harness, keys: &str) -> (String, String) {
    let events = parse_keys(keys).unwrap();
    match h.describe_key(&events).map(|d| d.action) {
        Some(KeyAction::Command { name, keymap, .. }) => (name, keymap),
        Some(KeyAction::Prefix(keymap)) => ("a prefix".into(), keymap),
        other => (format!("{other:?}"), String::new()),
    }
}

/// Assert that every key of mode `letter` runs its command from that mode's keymap, in the
/// focused buffer.
#[track_caller]
fn check_mode(h: &Harness, letter: char) {
    for (modes, keys, command) in BINDINGS.iter().filter(|b| b.0.contains(letter)) {
        for k in keys.split(' ') {
            // `<char>` is any printable key: try a few, those the lists bind among them.
            let typed: &[&str] = match k {
                "<char>" => &["x", "j", "q", "/", "Q", "é"],
                k => &[k],
            };
            for t in typed {
                let want = (command.to_string(), mode(letter).to_string());
                assert_eq!(does(h, t), want, "{t} in {modes}");
            }
        }
    }
}

#[test]
fn every_key_runs_its_delta_command_and_the_diff_shadows_only_its_own() {
    let (repo, _) = merged("keys");
    let (mut h, _) = harness(&repo, "src/lib.rs");
    let plain = h.open_text("plain", "some text\nmore\n").unwrap().0;
    let file = h.open_file(&repo.dir.join("src/lib.rs")).unwrap();
    h.show(file, ShowIn::Current).unwrap();
    delta(&mut h);
    check_mode(&h, 'l');
    keys(&mut h, "/");
    check_mode(&h, 's');
    // While searching, what searching doesn't bind is still the list's.
    assert_eq!(does(&h, "<CR>"), ("delta-open".into(), mode('l').into()));
    assert_eq!(does(&h, "<Down>"), ("delta-next".into(), mode('l').into()));
    keys(&mut h, "<Esc><CR>");
    check_mode(&h, 'f');
    keys(&mut h, "/");
    check_mode(&h, 's');
    keys(&mut h, "<Esc><CR>");
    assert!(h.find_buffer(DIFF_BUFFER).is_some());
    check_mode(&h, 'd');

    // Each command is bound where the brief has it and nowhere else, and says what it does.
    let mut want: BTreeMap<&str, BTreeSet<(String, String)>> = BTreeMap::new();
    for (modes, keys, command) in BINDINGS {
        for letter in modes.chars() {
            for k in keys.split(' ') {
                let at = (mode(letter).to_string(), k.to_string());
                want.entry(command).or_default().insert(at);
            }
        }
    }
    for (command, bound) in &want {
        let d = h.describe_command(command).expect(command);
        assert_eq!(d.owner, "delta");
        assert!(
            d.doc.ends_with('.') && d.doc.len() > 10,
            "{command}: {:?}",
            d.doc
        );
        let got: BTreeSet<(String, String)> = d
            .keys
            .iter()
            .map(|(map, state, keys)| {
                assert_eq!(*state, State::Normal, "{command} {keys}");
                (map.clone(), keys.clone())
            })
            .collect();
        assert_eq!(&got, bound, "{command}");
    }
    let start = h.describe_command("delta").expect("delta");
    assert_eq!(
        (start.owner, start.keys.len()),
        ("delta", 0),
        "your config binds it"
    );

    // The diff against a plain text buffer: what each key does.
    let mut candidates: Vec<String> = (b'!'..=b'~').map(|c| (c as char).to_string()).collect();
    for prefix in ["g", "z", "Z", "[", "]", "<C-w>"] {
        candidates.extend((b'!'..=b'~').map(|c| format!("{prefix}{}", c as char)));
    }
    // <C-m> is <CR> and <C-i> is <Tab>, as a terminal has them: each comes once, by its name.
    let ctrl = (b'a'..=b'z').filter(|c| !b"mi".contains(c));
    candidates.extend(ctrl.map(|c| format!("<C-{}>", c as char)));
    for special in [
        "<Space>",
        "<CR>",
        "<BS>",
        "<Tab>",
        "<Esc>",
        "<Left>",
        "<Right>",
        "<Up>",
        "<Down>",
        "<Home>",
        "<End>",
        "<PageUp>",
        "<PageDown>",
        "<Del>",
    ] {
        candidates.push(special.into());
    }
    let candidates: Vec<String> = candidates
        .into_iter()
        .filter(|k| parse_keys(k).is_ok())
        .collect();
    let in_diff: Vec<(String, String)> = candidates.iter().map(|k| does(&h, k)).collect();
    h.show(plain, ShowIn::Current).unwrap();
    let in_text: Vec<(String, String)> = candidates.iter().map(|k| does(&h, k)).collect();
    let mut shadowed = BTreeSet::new();
    for ((k, diff), text) in candidates.iter().zip(&in_diff).zip(&in_text) {
        if diff.1 == mode('d') && diff.0 != "a prefix" {
            shadowed.insert(k.as_str());
        } else {
            assert_eq!(diff.0, text.0, "{k} is die-vim's in the diff too");
        }
    }
    let want: BTreeSet<&str> = DIFF_KEYS.iter().copied().collect();
    assert_eq!(shadowed, want);
    // Of those, these are die-vim's own (f starts its f<char>); it leaves K and gy free.
    let vim: BTreeSet<&str> = candidates
        .iter()
        .zip(&in_text)
        .filter(|(k, text)| want.contains(k.as_str()) && text.1 == "kind text")
        .map(|(k, _)| k.as_str())
        .collect();
    let hidden = ["<CR>", "<Left>", "<Right>", "J", "N", "b", "f", "n", "q"];
    assert_eq!(vim, hidden.into_iter().collect());
}

/// A `git` that sleeps first, for 30 s, for any subcommand named in the file `slow` beside it,
/// writing its pid and its sleep's to a `pid.*` file there.
fn slow_git(repo: &Repo) -> (std::path::PathBuf, Options) {
    let body = r#"if [ -e "$HERE/slow" ]; then
  for w in $(cat "$HERE/slow"); do
    case " $* " in
      *" $w "*) sleep 30 & echo "$$ $!" > "$HERE/pid.$$"; wait ;;
    esac
  done
fi"#;
    let (dir, path) = wrapper(repo, body);
    let options = Options {
        path: Some(path),
        ..options(repo)
    };
    (dir, options)
}

/// Wait for git to be sleeping: its pids, all running.
fn sleeping(dir: &std::path::Path, n: usize) -> Vec<String> {
    assert!(
        wait_for(10, || pids(dir).len() >= 2 * n),
        "git never ran: {:?}",
        pids(dir)
    );
    let pids = pids(dir);
    assert!(pids.iter().all(|p| alive(p)), "{pids:?}");
    pids
}

/// Assert that every pid is gone, soon.
#[track_caller]
fn gone(pids: &[String], since: Instant) {
    let all_gone = wait_for(5, || pids.iter().all(|p| !alive(p)));
    assert!(all_gone, "git and its sleep are killed: {pids:?}");
    assert!(
        since.elapsed() < Duration::from_secs(10),
        "{:?}",
        since.elapsed()
    );
}

#[test]
fn killing_a_screen_while_git_works_kills_git() {
    let (repo, _) = merged("kill");
    let (dir, options) = slow_git(&repo);
    let (mut h, file) = harness_with(Delta::new(options), &repo, "src/lib.rs");
    let log = delta(&mut h);
    let rows = rows_from(&mut h, 7);
    assert_eq!(rows.len(), 2, "through the wrapper: {rows:?}");

    // `r` while git is slow: the old rows stay; `q` kills the buffer and git with it.
    fs::write(dir.join("slow"), "status").unwrap();
    let start = Instant::now();
    let args = Args {
        buffer: Some(log),
        ..Args::default()
    };
    h.run("delta-refresh", &args).unwrap();
    let pids = sleeping(&dir, 1);
    assert_eq!(
        rows_from(&mut h, 7),
        rows,
        "what's loaded stays while git works"
    );
    keys(&mut h, "q");
    gone(&pids, start);
    assert_eq!(h.find_buffer(LOG_BUFFER), None);
    assert_eq!(h.focused_buffer(), Some(file));
    assert!(
        !h.messages.iter().any(|m| m.contains("cancelled")),
        "{:?}",
        h.messages
    );

    // A fresh `delta`: a Loading… row till git answers, and killing the buffer kills git.
    for f in fs::read_dir(&dir).unwrap().flatten() {
        if f.file_name().to_string_lossy().starts_with("pid.") {
            fs::remove_file(f.path()).unwrap();
        }
    }
    let start = Instant::now();
    h.run("delta", &Args::default()).unwrap();
    assert!(step_until(&mut h, 10, |h| h
        .find_buffer(LOG_BUFFER)
        .is_some()));
    let log = h.find_buffer(LOG_BUFFER).unwrap();
    let pids = sleeping(&dir, 1);
    let screen = lines(&mut h);
    let keys_hint = "/ find   y yank   r refresh";
    assert_eq!(
        screen[1],
        lr(" first-parent (gp)", keys_hint, 80),
        "no count yet"
    );
    assert_eq!(screen[7..9], [" Loading…", ""], "{}", screen.join("\n"));
    assert_face(&mut h, log, " Loading…", "shadow");
    h.kill(log);
    gone(&pids, start);
    h.run_until_idle();
    assert_eq!(h.find_buffer(LOG_BUFFER), None);

    // The files: their load and the branches, two gits at once, both killed.
    fs::remove_file(dir.join("slow")).unwrap();
    for f in fs::read_dir(&dir).unwrap().flatten() {
        if f.file_name().to_string_lossy().starts_with("pid.") {
            fs::remove_file(f.path()).unwrap();
        }
    }
    delta(&mut h);
    fs::write(dir.join("slow"), "show branch").unwrap();
    let start = Instant::now();
    h.run("delta-open", &Args::default()).unwrap();
    let files = h.find_buffer(FILES_BUFFER).unwrap();
    let pids = sleeping(&dir, 2);
    while h.step() {}
    let screen = lines(&mut h);
    assert_eq!(screen[2], " checking branches…", "{}", screen.join("\n"));
    assert_eq!(screen[9], " Loading…", "{}", screen.join("\n"));
    h.kill(files);
    gone(&pids, start);
    h.run_until_idle();
    assert_eq!(h.focused_buffer(), h.find_buffer(LOG_BUFFER));

    // The diff: `Loading…` under its header till git answers, and `q` kills git.
    fs::remove_file(dir.join("slow")).unwrap();
    keys(&mut h, "<CR>");
    fs::write(dir.join("slow"), "show").unwrap();
    for f in fs::read_dir(&dir).unwrap().flatten() {
        if f.file_name().to_string_lossy().starts_with("pid.") {
            fs::remove_file(f.path()).unwrap();
        }
    }
    let start = Instant::now();
    h.run("delta-open", &Args::default()).unwrap();
    let diff = h.find_buffer(DIFF_BUFFER).unwrap();
    let pids = sleeping(&dir, 1);
    while h.step() {}
    let screen = lines(&mut h);
    assert!(
        screen[3].starts_with(" A  src/new.rs"),
        "{}",
        screen.join("\n")
    );
    assert_eq!(screen[4..6], ["  Loading…", ""], "{}", screen.join("\n"));
    assert_face(&mut h, diff, "Loading…", "shadow");
    keys(&mut h, "q");
    gone(&pids, start);
    for name in [LOG_BUFFER, FILES_BUFFER, DIFF_BUFFER] {
        assert_eq!(h.find_buffer(name), None, "{name}");
    }
    assert_eq!(h.focused_buffer(), Some(file));
}

#[test]
fn b_shows_the_commits_as_they_were_while_git_loads_them_again() {
    let (repo, [_, topic, _]) = merged("keep");
    let (dir, options) = slow_git(&repo);
    let (mut h, _) = harness_with(Delta::new(options), &repo, "src/lib.rs");
    let log = delta(&mut h);
    // A commit off the first-parent line, which only git's search finds.
    keys(&mut h, &format!("/{}<CR>", short(&topic)));
    assert!(h.find_buffer(FILES_BUFFER).is_some());
    fs::write(dir.join("slow"), "status").unwrap();
    let start = Instant::now();
    h.run("delta-back", &Args::default()).unwrap();
    let pids = sleeping(&dir, 1);
    while h.step() {}
    assert_eq!(h.focused_buffer(), Some(log));
    let screen = lines(&mut h);
    let keys_hint = "/ find   y yank   r refresh";
    let branch = lr(" main · first-parent (gp) · 2 commits", keys_hint, 80);
    assert_eq!(screen[1], branch, "{}", screen.join("\n"));
    assert_eq!(screen[7], " No loaded commit matches; git found 1");
    assert!(screen[8].contains(short(&topic)), "{}", screen.join("\n"));
    keys(&mut h, "q");
    gone(&pids, start);
}

/// A `git` that fails, as git does, for any subcommand named in the file `fail` beside it.
fn failing_git(repo: &Repo, timeout: Duration) -> (std::path::PathBuf, Options) {
    let body = r#"if [ -e "$HERE/fail" ]; then
  for w in $(cat "$HERE/fail"); do
    case " $* " in
      *" $w "*) echo "warning: about to fail" >&2; echo "fatal: $w went wrong" >&2; exit 128 ;;
    esac
  done
fi
if [ -e "$HERE/slow" ]; then
  for w in $(cat "$HERE/slow"); do
    case " $* " in
      *" $w "*) sleep 30 & wait ;;
    esac
  done
fi"#;
    let (dir, path) = wrapper(repo, body);
    let options = Options {
        path: Some(path),
        timeout,
        ..options(repo)
    };
    (dir, options)
}

#[test]
fn git_s_failure_shows_in_the_screen_and_the_messages() {
    let (repo, _) = merged("fail");
    let (dir, options) = failing_git(&repo, Duration::from_secs(30));
    let (mut h, _) = harness_with(Delta::new(options), &repo, "src/lib.rs");
    let log = delta(&mut h);

    // The commits.
    fs::write(dir.join("fail"), "log").unwrap();
    keys(&mut h, "r");
    assert_eq!(rows_from(&mut h, 7), [" fatal: log went wrong"]);
    assert_face(&mut h, log, " fatal: log went wrong", "error");
    assert_eq!(said(&h), Some("fatal: log went wrong"));
    fs::remove_file(dir.join("fail")).unwrap();
    keys(&mut h, "r");
    assert_eq!(rows_from(&mut h, 7).len(), 2, "back once git works");

    // The branches line, and the files.
    fs::write(dir.join("fail"), "branch").unwrap();
    keys(&mut h, "<CR>");
    let files = h.find_buffer(FILES_BUFFER).unwrap();
    assert_eq!(lines(&mut h)[2], " fatal: branch went wrong");
    assert_eq!(said(&h), Some("fatal: branch went wrong"));
    fs::write(dir.join("fail"), "show").unwrap();
    keys(&mut h, "r");
    assert_eq!(
        lines(&mut h)[9],
        " fatal: show went wrong",
        "{}",
        all(&mut h)
    );
    assert_face(&mut h, files, " fatal: show went wrong", "error");

    // The diff.
    fs::remove_file(dir.join("fail")).unwrap();
    keys(&mut h, "r");
    fs::write(dir.join("fail"), "show").unwrap();
    keys(&mut h, "<CR>");
    let diff = h.find_buffer(DIFF_BUFFER).unwrap();
    assert_eq!(
        lines(&mut h)[4],
        "  fatal: show went wrong",
        "{}",
        all(&mut h)
    );
    assert_face(&mut h, diff, "fatal: show went wrong", "error");
    assert_eq!(said(&h), Some("fatal: show went wrong"));

    // And `delta` itself.
    keys(&mut h, "q");
    fs::write(dir.join("fail"), "rev-parse").unwrap();
    h.run("delta", &Args::default()).unwrap();
    h.run_until_idle();
    assert_eq!(said(&h), Some("fatal: rev-parse went wrong"));
    assert_eq!(h.find_buffer(LOG_BUFFER), None);
}

#[test]
fn a_git_that_takes_too_long_is_stopped_and_says_so() {
    let (repo, _) = merged("timeout");
    let (dir, options) = failing_git(&repo, Duration::from_millis(500));
    let (mut h, _) = harness_with(Delta::new(options), &repo, "src/lib.rs");
    delta(&mut h);
    fs::write(dir.join("slow"), "branch").unwrap();
    let start = Instant::now();
    keys(&mut h, "<CR>");
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "{:?}",
        start.elapsed()
    );
    let why = "git took longer than 0.5 s, and was stopped";
    assert_eq!(lines(&mut h)[2], format!(" {why}"));
    assert_eq!(said(&h), Some(why));
    assert!(
        lines(&mut h)[9].starts_with(" A   src/new.rs"),
        "the rest came"
    );
}

#[test]
fn no_git_on_the_path_says_so() {
    let (repo, _) = merged("nogit");
    let empty = repo.root.join("empty");
    fs::create_dir_all(&empty).unwrap();
    let options = Options {
        path: Some(empty.into_os_string()),
        ..options(&repo)
    };
    let (mut h, _) = harness_with(Delta::new(options), &repo, "src/lib.rs");
    h.run("delta", &Args::default()).unwrap();
    h.run_until_idle();
    assert_eq!(said(&h), Some("git isn't on the PATH"));
    assert_eq!(h.find_buffer(LOG_BUFFER), None);
}

#[test]
fn the_options_default_as_the_brief_has_them() {
    let o = Options::default();
    assert!(o.first_parent);
    assert_eq!((o.page, o.timeout), (200, Duration::from_secs(30)));
    assert_eq!((o.path, o.env), (None, vec![]));
    assert_eq!(Delta::default().options, Options::default());
    let _: die_delta::Kill = die_vim::kill_new;
    let _ = Harness::new(vec![Box::new(Delta::default())]).expect("registers alone");
}

#[test]
fn narrow_and_tiny_windows_draw_without_a_fault() {
    let (repo, _) = merged("narrow");
    repo.write("new.txt", "x\n");
    let (mut h, _) = harness(&repo, "src/lib.rs");
    let log = delta(&mut h);
    let sizes = [(30, 12), (12, 6), (2, 3), (80, 24)];
    let visit = |h: &mut Harness, what: &str| {
        for (w, rows) in sizes {
            let errors = h.set_window_size(w, rows);
            assert!(errors.is_empty(), "{what} at {w}x{rows}: {errors:?}");
            let screen = lines(h);
            assert!(
                screen.iter().all(|l| die_delta::page::width(l) <= w),
                "{what} at {w}:\n{}",
                screen.join("\n")
            );
        }
    };
    visit(&mut h, "commits");
    h.set_window_size(30, 12);
    assert_eq!(lines(&mut h)[0], rule("delta · shop", 30));
    // The keys' hints give way to what's loaded, which is cut when it alone doesn't fit.
    let branch = " main · first-parent (gp) · 2 commits";
    assert_eq!(lines(&mut h)[1], fit(branch, "", 30));
    h.set_window_size(56, 12);
    assert_eq!(lines(&mut h)[1], branch);
    h.set_window_size(66, 12);
    assert_eq!(
        lines(&mut h)[1],
        lr(branch, "/ find   y yank   r refresh", 66)
    );
    h.set_window_size(30, 12);
    assert!(selected(&mut h, log).starts_with(" ◌  ········  now"));
    keys(&mut h, "jj<CR>");
    visit(&mut h, "files");
    keys(&mut h, "<CR>");
    visit(&mut h, "diff");
    h.set_window_size(12, 6);
    keys(&mut h, "nJKN");
}

#[test]
fn the_faces_sit_on_the_base_faces_a_theme_styles() {
    let h = Harness::new(vec![Box::new(Delta::default())]).unwrap();
    let style = |name: &str| h.face_style(name).unwrap_or_else(|| panic!("{name}"));
    let not_bold = die_core::Style::new().bold_is(false);
    let bold = die_core::Style::new().bold();
    for (face, parent) in [
        ("delta-search", "highlight"),
        ("delta-hash", "shadow"),
        ("delta-date", "shadow"),
        ("delta-ref", "bold"),
        ("delta-banner", "warning"),
        ("delta-hunk", "bold"),
        ("delta-file", "heading"),
    ] {
        assert_eq!(style(face), style(parent), "{face} is {parent}");
    }
    for (face, parent, own) in [
        ("delta-commit", "success", not_bold),
        ("delta-added", "success", not_bold),
        ("delta-removed", "error", not_bold),
        ("delta-added-word", "success", bold),
        ("delta-removed-word", "error", bold),
    ] {
        assert_eq!(style(face), own.over(style(parent)), "{face} on {parent}");
    }
    let purple = die_core::Style::new().fg(die_core::Rgb::hex("#c678dd"));
    assert_eq!(style("delta-merge"), purple);
}

/// Your margins, as a config of 80 columns centred gives every new buffer: each screen keeps
/// them in a 120-column window. `\z` turns them off and on in the screen it's run in, drawn again
/// at once, and a screen opened from one keeps its state: on, off, then on again. `b` finds each
/// screen as it was left. A file's margins aren't a screen's, so `delta` from a file with them off
/// starts with them on.
#[test]
fn the_screens_keep_your_margins_and_z_turns_them_off_and_on() {
    let (repo, [_, _, merge]) = merged("margins");
    let config = die_core::Config {
        text_defaults: die_core::Settings {
            max_width: Some(80),
            center: true,
            ..Default::default()
        },
        register: Some(Box::new(|reg: &mut die_core::Registry| {
            let k = reg.global_keymap();
            k.bind(State::Normal, "<leader>z", "toggle-max-width");
        })),
        ..Default::default()
    };
    let delta_ext = Delta::new(options(&repo));
    let exts: Vec<Box<dyn die_core::Extension>> =
        vec![Box::new(die_vim::Vim::default()), Box::new(delta_ext)];
    let mut h = Harness::with_config(exts, config).unwrap();
    let file = h.open_file(&repo.dir.join("src/lib.rs")).unwrap();
    h.show(file, ShowIn::Current).unwrap();
    h.set_window_size(120, 16);
    let pad = " ".repeat(20);
    let log_title = rule("delta · shop", 80);
    let files_title = |w| rule(&format!("delta · shop · {}", short(&merge)), w);
    let first = |h: &mut Harness| lines(h)[0].clone();

    delta(&mut h);
    assert_eq!(first(&mut h), format!("{pad}{log_title}"));
    keys(&mut h, "\\z");
    assert_eq!(first(&mut h), rule("delta · shop", 120));
    keys(&mut h, "<CR>");
    h.run_until_idle();
    assert_eq!(first(&mut h), files_title(120), "off, as the commits");
    keys(&mut h, "\\z");
    assert_eq!(first(&mut h), format!("{pad}{}", files_title(80)));
    keys(&mut h, "<CR>");
    h.run_until_idle();
    let diff_rule = |h: &mut Harness| lines(h)[2].clone();
    assert_eq!(diff_rule(&mut h), format!("{pad}{}", "─".repeat(80)));
    assert!(lines(&mut h)[5].starts_with(&format!("{pad}  +pub fn new")));
    keys(&mut h, "\\z");
    assert_eq!(diff_rule(&mut h), "─".repeat(120));
    assert!(lines(&mut h)[5].starts_with("  +pub fn new"));
    keys(&mut h, "b");
    assert_eq!(first(&mut h), format!("{pad}{}", files_title(80)));
    keys(&mut h, "b");
    assert_eq!(first(&mut h), rule("delta · shop", 120));

    // From a file with its margins off, delta starts with yours.
    h.show(file, ShowIn::Current).unwrap();
    keys(&mut h, "\\z");
    delta(&mut h);
    assert_eq!(first(&mut h), format!("{pad}{log_title}"));
}

/// `delta` again from any screen starts afresh with no error, though the screen it's run from
/// goes and its window shows another for a moment: the files, the diff, the commits, and the
/// diff beside the commits in a split.
#[test]
fn delta_again_from_any_screen_starts_afresh_without_an_error() {
    let (repo, _) = merged("again");
    let (mut h, _) = harness(&repo, "src/lib.rs");
    let again = |h: &mut Harness, from: &str| {
        h.run("delta", &Args::default()).unwrap();
        h.run_until_idle();
        assert_eq!(h.take_errors(), Vec::<String>::new(), "from {from}");
        let log = h.find_buffer(LOG_BUFFER);
        assert_eq!(h.focused_buffer(), log, "from {from}");
        assert!(h.find_buffer(FILES_BUFFER).is_none() && h.find_buffer(DIFF_BUFFER).is_none());
    };
    delta(&mut h);
    keys(&mut h, "<CR>");
    again(&mut h, "the files");
    keys(&mut h, "<CR><CR>");
    again(&mut h, "the diff");
    again(&mut h, "the commits");
    keys(&mut h, "<CR><CR><C-w>v");
    let diff = h.find_buffer(DIFF_BUFFER).unwrap();
    keys(&mut h, "<C-w>w");
    let log = h.find_buffer(LOG_BUFFER).unwrap();
    h.show(log, ShowIn::Current).unwrap();
    keys(&mut h, "<C-w>w");
    assert_eq!(h.focused_buffer(), Some(diff));
    again(&mut h, "the diff beside the commits");
    // And a commit opened beside its old diff: the diff goes, and its window must not fall back
    // on the old files, the hidden buffer used last, which go too.
    keys(&mut h, "<C-w>o<C-w>v<CR><CR>");
    let diff = h.find_buffer(DIFF_BUFFER).unwrap();
    keys(&mut h, "<C-w>w");
    assert_eq!(h.focused_buffer(), h.find_buffer(LOG_BUFFER));
    keys(&mut h, "j<CR>");
    assert_eq!(
        h.take_errors(),
        Vec::<String>::new(),
        "a commit beside its diff"
    );
    assert!(!h.is_live(diff));
    assert_eq!(h.focused_buffer(), h.find_buffer(FILES_BUFFER));
}
