# die-delta

Your git history in a [DIE](https://github.com/0xDEADBEE7/die) buffer: the commits, the files each
one changed, and their diffs, as text you move through with Vim's keys.

<img src="docs/images/commits.png" width="100%" alt="The commits of a small repository, newest first: a row for the uncommitted changes with their line counts, green dots for commits and purple diamonds for two merges, short hashes and dates, and the newest selected, its branch and tag beside it">

<img src="docs/images/files.png" width="49%" alt="One commit: its hash, date and tag, the branches that have it, its subject in bold and its message, then the five files it changed, a rename among them, with their counts and green and red stat bars"> <img src="docs/images/diff.png" width="49%" alt="One file's diff: the commit's subject and counts, then two hunks in green and red, the words that changed in bold, with the unchanged lines between them folded">

The repository is invented. [die-config](https://github.com/0xDEADBEE7/die-config)'s `delta_shot`
example makes it and draws these screens as DIE.app does.

## What it does

- `\d` shows the commits of the repository you're in, newest first: merges in purple, branches and
  tags beside their commits, and your uncommitted changes on top.
- `/` filters them by subject, author or hash; when nothing loaded matches, git searches the rest.
- `RET` on a commit shows its message and the files it changed, with counts, stat bars and renames.
- `RET` on a file shows its diff, the words that changed in bold. `n` `N` go between the files,
  `J` `K` between the hunks, and `RET` visits the line in your working copy.
- git runs in the background, so DIE never waits for it, and nothing delta runs changes the
  repository.

## Install

die-delta is a DIE extension. Add it to your config crate's `Cargo.toml`:

```toml
die-delta = { git = "https://github.com/0xDEADBEE7/die-delta", branch = "main" }
```

Then list it among your extensions and bind `\d`:

```rust
Box::new(die_delta::Delta::default()),

keys.bind(State::Normal, "<leader>d", "delta");
```

## Docs

- [Using it](docs/usage.md): the three screens and their keys, copying, options, faces and the git
  it runs
- [Development](docs/development.md): building beside DIE, the tests and the README's pictures

## Licence

MIT or Apache-2.0, at your option: [LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE).
