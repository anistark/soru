---
title: "Install"
description: "Install soru from crates.io, as a prebuilt binary or from GitHub, with shell completions and man pages."
section: start
order: 1
---

## From crates.io

The recommended way, with a Rust toolchain (1.95 or newer):

```console
$ cargo install soru
```

## Prebuilt binaries

From 0.8.0 on, releases come with binaries for macOS and Linux, on Apple silicon, Intel and ARM, so nothing has to compile. With [cargo-binstall](https://github.com/cargo-bins/cargo-binstall):

```console
$ cargo binstall soru
```

Or by hand, from the [latest release](https://github.com/anistark/soru/releases/latest). Each archive holds the `soru` binary, shell completions and man pages, and has a `.sha256` file next to it:

| Machine | Archive |
|---|---|
| macOS, Apple silicon | `soru-aarch64-apple-darwin.tar.gz` |
| macOS, Intel | `soru-x86_64-apple-darwin.tar.gz` |
| Linux, x86-64 | `soru-x86_64-unknown-linux-musl.tar.gz` |
| Linux, ARM64 | `soru-aarch64-unknown-linux-musl.tar.gz` |

```console
$ curl -LO https://github.com/anistark/soru/releases/latest/download/soru-x86_64-unknown-linux-musl.tar.gz
$ tar -xzf soru-x86_64-unknown-linux-musl.tar.gz
$ install soru-x86_64-unknown-linux-musl/soru ~/.local/bin/
```

The Linux binaries are static, so they run on any distribution.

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
 ▄▄▄  ▄▄  ▄ ▄▄ ▄  ▄   soru {{ site.version }}
▀▄▄  █  █ █▀   █  █   push a folder into any git repo
▄▄▄▀ ▀▄▄▀ █    ▀▄▄█   at an exact path, without cloning it
$ soru push --dry-run ./some-folder owner/repo:some/path
```

A dry run fetches, compares and prints the change list, and pushes nothing. To check the whole setup at once (git, who commits, the remote, whether your login may push), run [`soru doctor`](/docs/guides/doctor/) with the same target.

## Shell completions

`soru completions <shell>` prints a completion script for bash, zsh, fish, elvish or powershell. Save it where your shell looks:

```console
$ soru completions zsh > ~/.zfunc/_soru                          # a folder on your fpath
$ soru completions bash > ~/.local/share/bash-completion/completions/soru
$ soru completions fish > ~/.config/fish/completions/soru.fish
```

For zsh, the folder has to be on `fpath` before `compinit` runs in your `~/.zshrc` (`fpath=(~/.zfunc $fpath)`). Print the script again after an update, so it matches the soru you have. The release archives carry the same scripts in `completions/`.

## Man pages

`soru man` prints the manual page of soru, and `soru man push` that of a command. To install them all:

```console
$ soru man --dir ~/.local/share/man/man1
$ man soru-push
```

That writes `soru.1` and one page per command (`soru-push.1`, `soru-pull.1`, and so on). `~/.local/share/man` is on the default `MANPATH` of most Linux systems. On macOS, add it: `export MANPATH="$HOME/.local/share/man:$MANPATH"`.

## Updating

`soru --version` checks crates.io for a newer release when you run it in a terminal, and says how to update:

```console
$ soru --version
 ▄▄▄  ▄▄  ▄ ▄▄ ▄  ▄   soru 0.9.0
▀▄▄  █  █ █▀   █  █   push a folder into any git repo
▄▄▄▀ ▀▄▄▀ █    ▀▄▄█   at an exact path, without cloning it

Update available: 0.9.0 → 1.0.0
To update, run: soru self update
What's new: https://anistark.github.io/soru/docs/reference/changelog/
```

It reads soru's entry in the crates.io index (the same file cargo reads), gives up after two seconds, and says nothing when it can't reach it. Piped or captured, `--version` prints only the `soru <version>` line, without the wordmark, and never touches the network. Set `SORU_NO_UPDATE_CHECK=1` to turn the check off.

`soru self update` (or `soru self upgrade`) installs the newest release the way soru was installed:

- **In cargo's bin folder** (`~/.cargo/bin`, or `$CARGO_HOME/bin`): it runs `cargo binstall soru@<version>` when you have [cargo-binstall](https://github.com/cargo-bins/cargo-binstall), and `cargo install --locked soru@<version>` when you don't.
- **Anywhere else** (a release archive you unpacked): it downloads this machine's archive from the GitHub release, checks it against its `.sha256`, runs the new `soru --version` once, and only then renames it over the old one. A failure at any step leaves the old soru as it was. In a folder your user can't write, such as `/usr/local/bin`, run it with `sudo`.

```console
$ soru self update --check
soru 1.0.0 is out (this is 0.9.0)
  update with: soru self update (the release archive)
$ soru self update
soru: updating 0.9.0 to 1.0.0: https://github.com/anistark/soru/releases/download/v1.0.0/soru-aarch64-apple-darwin.tar.gz
soru: updated 0.9.0 to 1.0.0 with the release archive
  /usr/local/bin/soru
  what's new: https://anistark.github.io/soru/docs/reference/changelog/
```

`--check` only reads crates.io and changes nothing. Right after a release is published, its archives take a few minutes to build: until they're up, the update stops with `update-failed` and nothing changes.

## In CI

The [GitHub Action](/docs/automation/action/) installs and caches soru for you. Anywhere else, `cargo binstall soru` or `cargo install soru --locked` works, and soru never prompts without a terminal.
