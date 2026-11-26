//! What the integration tests share: repos made by git in temporary directories, with a HOME and a
//! config of their own and fixed names and dates, and a harness with die-vim and delta on them.
#![allow(dead_code)]

use die_core::{Args, BufferId, Harness, ShowIn};
use die_delta::page::width;
use die_delta::{Delta, LOG_BUFFER, Options, faces};
use die_vim::Vim;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// The dates the commits are made at, oldest first.
pub const D1: &str = "2026-11-20T09:00:00+11:00";
pub const D2: &str = "2026-11-21T10:30:00+11:00";
pub const D3: &str = "2026-11-22T14:02:00+11:00";
pub const D4: &str = "2026-11-23T08:15:00+11:00";
pub const D5: &str = "2026-11-24T16:45:00+11:00";

/// A repo in a temporary directory that goes when the test ends, made by git with a HOME and a
/// config of its own. The repo is `dir`, called `shop`.
pub struct Repo {
    pub root: PathBuf,
    pub dir: PathBuf,
}

static MADE: AtomicUsize = AtomicUsize::new(0);

impl Repo {
    /// An empty directory `shop`, not a repo yet.
    pub fn bare(tag: &str) -> Repo {
        Repo::bare_named(tag, "shop")
    }

    /// An empty directory called `name`, not a repo yet.
    pub fn bare_named(tag: &str, name: &str) -> Repo {
        let n = MADE.fetch_add(1, Ordering::Relaxed);
        let unique = format!("die-delta-it-{tag}-{}-{n}", std::process::id());
        let root = std::env::temp_dir().join(unique);
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join(name)).unwrap();
        fs::create_dir_all(root.join("home")).unwrap();
        // The real path, as git gives it (macOS's temp dir is behind a symlink).
        let root = root.canonicalize().unwrap();
        let dir = root.join(name);
        Repo { root, dir }
    }

    /// A repo `shop` with no commits yet, on `main`.
    pub fn new(tag: &str) -> Repo {
        Repo::new_named(tag, "shop")
    }

    /// A repo called `name` with no commits yet, on `main`.
    pub fn new_named(tag: &str, name: &str) -> Repo {
        let repo = Repo::bare_named(tag, name);
        repo.git(&["init", "-q", "-b", "main"], D1);
        repo
    }

    /// git's environment: nothing from this machine's config.
    pub fn env(&self) -> Vec<(OsString, OsString)> {
        vec![
            ("HOME".into(), self.root.join("home").into()),
            ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
            ("GIT_CONFIG_GLOBAL".into(), "/dev/null".into()),
        ]
    }

    /// git in the repo, as Ada at `date`: whether it worked and what it printed.
    pub fn try_git(&self, args: &[&str], date: &str) -> (bool, String) {
        let mut cmd = Command::new("git");
        cmd.args(args).current_dir(&self.dir).envs(self.env());
        for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_PREFIX"] {
            cmd.env_remove(name);
        }
        for (k, v) in [
            ("NAME", "Ada Lovelace"),
            ("EMAIL", "ada@example.com"),
            ("DATE", date),
        ] {
            cmd.env(format!("GIT_AUTHOR_{k}"), v);
            cmd.env(format!("GIT_COMMITTER_{k}"), v);
        }
        cmd.env("GIT_EDITOR", "true")
            .env("GIT_MERGE_AUTOEDIT", "no")
            .stdin(Stdio::null());
        let out = cmd.output().unwrap();
        let mut said = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !out.status.success() {
            said.push_str(&String::from_utf8_lossy(&out.stderr));
        }
        (out.status.success(), said)
    }

    /// git in the repo, as Ada at `date`, which must work: what it printed.
    pub fn git(&self, args: &[&str], date: &str) -> String {
        let (ok, said) = self.try_git(args, date);
        assert!(ok, "git {args:?}: {said}");
        said
    }

    /// Write `text` to `path` in the repo, making its directory.
    pub fn write(&self, path: &str, text: impl AsRef<[u8]>) {
        let path = self.dir.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// Add everything and commit it with `message` at `date`: its hash.
    pub fn commit(&self, message: &str, date: &str) -> String {
        self.git(&["add", "-A"], date);
        self.git(&["commit", "-q", "-m", message], date);
        self.rev("HEAD")
    }

    /// Add everything and commit it with `message` at `date` by `author` (`Name <email>`): its
    /// hash.
    pub fn commit_as(&self, message: &str, date: &str, author: &str) -> String {
        self.git(&["add", "-A"], date);
        self.git(&["commit", "-q", "--author", author, "-m", message], date);
        self.rev("HEAD")
    }

    /// `n` empty commits, `step 01` to `step <n>`, a minute apart from `D1`'s hour.
    pub fn steps(&self, n: usize) {
        for i in 1..=n {
            let date = format!("2026-11-20T{:02}:{:02}:00+11:00", 9 + i / 60, i % 60);
            let message = format!("step {i:02}");
            self.git(&["commit", "-q", "--allow-empty", "-m", &message], &date);
        }
    }

    /// The full hash `rev` names.
    pub fn rev(&self, rev: &str) -> String {
        self.git(&["rev-parse", rev], D1)
    }
}

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// Three commits: a root, a rename and a new file on `topic`, and `topic` merged into `main`
/// with `--no-ff`. Their hashes, oldest first: root, topic, merge.
pub fn merged(tag: &str) -> (Repo, [String; 3]) {
    let repo = Repo::new(tag);
    repo.write(
        "notes.md",
        "# Notes\n\nKeep the list short.\nOne line a day.\n",
    );
    repo.write("src/lib.rs", "pub fn answer() -> u32 {\n    42\n}\n");
    let root = repo.commit("first: notes and the answer", D1);
    repo.git(&["checkout", "-q", "-b", "topic"], D2);
    repo.git(&["mv", "notes.md", "usage.md"], D2);
    repo.write(
        "usage.md",
        "# Notes\n\nKeep the usage short.\nOne line a day.\n",
    );
    repo.write("src/new.rs", "pub fn new() {}\n");
    let topic = repo.commit("topic: notes become usage", D2);
    repo.git(&["checkout", "-q", "main"], D3);
    let merge = [
        "merge",
        "-q",
        "--no-ff",
        "topic",
        "-m",
        "Merge 'topic': notes become usage",
    ];
    repo.git(&merge, D3);
    let merge = repo.rev("HEAD");
    (repo, [root, topic, merge])
}

/// The subject of [`history`]'s last commit: a `|` and a `%` in it, and long enough to be cut at
/// 80 columns but not at 100.
pub const FIX: &str = "fix: a | b | 100% of %s, cut short when room runs out";

/// [`merged`], then a commit by Grace on `main` with a [`FIX`] subject, tagged `v1`, with a
/// remote's `main` and `HEAD` at it. Their hashes, oldest first: root, topic, merge, fix.
pub fn history(tag: &str) -> (Repo, [String; 4]) {
    let (repo, [root, topic, merge]) = merged(tag);
    repo.write("src/lib.rs", "pub fn answer() -> u32 {\n    43\n}\n");
    let fix = repo.commit_as(FIX, D4, "Grace Hopper <grace@example.com>");
    repo.git(&["tag", "v1"], D4);
    repo.git(&["update-ref", "refs/remotes/origin/main", "HEAD"], D4);
    let head = [
        "symbolic-ref",
        "refs/remotes/origin/HEAD",
        "refs/remotes/origin/main",
    ];
    repo.git(&head, D4);
    (repo, [root, topic, merge, fix])
}

/// delta's options for `repo`: git on this process's PATH (never the login shell's), with the
/// repo's own environment.
pub fn options(repo: &Repo) -> Options {
    Options {
        path: std::env::var_os("PATH"),
        env: repo.env(),
        ..Options::default()
    }
}

/// die-vim and `delta`, with `file` (in the repo) in the window.
pub fn harness_with(delta: Delta, repo: &Repo, file: &str) -> (Harness, BufferId) {
    let mut h = Harness::new(vec![Box::new(Vim::default()), Box::new(delta)]).unwrap();
    h.open_text("start", "").unwrap();
    let file = h.open_file(&repo.dir.join(file)).unwrap();
    h.show(file, ShowIn::Current).unwrap();
    (h, file)
}

/// die-vim and delta with [`options`], with `file` (in the repo) in the window.
pub fn harness(repo: &Repo, file: &str) -> (Harness, BufferId) {
    harness_with(Delta::new(options(repo)), repo, file)
}

/// `delta`, run until git has answered: the commits' buffer.
pub fn delta(h: &mut Harness) -> BufferId {
    h.run("delta", &Args::default()).unwrap();
    h.run_until_idle();
    match h.find_buffer(LOG_BUFFER) {
        Some(log) => log,
        None => panic!("no *delta*: {:?}\n{}", h.messages.clone(), h.screen()),
    }
}

/// Type `keys`, each of which must work.
pub fn keys(h: &mut Harness, keys: &str) {
    for k in h.type_keys(keys).unwrap() {
        assert!(
            k.errors.is_empty(),
            "{}: {:?}\n{}",
            k.key,
            k.errors,
            h.screen()
        );
    }
}

/// The frame's lines, without trailing spaces.
pub fn lines(h: &mut Harness) -> Vec<String> {
    h.screen().lines().map(String::from).collect()
}

/// The frame's lines from `from` down to the first empty one or the status line, as the rows of
/// a list.
pub fn rows_from(h: &mut Harness, from: usize) -> Vec<String> {
    let lines = lines(h);
    let status = |l: &str| l.trim().starts_with('*') && l.trim().ends_with('*');
    lines[from..]
        .iter()
        .take_while(|l| !l.is_empty() && !status(l))
        .cloned()
        .collect()
}

/// The frame as one string, for a failing assert to show.
pub fn all(h: &mut Harness) -> String {
    h.screen()
}

/// A rule `w` cells wide with `title` in the middle, an odd cell over going right.
pub fn rule(title: &str, w: usize) -> String {
    if title.is_empty() {
        return "─".repeat(w);
    }
    let title = format!(" {title} ");
    let n = width(&title);
    let left = (w - n) / 2;
    format!("{}{title}{}", "─".repeat(left), "─".repeat(w - n - left))
}

/// `left` and `right` on a row `w - 1` cells wide (a window `w` wide, less a margin), as the
/// screen shows it, without trailing spaces.
pub fn lr(left: &str, right: &str, w: usize) -> String {
    let gap = w - 1 - width(left) - width(right);
    format!("{left}{}{right}", " ".repeat(gap))
        .trim_end()
        .to_string()
}

/// `left` and `right` on a row `w - 1` cells wide, `left` cut with `…` and a space before
/// `right` when it doesn't fit.
pub fn fit(left: &str, right: &str, w: usize) -> String {
    let room = w - 1 - width(right);
    if width(left) < room || (right.is_empty() && width(left) == room) {
        return lr(left, right, w);
    }
    let cut = die_delta::page::trunc(left, room - 1);
    let gap = " ".repeat(room - width(&cut));
    format!("{cut}{gap}{right}").trim_end().to_string()
}

/// The selected row, without its padding.
pub fn selected(h: &mut Harness, buf: BufferId) -> String {
    let faces = faces(h, buf).unwrap();
    let row = faces.iter().find(|(_, f)| *f == "highlight");
    row.map_or(String::new(), |(t, _)| t.trim_end().to_string())
}

/// The faces in `buf`, each with the text it covers, trailing spaces trimmed.
pub fn styled(h: &mut Harness, buf: BufferId) -> Vec<(String, &'static str)> {
    let faces = faces(h, buf).unwrap();
    faces
        .into_iter()
        .map(|(t, f)| (t.trim_end().to_string(), f))
        .collect()
}

/// Assert that `text` is drawn in `face` in `buf`.
#[track_caller]
pub fn assert_face(h: &mut Harness, buf: BufferId, text: &str, face: &str) {
    let styled = styled(h, buf);
    let found = styled.iter().any(|(t, f)| t == text && *f == face);
    assert!(found, "{text:?} in {face}: {styled:?}");
}

/// The cursor's line in `buf`, in the focused window.
pub fn cursor_line(h: &Harness, buf: BufferId) -> usize {
    let t = h.text(buf).unwrap();
    t.line_of(t.cursor(h.focused().unwrap()).unwrap())
}

/// The cursor's line and column (in bytes) in `buf`, in the focused window.
pub fn cursor(h: &Harness, buf: BufferId) -> (usize, usize) {
    let t = h.text(buf).unwrap();
    let at = t.cursor(h.focused().unwrap()).unwrap();
    let line = t.line_of(at);
    (line, at - t.line_start(line))
}

/// The last message.
pub fn said(h: &Harness) -> Option<&str> {
    h.messages.last().map(String::as_str)
}

/// The first 8 digits of a hash.
pub fn short(hash: &str) -> &str {
    &hash[..8]
}

/// Wait for `f` to hold, for up to `secs` seconds.
pub fn wait_for(secs: u64, mut f: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    f()
}

/// Take the harness's turns without waiting for jobs, until `f` holds or `secs` seconds pass.
/// It's for watching a job that's still out, which [`Harness::run_until_idle`] would wait for.
pub fn step_until(h: &mut Harness, secs: u64, mut f: impl FnMut(&mut Harness) -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(secs);
    loop {
        while h.step() {}
        if f(h) {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A list's file row, `w` wide: the status, the path (with its similarity), the counts and the
/// bar.
pub fn file_row(status: &str, path: &str, added: u64, removed: u64, bar: &str, w: usize) -> String {
    let pw = w - 31;
    let fill = " ".repeat(pw.saturating_sub(width(path)));
    format!(" {status}   {path}{fill}{added:>6}{removed:>7}  {bar}")
        .trim_end()
        .to_string()
}

/// A binary file's row, `w` wide.
pub fn binary_row(status: &str, path: &str, w: usize) -> String {
    let pw = w - 31;
    let fill = " ".repeat(pw.saturating_sub(width(path)));
    format!(" {status}   {path}{fill}{:>13}", "binary")
}

/// The files' column heads, `w` wide.
pub fn file_columns(w: usize) -> String {
    let pw = w - 31;
    let fill = " ".repeat(pw - 4);
    format!(" ST  FILE{fill}{:>6}{:>7}", "+", "−")
}

/// Whether process `pid` is running.
pub fn alive(pid: &str) -> bool {
    Command::new("kill")
        .args(["-0", pid])
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .success()
}

/// The real git on this process's PATH.
pub fn real_git() -> PathBuf {
    let path = std::env::var_os("PATH").unwrap();
    std::env::split_paths(&path)
        .map(|d| d.join("git"))
        .find(|p| p.is_file())
        .expect("git on the PATH")
}

/// A `git` that runs `body` in sh before it hands over to the real git, in a directory of its
/// own under `repo`'s root, and a PATH that finds it first. `$HERE` in `body` is its directory.
/// It's run once first, as the first run of a new script can be slow (macOS checks it).
pub fn wrapper(repo: &Repo, body: &str) -> (PathBuf, OsString) {
    use std::os::unix::fs::PermissionsExt;
    let dir = repo.root.join("bin");
    fs::create_dir_all(&dir).unwrap();
    let git = dir.join("git");
    let script = format!(
        "#!/bin/sh\n[ -n \"$WARM\" ] && exit 0\nHERE='{}'\n{body}\nexec '{}' \"$@\"\n",
        dir.display(),
        real_git().display()
    );
    fs::write(&git, script).unwrap();
    fs::set_permissions(&git, fs::Permissions::from_mode(0o755)).unwrap();
    let warm = Command::new(&git).env("WARM", "1").status().unwrap();
    assert!(warm.success());
    let mut paths = vec![dir.clone()];
    paths.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap()));
    (dir, std::env::join_paths(paths).unwrap())
}

/// The pids the files called `pid.*` in `dir` hold.
pub fn pids(dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return vec![];
    };
    let mut pids: Vec<String> = entries
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("pid."))
        .filter_map(|e| fs::read_to_string(e.path()).ok())
        .flat_map(|s| s.split_whitespace().map(String::from).collect::<Vec<_>>())
        .collect();
    pids.sort();
    pids
}
