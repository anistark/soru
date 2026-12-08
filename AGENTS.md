# Working on soru as an agent

soru is a Rust command-line tool that will push a local folder into a remote Git repository at an exact path, without cloning the repository. It is pre-alpha (version `0.0.0`): the command line and the target parser work, but **the push itself isn't implemented yet.** This file describes only what is implemented today.

## What works today

```sh
soru push <dir> <target> [-m <message>] [--mode replace|overlay|add] [--dry-run] [-y]
```

- Arguments are parsed with clap. `<target>` is validated (see below).
- `push` then prints the parsed plan (folder, remote, branch, path, mode, message, flags) to stderr and exits `1`. It doesn't touch the network, git or the folder.
- The default commit message is `soru: update <path>`. The default mode is `replace`.

Exit codes today: `0` for `--help` / `--version`, `2` for bad arguments or a bad target (clap's usage error), `1` from the `push` stub.

### Target syntax: `<remote>[@<branch>]:<path>`

Implemented in `src/target.rs` (`Target`, `TargetError`, `parse`):

- `<path>` is everything after the **last** `:`, trimmed of surrounding `/`. It must not be empty and must not contain empty, `.`, `..` or `.git` segments, or backslashes.
- The branch separator is the **first `@` whose prefix (with any `scheme://` removed) contains a `/`**. This skips the `git@` / `user@` parts of URLs and allows `/` in branch names (`release/1.x`).
- `owner/repo` with no scheme, user or host (names start alphanumeric) expands to `https://github.com/owner/repo.git`.
- The remote must contain a `/` after stripping the scheme, so `git@github.com:owner/repo` (forgot the `:path`) is reported as a missing path instead of being misread.
- A branch can't be empty, start with `-`, contain `..` or contain whitespace.
- No branch means "the remote's default branch" (`branch: None`).

Examples: `anistark/soru:docs`, `anistark/soru@main:docs/api`, `git@github.com:o/r.git@release/1.x:site`, `https://gitlab.com/g/p@dev:data`, `ssh://git@host:2222/t/r.git:out`, `file:///srv/git/repo.git@main:a/b`.

## Where things are

```
src/main.rs                clap CLI (Cli, Command::Push, PushArgs, Mode) and the push() stub
src/target.rs              target parser and its 13 unit tests
justfile                   every dev command (`just --list`)
Cargo.toml                 crate metadata; one dependency: clap 4 (derive)
Cargo.lock                 committed (binary crate)
.github/workflows/ci.yml   CI on Ubuntu and macOS: `just check`
README.md                  user-facing intro and usage
CHANGELOG.md               user-facing changes, Keep a Changelog format
```

New code goes in `src/`, one module per concern, wired up from `src/main.rs`. Keep `main.rs` to CLI wiring.

## Checks

`just --list` has every command. You need Rust 1.85 or newer and [`just`](https://github.com/casey/just).

```sh
just check                                    # what CI runs: fmt --check, clippy -D warnings, tests
just test target                              # tests whose name matches a filter
just format                                   # format the code
just run push ./some-dir anistark/soru@main:docs   # prints the parsed plan, exits 1
just run push ./some-dir git@github.com:o/r        # bad target, exits 2
```

CI runs `just check` on Ubuntu and macOS, and it passes before a change is done.

## The roadmap

Planned and finished work lives in `plan/ROADMAP.md`, with the vision in `plan/overview.md` and the design in `plan/DESIGN.md`. These are internal: `plan/` is gitignored, so it exists only on the maintainers' machines and may be missing from your checkout. Nothing in the repository depends on it.

- **Before you start,** if `plan/` is there, find the work's task in the roadmap and read the design notes and gotchas for it.
- **After you finish,** tick the task in `plan/ROADMAP.md`, add user-facing changes to `CHANGELOG.md` under `[Unreleased]`, and update this file if implemented behaviour, layout or commands changed.
- Plans, task lists, design notes and prototypes stay in `plan/`. Don't add them to committed files.

## Conventions

- Rust edition 2024, MSRV 1.85. Keep dependencies few, and justify each new one.
- Clippy clean with `-D warnings`; rustfmt defaults.
- Unit tests live next to the code in a `#[cfg(test)] mod tests`.
- Errors go through clap where possible, so usage errors exit `2`. Error text says what was wrong and how to fix it.
- Output is plain and explicit. Never prompt without a TTY, and every prompt needs a flag that skips it (like `-y`).
- `CHANGELOG.md` lists only what a user would notice.
- Don't commit, push, publish to crates.io or change the version without the owner's go-ahead.

## What no check catches

- **soru must never lose anyone's work.** Code that pushes must never force-push, never overwrite an upstream change to the target path it hasn't seen (stop with exit `3` when unsure), and never download file contents outside the pushed folder.
- **Tests that run git must be hermetic.** Set `GIT_CONFIG_GLOBAL=/dev/null`, `GIT_CONFIG_NOSYSTEM=1` and the identity through `GIT_AUTHOR_*` / `GIT_COMMITTER_*`, or the machine's git config leaks in.
- **Run the binary,** not only the tests. Read what `just run push …` prints for a good target and a bad one, and check the exit code.
- **Keep this file true.** If it describes something that no longer matches the code, fix it in the same change.
- **Report what you checked and what you didn't.**
