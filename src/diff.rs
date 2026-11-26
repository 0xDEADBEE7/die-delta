//! The diff, `*delta diff*`: one file's diff in a commit or in the work tree, under a header that
//! says which commit and which file. Its hunks have their `@@` line, their lines with a marker
//! each, the changed words of paired lines in bold, and how many lines go unchanged between them.
//! The cursor is free, so Vim's motions stay; `n` and `N` go through the files, `J` and `K` the
//! hunks, and `RET` visits the line in the working file.

use crate::git::{FileChange, Git};
use crate::page::{Page, Piece, clean, left_right, rule, short_date};
use crate::patch::{self, FileDiff, Hunk, Kind as Line};
use crate::refine::refine;
use crate::{
    ADDED, ADDED_WORD, BANNER, DIFF_BUFFER, Drawn, FILE, HASH, HUNK, Job, Kind, REMOVED,
    REMOVED_WORD, Screen, Shared, Target, count, counts, failed, path_of, short, size, status_face,
    summary, update, windows,
};
use die_core::{Args, BufferId, Ctx, Error, PromptSpec, Result, ShowIn, WindowId, Wrap};
use std::ops::Range;
use std::rc::Rc;

/// The line the file's line is on: under the header's two lines and a rule.
const FILE_LINE: usize = 3;

/// A section of a file's diff, with the changed words of each of its hunks' lines.
struct Section {
    diff: FileDiff,
    words: Vec<Vec<Vec<Range<usize>>>>,
}

impl Section {
    fn new(diff: FileDiff) -> Section {
        let words = diff.hunks.iter().map(refine).collect();
        Section { diff, words }
    }
}

/// What git said about a file's diff.
type Loaded = Result<Vec<Section>, String>;

/// The diff's state, in its buffer.
#[derive(Default)]
pub(crate) struct Diff {
    pub(crate) shared: Rc<Shared>,
    pub(crate) target: Target,
    /// The commit's files, and which of them shows.
    files: Vec<FileChange>,
    index: usize,
    /// Its diff, once git gives it.
    sections: Option<Loaded>,
    /// As last drawn: the lines the hunks' `@@` lines are on, and for each line, the line of the
    /// working file `RET` visits.
    hunks: Vec<usize>,
    visits: Vec<u32>,
    /// Put the cursor on the file's line at the next draw.
    fresh: bool,
    job: Option<Job>,
    pub(crate) drawn: Drawn,
}

/// A page being drawn, with what each of its lines visits and where its hunks are.
#[derive(Default)]
struct Out {
    page: Page,
    hunks: Vec<usize>,
    visits: Vec<u32>,
}

impl Out {
    /// Add a line that visits line `visit` of the working file.
    fn add<S: AsRef<str>>(&mut self, pieces: &[(S, Option<&'static str>)], visit: u32) {
        self.page.pieces(pieces);
        self.visits.push(visit);
    }

    /// Add an indented note in `face`.
    fn note(&mut self, text: &str, face: &'static str) {
        self.add(&[("  ", None), (text, Some(face))], 1);
    }

    /// Add a file's section: its hunks and the unchanged lines between them.
    fn section(&mut self, s: &Section) {
        let d = &s.diff;
        if d.binary {
            return self.note("Binary file: nothing to show", "shadow");
        }
        if d.hunks.is_empty() {
            return self.note("No lines to show", "shadow");
        }
        let gaps = patch::gaps(d);
        for (i, (h, words)) in d.hunks.iter().zip(&s.words).enumerate() {
            if let Some(n) = i.checked_sub(1).and_then(|i| gaps.get(i)) {
                let unchanged = count(*n as usize, "unchanged line", "unchanged lines");
                let gap = format!("┄┄┄ {unchanged} ┄┄┄");
                self.add(&[("  ", None), (&gap, Some("shadow"))], h.new_start.max(1));
            }
            self.hunk(h, words);
        }
    }

    /// Add a hunk: its `@@` line, then each line with its marker, the changed words in bold.
    fn hunk(&mut self, h: &Hunk, words: &[Vec<Range<usize>>]) {
        let side = |start: u32, len: u32| match len {
            1 => start.to_string(),
            _ => format!("{start},{len}"),
        };
        let at = format!(
            "@@ -{} +{} @@",
            side(h.old_start, h.old_len),
            side(h.new_start, h.new_len)
        );
        let mut head: Vec<Piece> = vec![("  ".into(), None), (at, Some(HUNK))];
        if !h.function.is_empty() {
            head.push((format!(" {}", h.function), Some("shadow")));
        }
        self.hunks.push(self.page.rows());
        self.add(&head, h.new_start.max(1));
        // The new side's next line: where a removed line would stand.
        let mut next = h.new_start + u32::from(h.new_len == 0);
        for (line, changed) in h.lines.iter().zip(words) {
            let text = line.text.strip_suffix('\r').unwrap_or(&line.text);
            let (marker, face, word) = match line.kind {
                Line::Context => (' ', None, None),
                Line::Added => ('+', Some(ADDED), Some(ADDED_WORD)),
                Line::Removed => ('-', Some(REMOVED), Some(REMOVED_WORD)),
                Line::NoNewline => ('\\', Some("shadow"), None),
            };
            let space = if line.kind == Line::NoNewline {
                " "
            } else {
                ""
            };
            let start = self.page.text.len() + 3;
            let visit = line.new_no.unwrap_or(next).max(1);
            next = line.new_no.map_or(next, |n| n + 1);
            self.add(
                &[
                    ("  ".into(), None),
                    (format!("{marker}{space}{text}"), face),
                ],
                visit,
            );
            if let Some(word) = word {
                for r in changed.iter().filter(|r| r.end <= text.len()) {
                    self.page.spans.push((start + r.start..start + r.end, word));
                }
            }
        }
    }
}

impl Diff {
    /// Show file `index`: ask git for its diff, with the cursor on its line.
    fn go(&mut self, ctx: &mut Ctx, buf: BufferId, index: usize) {
        (self.index, self.sections, self.fresh) = (index, None, true);
        let Some(file) = self.files.get(index).cloned() else {
            self.job = None;
            return;
        };
        let target = self.target.clone();
        let work = move |git: &Git| {
            let text = match &target {
                Target::Commit(c) => git.diff(&c.hash, &file)?,
                Target::Work(t) => git.work_diff(t, &file)?,
            };
            Ok(patch::parse(&text).into_iter().map(Section::new).collect())
        };
        let done = move |ctx: &mut Ctx, r: Loaded| {
            update::<Diff>(ctx, buf, |d, ctx| {
                d.job = None;
                d.sections = Some(r.map_err(|why| failed(ctx, why)));
            })
        };
        self.job = Some(self.shared.spawn(ctx, work, done));
    }

    /// The header: the commit, and which of its files this is; then a rule and the file's line.
    fn header(&self, out: &mut Out, width: usize) {
        let w = width.saturating_sub(1);
        let of = [(
            format!("{} of {}", self.index + 1, self.files.len()),
            Some("shadow"),
        )];
        let (title, detail): (Vec<Piece>, Vec<Piece>) = match &self.target {
            Target::Commit(c) => {
                let parent = match c.parents.as_slice() {
                    [] => "root commit".into(),
                    [p] => format!("parent {}", short(p)),
                    [p, ..] => format!("first parent {}", short(p)),
                };
                let title = vec![
                    (" ".into(), None),
                    (short(&c.hash).into(), Some(HASH)),
                    ("  ".into(), None),
                    (clean(&c.subject), Some("bold")),
                ];
                let date = format!(" {} · {parent}", short_date(&c.date));
                (title, vec![(date, Some("shadow"))])
            }
            Target::Work(t) => {
                let title = vec![
                    (" ".into(), None),
                    ("Uncommitted changes".into(), Some("bold")),
                ];
                let against = match t.head {
                    Some(_) => " against HEAD",
                    None => " before the first commit",
                };
                let mut detail = vec![(against.into(), Some("shadow"))];
                if let Some(doing) = &t.in_progress {
                    detail.push((format!(" · {doing}"), Some(BANNER)));
                }
                (title, detail)
            }
        };
        out.add(&left_right(&title, &summary(&self.files), w), 1);
        out.add(&left_right(&detail, &of, w), 1);
        out.add(&rule(width, ""), 1);
        let Some(f) = self.files.get(self.index) else {
            return out.add(&[("", None)], 1);
        };
        let mut left: Vec<Piece> = vec![
            (" ".into(), None),
            (f.status.to_string(), Some(status_face(f.status))),
            ("  ".into(), None),
            (path_of(f), Some(FILE)),
        ];
        if let ('R' | 'C', Some(s)) = (f.status, f.similarity) {
            left.push((format!("  {s}% similar"), Some("shadow")));
        }
        let right = match (f.added, f.removed) {
            (Some(a), Some(r)) => counts(a, r, "  "),
            _ => vec![("binary".into(), Some("shadow"))],
        };
        out.add(&left_right(&left, &right, w), 1);
    }
}

crate::screen_mode!(Diff);

impl Screen for Diff {
    fn draw(&mut self, ctx: &mut Ctx, buf: BufferId) -> Result {
        let (width, _) = size(ctx, buf);
        let mut out = Out::default();
        self.header(&mut out, width);
        match &self.sections {
            None => out.note("Loading…", "shadow"),
            Some(Err(why)) => out.note(why, "error"),
            Some(Ok(sections)) if sections.is_empty() => out.note("No lines to show", "shadow"),
            Some(Ok(sections)) => sections.iter().for_each(|s| out.section(s)),
        }
        // Where each window's cursor was, to keep it on its line.
        let t = ctx.text(buf)?;
        let at = |w: WindowId| Some((w, t.point(t.cursor(w)?)));
        let before: Vec<_> = windows(ctx, buf).into_iter().filter_map(at).collect();
        let Out {
            page,
            hunks,
            visits,
        } = out;
        (self.hunks, self.visits) = (hunks, visits);
        self.drawn.write(ctx, buf, page)?;
        let fresh = std::mem::take(&mut self.fresh);
        let t = ctx.text_mut(buf)?;
        for (w, p) in before {
            let at = if fresh {
                t.set_scroll(w, 0, 0);
                t.line_start(FILE_LINE) + 1
            } else {
                let start = t.line_start(p.line);
                let end = t.line_start(p.line + 1).saturating_sub(1).max(start);
                Some((start + p.col).min(end))
                    .filter(|at| t.is_boundary(*at))
                    .unwrap_or(start)
            };
            t.set_cursor(w, at);
        }
        Ok(())
    }

    fn drawn(&self) -> &Drawn {
        &self.drawn
    }
}

/// Show file `index` of `files`, in `target`, in this window, in a new `*delta diff*`.
pub(crate) fn start(
    ctx: &mut Ctx,
    shared: Rc<Shared>,
    target: Target,
    files: Vec<FileChange>,
    index: usize,
) -> Result {
    let settings = |s: &mut die_core::Settings| (s.wrap, s.cursor_visible) = (Wrap::Word, true);
    let buf = crate::fresh(ctx, DIFF_BUFFER, &shared.toplevel, settings)?;
    ctx.enable_mode::<Diff>(buf)?;
    ctx.with_mode(buf, |d: &mut Diff, ctx| {
        (d.shared, d.target, d.files) = (shared, target, files);
        d.go(ctx, buf, index);
    })?;
    ctx.show(buf, ShowIn::Current)?;
    crate::redraw::<Diff>(ctx, buf)
}

/// The diff a command acts on.
fn here(ctx: &mut Ctx, args: &Args) -> Result<BufferId> {
    match crate::here(ctx, args)? {
        (buf, Kind::Diff) => Ok(buf),
        _ => Err(Error::Msg(format!("Not in {DIFF_BUFFER}"))),
    }
}

/// The window a command acts in on `buf`, and the line its cursor is on.
fn cursor(ctx: &Ctx, args: &Args, buf: BufferId) -> Option<(WindowId, usize)> {
    let showing = |w: &WindowId| ctx.window_buffer(*w) == Some(buf);
    let w = args.window.or(ctx.focused()).filter(showing)?;
    let t = ctx.text(buf).ok()?;
    Some((w, t.line_of(t.cursor(w)?)))
}

/// `n` (`by` 1) and `N` (-1): the next or previous file's diff, round from the end.
pub(crate) fn next_file(ctx: &mut Ctx, args: &Args, by: isize) -> Result {
    let buf = here(ctx, args)?;
    update::<Diff>(ctx, buf, |d, ctx| {
        let n = d.files.len() as isize;
        if n > 0 {
            let i = (d.index as isize + by).rem_euclid(n);
            d.go(ctx, buf, i as usize);
        }
    })
}

/// `J` (`forward`) and `K`: the next or previous hunk's `@@` line.
pub(crate) fn hunk(ctx: &mut Ctx, args: &Args, forward: bool) -> Result {
    let buf = here(ctx, args)?;
    let Some((w, line)) = cursor(ctx, args, buf) else {
        return Ok(());
    };
    let hunks = ctx.with_mode(buf, |d: &mut Diff, _| d.hunks.clone())?;
    let to = match forward {
        true => hunks.iter().find(|h| **h > line),
        false => hunks.iter().rev().find(|h| **h < line),
    };
    let Some(&to) = to else {
        ctx.messages.push("No more hunks".into());
        return Ok(());
    };
    let t = ctx.text_mut(buf)?;
    let at = t.line_start(to) + 2;
    t.set_cursor(w, at);
    Ok(())
}

/// `f`: pick one of the commit's files, and show its diff.
pub(crate) fn pick(ctx: &mut Ctx, args: &Args) -> Result {
    let buf = here(ctx, args)?;
    // A path in two rows, as a deleted file and an untracked one, has its status after it.
    let paths = |d: &mut Diff, _: &mut Ctx| -> Vec<String> {
        let twice = |f: &FileChange| d.files.iter().filter(|g| g.path == f.path).count() > 1;
        let name = |f: &FileChange| match twice(f) {
            true => format!("{} ({})", f.path, f.status),
            false => f.path.clone(),
        };
        d.files.iter().map(name).collect()
    };
    let paths = ctx.with_mode(buf, paths)?;
    let spec = PromptSpec::new("Diff of: ")
        .candidates(paths.clone())
        .require_match();
    ctx.prompt(spec, move |ctx, answer| {
        match answer.and_then(|a| paths.iter().position(|p| *p == a)) {
            Some(i) => update::<Diff>(ctx, buf, |d, ctx| d.go(ctx, buf, i)),
            None => Ok(()),
        }
    });
    Ok(())
}

/// `RET`: visit this line in the working file, in this window. A removed line goes to the line
/// that stands where it was.
pub(crate) fn visit(ctx: &mut Ctx, args: &Args) -> Result {
    let buf = here(ctx, args)?;
    let Some((_, line)) = cursor(ctx, args, buf) else {
        return Ok(());
    };
    let of = |d: &mut Diff, _: &mut Ctx| {
        let file = d.files.get(d.index).map(|f| f.path.clone());
        let visit = d.visits.get(line).copied().unwrap_or(1);
        (d.shared.toplevel.clone(), file, visit)
    };
    let (top, file, visit) = ctx.with_mode(buf, of)?;
    let Some(file) = file else {
        return Ok(());
    };
    let path = top.join(&file);
    if !path.is_file() {
        ctx.messages.push(format!("{file} isn't in the work tree"));
        return Ok(());
    }
    let opened = ctx.open_file(&path)?;
    if let Some(w) = ctx.show(opened, ShowIn::Current)? {
        let t = ctx.text_mut(opened)?;
        let at = t.line_start(visit as usize - 1);
        t.set_cursor(w, at);
    }
    Ok(())
}
