---
title: "Install"
description: "Install soru from crates.io or from GitHub, and what it needs."
section: start
order: 1
home: true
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
- **The native engine** (`--engine native`) needs no git at all for push, pull and status. It uses token variables or your `gh` / `glab` login for HTTPS, and your `ssh` for SSH remotes. See [Engines](/guides/engines/).
- **Platforms:** Linux and macOS. Windows support is tracked in [issue #2](https://github.com/anistark/soru/issues/2).

## Check it works

```console
$ soru --version
soru {{ site.version }}
$ soru push --dry-run ./some-folder owner/repo:some/path
```

A dry run fetches, compares and prints the change list, and pushes nothing.

## In CI

The [GitHub Action](/automation/action/) installs and caches soru for you. Anywhere else, `cargo install soru --locked` works, and soru never prompts without a terminal.
