//! die-delta: git history in DIE buffers, as delta shows it in Emacs, as an extension that depends
//! on die-core alone. [`Delta`] is the extension and [`Options`] its options. Its `delta` command
//! takes over this window with three screens, each a read-only buffer with a mode of its own:
//!
//! - `*delta*` ([`LOG_MODE`], `log.rs`): the commits from HEAD, and the uncommitted changes.
//! - `*delta files*` ([`FILES_MODE`], `files.rs`): a commit's header, message and files.
//! - `*delta diff*` ([`DIFF_MODE`], `diff.rs`): one file's diff, with a free cursor.
//!
//! [`SEARCH_MODE`] goes over a list while its query is typed. A screen draws its whole buffer
//! from its mode's state, which jobs fill, and [`faces`] gives its faces, for tests. Every git
//! call runs on a thread of its own, and is killed when the screen that asked goes. The pure parts
//! use nothing of DIE: [`git`] runs git and reads what it prints, [`patch`] parses a diff,
//! [`refine`] finds the changed words and [`page`] lays the screens out.
#![warn(missing_docs)]

#[cfg(test)]
use die_test_cap as _;

pub mod git;
pub mod page;
pub mod patch;
pub mod refine;

mod diff;
mod files;
mod log;

use die_core::{
    Args, BufferId, Checkout, Ctx, Error, Extension, LineNumbers, Mode, ModeSpec, Origin, RegKind,
    Register, Registry, Result, Rgb, Settings, ShowIn, State, Style, Sub, TextBuf, WindowId, Wrap,
};
use diff::Diff;
use files::Files;
use git::{Commit, FileChange, Git, ProcessRunner, WorkTree};
use log::Log;
use page::{Page, Piece, left_right};
use std::ffi::OsString;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// The commits' buffer.
pub const LOG_BUFFER: &str = "*delta*";
/// The files' buffer.
pub const FILES_BUFFER: &str = "*delta files*";
/// The diff's buffer.
pub const DIFF_BUFFER: &str = "*delta diff*";
/// The commits' mode: their state and their keys.
pub const LOG_MODE: &str = "delta-log";
/// The files' mode.
pub const FILES_MODE: &str = "delta-files";
/// The diff's mode.
pub const DIFF_MODE: &str = "delta-diff";
/// The mode typing a query adds over a list, whose keys come first.
pub const SEARCH_MODE: &str = "delta-search";

// The faces, as die-config's theme names them.
const SEARCH: &str = "delta-search";
const COMMIT: &str = "delta-commit";
const MERGE: &str = "delta-merge";
const HASH: &str = "delta-hash";
const DATE: &str = "delta-date";
const REF: &str = "delta-ref";
const BANNER: &str = "delta-banner";
const ADDED: &str = "delta-added";
const REMOVED: &str = "delta-removed";
const ADDED_WORD: &str = "delta-added-word";
const REMOVED_WORD: &str = "delta-removed-word";
const HUNK: &str = "delta-hunk";
const FILE: &str = "delta-file";

/// The most rows a list shows at once, as seek has it.
const MAX_ROWS: usize = 20;

// ------------------------------------------------------------------ options

/// Your options.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    /// Whether the commits start on the first-parent line, a row per merge (`gp` toggles it).
    pub first_parent: bool,
    /// How many commits to ask git for at a time.
    pub page: usize,
    /// How long a git call may take before it's stopped.
    pub timeout: Duration,
    /// The PATH git is found on. None asks your login shell, as DIE's own processes do.
    pub path: Option<OsString>,
    /// More environment for git, set last: a test's own HOME and git config.
    pub env: Vec<(OsString, OsString)>,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            first_parent: true,
            page: 200,
            timeout: Duration::from_secs(30),
            path: None,
            env: vec![],
        }
    }
}

/// How a copied hash reaches the registers: die-vim's `kill_new` (the clipboard and the kill
/// ring), as your config gives it ([`Delta::copying_with`]).
pub type Kill = fn(&mut Ctx, Register);

// ------------------------------------------------------------------ jobs

impl Options {
    /// A git that runs in `cwd` until `cancel` is set. It's made on the job's thread, since
    /// asking the login shell for the PATH the first time takes a moment.
    fn git(self, cwd: PathBuf, cancel: Arc<AtomicBool>) -> Git {
        let path = (self.path).unwrap_or_else(|| die_core::process::path().to_os_string());
        let runner = Arc::new(ProcessRunner {
            path,
            env: self.env,
        });
        let timeout = self.timeout;
        Git {
            runner,
            cwd,
            timeout,
            cancel,
        }
    }
}

/// A job running git. Dropping it, as dropping the mode state that holds it does, stops it: its
/// `done` doesn't run, and its cancel flag kills the git it's running.
struct Job {
    _sub: Sub,
    cancel: Arc<AtomicBool>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// Run `work` with a git in `cwd` on a thread of its own, then `done` with what it gave.
fn spawn<T: Send + 'static>(
    ctx: &mut Ctx,
    options: &Options,
    cwd: &Path,
    work: impl FnOnce(&Git) -> T + Send + 'static,
    done: impl FnOnce(&mut Ctx, T) -> Result + 'static,
) -> Job {
    let cancel = Arc::new(AtomicBool::new(false));
    let (options, cwd, flag) = (options.clone(), cwd.to_path_buf(), cancel.clone());
    let sub = ctx.spawn(move || work(&options.git(cwd, flag)), done);
    Job { _sub: sub, cancel }
}

/// What the three screens share: the repo, how git runs in it, and your options.
#[derive(Default)]
struct Shared {
    options: Options,
    /// The repo's top directory, where git runs.
    toplevel: PathBuf,
    /// Its git dir, where a merge or a rebase in progress shows.
    git_dir: PathBuf,
    /// The top directory's name, for the titles.
    name: String,
    kill: Option<Kill>,
}

impl Shared {
    /// How many commits to ask git for at a time.
    fn page(&self) -> usize {
        self.options.page.max(1)
    }

    /// Run `work` with a git in the repo, then `done` with what it gave.
    fn spawn<T: Send + 'static>(
        &self,
        ctx: &mut Ctx,
        work: impl FnOnce(&Git) -> T + Send + 'static,
        done: impl FnOnce(&mut Ctx, T) -> Result + 'static,
    ) -> Job {
        spawn(ctx, &self.options, &self.toplevel, work, done)
    }
}

/// What the files and the diff are of: a commit, or the work tree's changes against HEAD.
#[derive(Clone)]
enum Target {
    Work(WorkTree),
    Commit(Commit),
}

impl Default for Target {
    fn default() -> Target {
        Target::Work(WorkTree::default())
    }
}

// ------------------------------------------------------------------ screens

/// A screen: a mode that draws its whole buffer from its state.
trait Screen: Mode + Sized {
    fn draw(&mut self, ctx: &mut Ctx, buf: BufferId) -> Result;
    fn drawn(&self) -> &Drawn;
}

/// The text a screen drew last: its faces, the revision they're for, and the width it was drawn
/// at.
#[derive(Default)]
struct Drawn {
    spans: Vec<(Range<usize>, &'static str)>,
    rev: Option<u64>,
    width: usize,
}

impl Drawn {
    /// Put `page` in `buf`, silently, unless it's there already, and keep its faces.
    fn write(&mut self, ctx: &mut Ctx, buf: BufferId, page: Page) -> Result {
        self.width = size(ctx, buf).0;
        let t = ctx.text_mut(buf)?;
        if *t.rope() != *page.text {
            let whole = 0..t.len();
            t.tx(Origin::Extension)
                .silent()
                .replace(whole, page.text)
                .commit()?;
            t.set_modified(false);
        }
        self.rev = Some(t.rev());
        self.spans = page.spans;
        Ok(())
    }

    /// The faces in `visible`, while the text is the one they were drawn for.
    fn decorate(
        &self,
        text: &TextBuf,
        visible: Range<usize>,
        out: &mut Vec<(Range<usize>, &'static str)>,
    ) {
        if self.rev == Some(text.rev()) {
            let shown =
                |(r, _): &&(Range<usize>, &str)| r.start < visible.end && r.end > visible.start;
            out.extend(self.spans.iter().filter(shown).cloned());
        }
    }
}

/// A list's state: its query, its selection and how far it's scrolled.
#[derive(Default)]
struct List {
    query: String,
    /// Whether the query is being typed, with [`Search`] on.
    searching: bool,
    selected: usize,
    scroll: usize,
    /// The selected row's key, as last drawn: a redraw over a changed list keeps the selection on
    /// it, and a key that moves the selection forgets it first.
    on: Option<String>,
    /// How many rows showed: a page, for `J` and `K`.
    shown: usize,
    /// Whether a key moved the selection, and it's still on the last row: with a query, the
    /// commits ask for pages till one has a row the query keeps.
    wants_more: bool,
}

impl List {
    /// Keep the selection on its row among `keys` (or in range), and scroll to it in `shown` rows.
    fn select(&mut self, keys: &[&str], shown: usize) {
        if let Some(on) = self.on.as_deref()
            && keys.get(self.selected) != Some(&on)
            && let Some(i) = keys.iter().position(|k| *k == on)
        {
            self.selected = i;
        }
        self.selected = self.selected.min(keys.len().saturating_sub(1));
        self.scroll = self.scroll.min(self.selected);
        if self.selected >= self.scroll + shown {
            self.scroll = self.selected + 1 - shown;
        }
        self.shown = shown;
        // An empty list, as while git works, keeps the key for the rows to come.
        if !keys.is_empty() {
            self.on = keys.get(self.selected).map(|k| k.to_string());
        }
    }

    /// Move the selection by `by` rows.
    fn step(&mut self, by: isize) {
        (self.on, self.wants_more) = (None, true);
        self.selected = self.selected.saturating_add_signed(by);
    }

    /// A new query, which goes back to the first row.
    fn set_query(&mut self, query: &str) {
        if self.query != query {
            self.query = query.to_string();
            (self.on, self.selected, self.scroll, self.wants_more) = (None, 0, 0, false);
        }
    }

    /// Search, or stop.
    fn set_searching(&mut self, ctx: &mut Ctx, buf: BufferId, on: bool) {
        if self.searching != on {
            self.searching = on;
            let _ = if on {
                ctx.enable_mode::<Search>(buf)
            } else {
                ctx.disable_mode::<Search>(buf)
            };
        }
    }

    /// The search line, `w` cells wide: `/` and the query, with a bar for the cursor and the
    /// whole line in the search face while it's typed, then `right`.
    fn search_line(&self, right: &[Piece], w: usize) -> Vec<Piece> {
        let face = self.searching.then_some(SEARCH);
        let caret = if self.searching { "▏" } else { "" };
        let left = [(format!(" /{}{caret}", self.query), face)];
        let mut row = left_right(&left, right, w);
        if let Some(gap) = row.get_mut(1).filter(|p| p.1.is_none()) {
            gap.1 = face;
        }
        row
    }
}

/// Searching: its keys come before the list's.
struct Search;

impl Mode for Search {}

/// Add a line in `face` above a list's rows, `w` cells wide: `Loading…`, or what went wrong.
fn note(page: &mut Page, text: &str, face: &'static str, w: usize) {
    let none: &[Piece] = &[];
    page.pieces(&left_right(&[(format!(" {text}"), Some(face))], none, w));
}

/// Add a list's row to `page`: the selected one padded to `width` and in `highlight`, under the
/// row's own faces.
fn row(page: &mut Page, mut pieces: Vec<Piece>, width: usize, selected: bool) {
    let (at, n) = (page.text.len(), page.spans.len());
    if selected {
        let used: usize = pieces.iter().map(|(s, _)| page::width(s)).sum();
        pieces.push((" ".repeat(width.saturating_sub(used)), None));
    }
    page.pieces(&pieces);
    if selected {
        page.spans.insert(n, (at..page.text.len() - 1, "highlight"));
    }
}

/// The width a screen is drawn at and the rows it has: those of the window showing it, the
/// focused one first. Shown nowhere, 80 by 24.
fn size(ctx: &Ctx, buf: BufferId) -> (usize, usize) {
    let showing = |w: &WindowId| ctx.window_buffer(*w) == Some(buf);
    let w = ctx
        .focused()
        .filter(showing)
        .or_else(|| ctx.window_list().into_iter().find(showing));
    let g = w.and_then(|w| ctx.text(buf).ok()?.geometry(w));
    g.map_or((80, 24), |g| (g.text_w, g.rows))
}

/// The windows showing `buf`.
fn windows(ctx: &Ctx, buf: BufferId) -> Vec<WindowId> {
    let all = ctx.window_list().into_iter();
    all.filter(|w| ctx.window_buffer(*w) == Some(buf)).collect()
}

/// Put a list's hidden cursor on `line` in every window showing it, the top in view.
fn place(ctx: &mut Ctx, buf: BufferId, line: usize) -> Result {
    let windows = windows(ctx, buf);
    let t = ctx.text_mut(buf)?;
    let at = t.line_start(line);
    for w in windows {
        t.set_scroll(w, 0, 0);
        t.set_cursor(w, at);
    }
    Ok(())
}

/// A checkout's result, with a killed buffer, or one without the mode, as None.
fn quiet<T>(r: std::result::Result<T, Checkout>) -> Result<Option<T>> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(Checkout::Gone | Checkout::Missing) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Draw the screen in the buffer called `name` again if a window shows it and its width isn't
/// the one it was drawn at. A screen no window shows waits until one does.
fn rewidth<M: Screen>(ctx: &mut Ctx, name: &str) -> Result {
    let shown = |b: &BufferId| !windows(ctx, *b).is_empty();
    let Some(buf) = ctx.find_buffer(name).filter(shown) else {
        return Ok(());
    };
    let width = size(ctx, buf).0;
    let stale = quiet(ctx.with_mode(buf, |m: &mut M, _| m.drawn().width != width))?;
    match stale {
        Some(true) => redraw::<M>(ctx, buf),
        _ => Ok(()),
    }
}

/// Draw the screen in `buf` again. Nothing if it's gone.
fn redraw<M: Screen>(ctx: &mut Ctx, buf: BufferId) -> Result {
    update::<M>(ctx, buf, |_, _| {})
}

/// Change the screen in `buf` with `f`, then draw it. Nothing if it's gone, as when a job
/// answers for a buffer killed since.
fn update<M: Screen>(ctx: &mut Ctx, buf: BufferId, f: impl FnOnce(&mut M, &mut Ctx)) -> Result {
    let changed = |m: &mut M, ctx: &mut Ctx| {
        f(m, ctx);
        m.draw(ctx, buf)
    };
    quiet(ctx.with_mode(buf, changed))?.unwrap_or(Ok(()))
}

/// A screen's mode: on a resize, draw again; and serve the faces drawn.
macro_rules! screen_mode {
    ($t:ty) => {
        impl die_core::Mode for $t {
            fn on_resize(
                &mut self,
                win: die_core::WindowId,
                _: usize,
                _: usize,
                ctx: &mut die_core::Ctx,
            ) {
                if let Some(buf) = ctx.window_buffer(win) {
                    ctx.defer(move |ctx| $crate::redraw::<$t>(ctx, buf));
                }
            }

            fn decorate(
                &mut self,
                text: &die_core::TextBuf,
                visible: std::ops::Range<usize>,
                out: &mut Vec<(std::ops::Range<usize>, &'static str)>,
            ) {
                $crate::Screen::drawn(self).decorate(text, visible, out);
            }
        }
    };
}
pub(crate) use screen_mode;

/// A new buffer for a screen, in place of the one before, which goes with its jobs. It's an
/// output buffer, so a session doesn't bring it back without its mode. But it keeps the margins
/// a new buffer has (your `max_width` and `center`), which an output buffer would give up to fill
/// the window. If the delta screen it opens from has them turned off (`\z`), they're off here too.
fn fresh(ctx: &mut Ctx, name: &str, dir: &Path, f: impl FnOnce(&mut Settings)) -> Result<BufferId> {
    let from = here(ctx, &Args::default()).ok();
    let off = from.is_some_and(|(b, _)| ctx.settings(b).is_ok_and(|s| s.max_width.is_none()));
    if let Some(old) = ctx.find_buffer(name) {
        ctx.kill(old);
    }
    let new = ctx.create_text(name, "");
    let margins = ctx.settings(new).map(|s| (s.max_width, s.center))?;
    let buf = ctx.output_buffer(name, "", dir)?;
    ctx.change_settings(buf, |s| {
        (s.max_width, s.center) = margins;
        (s.line_numbers, s.undo_steps) = (LineNumbers::Off, 0);
        f(s);
    })?;
    if off && margins.0.is_some() {
        let args = Args {
            buffer: Some(buf),
            ..Default::default()
        };
        ctx.run("toggle-max-width", &args)?;
    }
    Ok(buf)
}

/// Kill the screens called `names` around `open`, which shows a new screen in this window: those
/// no window shows first, and the others once it's shown. A window whose buffer is killed shows
/// another, whose modes hear of its size later, so no window may fall back on a screen that's
/// about to go.
fn replacing(ctx: &mut Ctx, names: &[&str], open: impl FnOnce(&mut Ctx) -> Result) -> Result {
    let old: Vec<BufferId> = names.iter().filter_map(|n| ctx.find_buffer(n)).collect();
    let (shown, hidden): (Vec<_>, Vec<_>) =
        old.into_iter().partition(|b| !windows(ctx, *b).is_empty());
    for b in hidden {
        ctx.kill(b);
    }
    open(ctx)?;
    for b in shown {
        ctx.kill(b);
    }
    Ok(())
}

/// A new buffer for a list: no wrapping and no cursor.
fn list_buffer(ctx: &mut Ctx, name: &str, dir: &Path) -> Result<BufferId> {
    fresh(ctx, name, dir, |s| {
        (s.wrap, s.cursor_visible) = (Wrap::Off, false)
    })
}

// ------------------------------------------------------------------ shared drawing

/// The first 8 digits of a hash, as the lists show it.
fn short(hash: &str) -> &str {
    hash.get(..8).unwrap_or(hash)
}

/// `n` and the word for it: `1 file`, `2 files`.
fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The lines added and removed in `files`, binary files left out.
fn totals(files: &[FileChange]) -> (u64, u64) {
    let sum = |f: fn(&FileChange) -> Option<u64>| files.iter().filter_map(f).sum();
    (sum(|f| f.added), sum(|f| f.removed))
}

/// `+12 −3`, in the added and removed faces, `gap` apart.
fn counts(added: u64, removed: u64, gap: &str) -> Vec<Piece> {
    vec![
        (format!("+{added}"), Some(ADDED)),
        (gap.into(), None),
        (format!("−{removed}"), Some(REMOVED)),
    ]
}

/// `5 files  +188 −21`: how many files, and the lines they added and removed.
fn summary(files: &[FileChange]) -> Vec<Piece> {
    let (added, removed) = totals(files);
    let n = count(files.len(), "file", "files");
    let mut pieces = vec![(format!("{n}  "), Some("shadow"))];
    pieces.extend(counts(added, removed, " "));
    pieces
}

/// A commit's branches and tags, each as `‹name›`, a space apart.
fn refs(refs: &[String]) -> Vec<Piece> {
    let mut pieces = vec![];
    for (i, r) in refs.iter().enumerate() {
        if i > 0 {
            pieces.push((" ".into(), None));
        }
        pieces.push((format!("‹{r}›"), Some(REF)));
    }
    pieces
}

/// A status letter's face.
fn status_face(status: char) -> &'static str {
    match status {
        'A' | '?' => ADDED,
        'D' => REMOVED,
        'R' | 'C' => REF,
        'U' => BANNER,
        _ => "shadow",
    }
}

/// A file's path as the lists show it: a rename or a copy as `dir/{old → new}` when the two share
/// a directory, else `old → new`.
fn path_of(f: &FileChange) -> String {
    let Some(old) = &f.old_path else {
        return page::clean(&f.path);
    };
    let common = old
        .char_indices()
        .zip(f.path.chars())
        .take_while(|((_, a), b)| a == b)
        .filter(|((_, c), _)| *c == '/')
        .last()
        .map_or(0, |((i, _), _)| i + 1);
    page::clean(&match common {
        0 => format!("{old} → {}", f.path),
        n => format!("{}{{{} → {}}}", &old[..n], &old[n..], &f.path[n..]),
    })
}

/// Whether every word of `query` is in `text`, whatever the case.
fn words(query: &str, text: &str) -> bool {
    let text = text.to_lowercase();
    query
        .to_lowercase()
        .split_whitespace()
        .all(|w| text.contains(w))
}

/// A git failure: in the messages, and back for the list to show.
fn failed(ctx: &mut Ctx, why: String) -> String {
    ctx.messages.push(why.clone());
    why
}

// ------------------------------------------------------------------ commands

/// Which screen a buffer is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Log,
    Files,
    Diff,
}

/// Whether `buf` has the mode `M`.
fn has<M: Mode>(ctx: &mut Ctx, buf: BufferId) -> Result<bool> {
    Ok(quiet(ctx.with_mode(buf, |_: &mut M, _| ()))?.is_some())
}

/// The screen a command acts on: its buffer, or the focused one, which must be delta's.
fn here(ctx: &mut Ctx, args: &Args) -> Result<(BufferId, Kind)> {
    let not_here = || Error::Msg("Not in a delta buffer".into());
    let buf = args
        .buffer
        .or_else(|| ctx.focused_buffer())
        .ok_or_else(not_here)?;
    let kind = if has::<Log>(ctx, buf)? {
        Kind::Log
    } else if has::<Files>(ctx, buf)? {
        Kind::Files
    } else if has::<Diff>(ctx, buf)? {
        Kind::Diff
    } else {
        return Err(not_here());
    };
    Ok((buf, kind))
}

/// Change the list a command acts on with `f`, then draw it.
fn on_list(ctx: &mut Ctx, args: &Args, f: impl FnOnce(&mut List, &mut Ctx, BufferId)) -> Result {
    match here(ctx, args)? {
        (buf, Kind::Log) => update::<Log>(ctx, buf, |m, ctx| f(&mut m.list, ctx, buf)),
        (buf, Kind::Files) => update::<Files>(ctx, buf, |m, ctx| f(&mut m.list, ctx, buf)),
        (_, Kind::Diff) => Err(Error::Msg("Not in a delta list".into())),
    }
}

/// A page of rows down (`by` 1) or up (-1).
fn page_by(ctx: &mut Ctx, args: &Args, by: isize) -> Result {
    on_list(ctx, args, |l, _, _| l.step(by * l.shown.max(1) as isize))
}

/// Search, or stop.
fn search(ctx: &mut Ctx, args: &Args, on: bool) -> Result {
    on_list(ctx, args, |l, ctx, buf| l.set_searching(ctx, buf, on))
}

/// A printable key while searching: add it to the query.
fn insert(ctx: &mut Ctx, args: &Args) -> Result {
    let typed = args.typed().unwrap_or_default();
    on_list(ctx, args, |l, _, _| {
        l.set_query(&format!("{}{typed}", l.query))
    })
}

/// `DEL` while searching: take the query's last character back.
fn backspace(ctx: &mut Ctx, args: &Args) -> Result {
    on_list(ctx, args, |l, _, _| {
        let mut query = l.query.clone();
        query.pop();
        l.set_query(&query);
    })
}

/// The commit a command acts on, with what the screens share: the selected one in the commits,
/// and the one shown in the files and the diff.
fn chosen(ctx: &mut Ctx, args: &Args) -> Result<(Rc<Shared>, Option<Target>)> {
    Ok(match here(ctx, args)? {
        (buf, Kind::Log) => {
            ctx.with_mode(buf, |l: &mut Log, _| (l.shared.clone(), l.selected()))?
        }
        (buf, Kind::Files) => {
            let of = |f: &mut Files, _: &mut Ctx| (f.shared.clone(), Some(f.target.clone()));
            ctx.with_mode(buf, of)?
        }
        (buf, Kind::Diff) => {
            let of = |d: &mut Diff, _: &mut Ctx| (d.shared.clone(), Some(d.target.clone()));
            ctx.with_mode(buf, of)?
        }
    })
}

/// Copy the commit's full hash (`subject` false), or its short hash and subject.
fn yank(ctx: &mut Ctx, args: &Args, subject: bool) -> Result {
    let (shared, target) = chosen(ctx, args)?;
    let text = match target {
        Some(Target::Commit(c)) if subject => format!("{} (\"{}\")", short(&c.hash), c.subject),
        Some(Target::Commit(c)) => c.hash,
        Some(Target::Work(_)) => {
            ctx.messages
                .push("Nothing to copy: uncommitted changes".into());
            return Ok(());
        }
        None => {
            ctx.messages.push("No commit selected".into());
            return Ok(());
        }
    };
    let r = Register {
        kind: RegKind::Char,
        text: text.clone(),
    };
    match shared.kill {
        Some(kill) => kill(ctx, r),
        None => {
            ctx.write_clipboard(&r);
            ctx.set_register('"', r);
        }
    }
    ctx.messages.push(format!("Copied {text}"));
    Ok(())
}

/// `RET`: the selected commit's files, or the selected file's diff.
fn open(ctx: &mut Ctx, args: &Args) -> Result {
    match here(ctx, args)? {
        (buf, Kind::Log) => log::open(ctx, buf),
        (buf, Kind::Files) => files::open(ctx, buf),
        (_, Kind::Diff) => diff::visit(ctx, args),
    }
}

/// `r`: run the list's git again.
fn refresh(ctx: &mut Ctx, args: &Args) -> Result {
    match here(ctx, args)? {
        (buf, Kind::Log) => update::<Log>(ctx, buf, |l, ctx| l.reload(ctx, buf)),
        (buf, Kind::Files) => update::<Files>(ctx, buf, |f, ctx| f.reload(ctx, buf)),
        (_, Kind::Diff) => Ok(()),
    }
}

/// `b`: back to the commits from the files, or to the files from the diff.
fn back(ctx: &mut Ctx, args: &Args) -> Result {
    let (_, kind) = here(ctx, args)?;
    let name = if kind == Kind::Diff {
        FILES_BUFFER
    } else {
        LOG_BUFFER
    };
    let Some(buf) = ctx.find_buffer(name).filter(|_| kind != Kind::Log) else {
        ctx.messages.push(format!("No {name} to go back to"));
        return Ok(());
    };
    ctx.show(buf, ShowIn::Current)?;
    match kind {
        Kind::Files => update::<Log>(ctx, buf, |l, ctx| l.reload(ctx, buf)),
        _ => redraw::<Files>(ctx, buf),
    }
}

/// `q`: kill delta's buffers. The window shows the buffer it had before.
fn quit(ctx: &mut Ctx, args: &Args) -> Result {
    here(ctx, args)?;
    let focused = ctx.focused_buffer();
    let mut all: Vec<BufferId> = [DIFF_BUFFER, FILES_BUFFER, LOG_BUFFER]
        .iter()
        .filter_map(|name| ctx.find_buffer(name))
        .collect();
    // The one shown goes last, so its window goes back to what it had before delta.
    all.sort_by_key(|b| Some(*b) == focused);
    for buf in all {
        ctx.kill(buf);
    }
    Ok(())
}

type Command = fn(&mut Ctx, &Args) -> Result;

/// delta's commands and their docs.
#[rustfmt::skip]
const COMMANDS: &[(&str, &str, Command)] = &[
    ("delta-next", "Select the next row.", |c, a| on_list(c, a, |l, _, _| l.step(1))),
    ("delta-previous", "Select the previous row.", |c, a| on_list(c, a, |l, _, _| l.step(-1))),
    ("delta-page-down", "Move the selection down a page.", |c, a| page_by(c, a, 1)),
    ("delta-page-up", "Move the selection up a page.", |c, a| page_by(c, a, -1)),
    ("delta-open", "Open the selected commit's files, or file's diff.", open),
    ("delta-search", "Type a query to filter the list.", |c, a| search(c, a, true)),
    ("delta-search-exit", "Stop typing the query, keeping it.", |c, a| search(c, a, false)),
    ("delta-search-insert", "Add the typed character to the query.", insert),
    ("delta-search-backspace", "Take the query's last character back.", backspace),
    ("delta-clear", "Clear the query.", |c, a| on_list(c, a, |l, _, _| l.set_query(""))),
    ("delta-first-parent", "List the first-parent line, or every commit.", log::first_parent),
    ("delta-yank", "Copy the commit's full hash.", |c, a| yank(c, a, false)),
    ("delta-yank-subject", "Copy the commit's short hash and subject.", |c, a| yank(c, a, true)),
    ("delta-refresh", "Run git again for this list.", refresh),
    ("delta-message", "Show the commit's whole message, wrapped, or its start.", files::message),
    ("delta-back", "Go back to the commits, or from the diff to the files.", back),
    ("delta-quit", "Close delta's buffers.", quit),
    ("delta-next-file", "Show the next file's diff.", |c, a| diff::next_file(c, a, 1)),
    ("delta-previous-file", "Show the previous file's diff.", |c, a| diff::next_file(c, a, -1)),
    ("delta-next-hunk", "Go to the next hunk.", |c, a| diff::hunk(c, a, true)),
    ("delta-previous-hunk", "Go to the previous hunk.", |c, a| diff::hunk(c, a, false)),
    ("delta-pick-file", "Pick one of the commit's files to see its diff.", diff::pick),
    ("delta-visit", "Visit this line in the working file.", diff::visit),
];

/// The keys, in normal state: the modes they're in (`l` the commits, `f` the files, `d` the diff
/// and `s` searching), the keys, a space apart, and their command.
const KEYS: &[(&str, &str, &str)] = &[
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

/// What a delta buffer styles, as each face with the text it covers, in order.
pub fn faces(ctx: &mut Ctx, buf: BufferId) -> Result<Vec<(String, &'static str)>> {
    let args = Args {
        buffer: Some(buf),
        ..Args::default()
    };
    let spans = match here(ctx, &args)?.1 {
        Kind::Log => ctx.with_mode(buf, |m: &mut Log, _| m.drawn.spans.clone())?,
        Kind::Files => ctx.with_mode(buf, |m: &mut Files, _| m.drawn.spans.clone())?,
        Kind::Diff => ctx.with_mode(buf, |m: &mut Diff, _| m.drawn.spans.clone())?,
    };
    let text = ctx.text(buf)?.rope().to_string();
    let cover = |(r, f): (Range<usize>, &'static str)| text.get(r).map(|s| (s.to_string(), f));
    Ok(spans.into_iter().filter_map(cover).collect())
}

// ------------------------------------------------------------------ the extension

/// The extension: your options.
#[derive(Default)]
pub struct Delta {
    /// Your options.
    pub options: Options,
    kill: Option<Kill>,
    /// The job finding the repo for `delta`.
    starting: Option<Job>,
}

impl Delta {
    /// The extension with these options.
    pub fn new(options: Options) -> Delta {
        Delta {
            options,
            ..Delta::default()
        }
    }

    /// The extension, a copied hash going through `kill` (die-vim's `kill_new`: the clipboard
    /// and the kill ring, as Evil's `y`). Without it, a copy sets the unnamed register and the
    /// clipboard.
    pub fn copying_with(mut self, kill: Kill) -> Delta {
        self.kill = Some(kill);
        self
    }

    /// `delta`: find the repo the focused buffer's directory is in, then show its commits in this
    /// window, afresh.
    fn start(&mut self, ctx: &mut Ctx, args: &Args) -> Result {
        let buf = args.buffer.or_else(|| ctx.focused_buffer());
        // A new file's directory may not be made yet: the nearest one that is.
        let dir = buf
            .and_then(|b| ctx.directory(b))
            .filter(|d| d.is_absolute())
            .and_then(|d| d.ancestors().find(|a| a.is_dir()));
        let dir = dir
            .map(Path::to_path_buf)
            .or_else(|| std::env::current_dir().ok());
        let dir = dir.ok_or_else(|| Error::Msg("No directory to look for a repo in".into()))?;
        let (options, kill) = (self.options.clone(), self.kill);
        // The window it's run in, which may not have the focus by the time git answers.
        let window = args.window.or_else(|| ctx.focused());
        let done = move |ctx: &mut Ctx, repo: std::result::Result<git::Repo, String>| {
            ctx.with_ext(|d: &mut Delta, _| d.starting = None)?;
            if let Some(w) = window.filter(|w| ctx.window_list().contains(w)) {
                ctx.focus(w);
            }
            let repo = match repo {
                Ok(repo) => repo,
                Err(why) if why.contains("not a git repository") => {
                    ctx.messages.push("Not in a git repository".into());
                    return Ok(());
                }
                Err(why) => {
                    ctx.messages.push(why);
                    return Ok(());
                }
            };
            let name = repo.toplevel.file_name().unwrap_or_default();
            let shared = Shared {
                options: options.clone(),
                name: name.to_string_lossy().into_owned(),
                toplevel: repo.toplevel,
                git_dir: repo.git_dir,
                kill,
            };
            log::start(ctx, shared)
        };
        self.starting = Some(spawn(ctx, &self.options, &dir, |git| git.repo(), done));
        Ok(())
    }
}

/// Declare the faces, each on a base face, so a theme that styles only those draws them.
fn declare_faces(reg: &mut Registry) {
    let plain = || Style::new().bold_is(false);
    let none = Style::new;
    reg.face(SEARCH, Some("highlight"), none());
    reg.face(COMMIT, Some("success"), plain());
    reg.face(MERGE, None, Style::new().fg(Rgb::hex("#c678dd")));
    reg.face(HASH, Some("shadow"), none());
    reg.face(DATE, Some("shadow"), none());
    reg.face(REF, Some("bold"), none());
    reg.face(BANNER, Some("warning"), none());
    reg.face(ADDED, Some("success"), plain());
    reg.face(REMOVED, Some("error"), plain());
    reg.face(ADDED_WORD, Some("success"), Style::new().bold());
    reg.face(REMOVED_WORD, Some("error"), Style::new().bold());
    reg.face(HUNK, Some("bold"), none());
    reg.face(FILE, Some("heading"), none());
}

/// Bind the keys of the mode `letter` stands for in [`KEYS`].
fn bind(mode: &mut ModeSpec, letter: char) {
    for (_, keys, command) in KEYS.iter().filter(|k| k.0.contains(letter)) {
        for k in keys.split(' ') {
            mode.bind(State::Normal, k, command);
        }
    }
}

impl Extension for Delta {
    fn name(&self) -> &'static str {
        "delta"
    }

    fn register(&mut self, reg: &mut Registry) {
        declare_faces(reg);
        reg.ext_command(
            "delta",
            "Browse this repository's history: its commits, the files each changed, and their diffs.",
            Delta::start,
        );
        for (name, doc, f) in COMMANDS {
            reg.command(name, doc, *f);
        }
        bind(reg.mode(LOG_MODE, Log::default), 'l');
        bind(reg.mode(FILES_MODE, Files::default), 'f');
        bind(reg.mode(DIFF_MODE, Diff::default), 'd');
        bind(reg.mode(SEARCH_MODE, || Search), 's');
    }

    /// A screen is drawn at its window's text width, and a command can change that width
    /// without the window changing size: `\z`, or another window leaving the buffer. So after
    /// each command, a screen drawn at another width is drawn again. That costs three lookups
    /// by name.
    fn init(&mut self, ctx: &mut Ctx) -> Result {
        ctx.on_command_ended(|ctx| {
            rewidth::<Log>(ctx, LOG_BUFFER)?;
            rewidth::<Files>(ctx, FILES_BUFFER)?;
            rewidth::<Diff>(ctx, DIFF_BUFFER)
        })
        .detach();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renames_share_their_directory_and_words_match_in_any_case_and_order() {
        let mut f = FileChange::new('R', "docs/usage.md");
        f.old_path = Some("docs/notes.md".into());
        assert_eq!(path_of(&f), "docs/{notes.md → usage.md}");
        f.old_path = Some("notes.md".into());
        assert_eq!(path_of(&f), "notes.md → docs/usage.md");
        f.old_path = Some("docs/a/x.rs".into());
        f.path = "docs/b/x.rs".into();
        assert_eq!(path_of(&f), "docs/{a/x.rs → b/x.rs}");
        assert_eq!(path_of(&FileChange::new('M', "src/lib.rs")), "src/lib.rs");
        assert!(words("STATS renames", "log: renames keep their stats"));
        assert!(words("", "anything"));
        assert!(!words("rename x", "log: renames keep their stats"));
        assert_eq!(short("bf51d37c0123"), "bf51d37c");
        assert_eq!(count(1, "file", "files"), "1 file");
    }

    #[test]
    fn a_list_keeps_its_selection_on_its_row_and_scrolls_to_it() {
        let mut l = List::default();
        l.select(&["a", "b", "c", "d"], 2);
        assert_eq!((l.selected, l.on.as_deref()), (0, Some("a")));
        l.step(3);
        l.select(&["a", "b", "c", "d"], 2);
        assert_eq!((l.selected, l.scroll), (3, 2));
        l.select(&["x", "d", "a"], 2);
        assert_eq!((l.selected, l.scroll), (1, 1), "kept on d");
        l.step(5);
        l.select(&["x", "d", "a"], 2);
        assert_eq!(l.selected, 2, "clamped");
        l.select(&[], 2);
        l.select(&["a", "b", "x"], 2);
        assert_eq!(l.selected, 0, "kept on a through an empty list");
    }
}
