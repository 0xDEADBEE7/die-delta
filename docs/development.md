# Developing it beside DIE

die-delta depends on die-core alone. DIE's crates come from
[github.com/0xDEADBEE7/die](https://github.com/0xDEADBEE7/die) at `main` (never a `rev`, so every
repository in one build has the same die-core). To build against a DIE checkout instead, copy
`dev-config.example.toml` to `.cargo/config.toml`, which git ignores. Its paths are relative, for a
DIE checkout beside this one (`../die`), which cargo reads from this repository's root. The
`[patch]` points die-core, die-vim and die-test-cap at the checkout's crates, and `[env]` sets
`DIE_FONT_DIR` to its `fonts/` for the tests (`cargo xtask fonts` in DIE's checkout fetches them).
Patch every repository in one build to the same checkout.

```sh
mkdir -p .cargo
cp dev-config.example.toml .cargo/config.toml   # for a DIE checkout beside this one
```

Then, with the Rust that `rust-toolchain.toml` pins (1.96.0):

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
DIE_UNSEEN=1 cargo test
```

The tests make their repositories with git in temporary directories, each with a HOME and a git
config of its own, so nothing of yours is read or changed. They run through die-core's harness
with die-vim and need no window.

A build with the dev config rewrites `Cargo.lock` to the checkout's paths; don't commit that. The
committed lock pins DIE at a commit GitHub has.

## The README's animation

[die-config](https://github.com/0xDEADBEE7/die-config)'s `delta_shot` example records it. It makes
an invented repository, opens delta on it with `\d` through that config's keys, theme and faces,
plays a few seconds of keys (moves, a search, a commit's files, two diffs and back) and draws each
screen through DIE's renderer at 2x, as DIE.app does, with the keys captioned.
[filmstrip](https://github.com/0xDEADBEE7/filmstrip) films the screens into `tour.webp`, a lossless
animated WebP, which browsers and GitHub play as they play a GIF, in full colour. From a
die-config checkout beside this one:

```sh
cargo run --release --example delta_shot -- target/delta-tour
filmstrip target/delta-tour/manifest.json -o ../die-delta/docs/images/tour.webp
```

[Back to the README](../README.md)
