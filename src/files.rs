//! The files, `*delta files*`: a commit's header, which branches have it, its subject and the start
//! of its message, then a row per file it changed against its first parent, with its status, its
//! counts and a stat bar. For the uncommitted changes, the files changed against HEAD.

use crate::git::{FileChange, Git, WorkTree};
use crate::log::uncommitted;
use crate::page::{Page, Piece, bar, clean, left_right, pad, rule, short_date, trunc, width, wrap};
use crate::{
    ADDED, BANNER, DATE, Drawn, FILES_BUFFER, HASH, Job, Kind, List, MAX_ROWS, REMOVED, Screen,
    Shared, Target, count, diff, failed, list_buffer, path_of, place, refs, short, size,
    status_face, summary, update, words,
};
use die_core::{Args, BufferId, Ctx, Error, Result, ShowIn};
use std::rc::Rc;

/// The cells for the columns after a file's path: its status, the counts and the bar.
const COLUMNS: usize = 31;
/// What git said about a commit's message and its files.
type Loaded = Result<(String, Vec<FileChange>), String>;

/// The files' state, in their buffer.
#[derive(Default)]
pub(crate) struct Files {
    pub(crate) shared: Rc<Shared>,
    pub(crate) target: Target,
    /// The branch checked out, for the line that says which branches have the commit.
    branch: Option<String>,
    /// The commit's whole message, once git gives it.
    message: Option<String>,
    /// The files, once git gives them.
    files: Option<Vec<FileChange>>,
    /// Why git couldn't give them.
    failed: Option<String>,
    /// The local branches that have the commit.
    contains: Option<Result<Vec<String>, String>>,
    /// Whether the whole message shows.
    full: bool,
    pub(crate) list: List,
    load: Option<Job>,
    check: Option<Job>,
    pub(crate) drawn: Drawn,
}

/// The files `query` keeps, each with where it is in `files`: every word in the path, or in the
/// path a rename came from. A path can be in two rows, as a deleted file and an untracked one.
fn rows<'a>(files: &'a Option<Vec<FileChange>>, query: &str) -> Vec<(usize, &'a FileChange)> {
    let query = query.trim();
    let old = |f: &FileChange| f.old_path.clone().unwrap_or_default();
    let keep = |(_, f): &(usize, &FileChange)| words(query, &format!("{}\n{}", f.path, old(f)));
    files.iter().flatten().enumerate().filter(keep).collect()
}

/// A message's body: what comes after its subject's paragraph, without blank lines round it.
fn body(message: &str) -> Vec<&str> {
    let lines = message.trim_end().lines();
    let lines = lines.skip_while(|l| !l.trim().is_empty());
    lines.skip_while(|l| l.trim().is_empty()).collect()
}

/// A file's row: its status, its path (`pw` cells), its counts, and a bar of up to 10 cells
/// scaled to `max`, the largest file's total. A binary file says so in place of the counts.
fn file_row(f: &FileChange, max: u64, pw: usize) -> Vec<Piece> {
    let status = (f.status.to_string(), Some(status_face(f.status)));
    let mut row: Vec<Piece> = vec![(" ".into(), None), status, ("   ".into(), None)];
    let similar = match (f.status, f.similarity) {
        ('R' | 'C', Some(s)) => format!("  {s}%"),
        _ => String::new(),
    };
    let path = trunc(&path_of(f), pw.saturating_sub(width(&similar)));
    let fill = " ".repeat(pw.saturating_sub(width(&path) + width(&similar)));
    row.extend([(path, None), (similar, Some("shadow")), (fill, None)]);
    // `s` flush right in `w` cells, its face on it and not on the spaces before it.
    let right = |s: String, w: usize, face| [(pad("", w - s.len().min(w)), None), (s, Some(face))];
    match (f.added, f.removed) {
        (Some(a), Some(r)) => {
            let (green, red) = bar(a, r, max, 10);
            row.extend(right(a.to_string(), 6, ADDED));
            row.extend(right(r.to_string(), 7, REMOVED));
            row.extend([
                ("  ".into(), None),
                ("▰".repeat(green), Some(ADDED)),
                ("▰".repeat(red), Some(REMOVED)),
            ]);
        }
        _ => row.extend(right("binary".into(), 13, "shadow")),
    }
    row
}

impl Files {
    /// Ask git for the files again: the commit's message, files and branches, or the work tree.
    pub(crate) fn reload(&mut self, ctx: &mut Ctx, buf: BufferId) {
        let hash = match &self.target {
            Target::Commit(c) => c.hash.clone(),
            Target::Work(_) => {
                let git_dir = self.shared.git_dir.clone();
                let done = move |ctx: &mut Ctx, r: Result<WorkTree, String>| {
                    update::<Files>(ctx, buf, |f, ctx| {
                        f.load = None;
                        match r {
                            Ok(t) => {
                                (f.files, f.failed) = (Some(t.files.clone()), None);
                                f.target = Target::Work(t);
                            }
                            Err(why) => f.failed = Some(failed(ctx, why)),
                        }
                    })
                };
                let work = move |git: &Git| git.work_tree(&git_dir);
                self.load = Some(self.shared.spawn(ctx, work, done));
                return;
            }
        };
        let h = hash.clone();
        let work = move |git: &Git| Ok((git.header(&h)?.message, git.files(&h)?));
        let done = move |ctx: &mut Ctx, r: Loaded| {
            update::<Files>(ctx, buf, |f, ctx| {
                f.load = None;
                match r {
                    Ok((message, files)) => {
                        (f.message, f.files, f.failed) = (Some(message), Some(files), None);
                    }
                    Err(why) => f.failed = Some(failed(ctx, why)),
                }
            })
        };
        self.load = Some(self.shared.spawn(ctx, work, done));
        let done = move |ctx: &mut Ctx, r: Result<Vec<String>, String>| {
            update::<Files>(ctx, buf, |f, ctx| {
                f.check = None;
                f.contains = Some(r.map_err(|why| failed(ctx, why)));
            })
        };
        let work = move |git: &Git| git.contains(&hash);
        self.check = Some(self.shared.spawn(ctx, work, done));
    }

    /// Which branches have the commit: `on main · in 3 other branches`.
    fn branches(&self) -> String {
        let all = match &self.contains {
            None => return "checking branches…".into(),
            Some(Err(why)) => return why.clone(),
            Some(Ok(all)) => all,
        };
        let n = all.len();
        match &self.branch {
            Some(b) if all.contains(b) => {
                let others = count(n - 1, "other branch", "other branches");
                format!("on {b} · in {others}")
            }
            Some(b) => format!("not on {b} · in {}", count(n, "branch", "branches")),
            None => format!("in {}", count(n, "branch", "branches")),
        }
    }

    /// The lines above the search line: the title, the header, and the subject and message.
    fn top(&self, width: usize) -> Vec<Vec<Piece>> {
        let w = width.saturating_sub(1);
        let line = |pieces: &[Piece]| left_right(pieces, &[] as &[Piece], w);
        let name = &self.shared.name;
        let mut lines = vec![];
        match &self.target {
            Target::Work(t) => {
                lines.push(rule(width, &format!("delta · {name} · uncommitted")));
                // Before the first commit there's no HEAD to be against, as the diff says too.
                let against = match t.head {
                    Some(_) => "uncommitted changes against HEAD",
                    None => "uncommitted changes before the first commit",
                };
                let mut header = vec![(" ".into(), None), (against.into(), Some("shadow"))];
                if let Some(doing) = &t.in_progress {
                    header.push((format!(" · {doing}"), Some(BANNER)));
                }
                lines.push(line(&header));
                lines.push(line(&[(" ".into(), None), (uncommitted(t), Some("bold"))]));
            }
            Target::Commit(c) => {
                lines.push(rule(width, &format!("delta · {name} · {}", short(&c.hash))));
                let what = match c.parents.len() {
                    0 => "root commit",
                    1 => "",
                    _ => "merge · listing the diff against its first parent",
                };
                let header: Vec<Piece> = vec![
                    (" ".into(), None),
                    (short(&c.hash).into(), Some(HASH)),
                    ("  ".into(), None),
                    (short_date(&c.date), Some(DATE)),
                    ("  ".into(), None),
                    (what.into(), Some("shadow")),
                ];
                lines.push(left_right(&header, &refs(&c.refs), w));
                lines.push(line(&[(format!(" {}", self.branches()), Some("shadow"))]));
                let body = self.message.as_deref().map(body).unwrap_or_default();
                let blank = (!body.is_empty()).then_some("");
                let mut message = vec![(clean(&c.subject), Some("bold"))];
                message.extend(blank.into_iter().chain(body).map(|l| (clean(l), None)));
                // With M, all of it, wrapped. Else the subject and two lines of the body, each cut
                // to the width, the last with a hint when any of it doesn't show.
                let n = message.len().min(if self.full { usize::MAX } else { 4 });
                let room = if self.full { w.max(1) - 1 } else { usize::MAX };
                let hidden = message.len() - n;
                let wide = message[..n].iter().any(|(t, _)| crate::page::width(t) >= w);
                for (i, (text, face)) in message[..n].iter().enumerate() {
                    let mut right = vec![];
                    if !self.full && (hidden > 0 || wide) && i + 1 == n {
                        let more = (hidden > 0).then(|| count(hidden, "more line", "more lines"));
                        let more = more.unwrap_or_else(|| "more".into());
                        right.push((format!("… {more}  M"), Some("shadow")));
                    }
                    for part in wrap(text, room) {
                        lines.push(left_right(&[(" ".into(), None), (part, *face)], &right, w));
                    }
                }
            }
        }
        lines
    }
}

crate::screen_mode!(Files);

impl Screen for Files {
    fn draw(&mut self, ctx: &mut Ctx, buf: BufferId) -> Result {
        let (width, height) = size(ctx, buf);
        let w = width.saturating_sub(1);
        let top = self.top(width);
        let rows = rows(&self.files, &self.list.query);
        let note = match (&self.files, &self.failed) {
            (_, Some(why)) => Some((why.as_str(), "error")),
            (None, None) => Some(("Loading…", "shadow")),
            _ if rows.is_empty() && self.list.query.trim().is_empty() => {
                Some(("No files", "shadow"))
            }
            _ if rows.is_empty() => Some(("No file matches", "shadow")),
            _ => None,
        };
        let first = top.len() + 5 + usize::from(note.is_some());
        let shown = MAX_ROWS.min(height.saturating_sub(first).max(1));
        // A path can be in two rows: the status tells them apart.
        let key = |(_, f): &(usize, &FileChange)| format!("{} {}", f.status, f.path);
        let keys: Vec<String> = rows.iter().map(key).collect();
        let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
        self.list.select(&keys, shown);
        let (selected, scroll) = (self.list.selected, self.list.scroll);

        let mut page = Page::default();
        for line in &top {
            page.pieces(line);
        }
        page.pieces(&rule(width, ""));
        let mut right = vec![];
        if let Some(all) = &self.files {
            let at = if rows.is_empty() { 0 } else { selected + 1 };
            right = summary(all);
            right.push((format!("   {at} of {}", rows.len()), Some("shadow")));
        }
        page.pieces(&self.list.search_line(&right, w));
        page.pieces(&rule(width, ""));
        let pw = width.saturating_sub(COLUMNS).max(12);
        let columns = format!(" ST  {}{:>6}{:>7}", pad("FILE", pw), "+", "−");
        page.line(&columns, Some("shadow"));
        page.pieces(&rule(width, ""));
        if let Some((text, face)) = note {
            crate::note(&mut page, text, face, w);
        }
        let all = self.files.iter().flatten();
        let max = all.filter_map(|f| Some(f.added? + f.removed?)).max();
        for (i, (_, f)) in rows.iter().enumerate().skip(scroll).take(shown) {
            let pieces = file_row(f, max.unwrap_or(0), pw);
            crate::row(&mut page, pieces, width, i == selected);
        }
        self.drawn.write(ctx, buf, page)?;
        place(ctx, buf, first + selected - scroll)
    }

    fn drawn(&self) -> &Drawn {
        &self.drawn
    }
}

/// Show `target`'s files in this window, in a new `*delta files*`, asking git for what it
/// doesn't know yet. `branch` is the branch checked out. The diff before goes.
pub(crate) fn start(
    ctx: &mut Ctx,
    shared: Rc<Shared>,
    target: Target,
    branch: Option<String>,
) -> Result {
    crate::replacing(ctx, &[crate::DIFF_BUFFER], |ctx| {
        let buf = list_buffer(ctx, FILES_BUFFER, &shared.toplevel)?;
        ctx.enable_mode::<Files>(buf)?;
        ctx.with_mode(buf, |f: &mut Files, ctx| {
            (f.shared, f.branch) = (shared, branch);
            match &target {
                Target::Work(t) => f.files = Some(t.files.clone()),
                Target::Commit(_) => {}
            }
            f.target = target;
            if f.files.is_none() {
                f.reload(ctx, buf);
            }
        })?;
        ctx.show(buf, ShowIn::Current)?;
        crate::redraw::<Files>(ctx, buf)
    })
}

/// `RET`: stop searching, and show the selected file's diff.
pub(crate) fn open(ctx: &mut Ctx, buf: BufferId) -> Result {
    let picked = ctx.with_mode(buf, |f: &mut Files, ctx| {
        f.list.set_searching(ctx, buf, false);
        let index = rows(&f.files, &f.list.query)
            .get(f.list.selected)
            .map(|r| r.0);
        let all = f.files.clone().unwrap_or_default();
        (f.shared.clone(), f.target.clone(), all, index)
    })?;
    crate::redraw::<Files>(ctx, buf)?;
    match picked {
        (shared, target, all, Some(index)) => diff::start(ctx, shared, target, all, index),
        _ => {
            ctx.messages.push("No file selected".into());
            Ok(())
        }
    }
}

/// `M`: the whole message, wrapped, or the start of it.
pub(crate) fn message(ctx: &mut Ctx, args: &Args) -> Result {
    match crate::here(ctx, args)? {
        (buf, Kind::Files) => update::<Files>(ctx, buf, |f, _| f.full = !f.full),
        _ => Err(Error::Msg(format!("Not in {FILES_BUFFER}"))),
    }
}
