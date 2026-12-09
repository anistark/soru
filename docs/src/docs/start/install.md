---
title: "Install"
description: "Install soru from crates.io or from GitHub, and what it needs."
section: start
order: 1
---

## From crates.io

The recommended way, with a Rust toolchain (1.95 or newer):

```console
$ cargo install soru
```

## From GitHub

For the latest unreleased changes on `main`:

```console
$ cargo install --git https://github.com/anistark/soru
```

## What soru needs

- **The git engine** (the default) runs the `git` on your `PATH`, version 2.34 or newer, with your git credentials: SSH keys and credential helpers.
- **The native engine** (`--engine native`) needs no git at all for push, pull and status. It uses token variables or your `gh` / `glab` login for HTTPS, and your `ssh` for SSH remotes. See [Engines](/docs/guides/engines/).
- **Platforms:** Linux and macOS. Windows support is tracked in [issue #2](https://github.com/anistark/soru/issues/2).

## Check it works

```console
$ soru --version
soru {{ site.version }}
$ soru push --dry-run ./some-folder owner/repo:some/path
```

A dry run fetches, compares and prints the change list, and pushes nothing.

## Updating

`soru --version` checks crates.io for a newer release when you run it in a terminal, and says how to update:

```console
$ soru --version
soru 0.6.0

Update available: 0.6.0 → 0.7.0
To update, run: cargo install soru --locked
What's new: https://anistark.github.io/soru/docs/reference/changelog/
```

It reads soru's entry in the crates.io index (the same file cargo reads), gives up after two seconds, and says nothing when it can't reach it. Piped or captured, `--version` prints only the version line and never touches the network. Set `SORU_NO_UPDATE_CHECK=1` to turn the check off.

## In CI

The [GitHub Action](/docs/automation/action/) installs and caches soru for you. Anywhere else, `cargo install soru --locked` works, and soru never prompts without a terminal.
