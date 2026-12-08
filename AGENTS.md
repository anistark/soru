# Working on soru as an agent

soru is a Rust command-line tool that pushes a local folder into a remote Git repository at an exact path, without cloning the repository. It works on top of the system `git` (2.34 or newer). This file describes what is implemented today.

## What it does

```sh
soru push [<dir>] [<target>] [-m <msg>] [--author "Name <email>"] [--mode replace|overlay|add] [--dry-run] [-y]
          [--branch <name>] [--pr] [--sign|--no-sign] [--signoff] [--co-author "Name <email>"]... [-o <opt>]...
soru pull [<target>] [<dir>] [--merge]
soru status [<dir>]
```

Every command works in a throwaway bare repository in the OS temp dir (deleted at the end). It resolves the branch (the one in the target, or the remote's default via `git ls-remote --symref`), then fetches the tip with `git fetch --depth=1 --filter=blob:none`: one commit and its trees, no file contents. If the server ignores the filter, soru warns that one snapshot was downloaded.

### Tracking (`src/state.rs`, `src/sync.rs`)

- A folder is **tracked** once a push or pull has written `<dir>/.soru/`: `config.toml` (remote, branch, path), `state.toml` (`version = 1`, `base` commit, `files` path → mode and oid, `conflicts`, `branches` for review pushes), a `.gitignore` of `*`, and `theirs/<path>` for binary conflicts. `.soru/` is never pushed.
- Every successful push and pull writes it. `--dry-run` doesn't, and neither does a push to an explicit target other than the saved one: that runs untracked and prints a note.
- Without an explicit target, commands use the saved one. A pull with a different explicit target exits 2.
- `.soruignore` (gitignore syntax, relative to the folder) is copied with `/.soru/` into the scratch repo's `info/exclude`. Matching paths are never pushed, never pulled and never deleted upstream.
- **The decision** (`sync::decide`), per path over local L, base B and upstream U, where absent counts as a value:
  - L changed and U same: push sends L.
  - L same and U changed: push keeps U, pull takes U.
  - Both changed, to the same result: nothing.
  - Both changed, differently: conflict.
  - In overlay mode a local deletion counts as no change.

### Push (`src/push.rs`)

1. Look up the path with `git ls-tree`. `add` mode stops with exit 3 if something is there (and ignores state).
2. Hash the folder: `git add` into a temporary index with the folder as work tree, then `git write-tree`. `.gitignore` and `.soruignore` apply; the executable bit and symlinks are kept. Nested git repositories are left out with a warning. Folders with Git LFS files are refused. An empty result is refused.
3. **Tracked:** refuse while `state.conflicts` has a file with markers or a `.soru/theirs/` copy (exit 3). Then decide against `git ls-tree -r` of upstream. Any conflict means exit 3 with a `soru pull --merge` hint. Otherwise build the result tree from upstream's plus the "send" entries (`update-index --index-info`, `write-tree --missing-ok`).
4. **Untracked (v0.1):** replace uses the folder's tree, overlay seeds the index with the existing subtree, add creates.
5. Nothing to send means "nothing to push", exit 0. `--dry-run` prints the change list and exits 0. Replace mode deleting more than 10 files asks first (stdin and stderr both a TTY), or refuses with exit 1 without a TTY, unless `-y`.
6. One commit on top of the tip with `git fast-import` (`M 040000 <tree> <path>`), then `git push --porcelain` without force.
7. If the push is rejected because the branch moved:
   - **Tracked:** re-decide against the new tip.
   - **Untracked:** compare the entry at the path; unchanged means rebuild and retry, changed means exit 3.
   - Either way, 3 retries at most.
   - A host refusal (hook, protected branch, auth) exits 4 with the host's message.

### Review flows (`--branch`, `--pr`; `src/forge.rs`)

- `--branch R` pushes to `R`: its tip is the parent when it exists, otherwise the target branch's tip is, and the push creates `R`.
  - **Tracked folder:** three-way against `R`, with base = what this folder last pushed there (`state.branches[R]`), or the folder's normal base for a new `R`.
  - Afterwards only `state.branches[R]` is updated. `base` and `files` (the sync with the target branch) stay.
  - **Untracked folder:** v0.1 semantics against `R`, and nothing is recorded.
- `--pr` implies `--branch soru/<path>`. After the push, `forge::open` runs the host CLI:
  - GitHub: `gh pr list` then `gh pr create`
  - GitLab: `glab mr create`
  - Forgejo/Gitea: `tea pulls create` (its title and description flags aren't verified)
  - Already open means print the link. A missing CLI or a failure after the push means exit 1 with a compare link.
- **The forge** comes from the remote's host name, or `SORU_FORGE`. An unknown host with `--pr` exits 2 before pushing.
- **A refusal mentioning "protected"** gets a hint with the exact command plus `--pr` (`main.rs`, `with_pr_command`).
- **Signing:** `commit.gpgsign` (or `--sign` / `--no-sign`). The fast-import commit is rebuilt with `git commit-tree -S`, with author and committer passed through env.
- **Trailers:** `--signoff` adds `Signed-off-by:` (the committer from `git var`), and `--co-author` adds `Co-authored-by:`. `-o` goes to `git push -o`.

### Pull (`src/pull.rs`) and status (`src/status.rs`)

- **Pull, untracked:** the folder must be missing or empty, else exit 2. Without a dir it's the path's last segment. Files are downloaded by building a tree of just the needed entries and `read-tree -m -u` into a scratch folder (one batched blob fetch, only those blobs), then copied in. Submodules are skipped.
- **Pull, tracked:** write U for "take" paths, keep local changes.
  - Conflicts without `--merge` are left alone and exit 3.
  - With `--merge`, text goes through `git merge-file` (markers mean exit 3).
  - A binary file keeps the local copy and writes upstream's to `.soru/theirs/<path>`.
  - Local deleted and upstream changed brings upstream's back. Local changed and upstream deleted keeps yours.
  - Merged and conflicted paths record U as seen.
- **Status:** decides from trees only and prints to push, to pull, conflicts and unresolved files. Exit 0. A folder with no saved target exits 2.

Summaries go to stdout (with a web link for GitHub, GitLab and Codeberg). Progress, warnings and errors go to stderr.

### Exit codes (`src/exit.rs`)

`0` done, or nothing to do · `1` error (network, git missing, refused deletion, unreadable state, signing failed, pull request not opened, unexpected) · `2` usage (bad arguments, target, folder, `--author`, no saved target, pull into a non-empty untracked folder or with a different target, `--pr` on an unknown host) · `3` conflict (changed on both sides, unresolved files, path exists in `add` mode, or a pull left files to resolve) · `4` refused by the host.

### Target syntax: `<remote>[@<branch>]:<path>` (`src/target.rs`)

- `<path>` is everything after the **last** `:`, trimmed of surrounding `/`. Not empty; no empty, `.`, `..` or `.git` segments; no backslashes or control characters.
- The branch separator is the **first `@` whose prefix (with any `scheme://` removed) contains a `/`**. This skips `git@` / `user@` and allows `/` in branch names.
- `owner/repo` with no scheme, user or host expands to `https://<host>/owner/repo.git`, where `<host>` is `SORU_DEFAULT_HOST` (default `github.com`).
- The remote must contain a `/` after stripping the scheme, so `git@github.com:owner/repo` (forgot the `:path`) is reported as a missing path.
- A branch can't be empty, start with `-`, contain `..` or whitespace; git's `check-ref-format` checks the rest.

### Environment variables

- `SORU_DEFAULT_HOST`: the host `owner/repo` expands to.
- `SORU_FORGE`: `github`, `gitlab` or `forgejo`, for `--pr` and web links when the host name doesn't say.
- `SORU_SCRATCH_DIR`: keep the scratch repository in this folder instead of a temp dir, and don't delete it. For debugging and tests (the tests use it to check what was downloaded).

## Where things are

```
src/main.rs              CLI (clap): push, pull, status; target and state resolution; the terminal Ui
src/push.rs              push: Request, Mode, Ui trait, Report, run(), tracked and untracked; race and real-host tests
src/pull.rs              pull: first pull, tracked update, --merge
src/status.rs            status
src/forge.rs             host detection, web and compare links, pull requests through gh / glab / tea
src/sync.rs              the three-way decision (pure, unit-tested)
src/state.rs             .soru/config.toml and state.toml (serde + toml), versioned
src/engine/mod.rs        Engine trait and its types (Oid, Entry, Files, Update, Change, Fetched, PushOutcome)
src/engine/git_cli.rs    GitCli: the Engine on the system git binary, version check
src/plan.rs              change counts and file lists
src/output.rs            push, pull and status summaries
src/exit.rs              Exit codes and Failure (message, details, hint)
src/target.rs            target parser
tests/cli.rs             end-to-end tests of push against local bare remotes
tests/sync.rs            end-to-end tests of pull, status and tracked pushes (incl. two people taking turns)
tests/review.rs          --branch, --pr (with a fake gh on PATH), protected branches, signing, trailers, -o
tests/common/mod.rs      test helpers (hermetic git, bare remotes, mirrors); also the unit tests' `testutil`
tests/common/bin.rs      running the soru binary (integration tests only)
justfile                 dev commands (`just --list`)
assets/logo/             logo files (generated; don't edit the SVGs by hand)
.github/workflows/ci.yml just check and an MSRV 1.85 build, both on Ubuntu
```

Every git call goes through the `Engine` trait, so another implementation can replace `GitCli` without touching `push.rs`, `pull.rs` or `status.rs`. The decision logic in `sync.rs` never touches git. Keep `main.rs` to CLI wiring.

## Checks

`just --list` has every command. You need Rust 1.85 or newer, git 2.34 or newer and [`just`](https://github.com/casey/just).

```sh
just check                    # what CI runs: fmt --check, clippy -D warnings, tests
just test conflict            # tests whose name matches a filter
just format                   # format the code
just soru push --dry-run ./some-dir owner/repo@main:some/path   # soru from source, args passed as is
just publish --dry-run        # checks, then cargo publish; releases happen only this way, by the owner
```

CI runs `just check` and an MSRV (1.85) build, both on Ubuntu. All pass before a change is done. macOS and Windows aren't checked in CI, so run `just check` locally when you touch platform-specific code.

The push scenarios can run against a real host on a throwaway repository: `SORU_TEST_REMOTE=<url> cargo test real_host -- --ignored`. They use a fresh `soru-test/…` branch and delete it at the end.

## The roadmap

Planned and finished work lives in `plan/ROADMAP.md`, with the vision in `plan/overview.md` and the design in `plan/DESIGN.md`. These are internal: `plan/` is gitignored, so it exists only on the maintainers' machines and may be missing from your checkout. Nothing in the repository depends on it.

- **Before you start,** if `plan/` is there, find the work's task in the roadmap and read the design notes and gotchas for it.
- **After you finish,** tick the task in `plan/ROADMAP.md`, add user-facing changes to `CHANGELOG.md` under `[Unreleased]`, and update this file if implemented behaviour, layout or commands changed.
- Plans, task lists, design notes and prototypes stay in `plan/`. Don't add them to committed files.

## Conventions

- Rust edition 2024, MSRV 1.85 (no let-chains). Keep dependencies few, and justify each new one; today there are three: clap, serde and toml.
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
