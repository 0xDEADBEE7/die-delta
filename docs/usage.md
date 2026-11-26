# Using die-delta

`:delta`, or `\d` with the binding from the README, finds the git repository the buffer you're in
belongs to and shows its commits in this window. It looks from the buffer's directory, its file's
for a file, or from DIE's working directory when the buffer has none. Outside a repository it says
`Not in a git repository` and shows nothing. Running it again, in this repository or another,
starts afresh. The commits take the window you ran it in, which gets the focus back if you've
moved to another by the time git answers.

delta has three screens, each a read-only buffer that takes this window, never a split:

- `*delta*`, the commits;
- `*delta files*`, a commit's message and the files it changed;
- `*delta diff*`, one file's diff.

`RET` goes a screen in, `b` a screen back, and `q` closes all three, leaving the window on the
buffer you had before. There's one of each: opening a commit replaces the files and the diff
before it.

git runs in the background. A screen waiting for git shows `Loading…`; when git fails, its error
shows in place of the rows and in the messages.

Each screen is drawn at its window's text width, inside your margins as any new buffer is: with
80 columns centred, delta keeps to those 80. `toggle-max-width` (`\z`) turns them off or on in
the screen you're in, and it's drawn again at once. A screen you open from another starts with its
margins on or off as that one had them, and `b` finds each as you left it. A screen draws again
when its window changes size too.

## The commits

```text
───────────────────────────────── delta · shop ─────────────────────────────────
 main · first-parent (gp) · 3 commits               / find   y yank   r refresh
────────────────────────────────────────────────────────────────────────────────
 /
────────────────────────────────────────────────────────────────────────────────
    HASH      DATE              SUBJECT
────────────────────────────────────────────────────────────────────────────────
 ◌  ········  now               Uncommitted changes (2 files)             +3 −1
 ◆  1d28c58a  2026-11-22 14:02  Merge 'topic': notes become usage        ‹main›
 ●  bf51d37c  2026-11-21 10:30  lib: the answer is a constant
 ●  0b81e5aa  2026-11-20 09:00  first: notes and the answer              ‹v0.1›
```

The title is the repository's directory name. Under it: the branch you're on, or
`detached at <hash>`; which commits are listed; and how many are loaded, `N+ commits` while git
may have more. The keys' hints on the right show only when the rest fits whole beside them. `first-parent (gp)`, the default, follows each merge's first parent, so a merged
branch is its merge's row; `every commit (gp)` lists the merged branches' commits too.

The `◌` row is your uncommitted changes against HEAD, there only when there are some or a merge,
rebase, cherry-pick, revert or bisect is under way. It says how many files changed and how many of
them are unmerged, what's under way (`· merge`, `· rebase 3/7`), and the lines added and removed,
an untracked file's lines all counting as added. Then a row per commit, newest first: `●` a commit
or `◆` a merge, the first 8 digits of its hash, its author date in the author's own time zone, its
subject cut with `…` to fit, and its local branches and tags on the right, as `‹name›`. A tab in a
subject or a path shows as spaces to its next stop of 8, and any other control character as `�`.

The selected row is highlighted, and no cursor is drawn. A window shows at most 20 rows,
scrolling to keep the selection on screen. delta asks git for 200 commits at a time (the `page`
option): moving onto the last row, when git may have more, asks for the next 200. With a query,
it's the last row the query keeps: moving onto it asks for pages till one has a commit the query
keeps, or git has no more. Moving off it, or changing the query, stops them.

### Searching

`/` or `a` starts a query on the search line, which is highlighted while you type. A commit stays
when every word of the query is in its subject or its author's name, whatever the case, or when the
query is the start of its hash. Typing or deleting goes back to the first row.

When no loaded commit matches, delta asks git: for the commits whose whole message has every word,
those whose author's name or email has the query, and, for 4 to 40 hex digits, the commit they
name. It lists what git found under `No loaded commit matches; git found N`. Each query is asked
once, and a new one stops the search before it.

While you type, a character goes into the query, `j` and `q` too, and `Backspace` takes the last
one back. `Esc` or `C-g` stops typing and keeps the query; `RET` stops and opens the selected row;
`Down`, `Up`, `C-n` and `C-p` still move.

### Keys

| Key | What it does |
|---|---|
| `j`, `Down`, `C-n` | Select the next row |
| `k`, `Up`, `C-p` | Select the previous row |
| `J`, `K` | Move a page down, up: as many rows as show |
| `RET` | Open the selected commit's files |
| `/`, `a` | Type the query |
| `d` | Clear the query |
| `gp` | List every commit, or the first-parent line again |
| `y` | Copy the commit's full hash |
| `Y` | Copy its short hash and subject: `bf51d37c ("lib: the answer is a constant")` |
| `r` | Ask git again, for the uncommitted changes and as many commits as are loaded |
| `q` | Close delta |

The rows stay as they were until `r`'s answer comes. `gp` holds for this `*delta*`: the next
`delta` starts from the `first_parent` option again.

## A commit's files

```text
─────────────────────────── delta · shop · bf51d37c ────────────────────────────
 bf51d37c  2026-11-21 10:30
 on main · in 1 other branch
 lib: the answer is a constant

 The answer was a function. A constant reads better, and the compiler
 folds it where it's used.                                    … 2 more lines  M
────────────────────────────────────────────────────────────────────────────────
 /                                                   4 files  +184 −17   1 of 4
────────────────────────────────────────────────────────────────────────────────
 ST  FILE                                                  +      −
────────────────────────────────────────────────────────────────────────────────
 M   src/lib.rs                                           64     12  ▰▰▰▰▰▰
 A   src/answer.rs                                       118      0  ▰▰▰▰▰▰▰▰▰▰
 R   docs/{notes.md → usage.md}  96%                       2      5  ▰▰
 A   docs/images/answer.png                                  binary
```

The title ends in the commit's short hash. Under it:

- its hash and author date, `merge · listing the diff against its first parent` for a merge or
  `root commit` for a first commit, and its branches and tags on the right;
- which local branches have it: `on main · in 1 other branch`, `not on main · in 2 branches` when
  the branch you're on doesn't, or `in 2 branches` when HEAD is detached. It says
  `checking branches…` until git answers;
- its subject in bold, then the first two lines of the rest of its message, each cut to the
  window's width. The last line shown ends in `… N more lines  M` when there's more, or in
  `… more  M` when only the ends of lines are cut, as a long subject's is.

The files are the ones the commit changed against its first parent; a first commit's are all
added. The search line says how many there are and the lines they added and removed, and which
row is selected of those the query keeps. A row per file:

- its status: `M` modified, `A` added, `D` deleted, `R` renamed, `C` copied, `T` type changed, and
  for uncommitted changes `U` unmerged and `?` untracked;
- its path from the top of the repository, a rename or a copy as `dir/{old → new}` when the two
  share a directory, else `old → new`, then how alike they are;
- the lines it added and removed, and a bar of up to 10 `▰` cells: the file with the most lines
  changed fills all 10, and each bar is green for its added share and red for its removed, with
  at least a cell for each, so a file that added and removed as many lines shows both. A binary
  file says `binary` in their place.

For the `◌` row the title ends in `uncommitted`, and the header says
`uncommitted changes against HEAD` (`before the first commit` in a repository with none) and
what's under way. Its files are the ones the commits' row counted: the tracked files changed since
HEAD, staged or not, then the untracked ones.

Typing filters the files: one stays when every word of the query is in its path, or in the path it
was renamed from.

### Keys

Moving, paging, searching, `d`, `y`, `Y` and `q` work as in the commits. And:

| Key | What it does |
|---|---|
| `RET` | Show the selected file's diff |
| `M` | Show the whole message, wrapped at the window's width, or the start of it again |
| `r` | Ask git again: for the message, the files and the branches, or for the work tree |
| `b` | Back to the commits |

`b` shows the commits at once as you left them, with their query, while git loads them again
behind; the selection stays on the same commit.

## A file's diff

```text
 bf51d37c  lib: the answer is a constant                      4 files  +184 −17
 2026-11-21 10:30 · parent 0b81e5aa                                      1 of 4
────────────────────────────────────────────────────────────────────────────────
 M  src/lib.rs                                                         +64  −12
  @@ -1,4 +1,4 @@
   //! The answer, and what asks for it.
  -pub fn answer() -> u32 {
  +pub fn answer() -> u64 {
       42
   }
  ┄┄┄ 37 unchanged lines ┄┄┄
  @@ -42,7 +42,9 @@ fn ask(question: &str) -> u32
```

The header has the commit's hash and subject, with how many files and lines it changed; then its
date and what it's diffed against (`parent <hash>`, `first parent <hash>` for a merge, or
`root commit`), with which file this is: `1 of 4`. For uncommitted changes it says
`Uncommitted changes` and `against HEAD` (`before the first commit` in a repository with none),
with what's under way.

Then the file's line: its status, its path, `96% similar` for a rename or a copy, and its counts.
Then its hunks, without git's `diff --git`, `index`, `---` and `+++` lines: each hunk's
`@@ -old +new @@` and the function git gave it, then its lines, indented two spaces, each after
its `+`, `-` or space. When a run of removed lines is followed at once by a run of added lines
just as long, they pair up line by line, and the words that changed are in bold (`u32` and `u64`
above); lines over 1 KiB and hunks over 400 lines are left as they are. Between two hunks,
`┄┄┄ N unchanged lines ┄┄┄`. A binary file says `Binary file: nothing to show`, and a file whose
diff has no lines, as a rename with no change, `No lines to show`.

The buffer is read-only and wraps at words, and its cursor is free: Vim's motions, counts, visual
state, `/` and `y` work as in any buffer. Each file's diff starts with the cursor on its file line.

### Keys

| Key | What it does |
|---|---|
| `n`, `Right` | The next file's diff, the first after the last |
| `N`, `Left` | The previous file's diff, the last before the first |
| `J`, `K` | Go to the next, previous hunk's `@@` line; `No more hunks` past the end |
| `f` | Pick one of the commit's files by its path; one in two rows, as a deleted file that's also untracked, has its status after it |
| `RET` | Visit this line in your working file |
| `gy` | Copy the commit's full hash |
| `b` | Back to the files |
| `q` | Close delta |

These are the only keys the diff takes from Vim. `n` and `N` take the place of Vim's search repeat
here, on purpose: `/` still searches, but `n` and `N` go through the files. `y` stays Vim's yank,
so the hash is `gy`.

`RET` opens `<repository>/<path>` as an ordinary file in this window, the cursor on the matching
line of the new side: an added or unchanged line's own; for a removed line, the one that now
stands where it was; for a `@@` or `┄┄┄` line, the first of the hunk below it; and for the header,
the file's first. It's the file as it is in your work tree now, so for an older commit the line
may have moved since. When the file isn't there, it says
`<path> isn't in the work tree`.

## Copying

`y` and `Y` in the lists, and `gy` in the diff, copy the commit: its full hash, or with `Y` its
first 8 digits and its subject. The copy goes to the unnamed register `"` and the clipboard, and
delta says `Copied <text>`. Uncommitted changes have nothing to copy.

`Delta::copying_with(die::vim::kill_new)` sends a copy through die-vim's `kill_new` instead: to the
clipboard and the kill ring, as Evil's `y` does.

## Options

`die_delta::Options`, passed with `Delta::new(Options { .. })`:

| Option | Default | What it does |
|---|---|---|
| `first_parent` | `true` | Whether the commits start on the first-parent line; `gp` switches |
| `page` | `200` | How many commits to ask git for at a time, and the most each of git's searches gives |
| `timeout` | 30 seconds | How long one git call may run before it's stopped |
| `path` | `None`: the PATH your login shell gives, as DIE's own processes have it | The PATH git is looked up on and runs with |
| `env` | empty | More environment for git, set last: a test's own `HOME` and git config, say |

Every commit from the start, and copies through die-vim:

```rust
Box::new(
    die_delta::Delta::new(die_delta::Options {
        first_parent: false,
        ..die_delta::Options::default()
    })
    .copying_with(die::vim::kill_new),
),
```

## Faces

Each face is declared on one of DIE's, so a theme that styles only those draws delta well.

| Face | On | What it styles |
|---|---|---|
| `delta-search` | `highlight` | The search line while you type |
| `delta-commit` | `success`, not bold | `●` |
| `delta-merge` | none: `#c678dd`, a purple | `◆` |
| `delta-hash`, `delta-date` | `shadow` | Hashes and dates |
| `delta-ref` | `bold` | `‹branch›` and `‹tag›`, and `R` and `C` |
| `delta-banner` | `warning` | What's under way, and `U` |
| `delta-added`, `delta-removed` | `success`, `error`, not bold | Added and removed lines, counts and bars, `A` and `?`, `D` |
| `delta-added-word`, `delta-removed-word` | `success`, `error`, bold | The words that changed on paired lines |
| `delta-hunk` | `bold` | `@@ … @@` |
| `delta-file` | `heading` | The diff's file path |

The rest is DIE's own: `shadow`, `bold`, `error`, and `highlight` for the selected row.

## What it runs

Every git call runs on a thread of its own, never on DIE's main thread, in the repository's top
directory. It's the `git` on the `path` option's PATH, run with its arguments as they are, never
through a shell, and every call starts the same way, so your git config can't change what delta
reads:

```sh
git --no-pager -c core.quotePath=false -c color.ui=false -c log.showSignature=false \
    -c diff.external= -c diff.noprefix=false -c diff.mnemonicPrefix=false \
    -c diff.relative=false <arguments>
```

It has nothing on stdin, `GIT_TERMINAL_PROMPT=0` so it never asks for a password, and
`GIT_OPTIONAL_LOCKS=0` so `status` leaves the index alone. The work tree's `diff`s add
`-c diff.autoRefreshIndex=false` so they leave it alone too: git's own `diff` writes the index
when a file's stat has changed but not its text, whatever `GIT_OPTIONAL_LOCKS` says. `GIT_DIR`, `GIT_WORK_TREE`,
`GIT_INDEX_FILE` and git's other per-repository variables are removed, so a git that started DIE,
as a commit's editor say, can't point delta at its own repository. Each call has a process group
of its own, and the whole group is killed at the timeout, or when the screen that asked goes (`q`,
killing its buffer, `delta` again) or a newer call takes its place (a new query, `r`, `n`).
Nothing delta runs changes the repository.

**`delta`**, from the buffer's directory:

- `git rev-parse --show-toplevel --absolute-git-dir`: the repository's top directory and its git
  dir.

**The commits**, on `delta`, `r`, `gp`, and `b` from the files:

- `git status --porcelain=v2 --branch -z -uall`: the branch, HEAD, and the unmerged and untracked
  files.
- `git -c diff.autoRefreshIndex=false diff -z --raw --numstat -M HEAD`: the tracked files changed
  since HEAD, staged or not, with their counts, paired with them by path. A file it lists with no
  counts changed its stat but not its text, and is left out. Before the first commit it's against
  the empty tree, `4b825dc642cb6eb9a060e54bf8d69288fbee4904`.
- `git log -z --decorate=full --format=<fields> -n <N> --skip=0 [--first-parent] HEAD --`: N
  commits from HEAD, N being as many as are loaded and at least `page`. The fields are
  `%H %h %aN %aI %P %D %s`, apart by `%x1f`, with the subject last, so a `|` or `%` in it is only
  text.
- When the log fails, `git rev-parse --verify --quiet HEAD^{commit}` tells a repository with no
  commits yet, which has no rows, from a real error.

An untracked file's lines are counted by reading it (a symlink is one line, the path it points
to, as git diffs it), and what's under way comes from files in the
git dir, with no git: `rebase-merge/` (`msgnum` of `end`) or `rebase-apply/` (`next` of `last`) for
a rebase (`am` when it's applying patches), `MERGE_HEAD`, `CHERRY_PICK_HEAD`, `REVERT_HEAD` and
`BISECT_LOG`.

**More commits**, when the selection reaches the last row (of those a query keeps) and git may
have more:

- the same `git log` with `-n <page> --skip=<loaded>`.

**A query no loaded commit matches**, once per query:

- the commits' `git log` with `-n <page>`, and `-i -F --all-match --grep=<word>…` before `HEAD`,
  a `--grep` for each word: the commits whose message has them all;
- the same with `-i -F --author=<query>` in place of the greps: those whose author's name or email
  has the query;
- for 4 to 40 hex digits, `git rev-parse --verify --quiet <query>^{commit}`, then the commits'
  `git log` with `-n 1`, the hash in place of `HEAD` and no `--first-parent`: the commit it names,
  even one HEAD doesn't reach.

They're listed together newest first, each commit once.

**A commit's files**, on `RET` and `r`:

- `git show -s -z --decorate=full --format=%H%x00%P%x00%aN%x00%aI%x00%D%x00%B <hash> --`: its
  whole message;
- `git show -z --format= --root --raw --numstat -M --diff-merges=first-parent <hash> --`: the files
  it changed against its first parent, with renames found, and their counts (`-` for a binary
  file's);
- at the same time, `git branch --no-column --contains <hash> --format=%(refname:short)`: the
  local branches that have it.

**The uncommitted changes' files** need no git: they're the ones the commits loaded. `r` runs the
commits' `status` and `diff` again.

**A file's diff**, on `RET`, `n`, `N` and `f`: in a commit, uncommitted, and untracked.

```sh
git show --format= --no-ext-diff --no-color --root -M --diff-merges=first-parent <hash> -- <paths>
git -c diff.autoRefreshIndex=false diff --no-ext-diff --no-color -M HEAD -- <paths>
git diff --no-ext-diff --no-color --no-index -- /dev/null <path>
```

Before the first commit, the second is against the empty tree in place of `HEAD`. The third exits
1 when it works, and when it fails, which the `error:` it prints tells apart. Each of `<paths>` is `:(literal)<path>`, so a `*` in a name isn't a pattern, and
a rename gives its old path too, so git pairs the two. The diff is parsed, and its changed words
found, on the job's thread.
