//! Running git, and reading what it prints. It's std alone, with nothing of DIE, so it builds and
//! tests on its own.
//!
//! - A [`Runner`] runs one [`Call`] to a [`Reply`]. [`ProcessRunner`] is the real one: git found on
//!   its own PATH and run with argv alone, in a process group of its own that the call's timeout
//!   or cancel flag kills whole.
//! - Every call starts with [`PREFIX`], which pins the settings the parsers rely on, whatever your
//!   config says.
//! - The builders (`*_args`) give each command's arguments and the parsers (`parse_*`) read what
//!   it prints. Both are pure, and the parsers are tested on git's own bytes.
//! - [`Git`] puts them together for a job: it runs a command where the repo is, checks how it
//!   exited, and parses what it printed.
//! - [`in_progress`] reads a merge, rebase, cherry-pick, revert or bisect from the git dir.

use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

/// What every call starts with, after `git`, split at its spaces: no pager, paths unquoted, no
/// colour, no signatures, no external diff, and git's own `a/` and `b/` prefixes on paths from the
/// toplevel, whatever your config says.
pub const PREFIX: &str = "--no-pager -c core.quotePath=false -c color.ui=false \
    -c log.showSignature=false -c diff.external= -c diff.noprefix=false \
    -c diff.mnemonicPrefix=false -c diff.relative=false";

/// The empty tree, which a repo with no commits yet is diffed against in place of HEAD.
pub const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

/// The log's format: fields apart by `\x1f` with the subject last, so a `|` or `%` in it is text.
const LOG_FORMAT: &str = "--format=%H%x1f%h%x1f%aN%x1f%aI%x1f%P%x1f%D%x1f%s";

/// A `diff` of the work tree that leaves the index alone, as `GIT_OPTIONAL_LOCKS=0` doesn't.
const NO_REFRESH: &str = "-c diff.autoRefreshIndex=false diff";

/// The environment git mustn't inherit, as `git rev-parse --local-env-vars` lists it: a git that
/// started DIE (as a commit's editor, say) would point every call at its own repo and index.
const SCRUBBED: &str = "GIT_ALTERNATE_OBJECT_DIRECTORIES GIT_CONFIG GIT_CONFIG_PARAMETERS \
    GIT_CONFIG_COUNT GIT_OBJECT_DIRECTORY GIT_DIR GIT_WORK_TREE GIT_IMPLICIT_WORK_TREE \
    GIT_GRAFT_FILE GIT_INDEX_FILE GIT_NO_REPLACE_OBJECTS GIT_REPLACE_REF_BASE GIT_PREFIX \
    GIT_SHALLOW_FILE GIT_COMMON_DIR";

// ------------------------------------------------------------------ running

/// What runs git. It's called on a job's thread, so it may block.
pub trait Runner: Send + Sync + 'static {
    /// Run `git`, [`PREFIX`]'s words and `call.args` to the end, the timeout or the cancel.
    fn run(&self, call: &Call) -> Reply;
}

/// One git command.
#[derive(Clone, Debug)]
pub struct Call {
    /// Its arguments, after [`PREFIX`]'s.
    pub args: Vec<OsString>,
    /// Where it runs: the repo's toplevel.
    pub cwd: PathBuf,
    /// How long it may run before it's killed.
    pub timeout: Duration,
    /// Set when its job is gone, which kills it.
    pub cancel: Arc<AtomicBool>,
}

/// What a call gave back.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reply {
    /// Its exit code: None if it didn't exit by itself.
    pub code: Option<i32>,
    /// Everything it printed on stdout.
    pub stdout: Vec<u8>,
    /// Everything it printed on stderr.
    pub stderr: String,
    /// Why it didn't run to its end: git wasn't found, or it was stopped.
    pub failure: Option<String>,
}

impl Reply {
    /// Its stdout if it ran and exited with one of `ok`, else what went wrong: why it was
    /// stopped, or git's error line (its first `fatal:` or `error:` line, else its first line).
    pub fn result(self, ok: &[i32]) -> Result<Vec<u8>, String> {
        if let Some(why) = self.failure {
            return Err(why);
        }
        if self.code.is_some_and(|c| ok.contains(&c)) {
            return Ok(self.stdout);
        }
        let lines = || self.stderr.lines().map(str::trim).filter(|l| !l.is_empty());
        let error = lines().find(|l| l.starts_with("fatal:") || l.starts_with("error:"));
        Err(match (error.or_else(|| lines().next()), self.code) {
            (Some(line), _) => line.to_string(),
            (None, Some(code)) => format!("git exited with code {code}"),
            (None, None) => "git was stopped by a signal".into(),
        })
    }
}

/// git as a process: found on `path`, run with argv alone (never a shell) in a process group of
/// its own, with nothing on stdin and its stdout and stderr read apart. The group is killed at
/// the call's timeout, or as soon as its cancel flag is set.
#[derive(Clone, Debug, Default)]
pub struct ProcessRunner {
    /// The PATH git is looked up on, and runs with.
    pub path: OsString,
    /// More environment, set last: a test's own HOME and git config.
    pub env: Vec<(OsString, OsString)>,
}

impl Runner for ProcessRunner {
    fn run(&self, call: &Call) -> Reply {
        if call.cancel.load(Ordering::Relaxed) {
            return failed("cancelled".into());
        }
        let Some(git) = which("git", &self.path) else {
            return failed("git isn't on the PATH".into());
        };
        let mut cmd = Command::new(git);
        cmd.args(PREFIX.split(' '))
            .args(&call.args)
            .current_dir(&call.cwd);
        for name in SCRUBBED.split_whitespace() {
            cmd.env_remove(name);
        }
        cmd.env("PATH", &self.path)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .envs(self.env.iter().map(|(k, v)| (k, v)));
        // A group of its own, so a kill stops whatever git started too: a hook, ssh, a filter.
        std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        match cmd.spawn() {
            Ok(child) => wait(child, call, &self.path),
            Err(e) => failed(format!("git couldn't start in {}: {e}", call.cwd.display())),
        }
    }
}

fn failed(why: String) -> Reply {
    Reply {
        failure: Some(why),
        ..Reply::default()
    }
}

/// `child`'s output and exit, killing it and its group at the timeout or the cancel. Each stream
/// is read on a thread of its own, so neither fills its pipe while the other is read; one held
/// open by a process that left the group is given up on.
fn wait(mut child: Child, call: &Call, path: &OsStr) -> Reply {
    let start = Instant::now();
    let (out, err) = (read_all(child.stdout.take()), read_all(child.stderr.take()));
    let mut reply = Reply::default();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                reply.code = status.code();
                break;
            }
            Ok(None) => {}
            Err(e) => {
                reply.failure = Some(format!("git couldn't be waited for: {e}"));
                break;
            }
        }
        let why = if call.cancel.load(Ordering::Relaxed) {
            "cancelled".to_string()
        } else if start.elapsed() >= call.timeout {
            let limit = call.timeout.as_secs_f64();
            format!("git took longer than {limit} s, and was stopped")
        } else {
            std::thread::sleep(Duration::from_millis(5));
            continue;
        };
        kill_group(child.id(), path);
        let _ = child.kill();
        let _ = child.wait();
        reply.failure = Some(why);
        break;
    }
    // After a kill, what the group printed is all there is: a pipe held open elsewhere isn't.
    let left = match reply.failure {
        Some(_) => Duration::ZERO,
        None => call.timeout.saturating_sub(start.elapsed()),
    };
    let left = left.max(Duration::from_millis(100));
    reply.stdout = out.recv_timeout(left).unwrap_or_default();
    let err = err.recv_timeout(left).unwrap_or_default();
    reply.stderr = String::from_utf8_lossy(&err).into_owned();
    reply
}

/// Stop the process group `leader` leads, with the `kill` on `path` or else the system's, as std
/// can't signal a group.
fn kill_group(leader: u32, path: &OsStr) {
    let system = [Path::new("/bin/kill"), Path::new("/usr/bin/kill")];
    let system = system
        .into_iter()
        .find(|p| p.is_file())
        .map(Path::to_path_buf);
    let Some(kill) = which("kill", path).or(system) else {
        return;
    };
    let _ = Command::new(kill)
        .args(["-KILL", "--", &format!("-{leader}")])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// All of a stream, read on a thread.
fn read_all(stream: Option<impl Read + Send + 'static>) -> mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = vec![];
        if let Some(mut s) = stream {
            let _ = s.read_to_end(&mut bytes);
        }
        let _ = tx.send(bytes);
    });
    rx
}

/// The first executable file called `name` in `path`'s absolute directories. A relative one
/// would find a `git` in whatever directory DIE runs in.
fn which(name: &str, path: &OsStr) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    std::env::split_paths(path)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|p| {
            p.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
}

// ------------------------------------------------------------------ what git tells

/// Where a repo is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repo {
    /// Its top directory, where every other call runs.
    pub toplevel: PathBuf,
    /// Its git dir, absolute: `.git`, or a linked worktree's own.
    pub git_dir: PathBuf,
}

/// A commit, as the log lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Commit {
    /// Its full hash.
    pub hash: String,
    /// Its hash as short as git makes it (`%h`).
    pub short: String,
    /// Its author's name, as the mailmap has it.
    pub author: String,
    /// Its author date in strict ISO 8601 (`%aI`): `2026-11-25T14:02:11+11:00`, or `…Z` in UTC.
    pub date: String,
    /// Its parents' hashes: none for a root commit, more than one for a merge.
    pub parents: Vec<String>,
    /// The branches and tags at it, as [`parse_refs`] reads them.
    pub refs: Vec<String>,
    /// Its subject: its message's first paragraph, on one line.
    pub subject: String,
}

impl Commit {
    /// Whether it's a merge: more than one parent.
    pub fn is_merge(&self) -> bool {
        self.parents.len() > 1
    }
}

/// A file a commit, or the work tree, changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileChange {
    /// `A` added, `M` modified, `D` deleted, `R` renamed, `C` copied, `T` type changed, `U`
    /// unmerged, `?` untracked.
    pub status: char,
    /// Its path from the toplevel: the new one, for a rename or a copy.
    pub path: String,
    /// The path a rename or a copy came from.
    pub old_path: Option<String>,
    /// How alike a rename or a copy is to where it came from, in percent.
    pub similarity: Option<u8>,
    /// The lines added: None for a binary file.
    pub added: Option<u64>,
    /// The lines removed: None for a binary file.
    pub removed: Option<u64>,
}

impl FileChange {
    /// A change to `path` with nothing else known: no old path, similarity or counts.
    pub fn new(status: char, path: &str) -> FileChange {
        let (old_path, similarity, added, removed) = (None, None, None, None);
        let path = path.to_string();
        FileChange {
            status,
            path,
            old_path,
            similarity,
            added,
            removed,
        }
    }
}

/// A commit's header and whole message.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Header {
    /// Its full hash.
    pub hash: String,
    /// Its parents' hashes.
    pub parents: Vec<String>,
    /// Its author's name.
    pub author: String,
    /// Its author date, as [`Commit::date`].
    pub date: String,
    /// The branches and tags at it.
    pub refs: Vec<String>,
    /// Its message, the subject first, without the newlines at its end.
    pub message: String,
}

/// The work tree, against HEAD.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkTree {
    /// The branch checked out: None when HEAD is detached, as in a rebase.
    pub branch: Option<String>,
    /// HEAD's hash: None before the first commit.
    pub head: Option<String>,
    /// The tracked files changed against HEAD (unmerged ones as `U`), then the untracked ones.
    pub files: Vec<FileChange>,
    /// What's under way, from [`in_progress`]: `merge`, `rebase 3/7` and so on.
    pub in_progress: Option<String>,
}

impl WorkTree {
    /// What its changes are against: `HEAD`, or [`EMPTY_TREE`] before the first commit.
    pub fn base(&self) -> &'static str {
        if self.head.is_some() {
            "HEAD"
        } else {
            EMPTY_TREE
        }
    }
}

// ------------------------------------------------------------------ commands

/// What a log call looks for. A search is `-i -F`: plain text, in any case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Find<'a> {
    /// Every commit.
    All,
    /// Commits whose message has every word of the query.
    Words(&'a str),
    /// Commits whose author's name or email has the query.
    Author(&'a str),
}

/// The words of `line`, then `more`, as arguments.
fn args<'a>(line: &'a str, more: impl IntoIterator<Item = &'a str>) -> Vec<OsString> {
    line.split(' ').chain(more).map(OsString::from).collect()
}

/// A file's paths as pathspecs that mean only themselves, so `a*.txt` isn't a glob: a rename's
/// old path too, so git pairs the two.
fn pathspecs(file: &FileChange) -> impl Iterator<Item = OsString> + '_ {
    let paths = file.old_path.iter().chain([&file.path]);
    paths.map(|p| format!(":(literal){p}").into())
}

/// `rev-parse --show-toplevel --absolute-git-dir`, run from any directory in the repo.
pub fn repo_args() -> Vec<OsString> {
    args("rev-parse --show-toplevel --absolute-git-dir", [])
}

/// `log -z --decorate=full --format=<fields> -n <n> --skip=<skip> [--first-parent] [<find>] <rev>
/// --`: commits from `rev`, newest first. Full ref names tell a local branch from a remote's.
pub fn log_args(rev: &str, n: usize, skip: usize, first_parent: bool, find: Find) -> Vec<OsString> {
    let (n, skip) = (n.to_string(), format!("--skip={skip}"));
    let mut a = args("log -z --decorate=full", [LOG_FORMAT, "-n", &n, &skip]);
    if first_parent {
        a.push("--first-parent".into());
    }
    match find {
        Find::All => {}
        Find::Words(query) => {
            let greps = query.split_whitespace().map(|w| format!("--grep={w}"));
            a.extend(args("-i -F --all-match", []));
            a.extend(greps.map(OsString::from));
        }
        Find::Author(query) => {
            let author = format!("--author={}", query.trim());
            a.extend(args("-i -F", [&*author]));
        }
    }
    a.extend([rev, "--"].map(OsString::from));
    a
}

/// `rev-parse --verify --quiet <rev>^{commit}`: the commit's full hash, or exit 1.
pub fn verify_args(rev: &str) -> Vec<OsString> {
    let commit = format!("{rev}^{{commit}}");
    args("rev-parse --verify --quiet", [&*commit])
}

/// `show -s -z --decorate=full --format=<fields apart by NUL> <hash> --`: a commit's header and
/// whole message.
pub fn header_args(hash: &str) -> Vec<OsString> {
    let show = "show -s -z --decorate=full --format=%H%x00%P%x00%aN%x00%aI%x00%D%x00%B";
    args(show, [hash, "--"])
}

/// `show -z --format= --root --raw --numstat -M --diff-merges=first-parent <hash> --`: the files
/// a commit changed against its first parent, and a root commit's whatever `log.showRoot` says.
pub fn files_args(hash: &str) -> Vec<OsString> {
    let show = "show -z --format= --root --raw --numstat -M --diff-merges=first-parent";
    args(show, [hash, "--"])
}

/// `branch --no-column --contains <hash> --format=%(refname:short)`: the local branches that
/// have the commit, one a line, never in columns whatever `column.ui` says.
pub fn contains_args(hash: &str) -> Vec<OsString> {
    let format = "--format=%(refname:short)";
    args("branch --no-column --contains", [hash, format])
}

/// `status --porcelain=v2 --branch -z -uall`: the branch, HEAD and every changed file.
pub fn status_args() -> Vec<OsString> {
    args("status --porcelain=v2 --branch -z -uall", [])
}

/// `-c diff.autoRefreshIndex=false diff -z --raw --numstat -M <base>`: the tracked files changed
/// since `base` (HEAD, or [`EMPTY_TREE`] before the first commit), staged or not. A diff of the
/// work tree would otherwise write the index when a file's stat changed but not its text.
pub fn work_files_args(base: &str) -> Vec<OsString> {
    args(&format!("{NO_REFRESH} -z --raw --numstat -M"), [base])
}

/// `show --format= --no-ext-diff --no-color --root -M --diff-merges=first-parent <hash> --
/// <paths>`: one file's patch in a commit.
pub fn diff_args(hash: &str, file: &FileChange) -> Vec<OsString> {
    let show = "show --format= --no-ext-diff --no-color --root -M --diff-merges=first-parent";
    let mut a = args(show, [hash, "--"]);
    a.extend(pathspecs(file));
    a
}

/// One file's patch in the work tree against `base`: `-c diff.autoRefreshIndex=false diff
/// --no-ext-diff --no-color -M <base> -- <paths>`, or for an untracked file `diff --no-ext-diff
/// --no-color --no-index -- /dev/null <path>`, which exits 1 when it works.
pub fn work_diff_args(base: &str, file: &FileChange) -> Vec<OsString> {
    if file.status == '?' {
        let diff = "diff --no-ext-diff --no-color --no-index -- /dev/null";
        return args(diff, [file.path.as_str()]);
    }
    let mut a = args(
        &format!("{NO_REFRESH} --no-ext-diff --no-color -M"),
        [base, "--"],
    );
    a.extend(pathspecs(file));
    a
}

// ------------------------------------------------------------------ parsers

/// The NUL-ended fields of `out`, as text.
fn fields(out: &[u8]) -> impl Iterator<Item = String> + '_ {
    out.split(|&b| b == 0)
        .filter(|f| !f.is_empty())
        .map(|f| String::from_utf8_lossy(f).into_owned())
}

/// `out` as one trimmed line of text.
fn text(out: &[u8]) -> String {
    String::from_utf8_lossy(out).trim().to_string()
}

/// [`repo_args`]'s two lines: the toplevel, then the git dir.
pub fn parse_repo(out: &[u8]) -> Option<Repo> {
    let mut lines = out.split(|&b| b == b'\n');
    let mut path = || {
        let line = lines.next().filter(|l| !l.is_empty())?;
        Some(PathBuf::from(OsStr::from_bytes(line)))
    };
    Some(Repo {
        toplevel: path()?,
        git_dir: path()?,
    })
}

/// The local branches and tags in a `%D` of full names (`--decorate=full`), shortened: `HEAD ->
/// refs/heads/main` is `main` and `tag: refs/tags/v1` is `v1`. A remote's branches and `HEAD`, a
/// detached `HEAD`, `refs/stash` and `grafted` are left out.
pub fn parse_refs(decorations: &str) -> Vec<String> {
    let name = |d: &str| {
        let d = d.strip_prefix("HEAD -> ").unwrap_or(d);
        let d = d.strip_prefix("tag: ").unwrap_or(d);
        let short = d.strip_prefix("refs/heads/");
        short
            .or_else(|| d.strip_prefix("refs/tags/"))
            .map(String::from)
    };
    decorations.split(", ").filter_map(name).collect()
}

/// [`log_args`]'s commits.
pub fn parse_log(out: &[u8]) -> Vec<Commit> {
    let commit = |record: String| {
        let mut f = record.splitn(7, '\x1f').map(String::from);
        Some(Commit {
            hash: f.next()?,
            short: f.next()?,
            author: f.next()?,
            date: f.next()?,
            parents: f.next()?.split_whitespace().map(String::from).collect(),
            refs: parse_refs(&f.next()?),
            subject: f.next()?,
        })
    };
    fields(out).filter_map(commit).collect()
}

/// [`header_args`]'s header.
pub fn parse_header(out: &[u8]) -> Option<Header> {
    let text = String::from_utf8_lossy(out);
    let mut f = text.splitn(6, '\0');
    Some(Header {
        hash: f.next().filter(|h| !h.is_empty())?.into(),
        parents: f.next()?.split_whitespace().map(String::from).collect(),
        author: f.next()?.into(),
        date: f.next()?.into(),
        refs: parse_refs(f.next()?),
        message: f
            .next()?
            .trim_end_matches(|c: char| c == '\0' || c.is_whitespace())
            .into(),
    })
}

/// The files in `--raw --numstat -z` output ([`files_args`], [`work_files_args`]). The `--raw`
/// records come first, one a file with its status and paths, then the `--numstat` records with
/// its counts (`-` for a binary file's), paired by path. A rename or a copy has its old and new
/// paths in fields of their own, in both. A modified file with no counts changed only its stat,
/// as a diff that doesn't refresh the index lists it, and is left out.
pub fn parse_files(out: &[u8]) -> Vec<FileChange> {
    let (mut files, mut counts) = (vec![], HashMap::new());
    let mut f = fields(out);
    while let Some(field) = f.next() {
        let Some(raw) = field.strip_prefix(':') else {
            // `2\t1\tpath`, or `2\t1\t` with the old and new paths after it.
            let mut parts = field.splitn(3, '\t');
            let mut count = || parts.next().and_then(|n| n.parse::<u64>().ok());
            let (added, removed) = (count(), count());
            let path = match parts.next() {
                Some("") => f.nth(1),
                path => path.map(String::from),
            };
            counts.insert(path.unwrap_or_default(), (added, removed));
            continue;
        };
        // `:100644 100644 c9e9e05 2617143 R078`, then the path, or the old and new paths.
        let code = raw.rsplit(' ').next().unwrap_or_default();
        let status = code.chars().next().unwrap_or('M');
        let moved = matches!(status, 'R' | 'C');
        let old_path = if moved { f.next() } else { None };
        let path = f.next().unwrap_or_default();
        let similarity = code.get(1..).filter(|_| moved).and_then(|s| s.parse().ok());
        files.push(FileChange {
            old_path,
            similarity,
            ..FileChange::new(status, &path)
        });
    }
    files.retain_mut(|file| match counts.get(&file.path) {
        Some(&(added, removed)) => {
            (file.added, file.removed) = (added, removed);
            true
        }
        None => file.status != 'M',
    });
    files
}

/// [`status_args`]'s branch and HEAD, and its unmerged (`u`, as `U`) and untracked (`?`) files,
/// with no counts. Its changed files (`1` and `2`) are left to [`work_files_args`], which counts
/// them against HEAD.
pub fn parse_status(out: &[u8]) -> WorkTree {
    let mut tree = WorkTree::default();
    let mut f = fields(out);
    while let Some(record) = f.next() {
        if let Some(oid) = record.strip_prefix("# branch.oid ") {
            tree.head = (oid != "(initial)").then(|| oid.into());
        } else if let Some(head) = record.strip_prefix("# branch.head ") {
            tree.branch = (head != "(detached)").then(|| head.into());
        } else if record.starts_with("2 ") {
            f.next(); // The path it was renamed or copied from.
        } else if let Some(path) = record
            .strip_prefix("u ")
            .and_then(|r| r.splitn(10, ' ').nth(9))
        {
            tree.files.push(FileChange::new('U', path));
        } else if let Some(path) = record.strip_prefix("? ") {
            tree.files.push(FileChange::new('?', path));
        }
    }
    tree
}

/// [`contains_args`]'s branches, without git's `(HEAD detached at …)` or `(no branch, rebasing
/// …)` entries.
pub fn parse_contains(out: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(out);
    let lines = text.lines().map(str::trim);
    lines
        .filter(|l| !l.is_empty() && !l.starts_with('('))
        .map(String::from)
        .collect()
}

/// What's under way in the repo whose git dir is `git_dir`: `rebase 3/7` (or `am 1/2`, and
/// `rebase` before it has counted), `merge`, `cherry-pick`, `revert` or `bisect`.
pub fn in_progress(git_dir: &Path) -> Option<String> {
    let has = |name: &str| git_dir.join(name).exists();
    let read = |name: &str| std::fs::read_to_string(git_dir.join(name)).ok();
    let steps = |what: &str, at: &str, of: &str| match read(at).zip(read(of)) {
        Some((at, of)) => format!("{what} {}/{}", at.trim(), of.trim()),
        None => what.to_string(),
    };
    if has("rebase-merge") {
        return Some(steps("rebase", "rebase-merge/msgnum", "rebase-merge/end"));
    }
    if has("rebase-apply") {
        let am = has("rebase-apply/applying");
        let what = if am { "am" } else { "rebase" };
        return Some(steps(what, "rebase-apply/next", "rebase-apply/last"));
    }
    let markers = [
        ("MERGE_HEAD", "merge"),
        ("CHERRY_PICK_HEAD", "cherry-pick"),
        ("REVERT_HEAD", "revert"),
        ("BISECT_LOG", "bisect"),
    ];
    let (_, what) = markers.into_iter().find(|(file, _)| has(file))?;
    Some(what.into())
}

/// The lines an untracked file would add: None if it's binary (a NUL in its first 8000 bytes, as
/// git tells) or can't be read. It's read a piece at a time, so a big one costs no memory. A
/// symlink is the path it points to, one line, as git diffs it.
fn count_lines(path: &Path) -> Option<u64> {
    if path.symlink_metadata().ok()?.is_symlink() {
        return Some(1);
    }
    let mut file = std::fs::File::open(path).ok()?;
    let mut buf = vec![0; 64 * 1024];
    let (mut lines, mut last, mut first) = (0, b'\n', true);
    loop {
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            return Some(lines + u64::from(last != b'\n'));
        }
        if first && buf[..n.min(8000)].contains(&0) {
            return None;
        }
        first = false;
        lines += buf[..n].iter().filter(|&&b| b == b'\n').count() as u64;
        last = buf[n - 1];
    }
}

/// Seconds since 1970 for a `%aI` date, to put commits from different searches in order.
fn epoch(date: &str) -> i64 {
    let n = |at: usize, len: usize| date.get(at..at + len).and_then(|s| s.parse::<i64>().ok());
    let n = |at, len| n(at, len).unwrap_or(0);
    let (m, d) = (n(5, 2), n(8, 2));
    let y = n(0, 4) - i64::from(m <= 2);
    // Days from the civil date, as Howard Hinnant's `days_from_civil` counts them.
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    let offset = match date.get(19..20) {
        Some("+") => n(20, 2) * 3600 + n(23, 2) * 60,
        Some("-") => -(n(20, 2) * 3600 + n(23, 2) * 60),
        _ => 0,
    };
    days * 86_400 + n(11, 2) * 3600 + n(14, 2) * 60 + n(17, 2) - offset
}

// ------------------------------------------------------------------ a job's git

/// git for a job: what runs it, where, for how long, and the job's cancel flag. Each method runs
/// its command and parses what it printed; a call that failed or exited non-zero is `Err` with
/// git's error line.
#[derive(Clone)]
pub struct Git {
    /// What runs git.
    pub runner: Arc<dyn Runner>,
    /// Where git runs: the repo's toplevel (for [`Git::repo`], any directory in it).
    pub cwd: PathBuf,
    /// How long each call may take.
    pub timeout: Duration,
    /// Set when the job is gone: it kills the call that's running and fails the ones after.
    pub cancel: Arc<AtomicBool>,
}

impl Git {
    /// The whole reply to `args`, however it exited.
    pub fn call(&self, args: Vec<OsString>) -> Reply {
        let (cwd, timeout, cancel) = (self.cwd.clone(), self.timeout, self.cancel.clone());
        self.runner.run(&Call {
            args,
            cwd,
            timeout,
            cancel,
        })
    }

    /// What `args` printed, if git exited 0.
    pub fn run(&self, args: Vec<OsString>) -> Result<Vec<u8>, String> {
        self.call(args).result(&[0])
    }

    /// The repo `cwd` is in.
    pub fn repo(&self) -> Result<Repo, String> {
        parse_repo(&self.run(repo_args())?).ok_or_else(|| "git didn't say where the repo is".into())
    }

    /// `n` commits from HEAD after the first `skip`, newest first: none in a repo with no
    /// commits yet.
    pub fn log(&self, n: usize, skip: usize, first_parent: bool) -> Result<Vec<Commit>, String> {
        self.commits(log_args("HEAD", n, skip, first_parent, Find::All))
    }

    /// The commits `query` finds that the loaded ones may not have: up to `n` from HEAD whose
    /// message has all its words, up to `n` whose author has it, and the commit it names when it's
    /// 4 to 40 hex digits, without repeats and newest first.
    pub fn search(&self, query: &str, n: usize, first_parent: bool) -> Result<Vec<Commit>, String> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(vec![]);
        }
        let mut found = self.commits(log_args("HEAD", n, 0, first_parent, Find::Words(query)))?;
        found.extend(self.commits(log_args("HEAD", n, 0, first_parent, Find::Author(query)))?);
        if (4..=40).contains(&query.len()) && query.bytes().all(|b| b.is_ascii_hexdigit()) {
            let reply = self.call(verify_args(query));
            if reply.code == Some(0) && reply.failure.is_none() {
                let hash = text(&reply.stdout);
                found.extend(self.commits(log_args(&hash, 1, 0, false, Find::All))?);
            }
        }
        let mut seen = HashSet::new();
        found.retain(|c| seen.insert(c.hash.clone()));
        found.sort_by_key(|c| std::cmp::Reverse(epoch(&c.date)));
        Ok(found)
    }

    /// The commits a log call lists, where a repo with no HEAD yet has none.
    fn commits(&self, args: Vec<OsString>) -> Result<Vec<Commit>, String> {
        let error = match self.run(args) {
            Ok(out) => return Ok(parse_log(&out)),
            Err(error) => error,
        };
        let head = self.call(verify_args("HEAD"));
        match head.code == Some(1) && head.failure.is_none() && head.stdout.is_empty() {
            true => Ok(vec![]),
            false => Err(error),
        }
    }

    /// The header and whole message of commit `hash`.
    pub fn header(&self, hash: &str) -> Result<Header, String> {
        let out = self.run(header_args(hash))?;
        parse_header(&out).ok_or_else(|| format!("git showed nothing for {hash}"))
    }

    /// The files commit `hash` changed, against its first parent.
    pub fn files(&self, hash: &str) -> Result<Vec<FileChange>, String> {
        Ok(parse_files(&self.run(files_args(hash))?))
    }

    /// The local branches that have commit `hash`.
    pub fn contains(&self, hash: &str) -> Result<Vec<String>, String> {
        Ok(parse_contains(&self.run(contains_args(hash))?))
    }

    /// The work tree against HEAD, where `git_dir` is the repo's [`Repo::git_dir`]: the tracked
    /// files changed (unmerged ones as `U`), then the untracked ones with their lines as added,
    /// and what's in progress.
    pub fn work_tree(&self, git_dir: &Path) -> Result<WorkTree, String> {
        let mut tree = parse_status(&self.run(status_args())?);
        let mut files = parse_files(&self.run(work_files_args(tree.base()))?);
        for other in std::mem::take(&mut tree.files) {
            let tracked = files.iter_mut().find(|f| f.path == other.path);
            if let (Some(file), 'U') = (tracked, other.status) {
                file.status = 'U';
                continue;
            }
            // An untracked file's lines all count as added. Reading them all can take a while.
            if self.cancel.load(Ordering::Relaxed) {
                return Err("cancelled".into());
            }
            let added = match other.status {
                'U' => Some(0),
                _ => count_lines(&self.cwd.join(&other.path)),
            };
            let removed = added.map(|_| 0);
            files.push(FileChange {
                added,
                removed,
                ..other
            });
        }
        tree.files = files;
        tree.in_progress = in_progress(git_dir);
        Ok(tree)
    }

    /// `file`'s patch in commit `hash`, as git prints it.
    pub fn diff(&self, hash: &str, file: &FileChange) -> Result<String, String> {
        let out = self.run(diff_args(hash, file))?;
        Ok(String::from_utf8_lossy(&out).into_owned())
    }

    /// `file`'s patch in the work tree `tree`, against HEAD, as git prints it.
    pub fn work_diff(&self, tree: &WorkTree, file: &FileChange) -> Result<String, String> {
        let reply = self.call(work_diff_args(tree.base(), file));
        // `--no-index` exits 1 for a diff, and for an error, which it says.
        let said = |l: &str| l.starts_with("error:") || l.starts_with("fatal:");
        let ok = if reply.stderr.lines().any(said) { 0 } else { 1 };
        let out = reply.result(&[0, ok])?;
        Ok(String::from_utf8_lossy(&out).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    // What git 2.54 printed for each command, captured from throwaway repos with fixed names and
    // dates (GIT_CONFIG_NOSYSTEM=1, GIT_CONFIG_GLOBAL=/dev/null, HOME in a temp dir).
    //
    // hist: a root commit with paths that have spaces, a tab, a quote and non-ASCII, and a `|` and
    // `%` in its subject; a rename with edits and a binary file (tagged v1); a branch merged with
    // --no-ff; a delete and two adds of the same text (a rename to -M, a copy to -C). A remote's
    // main and HEAD are at the tip, and a local branch called origin/x is at the merge. Its work
    // tree has a change, a staged rename, a deleted file, a staged add and untracked files.
    const LOG: &[u8] = b"3f021b69c41bc2fdbbafad4c702bcebf43483670\x1f3f021b6\x1fAnn Author\x1f\
        2026-11-25T14:02:11+11:00\x1f180c03c92285be7ac0137190d65e717e32abdb1a\x1f\
        HEAD -> refs/heads/main, refs/remotes/origin/main, refs/remotes/origin/HEAD\x1f\
        copy: 50% | pipes %s %x00\x00180c03c92285be7ac0137190d65e717e32abdb1a\x1f180c03c\x1f\
        Ann Author\x1f2026-11-24T08:00:00+11:00\x1f\
        e30d1ebc953f53f56e99a82a4ceca4034107092c 4f41c907e7377d07d5cffce416e9afb69ea82d2d\x1f\
        refs/heads/origin/x\x1fMerge 'topic': changed words stand out\x00\
        e30d1ebc953f53f56e99a82a4ceca4034107092c\x1fe30d1eb\x1fAnn Author\x1f\
        2026-11-23T08:00:00Z\x1f2973ccd1f409771f196abd30475583c3139807ee\x1f\x1fmain: edit a b\x00\
        4f41c907e7377d07d5cffce416e9afb69ea82d2d\x1f4f41c90\x1fAnn Author\x1f\
        2026-11-22T08:00:00Z\x1f2973ccd1f409771f196abd30475583c3139807ee\x1frefs/heads/topic\x1f\
        topic: add a file\x002973ccd1f409771f196abd30475583c3139807ee\x1f2973ccd\x1fAnn Author\x1f\
        2026-11-21T10:30:00-05:00\x1f779c2504b1f7933fb983e17d4be61e4c0f3ca922\x1f\
        tag: refs/tags/v1\x1flog: renames keep their stats\x00\
        779c2504b1f7933fb983e17d4be61e4c0f3ca922\x1f779c250\x1fAnn Author\x1f\
        2026-11-20T09:00:00+11:00\x1f\x1f\x1fRoot: start | with 100% of it\x00";
    const LOG_PAGE: &[u8] = b"180c03c92285be7ac0137190d65e717e32abdb1a\x1f180c03c\x1f\
        Ann Author\x1f2026-11-24T08:00:00+11:00\x1f\
        e30d1ebc953f53f56e99a82a4ceca4034107092c 4f41c907e7377d07d5cffce416e9afb69ea82d2d\x1f\
        refs/heads/origin/x\x1fMerge 'topic': changed words stand out\x00\
        e30d1ebc953f53f56e99a82a4ceca4034107092c\x1fe30d1eb\x1fAnn Author\x1f\
        2026-11-23T08:00:00Z\x1f2973ccd1f409771f196abd30475583c3139807ee\x1f\x1fmain: edit a b\x00";
    const HEADER_BODY: &[u8] = b"2973ccd1f409771f196abd30475583c3139807ee\x00\
        779c2504b1f7933fb983e17d4be61e4c0f3ca922\x00Ann Author\x002026-11-21T10:30:00-05:00\x00\
        tag: refs/tags/v1\x00\
        log: renames keep their stats\n\nBody line one.\nBody line two.\n\nThird para.\n\x00";
    const HEADER_ROOT: &[u8] = b"779c2504b1f7933fb983e17d4be61e4c0f3ca922\x00\x00Ann Author\x00\
        2026-11-20T09:00:00+11:00\x00\x00Root: start | with 100% of it\n\x00";
    const HEADER_MERGE: &[u8] = b"180c03c92285be7ac0137190d65e717e32abdb1a\x00\
        e30d1ebc953f53f56e99a82a4ceca4034107092c 4f41c907e7377d07d5cffce416e9afb69ea82d2d\x00\
        Ann Author\x002026-11-24T08:00:00+11:00\x00refs/heads/origin/x\x00\
        Merge 'topic': changed words stand out\n\x00";
    const FILES_ROOT: &[u8] = b":000000 100644 0000000 ce01362 A\x00a b.txt\x00\
        :000000 100644 0000000 859f8bd A\x00na\xc3\xafve \xe6\x97\xa5\xe6\x9c\xac.txt\x00\
        :000000 100644 0000000 c9e9e05 A\x00notes.md\x00:000000 100644 0000000 bca70f3 A\x00\
        quo\"te.txt\x00:000000 100644 0000000 353eb74 A\x00src.txt\x00\
        :000000 100644 0000000 8cc35a3 A\x00tab\there.txt\x001\t0\ta b.txt\x00\
        1\t0\tna\xc3\xafve \xe6\x97\xa5\xe6\x9c\xac.txt\x0010\t0\tnotes.md\x00\
        1\t0\tquo\"te.txt\x005\t0\tsrc.txt\x001\t0\ttab\there.txt\x00";
    const FILES_RENAME: &[u8] = b":000000 100644 0000000 d186a24 A\x00image.png\x00\
        :100644 100644 c9e9e05 2617143 R078\x00notes.md\x00usage.md\x00-\t-\timage.png\x00\
        2\t1\t\x00notes.md\x00usage.md\x00";
    const FILES_MERGE: &[u8] = b":000000 100644 0000000 0f62d67 A\x00topic.txt\x00\
        1\t0\ttopic.txt\x00";
    const FILES_MOVED: &[u8] = b":100644 100644 353eb74 353eb74 R100\x00src.txt\x00copy1.txt\x00\
        :000000 100644 0000000 353eb74 A\x00copy2.txt\x000\t0\t\x00src.txt\x00copy1.txt\x00\
        5\t0\tcopy2.txt\x00";
    const FILES_COPIES: &[u8] = b":100644 100644 353eb74 353eb74 C100\x00src.txt\x00copy1.txt\x00\
        :100644 100644 353eb74 353eb74 R100\x00src.txt\x00copy2.txt\x000\t0\t\x00src.txt\x00\
        copy1.txt\x000\t0\t\x00src.txt\x00copy2.txt\x00";
    const STATUS: &[u8] = b"# branch.oid 3f021b69c41bc2fdbbafad4c702bcebf43483670\x00\
        # branch.head main\x001 .M N... 100644 100644 100644 \
        94954abda49de8615a048f8d2e64b5de848e27a1 94954abda49de8615a048f8d2e64b5de848e27a1 a \
        b.txt\x002 R. N... 100644 100644 100644 2617143fe4e62c4edad0ab0c7fc5f532f42a0ee5 \
        2617143fe4e62c4edad0ab0c7fc5f532f42a0ee5 R100 docs usage.md\x00usage.md\x001 .D N... \
        100644 100644 000000 bca70f35318f31dd1d1d1d2d2e64c19b880899ff \
        bca70f35318f31dd1d1d1d2d2e64c19b880899ff quo\"te.txt\x001 A. N... 000000 100644 100644 \
        0000000000000000000000000000000000000000 19d9cc8584ac2c7dcf57d2680375e80f099dc481 \
        staged.txt\x00? new file.txt\x00? sub dir/\xc3\xbc.txt\x00";
    const WORK_FILES: &[u8] = b":100644 100644 94954ab 0000000 M\x00a b.txt\x00\
        :100644 100644 2617143 2617143 R100\x00usage.md\x00docs usage.md\x00\
        :100644 000000 bca70f3 0000000 D\x00quo\"te.txt\x00:000000 100644 0000000 19d9cc8 A\x00\
        staged.txt\x001\t0\ta b.txt\x000\t0\t\x00usage.md\x00docs usage.md\x00\
        0\t1\tquo\"te.txt\x001\t0\tstaged.txt\x00";
    // stat: a and b touched but not changed, c changed, with diff.autoRefreshIndex=false
    const WORK_FILES_STAT: &[u8] = b":100644 100644 7898192 0000000 M\x00a\x00\
        :100644 100644 6178079 0000000 M\x00b\x00:100644 100644 f2ad6c7 0000000 M\x00c\x00\
        1\t0\tc\x00";
    const CONTAINS: &[u8] = b"main\norigin/x\ntopic\n";
    const REFS_DETACHED: &[u8] = b"HEAD, refs/heads/origin/x\x00";
    const CONTAINS_DETACHED: &[u8] = b"(HEAD detached at 180c03c)\nmain\norigin/x\n";
    // conflict: a merge stopped on a file both sides changed, and an untracked file
    const STATUS_CONFLICT: &[u8] = b"# branch.oid e732e5ccd38ae3ae89f27d159342f958d1ccac70\x00\
        # branch.head main\x001 A. N... 000000 100644 100644 \
        0000000000000000000000000000000000000000 76d4bb83f8dab3933a481bd2d65fbcc1283ef9b7 \
        added.txt\x00u UU N... 100644 100644 100644 100644 \
        df967b96a579e45a18b8251732d16804b2e56a55 b19a1e93bec1317dc6097229e12afaffbfa74dc2 \
        950b81b7eee953d050aa05a641f8e056c85dd1bd both mod.txt\x00? untracked.txt\x00";
    const WORK_FILES_CONFLICT: &[u8] = b":000000 100644 0000000 76d4bb8 A\x00added.txt\x00\
        :100644 100644 b19a1e9 0000000 M\x00both mod.txt\x001\t0\tadded.txt\x00\
        4\t0\tboth mod.txt\x00";
    // rebase-m: a rebase stopped on a conflict at its second step of three
    const STATUS_REBASE: &[u8] = b"# branch.oid e0f35d6437d19ea21a3abc8511e52d76b90ae55c\x00\
        # branch.head (detached)\x001 A. N... 000000 100644 100644 \
        0000000000000000000000000000000000000000 307220e8ca9a51a46b2104ac8734d40a4b3ac755 \
        g2.txt\x00u UU N... 100644 100644 100644 100644 78981922613b2afb6025042ff6bd878ac1994e85 \
        ba2906d0666cf726c7eaadd2cd3db615dedfdf3a a7453f07505c42ea8d6fdda75fa91710c81c53d6 \
        f.txt\x00";
    const CONTAINS_REBASING: &[u8] = b"(no branch, rebasing feature)\n";
    // empty: no commits, a staged file and an untracked one
    const STATUS_EMPTY: &[u8] = b"# branch.oid (initial)\x00# branch.head main\x001 A. N... \
        000000 100644 100644 0000000000000000000000000000000000000000 \
        8ba3a16384aacc37d01564b28401755ce8053f51 new.txt\x00? u.txt\x00";

    fn change(status: char, path: &str, counts: Option<(u64, u64)>) -> FileChange {
        let (added, removed) = (counts.map(|c| c.0), counts.map(|c| c.1));
        FileChange {
            added,
            removed,
            ..FileChange::new(status, path)
        }
    }

    fn moved(
        status: char,
        old: &str,
        path: &str,
        similarity: Option<u8>,
        counts: (u64, u64),
    ) -> FileChange {
        let old_path = Some(old.into());
        FileChange {
            old_path,
            similarity,
            ..change(status, path, Some(counts))
        }
    }

    fn words(args: Vec<OsString>) -> Vec<String> {
        args.into_iter().map(|a| a.into_string().unwrap()).collect()
    }

    /// An empty directory of its own under the system's temp dir, by its real path.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("delta-git-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir.canonicalize().unwrap()
    }

    #[test]
    fn the_log_reads_merges_roots_refs_and_subjects_with_pipes() {
        let log = parse_log(LOG);
        assert_eq!(log.len(), 6);
        assert_eq!(
            log[0],
            Commit {
                hash: "3f021b69c41bc2fdbbafad4c702bcebf43483670".into(),
                short: "3f021b6".into(),
                author: "Ann Author".into(),
                date: "2026-11-25T14:02:11+11:00".into(),
                parents: vec!["180c03c92285be7ac0137190d65e717e32abdb1a".into()],
                refs: vec!["main".into()],
                subject: "copy: 50% | pipes %s %x00".into(),
            }
        );
        assert!(log[1].is_merge() && !log[0].is_merge());
        assert_eq!(log[1].refs, ["origin/x"]);
        assert_eq!(log[1].parents.len(), 2);
        assert_eq!(log[1].subject, "Merge 'topic': changed words stand out");
        assert_eq!(log[2].date, "2026-11-23T08:00:00Z", "UTC is Z");
        assert_eq!(
            (log[3].refs.clone(), log[4].refs.clone()),
            (vec!["topic".into()], vec!["v1".into()])
        );
        let root = &log[5];
        assert_eq!((root.parents.len(), root.refs.len()), (0, 0));
        assert_eq!(root.subject, "Root: start | with 100% of it");
        let page: Vec<String> = parse_log(LOG_PAGE).into_iter().map(|c| c.short).collect();
        assert_eq!(page, ["180c03c", "e30d1eb"], "--skip=1 -n 2 --first-parent");
        assert_eq!(parse_log(b""), vec![]);
    }

    #[test]
    fn refs_are_local_branches_and_tags() {
        let remotes = "HEAD -> refs/heads/main, refs/remotes/origin/main, refs/remotes/origin/HEAD";
        assert_eq!(parse_refs(remotes), ["main"]);
        let detached = std::str::from_utf8(REFS_DETACHED)
            .unwrap()
            .trim_end_matches('\0');
        assert_eq!(
            parse_refs(detached),
            ["origin/x"],
            "a local branch with a / in its name"
        );
        let more = "tag: refs/tags/v1.2, refs/heads/feature/x, refs/stash, grafted";
        assert_eq!(parse_refs(more), ["v1.2", "feature/x"]);
        assert_eq!(parse_refs(""), Vec::<String>::new());
    }

    #[test]
    fn a_header_has_the_whole_message() {
        let header = parse_header(HEADER_BODY).unwrap();
        assert_eq!(
            header,
            Header {
                hash: "2973ccd1f409771f196abd30475583c3139807ee".into(),
                parents: vec!["779c2504b1f7933fb983e17d4be61e4c0f3ca922".into()],
                author: "Ann Author".into(),
                date: "2026-11-21T10:30:00-05:00".into(),
                refs: vec!["v1".into()],
                message:
                    "log: renames keep their stats\n\nBody line one.\nBody line two.\n\nThird para."
                        .into(),
            }
        );
        let root = parse_header(HEADER_ROOT).unwrap();
        assert_eq!((root.parents.len(), root.refs.len()), (0, 0));
        assert_eq!(root.message, "Root: start | with 100% of it");
        assert_eq!(parse_header(HEADER_MERGE).unwrap().parents.len(), 2);
        assert_eq!(parse_header(b""), None);
    }

    #[test]
    fn files_pair_raw_records_with_their_counts() {
        let root = [
            change('A', "a b.txt", Some((1, 0))),
            change('A', "naïve 日本.txt", Some((1, 0))),
            change('A', "notes.md", Some((10, 0))),
            change('A', "quo\"te.txt", Some((1, 0))),
            change('A', "src.txt", Some((5, 0))),
            change('A', "tab\there.txt", Some((1, 0))),
        ];
        assert_eq!(parse_files(FILES_ROOT), root);
        let rename = [
            change('A', "image.png", None),
            moved('R', "notes.md", "usage.md", Some(78), (2, 1)),
        ];
        assert_eq!(
            parse_files(FILES_RENAME),
            rename,
            "a binary file has no counts"
        );
        assert_eq!(
            parse_files(FILES_MERGE),
            [change('A', "topic.txt", Some((1, 0)))],
            "first parent"
        );
        let moved_ = [
            moved('R', "src.txt", "copy1.txt", Some(100), (0, 0)),
            change('A', "copy2.txt", Some((5, 0))),
        ];
        assert_eq!(parse_files(FILES_MOVED), moved_);
        let copies = [
            moved('C', "src.txt", "copy1.txt", Some(100), (0, 0)),
            moved('R', "src.txt", "copy2.txt", Some(100), (0, 0)),
        ];
        assert_eq!(parse_files(FILES_COPIES), copies);
        let work = [
            change('M', "a b.txt", Some((1, 0))),
            moved('R', "usage.md", "docs usage.md", Some(100), (0, 0)),
            change('D', "quo\"te.txt", Some((0, 1))),
            change('A', "staged.txt", Some((1, 0))),
        ];
        assert_eq!(parse_files(WORK_FILES), work);
        let conflict = [
            change('A', "added.txt", Some((1, 0))),
            change('M', "both mod.txt", Some((4, 0))),
        ];
        assert_eq!(parse_files(WORK_FILES_CONFLICT), conflict);
        assert_eq!(
            parse_files(WORK_FILES_STAT),
            [change('M', "c", Some((1, 0)))],
            "a file whose stat changed but not its text isn't listed, and counts go by path"
        );
        assert_eq!(parse_files(b""), []);
    }

    #[test]
    fn status_gives_the_branch_head_unmerged_and_untracked() {
        let tree = parse_status(STATUS);
        assert_eq!(tree.branch.as_deref(), Some("main"));
        assert_eq!(
            tree.head.as_deref(),
            Some("3f021b69c41bc2fdbbafad4c702bcebf43483670")
        );
        assert_eq!(
            tree.files,
            [
                FileChange::new('?', "new file.txt"),
                FileChange::new('?', "sub dir/ü.txt")
            ],
            "1 and 2 records are skipped, and 2's old path with them"
        );
        assert_eq!(tree.base(), "HEAD");
        let conflict = parse_status(STATUS_CONFLICT);
        assert_eq!(
            conflict.files,
            [
                FileChange::new('U', "both mod.txt"),
                FileChange::new('?', "untracked.txt")
            ]
        );
        let rebase = parse_status(STATUS_REBASE);
        assert_eq!(
            (rebase.branch, rebase.files),
            (None, vec![FileChange::new('U', "f.txt")]),
            "detached"
        );
        let empty = parse_status(STATUS_EMPTY);
        assert_eq!(
            (empty.head.as_deref(), empty.branch.as_deref()),
            (None, Some("main"))
        );
        assert_eq!(empty.base(), EMPTY_TREE);
        assert_eq!(empty.files, [FileChange::new('?', "u.txt")]);
        assert_eq!(parse_status(b""), WorkTree::default());
    }

    #[test]
    fn contains_leaves_out_what_isnt_a_branch() {
        assert_eq!(parse_contains(CONTAINS), ["main", "origin/x", "topic"]);
        assert_eq!(parse_contains(CONTAINS_DETACHED), ["main", "origin/x"]);
        assert_eq!(parse_contains(CONTAINS_REBASING), Vec::<String>::new());
        assert_eq!(parse_contains(b""), Vec::<String>::new());
    }

    #[test]
    fn a_repo_is_two_lines() {
        let repo = parse_repo(b"/tmp/a b/r\xc3\xbc\n/tmp/a b/r\xc3\xbc/.git\n").unwrap();
        assert_eq!(repo.toplevel, Path::new("/tmp/a b/rü"));
        assert_eq!(repo.git_dir, Path::new("/tmp/a b/rü/.git"));
        assert_eq!(
            parse_repo(b"/r\xff\n/g\n")
                .unwrap()
                .toplevel
                .as_os_str()
                .as_bytes(),
            b"/r\xff",
            "not UTF-8"
        );
        assert_eq!(parse_repo(b""), None);
        assert_eq!(parse_repo(b"/only\n"), None);
    }

    #[test]
    fn a_reply_says_what_went_wrong() {
        let reply = |code, stderr: &str| Reply {
            code,
            stderr: stderr.into(),
            ..Reply::default()
        };
        assert_eq!(reply(Some(0), "").result(&[0]), Ok(vec![]));
        assert_eq!(reply(Some(1), "").result(&[0, 1]), Ok(vec![]));
        let not_a_repo = "fatal: not a git repository (or any of the parent directories): .git";
        let said = reply(Some(128), &format!("warning: first\n{not_a_repo}\n")).result(&[0]);
        assert_eq!(said, Err(not_a_repo.into()));
        assert_eq!(
            reply(Some(1), "\n  odd\nmore\n").result(&[0]),
            Err("odd".into())
        );
        assert_eq!(
            reply(Some(2), "").result(&[0]),
            Err("git exited with code 2".into())
        );
        assert_eq!(
            reply(None, "").result(&[0]),
            Err("git was stopped by a signal".into())
        );
        let stopped = Reply {
            code: Some(0),
            failure: Some("cancelled".into()),
            ..Reply::default()
        };
        assert_eq!(stopped.result(&[0]), Err("cancelled".into()));
    }

    #[test]
    fn the_commands_are_as_the_brief_has_them() {
        let pinned = "core.quotePath=false color.ui=false log.showSignature=false diff.external= \
            diff.noprefix=false diff.mnemonicPrefix=false diff.relative=false";
        let pinned = pinned.split(' ').flat_map(|setting| ["-c", setting]);
        let prefix: Vec<&str> = ["--no-pager"].into_iter().chain(pinned).collect();
        assert_eq!(PREFIX.split(' ').collect::<Vec<_>>(), prefix);
        assert_eq!(SCRUBBED.split_whitespace().count(), 15);
        let log = "log -z --decorate=full --format=%H%x1f%h%x1f%aN%x1f%aI%x1f%P%x1f%D%x1f%s -n 200";
        assert_eq!(
            words(log_args("HEAD", 200, 400, true, Find::All)).join(" "),
            format!("{log} --skip=400 --first-parent HEAD --")
        );
        let grep = words(log_args("HEAD", 200, 0, false, Find::Words(" fix  diff ")));
        assert_eq!(
            grep.join(" "),
            format!("{log} --skip=0 -i -F --all-match --grep=fix --grep=diff HEAD --")
        );
        let author = words(log_args("HEAD", 200, 0, true, Find::Author(" Ann A ")));
        assert_eq!(
            author[7..],
            ["--first-parent", "-i", "-F", "--author=Ann A", "HEAD", "--"]
        );
        assert_eq!(
            words(repo_args()),
            ["rev-parse", "--show-toplevel", "--absolute-git-dir"]
        );
        assert_eq!(
            words(verify_args("bf51d37c")),
            ["rev-parse", "--verify", "--quiet", "bf51d37c^{commit}"]
        );
        assert_eq!(
            words(header_args("h")).join(" "),
            "show -s -z --decorate=full --format=%H%x00%P%x00%aN%x00%aI%x00%D%x00%B h --"
        );
        assert_eq!(
            words(files_args("h")).join(" "),
            "show -z --format= --root --raw --numstat -M --diff-merges=first-parent h --"
        );
        assert_eq!(
            words(contains_args("h")),
            [
                "branch",
                "--no-column",
                "--contains",
                "h",
                "--format=%(refname:short)"
            ]
        );
        assert_eq!(
            words(status_args()).join(" "),
            "status --porcelain=v2 --branch -z -uall"
        );
        assert_eq!(
            words(work_files_args(EMPTY_TREE)).join(" "),
            format!("-c diff.autoRefreshIndex=false diff -z --raw --numstat -M {EMPTY_TREE}")
        );
        let renamed = FileChange {
            old_path: Some("docs/notes.md".into()),
            ..FileChange::new('R', "docs/a*.md")
        };
        let show =
            "show --format= --no-ext-diff --no-color --root -M --diff-merges=first-parent h --";
        let diff = words(diff_args("h", &renamed));
        assert_eq!(diff[..9].join(" "), show);
        assert_eq!(
            diff[9..],
            [":(literal)docs/notes.md", ":(literal)docs/a*.md"]
        );
        let changed = words(work_diff_args("HEAD", &FileChange::new('M', "a b.txt")));
        assert_eq!(
            changed,
            [
                "-c",
                "diff.autoRefreshIndex=false",
                "diff",
                "--no-ext-diff",
                "--no-color",
                "-M",
                "HEAD",
                "--",
                ":(literal)a b.txt"
            ]
        );
        let untracked = words(work_diff_args(
            "HEAD",
            &FileChange::new('?', "new file.txt"),
        ));
        assert_eq!(
            untracked,
            [
                "diff",
                "--no-ext-diff",
                "--no-color",
                "--no-index",
                "--",
                "/dev/null",
                "new file.txt"
            ]
        );
    }

    #[test]
    fn dates_put_commits_in_order_across_offsets() {
        assert_eq!(epoch("1970-01-01T00:00:00Z"), 0);
        assert_eq!(epoch("1970-01-01T10:00:00+10:00"), 0);
        assert_eq!(epoch("1969-12-31T23:59:59Z"), -1);
        assert_eq!(epoch("2026-11-25T14:02:11+11:00"), 1_795_575_731);
        assert_eq!(epoch("2000-03-01T00:00:00-05:00"), 951_886_800);
        assert!(epoch("2026-11-24T08:00:00+11:00") < epoch("2026-11-23T22:00:00Z"));
    }

    #[test]
    fn in_progress_reads_the_git_dir() {
        let dir = scratch("progress");
        let mut n = 0;
        let mut at = |files: &[(&str, &str)]| {
            n += 1;
            let git_dir = dir.join(n.to_string());
            fs::create_dir_all(&git_dir).unwrap();
            for (name, text) in files {
                let path = git_dir.join(name);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, text).unwrap();
            }
            in_progress(&git_dir)
        };
        assert_eq!(at(&[]), None);
        // What a rebase stopped at its second step of three had (msgnum "2\n", end "3\n").
        let rebase = [
            ("rebase-merge/msgnum", "2\n"),
            ("rebase-merge/end", "3\n"),
            ("MERGE_MSG", ""),
        ];
        assert_eq!(at(&rebase).as_deref(), Some("rebase 2/3"));
        assert_eq!(
            at(&[("rebase-merge/interactive", "")]).as_deref(),
            Some("rebase"),
            "not counted yet"
        );
        let apply = [
            ("rebase-apply/next", "2\n"),
            ("rebase-apply/last", "3\n"),
            ("rebase-apply/rebasing", ""),
        ];
        assert_eq!(at(&apply).as_deref(), Some("rebase 2/3"));
        let am = [
            ("rebase-apply/next", "1\n"),
            ("rebase-apply/last", "4\n"),
            ("rebase-apply/applying", ""),
        ];
        assert_eq!(at(&am).as_deref(), Some("am 1/4"));
        assert_eq!(at(&[("MERGE_HEAD", "abc\n")]).as_deref(), Some("merge"));
        assert_eq!(
            at(&[("CHERRY_PICK_HEAD", "abc\n")]).as_deref(),
            Some("cherry-pick")
        );
        assert_eq!(at(&[("REVERT_HEAD", "abc\n")]).as_deref(), Some("revert"));
        assert_eq!(at(&[("BISECT_LOG", "# bad\n")]).as_deref(), Some("bisect"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn untracked_lines_count_as_git_counts_them() {
        let dir = scratch("lines");
        let lines = |text: &[u8]| {
            fs::write(dir.join("f"), text).unwrap();
            count_lines(&dir.join("f"))
        };
        assert_eq!(lines(b"a\nb\nc"), Some(3), "a last line without a newline");
        assert_eq!(lines(b"a\n"), Some(1));
        assert_eq!(lines(b""), Some(0));
        assert_eq!(
            lines(&b"x\n".repeat(100_000)),
            Some(100_000),
            "more than one piece"
        );
        assert_eq!(lines(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"), None, "binary");
        assert_eq!(count_lines(&dir.join("missing")), None);
        fs::write(dir.join("f"), "1\n2\n3\n").unwrap();
        std::os::unix::fs::symlink("f", dir.join("link")).unwrap();
        std::os::unix::fs::symlink(".", dir.join("here")).unwrap();
        let links = (
            count_lines(&dir.join("link")),
            count_lines(&dir.join("here")),
        );
        assert_eq!(links, (Some(1), Some(1)), "a symlink is its target's path");
        let _ = fs::remove_dir_all(&dir);
    }

    // ------------------------------------------------------------------ the runner

    /// A `git` that is `body` in sh, alone in a directory, and a PATH that finds it first. It's
    /// run once first, as the first run of a new script can be slow (macOS checks it).
    fn fake_git(name: &str, body: &str) -> (PathBuf, ProcessRunner) {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch(name);
        let git = dir.join("git");
        fs::write(
            &git,
            format!("#!/bin/sh\n[ -n \"$WARM\" ] && exit 0\n{body}\n"),
        )
        .unwrap();
        fs::set_permissions(&git, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(
            Command::new(&git)
                .env("WARM", "1")
                .status()
                .unwrap()
                .success()
        );
        let path = std::env::join_paths([dir.as_path(), Path::new("/bin"), Path::new("/usr/bin")]);
        (
            dir,
            ProcessRunner {
                path: path.unwrap(),
                env: vec![],
            },
        )
    }

    fn call(cwd: &Path, timeout: Duration) -> Call {
        let (args, cwd, cancel) = (vec![], cwd.to_path_buf(), Arc::default());
        Call {
            args,
            cwd,
            timeout,
            cancel,
        }
    }

    /// Whether process `pid` is gone, given a moment to be reaped.
    fn gone(pid: &str) -> bool {
        (0..300).any(|_| {
            let alive = Command::new("kill")
                .args(["-0", pid])
                .stderr(Stdio::null())
                .status();
            let gone = !alive.unwrap().success();
            if !gone {
                std::thread::sleep(Duration::from_millis(10));
            }
            gone
        })
    }

    #[test]
    fn git_gets_the_prefix_the_args_and_its_environment() {
        let script = r#"printf '%s\n' "$@"; pwd -P
echo "$GIT_TERMINAL_PROMPT $GIT_OPTIONAL_LOCKS ${GIT_DIR-none} $EXTRA"
echo 'warning: first' >&2; echo 'fatal: no' >&2; exit 3"#;
        let (dir, mut runner) = fake_git("args", script);
        runner.env = vec![("EXTRA".into(), "more".into())];
        let reply = runner.run(&Call {
            args: argv_of(&["log", "a b"]),
            ..call(&dir, Duration::from_secs(10))
        });
        assert_eq!(reply.code, Some(3));
        let out = String::from_utf8(reply.stdout.clone()).unwrap();
        let mut expected: Vec<String> = PREFIX.split(' ').map(String::from).collect();
        expected.extend([
            "log".into(),
            "a b".into(),
            dir.display().to_string(),
            "0 0 none more".into(),
        ]);
        assert_eq!(out.lines().collect::<Vec<_>>(), expected);
        assert_eq!(reply.stderr, "warning: first\nfatal: no\n");
        assert_eq!(reply.result(&[0]), Err("fatal: no".into()));
        let _ = fs::remove_dir_all(&dir);
    }

    fn argv_of(words: &[&str]) -> Vec<OsString> {
        words.iter().map(OsString::from).collect()
    }

    #[test]
    fn a_timeout_kills_git_and_what_it_started() {
        let (dir, runner) = fake_git("timeout", r#"sleep 30 & echo $! > "${0%/git}/pid"; wait"#);
        let start = Instant::now();
        let reply = runner.run(&call(&dir, Duration::from_millis(500)));
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "{:?}",
            start.elapsed()
        );
        let why = "git took longer than 0.5 s, and was stopped";
        assert_eq!((reply.code, reply.failure.as_deref()), (None, Some(why)));
        let pid = fs::read_to_string(dir.join("pid")).unwrap();
        assert!(
            gone(pid.trim()),
            "the sleep git started dies with its group"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_path_with_no_kill_on_it_still_kills_what_git_started() {
        let body = r#"/bin/sleep 30 & echo $! > "${0%/git}/pid"; wait"#;
        let (dir, mut runner) = fake_git("nokill", body);
        runner.path = dir.clone().into_os_string();
        runner.run(&call(&dir, Duration::from_millis(300)));
        let pid = fs::read_to_string(dir.join("pid")).unwrap();
        assert!(gone(pid.trim()), "the system's kill stops the group");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_cancel_flag_kills_git_at_once() {
        let (dir, runner) = fake_git("cancel", r#"sleep 30 & echo $! > "${0%/git}/pid"; wait"#);
        let call = call(&dir, Duration::from_secs(60));
        let (cancel, pid) = (call.cancel.clone(), dir.join("pid"));
        let setter = std::thread::spawn(move || {
            // Once git has started its sleep, as a job is dropped while git works.
            while fs::metadata(&pid).map_or(true, |m| m.len() == 0) {
                std::thread::sleep(Duration::from_millis(5));
            }
            let cancelled = Instant::now();
            cancel.store(true, Ordering::Relaxed);
            cancelled
        });
        let reply = runner.run(&call);
        let cancelled = setter.join().unwrap();
        assert!(
            cancelled.elapsed() < Duration::from_secs(2),
            "{:?}",
            cancelled.elapsed()
        );
        assert_eq!(
            (reply.code, reply.failure.as_deref()),
            (None, Some("cancelled"))
        );
        let pid = fs::read_to_string(dir.join("pid")).unwrap();
        assert!(gone(pid.trim()));
        let again = runner.run(&call);
        assert_eq!(
            again.failure.as_deref(),
            Some("cancelled"),
            "a call after the cancel never starts"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_git_says_so() {
        let dir = scratch("missing");
        let path = std::env::join_paths([dir.as_path(), Path::new("relative")]).unwrap();
        fs::create_dir_all(dir.join("relative")).unwrap();
        let runner = ProcessRunner { path, env: vec![] };
        let reply = runner.run(&call(&dir, Duration::from_secs(5)));
        assert_eq!(
            (reply.code, reply.failure.as_deref()),
            (None, Some("git isn't on the PATH"))
        );
        assert_eq!(reply.result(&[0]), Err("git isn't on the PATH".into()));
        let _ = fs::remove_dir_all(&dir);
    }

    // ------------------------------------------------------------------ real git

    /// git for the test's own setup in `dir`, isolated as [`Git`]'s calls are, dated `date`.
    fn setup(dir: &Path, env: &[(OsString, OsString)], date: &str, args: &[&str]) -> bool {
        let mut cmd = Command::new("git");
        for name in SCRUBBED.split_whitespace() {
            cmd.env_remove(name);
        }
        cmd.args(args)
            .current_dir(dir)
            .envs(env.iter().map(|(k, v)| (k, v)));
        cmd.env("GIT_AUTHOR_DATE", date)
            .env("GIT_COMMITTER_DATE", date);
        cmd.stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success()
    }

    #[test]
    fn git_answers_on_a_real_repo() {
        let base = scratch("real");
        let (home, top) = (base.join("home"), base.join("repo"));
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(top.join("sub dir")).unwrap();
        let env: Vec<(OsString, OsString)> = [
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_CONFIG_GLOBAL", "/dev/null"),
            ("GIT_AUTHOR_NAME", "Ann Author"),
            ("GIT_AUTHOR_EMAIL", "ann@example.com"),
            ("GIT_COMMITTER_NAME", "Ann Author"),
            ("GIT_COMMITTER_EMAIL", "ann@example.com"),
        ]
        .into_iter()
        .map(|(k, v)| (k.into(), v.into()))
        .chain([
            ("HOME".into(), home.clone().into()),
            ("GIT_CEILING_DIRECTORIES".into(), base.clone().into()),
        ])
        .collect();
        let path = std::env::var_os("PATH").unwrap_or_default();
        let runner = Arc::new(ProcessRunner {
            path,
            env: env.clone(),
        });
        let git = Git {
            runner,
            cwd: top.clone(),
            timeout: Duration::from_secs(30),
            cancel: Arc::default(),
        };
        let day = |d: u32| format!("2026-11-{d}T09:00:00+11:00");
        let sh = |d: u32, args: &[&str]| assert!(setup(&top, &env, &day(d), args), "{args:?}");
        let write = |path: &str, text: &[u8]| fs::write(top.join(path), text).unwrap();

        // Not a repo, then an empty one.
        assert!(
            git.repo()
                .unwrap_err()
                .starts_with("fatal: not a git repository")
        );
        sh(20, &["init", "-q", "-b", "main"]);
        let repo = Git {
            cwd: top.join("sub dir"),
            ..git.clone()
        }
        .repo()
        .unwrap();
        assert_eq!(
            repo,
            Repo {
                toplevel: top.clone(),
                git_dir: top.join(".git")
            },
            "from a subdirectory"
        );
        assert_eq!(
            git.log(200, 0, true),
            Ok(vec![]),
            "no commits isn't an error"
        );
        assert_eq!(git.search("anything", 200, true), Ok(vec![]));
        write("a b.txt", b"one\ntwo\n");
        write("notes.md", b"1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n");
        sh(20, &["add", "a b.txt"]);
        let tree = git.work_tree(&repo.git_dir).unwrap();
        assert_eq!(
            (tree.head.as_deref(), tree.in_progress.as_deref()),
            (None, None)
        );
        let unborn = [
            change('A', "a b.txt", Some((2, 0))),
            change('?', "notes.md", Some((10, 0))),
        ];
        assert_eq!(tree.files, unborn, "against the empty tree");
        assert!(
            git.work_diff(&tree, &tree.files[0])
                .unwrap()
                .contains("+two\n")
        );

        // A root commit, a rename with edits and a binary file, and a branch merged with --no-ff.
        sh(20, &["add", "-A"]);
        sh(20, &["commit", "-q", "-m", "root: 100% | done"]);
        sh(21, &["mv", "notes.md", "usage.md"]);
        write("usage.md", b"1\n2\n3\n4\nFIVE\n6\n7\n8\n9\n10\n11\n");
        write("image.png", b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR");
        sh(21, &["add", "-A"]);
        sh(21, &["commit", "-q", "-m", "rename"]);
        sh(22, &["checkout", "-q", "-b", "topic"]);
        write("topic.txt", b"topic\n");
        sh(22, &["add", "-A"]);
        sh(22, &["commit", "-q", "-m", "topic"]);
        sh(23, &["checkout", "-q", "main"]);
        write("a b.txt", b"one\ntwo\nthree\n");
        sh(23, &["commit", "-q", "-am", "main"]);
        sh(
            24,
            &["merge", "-q", "--no-ff", "topic", "-m", "Merge topic"],
        );

        let log = git.log(200, 0, true).unwrap();
        let subjects: Vec<&str> = log.iter().map(|c| c.subject.as_str()).collect();
        assert_eq!(
            subjects,
            ["Merge topic", "main", "rename", "root: 100% | done"]
        );
        let (merge, rename, root) = (&log[0], &log[2], &log[3]);
        assert!(merge.is_merge() && root.parents.is_empty());
        assert_eq!(merge.refs, ["main"]);
        assert_eq!(git.log(200, 0, false).unwrap().len(), 5, "every commit");
        let page = git.log(2, 1, true).unwrap();
        assert_eq!(
            page.iter().map(|c| c.subject.as_str()).collect::<Vec<_>>(),
            ["main", "rename"]
        );

        let found = |q: &str| -> Vec<String> {
            git.search(q, 200, true)
                .unwrap()
                .into_iter()
                .map(|c| c.subject)
                .collect()
        };
        assert_eq!(
            found("100% |"),
            ["root: 100% | done"],
            "plain text, every word"
        );
        assert_eq!(found("[ROOT"), Vec::<String>::new(), "not a pattern");
        assert_eq!(found("EXAMPLE.com").len(), 4, "by author, first parent");
        assert_eq!(found(&root.hash[..7]), ["root: 100% | done"]);
        assert_eq!(found("topic"), ["Merge topic"], "first parent only");
        let mixed = git.search("topic", 200, false).unwrap();
        assert_eq!(
            mixed.iter().map(|c| c.subject.as_str()).collect::<Vec<_>>(),
            ["Merge topic", "topic"],
            "newest first"
        );

        let header = git.header(&merge.hash).unwrap();
        assert_eq!(
            (header.parents.len(), header.message.as_str()),
            (2, "Merge topic")
        );
        assert!(
            git.header("0000000000000000000000000000000000000000")
                .is_err()
        );
        let root_files = [
            change('A', "a b.txt", Some((2, 0))),
            change('A', "notes.md", Some((10, 0))),
        ];
        assert_eq!(git.files(&root.hash).unwrap(), root_files);
        let renamed = moved('R', "notes.md", "usage.md", Some(70), (2, 1));
        assert_eq!(
            git.files(&rename.hash).unwrap(),
            [change('A', "image.png", None), renamed.clone()]
        );
        assert_eq!(
            git.files(&merge.hash).unwrap(),
            [change('A', "topic.txt", Some((1, 0)))]
        );
        assert_eq!(git.contains(&rename.hash).unwrap(), ["main", "topic"]);
        assert_eq!(git.contains(&merge.hash).unwrap(), ["main"]);
        let patch = git.diff(&rename.hash, &renamed).unwrap();
        assert!(
            patch.starts_with("diff --git a/notes.md b/usage.md\n") && patch.contains("\n+FIVE\n"),
            "{patch}"
        );
        assert!(
            git.diff(&root.hash, &root_files[0])
                .unwrap()
                .contains("+++ b/a b.txt"),
            "a root commit's"
        );

        // A work tree with a change and an untracked file, then a merge that stops on a conflict.
        write("a b.txt", b"one\ntwo\nthree\nfour\n");
        write("new file.txt", b"x\ny\nz\n");
        let tree = git.work_tree(&repo.git_dir).unwrap();
        assert_eq!(
            (tree.branch.as_deref(), tree.head.as_deref()),
            (Some("main"), Some(merge.hash.as_str()))
        );
        assert_eq!(
            tree.files,
            [
                change('M', "a b.txt", Some((1, 0))),
                change('?', "new file.txt", Some((3, 0)))
            ]
        );
        assert!(
            git.work_diff(&tree, &tree.files[0])
                .unwrap()
                .contains("\n+four\n")
        );
        assert!(
            git.work_diff(&tree, &tree.files[1])
                .unwrap()
                .contains("+++ b/new file.txt"),
            "exit 1 is fine"
        );
        assert_eq!(
            git.work_diff(&tree, &FileChange::new('?', "gone.txt")),
            Err("error: Could not access 'gone.txt'".into()),
            "but not with an error"
        );
        sh(25, &["checkout", "-q", "--", "a b.txt"]);
        sh(25, &["checkout", "-q", "-b", "other", "HEAD~1"]);
        write("a b.txt", b"theirs\n");
        sh(25, &["commit", "-q", "-am", "theirs"]);
        sh(25, &["checkout", "-q", "main"]);
        write("a b.txt", b"ours\n");
        sh(25, &["commit", "-q", "-am", "ours"]);
        assert!(
            !setup(&top, &env, &day(26), &["merge", "-q", "other"]),
            "the merge stops"
        );
        let tree = git.work_tree(&repo.git_dir).unwrap();
        assert_eq!(tree.in_progress.as_deref(), Some("merge"));
        assert_eq!(
            tree.files
                .iter()
                .map(|f| (f.status, f.path.as_str()))
                .collect::<Vec<_>>(),
            [('U', "a b.txt"), ('?', "new file.txt")]
        );
        assert_eq!(tree.branch.as_deref(), Some("main"));
        sh(26, &["merge", "--abort"]);
        sh(26, &["checkout", "-q", "--detach"]);
        assert_eq!(
            git.work_tree(&repo.git_dir).unwrap().branch,
            None,
            "detached"
        );
        let _ = fs::remove_dir_all(&base);
    }
}
