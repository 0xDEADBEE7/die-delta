# die-delta

Your git history in a [DIE](https://github.com/0xDEADBEE7/die) buffer: the commits, the files each
one changed, and their diffs, as text you move through with Vim's keys.

<img src="docs/images/tour.webp" width="100%" alt="An animated tour of delta in DIE: the commits of a small repository, with green dots for commits and purple diamonds for merges; the selection moves down and up; typing /station filters the list to five commits; RET on one opens its message and files, with a rename and stat bars; RET on a file opens its diff in green and red with the changed words in bold; n goes to the next file; b twice goes back to the commits, and d clears the query">

The repository is invented. [die-config](https://github.com/0xDEADBEE7/die-config)'s `delta_shot`
example makes it, plays these keys and draws each screen as DIE.app does, and
[filmstrip](https://github.com/0xDEADBEE7/filmstrip) films them; the caption at the bottom right is
the key just pressed.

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
- [Development](docs/development.md): building beside DIE, the tests and the README's animation

## Licence

MIT or Apache-2.0, at your option: [LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE).
