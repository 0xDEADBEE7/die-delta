# die-delta

A browser for your git history in a [DIE](https://github.com/0xDEADBEE7/die) buffer: the commits,
the files each one changed, and their diffs.

- `:delta` (bound to `\d` by your config) shows the commits of the repository you're in, in this
  window.
- A row per commit from HEAD, newest first, on the first-parent line until `gp` lists them all,
  and a row for your uncommitted changes when there are any.
- `/` and a query filter the commits by subject, author or hash. More load as you reach the last
  one, and when nothing loaded matches, git searches for it.
- `RET` on a commit shows its message and the files it changed, with their counts and a stat bar.
  `RET` on a file shows its diff, the words that changed on paired lines in bold.
- The diff keeps Vim's cursor and motions. `n` and `N` go through the files, `J` and `K` through
  the hunks, and `RET` visits the line in your working file.
- git runs in the background, so DIE never waits for it, and closing delta stops it. Nothing
  delta runs changes the repository.
- An extension of its own: it depends on die-core only.

| Key | Commits | Files | Diff |
|---|---|---|---|
| `j` `k`, `Down` `Up`, `C-n` `C-p` | Move | Move | Vim's |
| `J`, `K` | A page down, up | A page down, up | The next, previous hunk |
| `RET` | The commit's files | The file's diff | Visit the line in the work tree |
| `/`, `d` | Search, clear the query | Search, clear the query | Vim's |
| `n` `N`, `Right` `Left` | | | The next, previous file |
| `f` | | | Pick a file |
| `y`, `Y` | Copy the hash, the hash and subject | The same | `gy` copies the hash |
| `M` | | The whole message | |
| `gp` | Every commit, or the first-parent line | | |
| `r` | Ask git again | Ask git again | |
| `b` | | Back to the commits | Back to the files |
| `q` | Close delta | Close delta | Close delta |

The diff takes only `n` `N` `J` `K` `f` `b` `q` `gy` `RET` `Left` `Right` from Vim, and leaves it
the rest. `n` and `N` take the place of Vim's search repeat there, on purpose.

## Install

Add it to your config's `Cargo.toml`:

```toml
die-delta = { git = "https://github.com/0xDEADBEE7/die-delta", branch = "main" }
```

to its list of extensions:

```rust
Box::new(die_delta::Delta::default()),
```

and bind it:

```rust
keys.bind(State::Normal, "<leader>d", "delta");
```

See [docs/usage.md](docs/usage.md) for the screens, the keys, the options and the git it runs.

## Licence

MIT or Apache-2.0, at your option: `LICENSE-MIT`, `LICENSE-APACHE`.
