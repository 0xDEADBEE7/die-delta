//! The commits, `*delta*`: a row for the uncommitted changes when there are any, then the commits
//! from HEAD, newest first, on the first-parent line or every one. Typing filters them; reaching
//! the last loaded asks git for the next page; and a query nothing loaded matches is git's to
//! search for.

use crate::git::{Commit, WorkTree};
use crate::page::{Page, Piece, clean, left_right, pad, rule, short_date, trunc, width};
use crate::{
    BANNER, COMMIT, DATE, Drawn, HASH, Job, LOG_BUFFER, List, MAX_ROWS, MERGE, Screen, Shared,
    Target, count, counts, failed, files, list_buffer, place, refs, short, size, totals, update,
    words,
};
use die_core::{Args, BufferId, Ctx, Result, ShowIn};
use std::rc::Rc;

/// The lines above the rows: the title, the branch, the search line, the columns and three rules.
const CHROME: usize = 7;
/// What git found for a query: the query, and its answer.
type Found = (String, Result<Vec<Commit>, String>);

/// The commits' state, in their buffer.
#[derive(Default)]
pub(crate) struct Log {
    pub(crate) shared: Rc<Shared>,
    pub(crate) list: List,
    first_parent: bool,
    data: Data,
    load: Option<Job>,
    more: Option<Job>,
    search: Option<Job>,
    pub(crate) drawn: Drawn,
}

/// What git said.
#[derive(Default)]
struct Data {
    /// The work tree, once the first load answers.
    tree: Option<WorkTree>,
    commits: Vec<Commit>,
    /// Whether git may have commits after the last loaded.
    more: bool,
    /// Whether a load is running.
    loading: bool,
    /// Why the last load failed.
    failed: Option<String>,
    /// git's search for a query nothing loaded matches: the query it's asked about, and what
    /// it found, which stays on screen while it's asked again after a reload.
    asked: Option<String>,
    found: Option<Found>,
}

/// A row of the list.
#[derive(Clone, Copy)]
enum Row<'a> {
    Work(&'a WorkTree),
    Commit(&'a Commit),
}

impl Row<'_> {
    /// What the selection is kept by: the hash, or nothing for the uncommitted changes.
    fn key(&self) -> &str {
        match self {
            Row::Work(_) => "",
            Row::Commit(c) => &c.hash,
        }
    }

    /// Whether `query` keeps it: every word in its subject or author, or the start of its hash.
    fn matches(&self, query: &str) -> bool {
        match self {
            Row::Work(_) => words(query, "Uncommitted changes"),
            Row::Commit(c) => {
                let hash = !query.is_empty() && c.hash.starts_with(&query.to_lowercase());
                hash || words(query, &format!("{}\n{}", c.subject, c.author))
            }
        }
    }

    /// Its line, `w` cells wide.
    fn pieces(&self, w: usize) -> Vec<Piece> {
        let mut left: Vec<Piece> = vec![(" ".into(), None)];
        let mut right: Vec<Piece> = vec![];
        let mut add = |glyph: (&str, &'static str), hash: (&str, &'static str), date: String| {
            left.extend([
                (glyph.0.into(), Some(glyph.1)),
                ("  ".into(), None),
                (hash.0.into(), Some(hash.1)),
                ("  ".into(), None),
                (pad(&date, 16), Some(DATE)),
                ("  ".into(), None),
            ]);
        };
        match self {
            Row::Work(t) => {
                add(("◌", "shadow"), ("········", "shadow"), "now".into());
                let (added, removed) = totals(&t.files);
                right = counts(added, removed, " ");
                // The banner stays whole: what comes before it is cut to leave it room.
                let banner = t.in_progress.as_ref().map(|doing| format!(" · {doing}"));
                let used: usize = left.iter().chain(&right).map(|(s, _)| width(s)).sum();
                let room = w.saturating_sub(used + banner.as_deref().map_or(0, width) + 1);
                left.push((trunc(&uncommitted(t), room), None));
                left.extend(banner.map(|b| (b, Some(BANNER))));
            }
            Row::Commit(c) => {
                let glyph = if c.is_merge() {
                    ("◆", MERGE)
                } else {
                    ("●", COMMIT)
                };
                add(glyph, (short(&c.hash), HASH), short_date(&c.date));
                left.push((clean(&c.subject), None));
                right = refs(&c.refs);
            }
        }
        left_right(&left, &right, w)
    }
}

/// The uncommitted row's subject: `Uncommitted changes (3 files, 1 unmerged)`.
pub(crate) fn uncommitted(t: &WorkTree) -> String {
    let mut what = count(t.files.len(), "file", "files");
    let unmerged = t.files.iter().filter(|f| f.status == 'U').count();
    if unmerged > 0 {
        what.push_str(&format!(", {unmerged} unmerged"));
    }
    format!("Uncommitted changes ({what})")
}

impl Data {
    /// The rows `query` keeps of those loaded: the uncommitted changes when there are any, then
    /// the commits.
    fn loaded(&self, query: &str) -> Vec<Row<'_>> {
        let Some(tree) = &self.tree else {
            return vec![];
        };
        let dirty = !tree.files.is_empty() || tree.in_progress.is_some();
        let work = dirty.then_some(Row::Work(tree));
        let all = work.into_iter().chain(self.commits.iter().map(Row::Commit));
        all.filter(|r| r.matches(query)).collect()
    }

    /// The rows, with a line above them when there's something to say: that git is still
    /// working, what went wrong, or what git found for a query nothing loaded matches.
    fn rows(&self, query: &str) -> (Option<(String, &'static str)>, Vec<Row<'_>>) {
        let note = |s: &str, face| (Some((s.to_string(), face)), vec![]);
        if let Some(why) = &self.failed {
            return note(why, "error");
        }
        if self.tree.is_none() || (self.loading && self.commits.is_empty()) {
            return note("Loading…", "shadow");
        }
        let query = query.trim();
        let loaded = self.loaded(query);
        if !loaded.is_empty() {
            return (None, loaded);
        }
        match &self.found {
            _ if query.is_empty() => note("No commits yet", "shadow"),
            Some((asked, Ok(found))) if asked == query => {
                let says = format!("No loaded commit matches; git found {}", found.len());
                (
                    Some((says, "shadow")),
                    found.iter().map(Row::Commit).collect(),
                )
            }
            Some((asked, Err(why))) if asked == query => note(why, "error"),
            _ => note("Loading…", "shadow"),
        }
    }
}

impl Log {
    /// The selected row, as what the files and the diff are of.
    pub(crate) fn selected(&self) -> Option<Target> {
        let (_, rows) = self.data.rows(&self.list.query);
        rows.get(self.list.selected).map(|r| match r {
            Row::Work(t) => Target::Work((*t).clone()),
            Row::Commit(c) => Target::Commit((*c).clone()),
        })
    }

    /// Ask git for the work tree and the commits again, as many as are loaded and at least a
    /// page. What's loaded stays on screen until it answers.
    pub(crate) fn reload(&mut self, ctx: &mut Ctx, buf: BufferId) {
        let n = self.data.commits.len().max(self.shared.page());
        let (git_dir, first_parent) = (self.shared.git_dir.clone(), self.first_parent);
        let work = move |git: &crate::git::Git| {
            let tree = git.work_tree(&git_dir)?;
            Ok::<_, String>((tree, git.log(n, 0, first_parent)?))
        };
        let done = move |ctx: &mut Ctx, r: Result<(WorkTree, Vec<Commit>), String>| {
            update::<Log>(ctx, buf, |l, ctx| {
                (l.load, l.data.loading, l.data.asked) = (None, false, None);
                match r {
                    Ok((tree, commits)) => {
                        l.data.more = commits.len() == n;
                        (l.data.tree, l.data.commits, l.data.failed) = (Some(tree), commits, None);
                    }
                    Err(why) => l.data.failed = Some(failed(ctx, why)),
                }
            })
        };
        // git's search is asked again once the load answers.
        (self.more, self.search) = (None, None);
        self.data.loading = true;
        self.load = Some(self.shared.spawn(ctx, work, done));
    }

    /// Ask git for the page after the last commit loaded.
    fn load_more(&mut self, ctx: &mut Ctx, buf: BufferId) {
        let (n, skip, first_parent) = (
            self.shared.page(),
            self.data.commits.len(),
            self.first_parent,
        );
        let done = move |ctx: &mut Ctx, r: Result<Vec<Commit>, String>| {
            update::<Log>(ctx, buf, |l, ctx| {
                l.more = None;
                match r {
                    // A reload answered first: these may not follow on.
                    Ok(_) if l.data.commits.len() != skip => {}
                    Ok(more) => {
                        l.data.more = more.len() == n;
                        l.data.commits.extend(more);
                    }
                    Err(why) => {
                        l.data.more = false;
                        failed(ctx, why);
                    }
                }
            })
        };
        let work = move |git: &crate::git::Git| git.log(n, skip, first_parent);
        self.more = Some(self.shared.spawn(ctx, work, done));
    }

    /// When the query matches nothing loaded, ask git for it, once per query and load;
    /// otherwise forget what git found. While a load runs, what git found stays.
    fn ask_git(&mut self, ctx: &mut Ctx, buf: BufferId) {
        let query = self.list.query.trim().to_string();
        let d = &mut self.data;
        if d.tree.is_none() || d.loading || d.failed.is_some() {
            return;
        }
        if query.is_empty() || !d.loaded(&query).is_empty() {
            (d.asked, d.found, self.search) = (None, None, None);
            return;
        }
        if d.asked.as_ref() == Some(&query) {
            return;
        }
        d.asked = Some(query.clone());
        let (n, first_parent, q) = (self.shared.page(), self.first_parent, query.clone());
        let work = move |git: &crate::git::Git| git.search(&q, n, first_parent);
        let done = move |ctx: &mut Ctx, r: Result<Vec<Commit>, String>| {
            update::<Log>(ctx, buf, |l, ctx| {
                l.search = None;
                if l.data.asked.as_ref() == Some(&query) {
                    l.data.found = Some((query, r.map_err(|why| failed(ctx, why))));
                }
            })
        };
        self.search = Some(self.shared.spawn(ctx, work, done));
    }

    /// The branch line: where HEAD is, which commits are listed, and how many are loaded.
    fn branch_line(&self, w: usize) -> Vec<Piece> {
        let mut left: Vec<Piece> = vec![(" ".into(), None)];
        if let Some(t) = &self.data.tree {
            let on = match (&t.branch, &t.head) {
                (Some(b), _) => b.clone(),
                (None, Some(head)) => format!("detached at {}", short(head)),
                (None, None) => "no branch".into(),
            };
            left.extend([(on, Some("bold")), (" · ".into(), Some("shadow"))]);
        }
        let which = match self.first_parent {
            true => "first-parent (gp)",
            false => "every commit (gp)",
        };
        left.push((which.into(), None));
        // What's loaded, which a reload keeps on screen.
        if self.data.tree.is_some() && !(self.data.loading && self.data.commits.is_empty()) {
            let (n, more) = (self.data.commits.len(), self.data.more);
            let word = if n == 1 && !more { "commit" } else { "commits" };
            let plus = if more { "+" } else { "" };
            left.push((format!(" · {n}{plus} {word}"), None));
        }
        // The keys' hints, when the rest fits whole beside them.
        let hints = "/ find   y yank   r refresh";
        let fits = left.iter().map(|(s, _)| width(s)).sum::<usize>() + width(hints) < w;
        left_right(&left, &[(if fits { hints } else { "" }, Some("shadow"))], w)
    }
}

crate::screen_mode!(Log);

impl Screen for Log {
    fn draw(&mut self, ctx: &mut Ctx, buf: BufferId) -> Result {
        self.ask_git(ctx, buf);
        let (width, height) = size(ctx, buf);
        let w = width.saturating_sub(1);
        let (note, rows) = self.data.rows(&self.list.query);
        let first = CHROME + usize::from(note.is_some());
        let shown = MAX_ROWS.min(height.saturating_sub(first).max(1));
        let keys: Vec<&str> = rows.iter().map(Row::key).collect();
        self.list.select(&keys, shown);

        let mut page = Page::default();
        page.pieces(&rule(width, &format!("delta · {}", self.shared.name)));
        page.pieces(&self.branch_line(w));
        page.pieces(&rule(width, ""));
        page.pieces(&self.list.search_line(&[], w));
        page.pieces(&rule(width, ""));
        page.line("    HASH      DATE              SUBJECT", Some("shadow"));
        page.pieces(&rule(width, ""));
        if let Some((text, face)) = &note {
            crate::note(&mut page, text, face, w);
        }
        let (selected, scroll) = (self.list.selected, self.list.scroll);
        for (i, r) in rows.iter().enumerate().skip(scroll).take(shown) {
            crate::row(&mut page, r.pieces(w), width, i == selected);
        }
        // On the last of the loaded rows (not one git found), the next page comes. With a query,
        // once a key moves there, and the next after it while a page adds no row the query keeps.
        let at_end = note.is_none() && selected + 1 == rows.len();
        self.list.wants_more &= at_end;
        let more = at_end && (self.list.wants_more || self.list.query.trim().is_empty());

        self.drawn.write(ctx, buf, page)?;
        place(ctx, buf, first + selected - scroll)?;
        if more && self.data.more && self.more.is_none() && !self.data.loading {
            self.load_more(ctx, buf);
        }
        Ok(())
    }

    fn drawn(&self) -> &Drawn {
        &self.drawn
    }
}

/// Show the commits of the repo `shared` is about in this window, in a new `*delta*`, and ask
/// git for them. The files and the diff go.
pub(crate) fn start(ctx: &mut Ctx, shared: Shared) -> Result {
    for name in [crate::DIFF_BUFFER, crate::FILES_BUFFER] {
        if let Some(old) = ctx.find_buffer(name) {
            ctx.kill(old);
        }
    }
    let buf = list_buffer(ctx, LOG_BUFFER, &shared.toplevel)?;
    ctx.enable_mode::<Log>(buf)?;
    ctx.with_mode(buf, |l: &mut Log, ctx| {
        l.first_parent = shared.options.first_parent;
        l.shared = Rc::new(shared);
        l.reload(ctx, buf);
    })?;
    ctx.show(buf, ShowIn::Current)?;
    crate::redraw::<Log>(ctx, buf)
}

/// `RET`: stop searching, and open the selected row's files.
pub(crate) fn open(ctx: &mut Ctx, buf: BufferId) -> Result {
    let picked = ctx.with_mode(buf, |l: &mut Log, ctx| {
        l.list.set_searching(ctx, buf, false);
        let branch = l.data.tree.as_ref().and_then(|t| t.branch.clone());
        (l.shared.clone(), l.selected(), branch)
    })?;
    crate::redraw::<Log>(ctx, buf)?;
    match picked {
        (shared, Some(target), branch) => files::start(ctx, shared, target, branch),
        _ => {
            ctx.messages.push("No commit selected".into());
            Ok(())
        }
    }
}

/// `gp`: list the first-parent line only, or every commit.
pub(crate) fn first_parent(ctx: &mut Ctx, args: &Args) -> Result {
    let (buf, _) = crate::here(ctx, args)?;
    update::<Log>(ctx, buf, |l, ctx| {
        l.first_parent = !l.first_parent;
        (l.data.commits, l.data.more, l.data.asked, l.data.found) = (vec![], false, None, None);
        l.reload(ctx, buf);
    })
}
