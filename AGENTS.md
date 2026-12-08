# Working on soru as an agent

soru is a Rust command-line tool that pushes a local folder into a remote Git repository at an exact path, without cloning the repository. It works on top of the system `git` (2.34 or newer). This file describes what is implemented today.

## What it does

```sh
soru push <dir> <target> [-m <msg>] [--author "Name <email>"] [--mode replace|overlay|add] [--dry-run] [-y]
```

Each run, in a throwaway bare repository in the OS temp dir (deleted at the end):

1. Resolve the branch: the one in the target, or the remote's default (`git ls-remote --symref`).
2. Fetch the tip: `git fetch --depth=1 --filter=blob:none`, so one commit and its trees, no file contents. If the server ignores the filter, warn that one snapshot was downloaded.
3. Look up what's at the path with `git ls-tree`. `add` mode stops with exit 3 if something is there.
4. Hash the folder: `git add` into a temporary index with the folder as work tree, then `git write-tree`. `.gitignore` files inside the folder apply; the executable bit and symlinks are kept. Nested git repositories are left out with a warning. Folders with Git LFS files are refused. Overlay mode seeds the index with the existing subtree and never deletes.
5. Same tree as upstream → "nothing to push", exit 0. Otherwise compare trees (`git diff-tree`, object ids only) for the added / modified / deleted list. `--dry-run` prints it and exits 0.
6. Replace mode deleting more than 10 files asks first (stdin and stderr both a TTY), or refuses with exit 1 without a TTY, unless `-y`.
7. Build one commit on top of the tip with `git fast-import` (`M 040000 <tree> <path>`), then `git push --porcelain` without force.
8. If the push is rejected because the branch moved: re-fetch and compare the entry at the path. Unchanged → rebuild on the new tip and retry (3 times at most). Changed → exit 3 and list the upstream changes. A host refusal (hook, protected branch, auth) exits 4 with the host's message.

The summary goes to stdout (with a web link for GitHub, GitLab and Codeberg); progress, warnings and errors go to stderr.

### Exit codes (`src/exit.rs`)

`0` pushed or nothing to push · `1` error (network, git missing, refused deletion, unexpected) · `2` usage (bad arguments, target, folder or `--author`) · `3` conflict, or the path exists in `add` mode · `4` refused by the host.

### Target syntax: `<remote>[@<branch>]:<path>` (`src/target.rs`)

- `<path>` is everything after the **last** `:`, trimmed of surrounding `/`. Not empty; no empty, `.`, `..` or `.git` segments; no backslashes or control characters.
- The branch separator is the **first `@` whose prefix (with any `scheme://` removed) contains a `/`**. This skips `git@` / `user@` and allows `/` in branch names.
- `owner/repo` with no scheme, user or host expands to `https://<host>/owner/repo.git`, where `<host>` is `SORU_DEFAULT_HOST` (default `github.com`).
- The remote must contain a `/` after stripping the scheme, so `git@github.com:owner/repo` (forgot the `:path`) is reported as a missing path.
- A branch can't be empty, start with `-`, contain `..` or whitespace; git's `check-ref-format` checks the rest.

### Environment variables

- `SORU_DEFAULT_HOST`: the host `owner/repo` expands to.
- `SORU_SCRATCH_DIR`: keep the scratch repository in this folder instead of a temp dir, and don't delete it. For debugging and tests (the tests use it to check what was downloaded).

## Where things are

```
src/main.rs              CLI (clap), --author and folder checks, the terminal Ui
src/push.rs              the push: Request, Mode, Ui trait, Report, run(); race and real-host tests
src/engine/mod.rs        Engine trait and its types (Oid, Entry, Change, Fetched, PushOutcome)
src/engine/git_cli.rs    GitCli: the Engine on the system git binary, version check
src/plan.rs              change counts and file lists
src/output.rs            the stdout summary and host web links
src/exit.rs              Exit codes and Failure (message, details, hint)
src/target.rs            target parser
tests/cli.rs             end-to-end tests of the binary against local bare remotes
tests/common/mod.rs      test helpers (hermetic git, bare remotes, mirrors); also the unit tests' `testutil`
justfile                 dev commands (`just --list`)
assets/logo/             logo files (generated; don't edit the SVGs by hand)
.github/workflows/ci.yml just check on Ubuntu and macOS, MSRV 1.85 build, Windows build
```

Every git call goes through the `Engine` trait, so another implementation can replace `GitCli` without touching `push.rs`. Keep `main.rs` to CLI wiring.

## Checks

`just --list` has every command. You need Rust 1.85 or newer, git 2.34 or newer and [`just`](https://github.com/casey/just).

```sh
just check                    # what CI runs: fmt --check, clippy -D warnings, tests
just test conflict            # tests whose name matches a filter
just format                   # format the code
just soru push --dry-run ./some-dir owner/repo@main:some/path   # soru from source, args passed as is
just publish --dry-run        # checks, then cargo publish; releases happen only this way, by the owner
```

CI runs `just check` on Ubuntu and macOS, plus an MSRV (1.85) build and a Windows build. All pass before a change is done.

The push scenarios can run against a real host on a throwaway repository: `SORU_TEST_REMOTE=<url> cargo test real_host -- --ignored`. They use a fresh `soru-test/…` branch and delete it at the end.

## The roadmap

Planned and finished work lives in `plan/ROADMAP.md`, with the vision in `plan/overview.md` and the design in `plan/DESIGN.md`. These are internal: `plan/` is gitignored, so it exists only on the maintainers' machines and may be missing from your checkout. Nothing in the repository depends on it.

- **Before you start,** if `plan/` is there, find the work's task in the roadmap and read the design notes and gotchas for it.
- **After you finish,** tick the task in `plan/ROADMAP.md`, add user-facing changes to `CHANGELOG.md` under `[Unreleased]`, and update this file if implemented behaviour, layout or commands changed.
- Plans, task lists, design notes and prototypes stay in `plan/`. Don't add them to committed files.

## Conventions

- Rust edition 2024, MSRV 1.85 (no let-chains). Keep dependencies few, and justify each new one; today there's one, clap.
- Clippy clean with `-D warnings`; rustfmt defaults.
- Unit tests live next to the code in a `#[cfg(test)] mod tests`.
- Errors are a `Failure` with an exit code, a message, detail lines and a hint saying what to do next.
- Output is plain and explicit. Never prompt without a TTY, and every prompt has a flag that skips it (`-y`).
- `CHANGELOG.md` lists only what a user would notice.
- Don't commit, push, publish to crates.io or change the version without the owner's go-ahead.

## Git rules learned the hard way

- **Read tree entries with `git ls-tree -z <treeish> -- <path>`.** `<rev>:<path>^{tree}` isn't valid syntax, and a failed lookup must be an error, never "missing": treating it as missing once let a race overwrite someone's change.
- **Build commits with `git fast-import`, never `git mktree`.** `mktree --missing` on older git downloads the files next to the target path.
- **Always push with `-c push.negotiate=false`.** It fails against a shallow, blobless repository otherwise.
- **Use `--literal-pathspecs` (or `:(literal)`) when passing user paths to git,** so `*` or `[` in a path isn't a pattern.
- **Never pass `--force`,** and never add a code path that rewrites the branch.

## What no check catches

- **soru must never lose anyone's work.** Never force-push, never overwrite an upstream change to the target path it hasn't seen (exit `3` when unsure), and never download file contents outside the pushed folder (`tests/cli.rs` checks the scratch repository for this; extend it when you touch fetching or hashing).
- **Tests that run git must be hermetic.** Use the helpers in `tests/common/mod.rs`: no global or system config, a fixed identity.
- **Run the binary,** not only the tests. Try `just soru push --dry-run …` and a real push against a local bare remote, and check the exit code.
- **Keep this file true.** If it describes something that no longer matches the code, fix it in the same change.
- **Report what you checked and what you didn't.**
