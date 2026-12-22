# Working on soru as an agent

soru is a Rust command-line tool that pushes a local folder into a remote Git repository at an exact path, without cloning the repository. It has two engines: the system `git` (2.34 or newer, the default) and a native one built on gitoxide (`--engine native`). This file describes what is implemented today.

## What it does

```sh
soru [--engine git|native] [--json] push [<dir>] [<target>] [-m <msg>] [--author "Name <email>"] [--mode replace|overlay|add] [--dry-run] [-y]
          [--branch <name>] [--pr] [--sign|--no-sign] [--signoff] [--co-author "Name <email>"]... [-o <opt>]...
soru pull [<target>] [<dir>] [--merge]
soru status [<dir>]
soru doctor [<target> | <dir>]
soru mcp
soru completions <shell>
soru man [<command>] [--dir <dir>]
soru self update [--check]          # also: soru self upgrade
```

Every command works in a throwaway bare repository in the OS temp dir (deleted at the end). It resolves the branch (the one in the target, or the remote's default), then fetches the tip without file contents. If the server ignores filters, soru warns that one snapshot was downloaded. The steps below name the git engine's commands; the native engine does the same through gix (see Engines).

### Engines (`src/engine/`)

- `--engine` (global flag) or `SORU_ENGINE` picks `git` (default) or `native` (`main.rs`, `open_engine`). Both implement the `Engine` trait, and the CLI holds a `Box<dyn Engine>`.
- **`GitCli`** (`git_cli.rs`): HTTPS logins are git's own first; when it has none (`could not read Username`), `remote_output` retries with a token variable (`auth::token_login`) through a helper scoped to that `https://host`, with the configured helpers dropped so they can't save it, and only then lets git ask. `git fetch --depth=1 --filter=blob:none` (every tree of the tip), `git add` to hash, `fast-import` to commit, `git push --porcelain`.
- **`Native`** (`native/`): gix 0.91 over protocol v2, with a scratch repo that is a real bare repo (so `SORU_SCRATCH_DIR` and git-based test checks work).
  - **Lazy fetching**, like a partial clone: the tip commit with `filter tree:0` + `deepen 1`, each tree on the path with `filter tree:0` (exactly that tree), a folder's whole subtree with `filter blob:none` when its files are listed, and blobs in one request for a pull. Without filter support it fetches the whole snapshot once.
  - **Folder hashing** uses gix's dirwalk with the folder as the scratch repo's work tree (same ignore rules as git, `info/exclude` holds `/.soru/` and `.soruignore`), and gix's filter pipeline (`Filters`, the `lfs` driver removed) for `text`/`eol`/drivers and `core.autocrlf`. Checkouts convert to the work tree the same way.
  - **Push** is soru's own (`native/wire.rs`; gix can't push): a pack of objects this run created that the server doesn't have, sent to receive-pack with the commit it was built on as the old value. The server compare-and-swaps; an advertised value that differs, or `ng … failed to update ref`, is Stale. Other `ng` lines are refusals with the side-band messages.
  - **Credentials** (`native/auth.rs`, only on an HTTP 401): `SORU_TOKEN`, then `GH_TOKEN`/`GITHUB_TOKEN` (or the `GH_ENTERPRISE_` ones), `GITLAB_TOKEN`/`CI_JOB_TOKEN`, `FORGEJO_TOKEN`/`GITEA_TOKEN`, then `gh auth token` / `glab config get token`. Never over plain `http://` (gix refuses; soru exits 2 with a hint). SSH goes through the system `ssh`.
  - **Still needs git:** `pull --merge` (`git merge-file`) and `--sign` (`git commit-tree -S`), run against the scratch repo with a clear error when git is missing. `file://` remotes spawn `git-upload-pack` / `git-receive-pack`.
  - **Modes are strings as `ls-tree` prints them** (`040000`, `100644`): state files store them, so both engines must agree.
  - A branch listed twice in one run reconnects first: a long-lived upload-pack (`file://`, SSH) can answer from a stale ref cache.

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
2. Hash the folder: `git add` into a temporary index with the folder as work tree, then `git write-tree`. `.gitignore`, `.soruignore` and the folder's `.gitattributes` apply; the executable bit and symlinks are kept. Nested git repositories are left out with a warning. LFS files are left out of `git add` and stored as pointers (see Fidelity). An empty result is refused. Then note `.gitattributes` files above the path (`push::note_outer_attributes`, trees only).
3. **Tracked:** refuse while `state.conflicts` has a file with markers or a `.soru/theirs/` copy (exit 3). Then decide against `git ls-tree -r` of upstream. Any conflict means exit 3 with a `soru pull --merge` hint. Otherwise build the result tree from upstream's plus the "send" entries (`update-index --index-info`, `write-tree --missing-ok`).
4. **Untracked (v0.1):** replace uses the folder's tree, overlay seeds the index with the existing subtree, add creates.
   - A deletion here may be a file the folder never had: `Report.unseen_deletions` lists them, the summary names them.
5. Nothing to send means "nothing to push", exit 0. `--dry-run` prints the change list and exits 0. Replace mode deleting more than 10 files asks first (stdin and stderr both a TTY), or refuses with exit 1 without a TTY, unless `-y`.
6. One commit on top of the tip with `git fast-import` (`M 040000 <tree> <path>`), then `git push --porcelain` without force.
7. If the push is rejected because the branch moved:
   - **Tracked:** re-decide against the new tip.
   - **Untracked:** compare the entry at the path; unchanged means rebuild and retry, changed means exit 3.
   - Either way, 3 retries at most.
   - A host refusal (hook, protected branch, auth) exits 4 with the host's message.

### Fidelity (v0.5)

- **Attributes:** only the folder's own `.gitattributes` (owner's rule: no file contents outside the folder). git: `git add` and `read-tree -u` with `LFS_OFF` (`-c filter.lfs.*=` empties, so a global git-lfs install never runs). Native: `Filters` in `native/mod.rs`. Pull always puts the folder's upstream `.gitattributes` in the checkout, but copies only the files it decided to take.
- **LFS** (`src/lfs.rs`): paths with `filter=lfs` by the folder's attributes (`Engine::lfs_paths`). `lfs::clean` makes the pointer as git-lfs does (empty files and existing pointers stay as they are). `write_dir` returns `DirTree.lfs`; push uploads changed objects before its first push attempt (`push::upload_lfs`), so a failed upload pushes nothing. Pull replaces placed pointer files (`pull::download_lfs`); an LFS file in conflict is handled like a binary one, and its `.soru/theirs/` copy is downloaded.
  - **Stores:** `https://…/repo.git/info/lfs` batch API (`basic` transfer), credentials only after a 401 from `Engine::http_credentials` (git: `git credential fill` with `GIT_TERMINAL_PROMPT=0`; native: the token sources), never over plain `http://`. SSH: `ssh host git-lfs-authenticate <path> <op>` with the path bare when plain (GitHub rejects a quoted one), else the HTTPS address. `file://`: git-lfs's local layout `<repo>/lfs/objects/aa/bb/<oid>`.
- **Submodules:** upstream gitlinks inside the path are kept. Untracked replace adds them back (`push::keep_submodules`, also used by status); tracked decisions skip gitlink paths (`sync::submodules`).
- **Symlinks:** pull checks every parent of a path it writes or deletes (`pull::inside`) and refuses to go through a symlink.
- **Case collisions** (`src/case.rs`): when the folder's file system ignores case (`case::ignores_case` probes it), paths on any side whose names (or folder names) differ only in case are left alone, with a warning (`push::case_collisions`). Tracked decisions skip them; untracked pushes set them back to upstream (`push::keep_upstream_at`); a first pull doesn't write them. Case-sensitive file systems see no change.
- **Unsafe names** (`src/names.rs`, v0.7): a repository is someone else's data, and its trees can name `.git/…` (any spelling git's own protections catch), `..` or a top-level `.soru/…`. `push::left_alone` puts such paths (with the case collisions) in the set no side touches: never written by a pull, never pushed, never deleted upstream. `pull::inside` refuses them again. The git engine builds trees through its index, which won't hold names git refuses, so it stops (`push::can_keep`, `Engine::keeps_any_name`) where the native engine keeps them.
- **A path through a file:** `push::look` refuses a new path whose parent is a file or submodule upstream (`path-blocked`, exit 3): making it would delete that entry.
- **Secrets** (`src/secret.rs`): a password in the remote's address is used and never shown. `lib.rs` wraps the `Ui` (`Hush`) and the result (`settle`) of every command, so new code paths are covered without thinking about it. `.soru/config.toml` keeps the address as given (the next push needs it) and is 0600 when it holds a password.
- **The scratch directory** (`engine::Scratch`): made new with `create_dir` (a name that exists is never used) and 0700 on Unix. `SORU_SCRATCH_DIR` is used as given.
- **SHA-256:** refused with `engine::sha256_unsupported` (git: "mismatched algorithms"; native: `object-format=sha256` in the handshake).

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

### Doctor (`src/doctor.rs`, v0.8)

`soru doctor [<target> | <dir>]` (`soru::doctor`) runs checks in order and stops at the first one the rest depend on. It only reads: every test asserts the remote's tip didn't move.

- **This machine:** `soru` (`update::standing`: newest, behind, or unknown), `git` (failed on the git engine, a warning on native), `engine` (and where the choice came from), `identity`, `signing` (only when `commit.gpgsign` is on), `folder` (a tracked folder's state and unresolved files).
- **The remote** (a target given, or the folder's saved one): `credentials` (over HTTPS; on git only when a token variable is set: `Engine::credential_source`, a name and never the value), `remote` (`default_branch`), `branch` (`branch_tip`), `filters` (`Fetched.filtered`), `path` (`push::look`, so `path-blocked` shows here), `push-access`.
- **`push-access` is `Engine::can_push`:** the conversation a push opens, ended before anything is sent. git: `git push --dry-run` of the branch's own tip. Native: `wire::can_push` connects to receive-pack and, on a connection that stays open (SSH, a local process), sends a flush so it ends without a hang-up message. It can't see a hook or a branch rule, which only refuse a real push.
- **The host** (`forge::cli`, `forge::protection`, through `gh api` / `glab api`): `protection` (GitHub: the branch's `protected` flag and its rulesets; GitLab: `protected` and `can_push`; Forgejo isn't asked) and `pull-requests` (the CLI installed and logged in). No CLI means a `note`, not a failure.
- **It never asks for a login** (`Engine::never_prompt`, whatever the `Ui`): the git engine gets `GIT_TERMINAL_PROMPT=0`, an empty `GIT_ASKPASS` (which also skips `core.askPass` and `SSH_ASKPASS`) and `GCM_INTERACTIVE=never`. A login that isn't saved is a failed check, not a question. SSH can still ask for a key's passphrase.
- **Statuses:** `ok`, `warning`, `failed`, `note`. Check names are stable (`--json`). `Report::problem()` is `checks-failed` (exit 1) when anything failed. A password in the address is taken out of every line (`Report::hide`).

### Completions and man pages (`main.rs`)

`soru completions <shell>` (clap_complete) and `soru man [<command>] [--dir <dir>]` (clap_mangen) are made from the clap definition at run time, so they can't drift from `--help`. `man` uses the plain command (no banner, no colours), one page per command named `soru-<command>.1`.

### Self update (`src/self_update.rs`)

`soru self update [--check]` (`soru::self_update`, alias `self upgrade`) reads the newest stable release from the crates.io index (`update::fetch`, not turned off by `SORU_NO_UPDATE_CHECK`: it was asked for) and installs it the way soru was installed:

- **In cargo's bin folder** (`$CARGO_HOME/bin` or `~/.cargo/bin`, compared after `canonicalize`): `cargo binstall --no-confirm soru@<v>` when `cargo-binstall` is on `PATH`, else `cargo install --locked soru@<v>`. cargo's stdout goes to soru's stderr, so `--json` stays one object. Afterwards `<exe> --version` must say the new version.
- **Anywhere else:** the release archive for this machine (`self_update::target`, the release workflow's four targets) from `RELEASES/v<v>/soru-<target>.tar.gz`, checked against its `.sha256` (gix's SHA-256 hasher, no new dependency), unpacked with the system `tar` in a `Scratch` folder, run once (`--version` must say `soru <v>`), copied next to the old soru and renamed over it. Any failure before the rename leaves the old soru as it was.
- **Failures:** `network` (crates.io or the download unreachable), `update-failed` (no build for this machine or not uploaded yet, a checksum mismatch, a new soru that says another version, cargo failing or missing, a folder it can't write).
- `SelfUpdateOptions` takes the index, the releases, the exe, cargo's bin folder and `PATH`, so `tests/self_update.rs` runs both paths against `tests/common/files.rs` (a static HTTP server) with fake `cargo` and `cargo-binstall` scripts, and nothing touches the network.
- `self` is a command with commands of its own, the only one. `docs/src/_data/cli.json` names it `self update`: `tests/docs.rs` and `tests/contract.rs` split names on the space, the web terminal uses `self-update` as its anchor and lists it as `self` in the root help, as clap does. `soru man --dir` writes `soru-self.1` and `soru-self-update.1`.

**Help** (`main.rs`, `command()`): clap `STYLES` in ANSI colours, a docs link in `after_help`, and on a terminal (stdout and stderr, `COLUMNS` not under 60) the half-block wordmark replaces the `about` line. `--version` prints the same wordmark (`banner`, with the version beside it) under the same conditions, or the plain `soru <version>` line (piped, narrow), then (both streams a terminal, `SORU_NO_UPDATE_CHECK` unset) `update::available()` reads `https://index.crates.io/so/ru/soru` with a 2 s timeout and, for a newer stable release, adds an "Update available" notice with `soru self update` on stderr.

### Automation (v0.6)

- **Library** (`src/lib.rs`): `soru::push(&PushOptions, &mut dyn Ui) -> Result<Pushed>`, `soru::pull(&PullOptions, ..) -> Result<pull::Report>`, `soru::status(&StatusOptions, ..)`. Target and state resolution, argument checks, engine choice (`open_engine`) and pull requests live here. `Pushed::problem()` is a pull request that failed after the push; `pull::Report::problem()` is files left in conflict. `src/main.rs` only parses arguments, renders and prints. Reports derive `Serialize`; that serialization *is* the JSON format.
- **Error codes** (`exit::Code`): stable kebab-case names, each tied to one exit code (`Code::exit`). `Failure::coded(code, msg)` / `.with_code(code)`; a plain `Failure::new/error/usage` gets the generic code for its exit. `Failure::io`, `Failure::scratch` and `Failure::bug` are the three ready-made kinds (a file-system call, soru's temp folder, something soru never expects), each with its own hint. Adding a code is fine; renaming or moving one is a breaking change. The README lists them all.
- **`--json`** (global): one object on stdout. Success: `{"ok": true, "command", ...report}`; failure: `{"ok": false, "command", "error": Failure::to_json()}`; a `problem()` gives `ok: false` with the report and `error`. clap's own errors become `usage`. Never prompts (`Terminal { interactive: false }`).
- **`soru mcp`** (`src/mcp.rs`): stdio, one JSON-RPC message per line, nothing else on stdout (the library never prints). Dual-era: 2026-07-28 clients (`server/discover`, `_meta["io.modelcontextprotocol/protocolVersion"]` on each request, `-32022` for an unknown version, `-32602` without `_meta`) and legacy clients (`initialize`, 2025-11-25 and older). Every result has `resultType: "complete"`. Tools `soru_push`, `soru_pull`, `soru_status`; failures are `isError: true` results with the `--json` object in `structuredContent` and as text.
- **GitHub Action** (`action.yml`, composite): installs with `cargo install soru --locked` + `actions/cache` (or `skip-install`), runs `soru --json push`, outputs `ok`, `status`, `commit`, `pull-request-url`, `error-code`, `result`. Inputs reach the shell only through `env:`. Defaults to the native engine with `SORU_TOKEN`/`GH_TOKEN` from `inputs.token`, and the bot as author and committer. CI runs it (`uses: ./`, dry run) with the build it just tested.
- **Prompts:** only the replace-mode delete confirmation, skipped by `-y`; it asks only with an interactive terminal and never under `--json`, MCP or the library (`Quiet`).
- **git's own questions** (a login) go to the terminal, not through `Ui::confirm`, so `Ui::interactive` (default `false`) says whether anyone may answer them. Only the command's `Terminal` without `--json` says yes. Otherwise `lib.rs` (`engine_for`) calls `Engine::never_prompt`, and a login that isn't saved fails with `auth` instead of waiting. `tests/failures.rs` (`nothing_but_the_command_asks_for_a_login`) checks `--json`, MCP and the command with an askpass program that records each question.

### Exit codes (`src/exit.rs`)

`0` done, or nothing to do · `1` error (network, git missing, refused deletion, unreadable state, signing failed, pull request not opened, an LFS transfer failed, a pull would write through a symlink, a SHA-256 repository, a doctor check failed, a self update failed, unexpected) · `2` usage (bad arguments, target, folder, `--author`, no saved target, pull into a non-empty untracked folder or with a different target, `--pr` on an unknown host, an `http://` remote that wants a token, a bad `SORU_ENGINE`) · `3` conflict (changed on both sides, unresolved files, path exists in `add` mode, a path that runs through a file upstream, or a pull left files to resolve) · `4` refused by the host.

### Target syntax: `<remote>[@<branch>]:<path>` (`src/target.rs`)

- `<path>` is everything after the **last** `:`, trimmed of surrounding `/`. Not empty; no empty, `.`, `..` or `.git` segments; no backslashes or control characters.
- The branch separator is the **first `@` whose prefix (with any `scheme://` removed) contains a `/`**. This skips `git@` / `user@` and allows `/` in branch names.
- `owner/repo` with no scheme, user or host expands to `https://<host>/owner/repo.git`, where `<host>` is `SORU_DEFAULT_HOST` (default `github.com`).
- A relative local path as the remote (no `scheme://`, no `:` before the first `/`) is made absolute against the current folder (`Target::anchored`, `target::anchor_remote`) where the library first takes a target (`push`, `pull`, `doctor`) and when it reads a saved one (`Config::target`, `Config::matches`). git runs inside the scratch repository, so `./repo.git` would otherwise be looked up there. New saves are absolute.
- The remote must contain a `/` after stripping the scheme, so `git@github.com:owner/repo` (forgot the `:path`) is reported as a missing path.
- A branch can't be empty, start with `-`, contain `..` or whitespace; git's `check-ref-format` checks the rest.

### Environment variables

- `SORU_DEFAULT_HOST`: the host `owner/repo` expands to.
- `SORU_FORGE`: `github`, `gitlab` or `forgejo`, for `--pr` and web links when the host name doesn't say.
- `SORU_SCRATCH_DIR`: keep the scratch repository in this folder instead of a temp dir, and don't delete it. For debugging and tests (the tests use it to check what was downloaded).
- `SORU_ENGINE`: `git` or `native`, when `--engine` isn't given.
- `SORU_NO_UPDATE_CHECK`: anything but empty or `0` stops `--version` checking crates.io.
- `SORU_TOKEN` and the host token variables above: HTTPS credentials for the native engine, and for the git engine when git has no login.

### The frozen surface (v0.9)

From 0.9.0, what scripts and agents use is frozen until a 2.0: the commands (`self update` included), their arguments (in order) and flags with their short forms, the values of `--engine`, `--mode` and the other choices, the target syntax, the environment variables (not `SORU_SCRATCH_DIR`), exit and error codes, the `--json` fields and their types (enum values included: push statuses, change kinds, pull request states, check names and statuses), the MCP tools and their arguments (no optional one may become required), the Action's inputs and outputs, and `.soru/` format version 1. Adding is fine; renaming, removing or changing a type or meaning isn't.

- `tests/contract.rs` lists all of it. When you add a flag, field, code, check, tool or input on purpose, add it to the list there too.
- Not frozen: text for people (summaries, progress, warnings, messages, hints, `--help` layout), the Rust library (owner's choice: usable, pinned by users, free to change in a minor release), the scratch repository and what's downloaded.
- `state.toml` can only grow optional fields under version 1. A change older releases can't read means version 2, and an older soru then stops with `state`. `every_0x_state_file_still_reads` keeps the 0.2.0 and 0.3.0 formats working.
- `docs/src/docs/reference/stability.md` says this for users. Keep the two in step.

## Where things are

```
src/lib.rs               the library: push/pull/status/doctor options and functions, open_engine, pull requests, target resolution
src/main.rs              CLI (clap): parse, call the library, render text or --json; the terminal Ui; completions and man pages
src/mcp.rs               soru mcp: the MCP server (both protocol eras, three tools)
src/push.rs              push: Request, Mode, Ui trait, Report, run(), tracked and untracked; race and real-host tests
src/pull.rs              pull: first pull, tracked update, --merge
src/status.rs            status
src/doctor.rs            doctor: the checks, their report, the remote and host questions
src/self_update.rs       soru self update: cargo binstall / cargo install, or the release archive (sha256, tried, renamed into place)
src/forge.rs             host detection, web and compare links, pull requests and branch rules through gh / glab / tea
src/case.rs              names that differ only in case: file-system probe and collision grouping
src/names.rs             names no side touches: `.git/…`, `..`, top-level `.soru/…`
src/secret.rs            a password in the remote's address: found, hidden in all output
src/lfs.rs               Git LFS: pointers, the batch API (upload, download, verify), SSH authenticate, file:// stores
src/sync.rs              the three-way decision (pure, unit-tested)
src/state.rs             .soru/config.toml and state.toml (serde + toml), versioned
src/engine/mod.rs        Engine trait and its types (Oid, Entry, Files, Update, Change, Fetched, PushOutcome), Scratch
src/engine/git_cli.rs    GitCli: the Engine on the system git binary, version check; git helpers native reuses
src/engine/native/mod.rs Native: the Engine on gix (lazy fetching, dirwalk hashing, tree editing)
src/engine/native/wire.rs fetch (ls-refs, filtered fetch) and push (pack writer, receive-pack, report-status)
src/engine/native/auth.rs HTTPS credentials from token variables and host CLIs
src/update.rs            the update check behind --version and self update (crates.io sparse index, version comparison)
src/plan.rs              change counts and file lists
src/output.rs            push, pull, status and doctor summaries
src/exit.rs              Exit codes, error codes and Failure (message, details, hint; io, scratch, bug)
src/target.rs            target parser
tests/cli.rs             end-to-end tests of push against local bare remotes
tests/sync.rs            end-to-end tests of pull, status and tracked pushes (incl. two people taking turns)
tests/review.rs          --branch, --pr (with a fake gh on PATH), protected branches, signing, trailers, -o
tests/native.rs          native only: path-only fetching, pull downloads, HTTP without git on PATH, auth refusals
tests/json.rs            --json output and error codes
tests/mcp.rs             soru mcp over stdio, both protocol eras, real pushes and pulls
tests/library.rs         soru::push/pull/status and codes through the library (sets the hermetic env in-process)
tests/docs.rs            the web terminal's data (`docs/src/_data/cli.json`) against the binary's `--help`
tests/security.rs        hostile repositories (hand-built trees), a password in the address
tests/failures.rs        failure injection: dropped connections, a login that stopped working, hooks that say no
tests/hosts.rs           one round trip over a local path, smart HTTP, git daemon and a stand-in ssh
tests/props.rs           property test: a push changes the path and nothing else (real pushes)
tests/doctor.rs          soru doctor: a healthy setup, each failure, a fake gh for branch rules, nothing moves
tests/skill.rs           the agent skill's header, commands, flags and error codes against the binary
tests/hints.rs           reads src/: every Failure is built with a hint
tests/self_update.rs     soru self update through the library: the release archive and cargo paths, against a local stand-in for crates.io and GitHub
tests/contract.rs        the frozen surface: commands, flags, JSON fields, codes, MCP tools, Action inputs, 0.x state files
tests/fidelity.rs        v0.5: submodules, file/folder swaps, symlinks, case collisions, SHA-256, .gitattributes, LFS; compared with real git and git-lfs commits
tests/common/mod.rs      test helpers (hermetic git, bare remotes, mirrors); also the unit tests' `testutil`
tests/common/bin.rs      running the soru binary (integration tests only)
tests/common/files.rs    a static-file HTTP server (crates.io's index and release downloads, for self update)
tests/common/http.rs     a smart-HTTP server (`git http-backend` behind a tiny HTTP front, optional basic auth) and a minimal LFS batch server
skills/soru/SKILL.md     the agent skill (`npx skills add anistark/soru`): when to use soru, modes, errors
justfile                 dev commands (`just --list`)
assets/logo/             logo files (generated; don't edit the SVGs by hand)
docs/                    the site: Eleventy 3 + Tailwind 4 + TypeScript (pnpm), deployed to GitHub Pages. `/` landing page, `/cli/` web terminal, `/docs/` the docs, `/404.html`
docs/lib/                build code: markdown, terminal sessions, icons, the web terminal's rows and help text
docs/src/_data/cli.json  every command, argument and option of the web terminal, with sample output
action.yml               the GitHub Action (composite: install, soru --json push, outputs)
.github/workflows/ci.yml just check, the Action (dry run) and an MSRV 1.95 build, all on Ubuntu
.github/workflows/hosts.yml the host matrix, weekly and by hand: `real_host` against GitHub, GitLab, Codeberg and Bitbucket (each skipped until its `SORU_HOST_<HOST>_REMOTE` and `_TOKEN` secrets exist) and a real sshd
.github/workflows/release.yml on a v<version> tag: `just package` for four targets (macOS arm64 and Intel, Linux musl x86-64 and arm64), then a GitHub Release with the archives, checksums and that version's changelog. By hand: builds only, nothing released
.github/workflows/docs.yml builds docs/ (type-check, SORU_DOCS_PREFIX=/soru/) and deploys it to Pages on pushes to main that touch it
```

Every git call goes through the `Engine` trait, so `push.rs`, `pull.rs` and `status.rs` don't know which engine runs. The decision logic in `sync.rs` never touches git. Keep `main.rs` to CLI wiring; behaviour belongs in the library.

## Checks

`just --list` has every command. You need Rust 1.95 or newer, git 2.34 or newer and [`just`](https://github.com/casey/just).

```sh
just check                    # what CI runs: fmt --check, clippy -D warnings, tests, then the end-to-end tests on native
just test conflict            # tests whose name matches a filter
just test-native conflict     # the end-to-end tests (cli, sync, review, fidelity, json, mcp, security, failures, hosts, props, doctor, contract) with SORU_ENGINE=native
just format                   # format the code
just soru push --dry-run ./some-dir owner/repo@main:some/path   # soru from source, args passed as is
just publish --dry-run        # checks, then cargo publish, then just gh-tag; releases happen only this way, by the owner
just gh-tag                   # tag v<version> and push the tag (run by just publish); the tag starts the release workflow
just package <target>         # the release archive for a target in dist/: binary, completions, man pages
just docs                     # the docs site with live reload on http://localhost:8080
just docs-build               # build the docs as the Pages workflow does (type-check included)
```

CI runs `just check` and an MSRV (1.95) build, both on Ubuntu. All pass before a change is done. macOS and Windows aren't checked in CI, so run `just check` locally when you touch platform-specific code.

The push unit scenarios (`push.rs`, including the races) run on both engines. They can also run against a real host on a throwaway repository: `SORU_TEST_REMOTE=<url> cargo test real_host -- --ignored`. They use a fresh `soru-test/…` branch and delete it at the end.

## The roadmap

Planned and finished work lives in `plan/ROADMAP.md`, with the vision in `plan/overview.md` and the design in `plan/DESIGN.md`. These are internal: `plan/` is gitignored, so it exists only on the maintainers' machines and may be missing from your checkout. Nothing in the repository depends on it.

- **Before you start,** if `plan/` is there, find the work's task in the roadmap and read the design notes and gotchas for it.
- **After you finish,** tick the task in `plan/ROADMAP.md`, add user-facing changes to `CHANGELOG.md` under `[Unreleased]`, and update this file if implemented behaviour, layout or commands changed.
- Plans, task lists, design notes and prototypes stay in `plan/`. Don't add them to committed files.

## Conventions

- Rust edition 2024, MSRV 1.95 (set by gix 0.91). Keep dependencies few, and justify each new one; today there are eight: clap, serde, toml, gix (the native engine), reqwest (already in gix's tree; LFS transfers), serde_json (the LFS batch API), clap_complete and clap_mangen (completions and man pages from the clap definition, owner's choice). One more for tests only: proptest (property tests; `default-features = false`).
- Clippy clean with `-D warnings`; rustfmt defaults.
- Unit tests live next to the code in a `#[cfg(test)] mod tests`.
- Errors are a `Failure` with an exit code, a message, detail lines and a hint saying what to do next. The hint isn't optional: `tests/hints.rs` reads `src/` and fails on a `Failure` built without one.
- Output is plain and explicit. Never prompt without a TTY, and every prompt has a flag that skips it (`-y`).
- `CHANGELOG.md` lists only what a user would notice.
- Don't commit, push, publish to crates.io or change the version without the owner's go-ahead.

## Git rules learned the hard way

- **Read tree entries with `git ls-tree -z <treeish> -- <path>`.** `<rev>:<path>^{tree}` isn't valid syntax, and a failed lookup must be an error, never "missing": treating it as missing once let a race overwrite someone's change.
- **Build commits with `git fast-import`, never `git mktree`.** `mktree --missing` on older git downloads the files next to the target path.
- **Always push with `-c push.negotiate=false`.** It fails against a shallow, blobless repository otherwise.
- **Use `--literal-pathspecs` (or `:(literal)`) when passing user paths to git,** so `*` or `[` in a path isn't a pattern.
- **Never pass `--force`,** and never add a code path that rewrites the branch.
- **Native push: the old value is the commit you built on,** never the advertised one. receive-pack accepts non-fast-forwards (only the `git push` client refuses them), so the compare-and-swap is the only protection.
- **Native fetch: use `filter tree:0` to get one tree.** `tree:1` also sends its children. Drain the reader to the final flush after a pack, or the next request on a persistent connection fails.
- **gix's high-level tree editor refuses entries whose objects aren't local;** in the blobless scratch repo use the plumbing editor (`.detach()`).

## What no check catches

- **soru must never lose anyone's work.** Never force-push, never overwrite an upstream change to the target path it hasn't seen (exit `3` when unsure), and never download file contents outside the pushed folder (`tests/cli.rs` and `tests/native.rs` check the scratch repository for this; extend them when you touch fetching or hashing).
- **Run both engines.** `just check` does. A behaviour change in one engine needs the same in the other.
- **The command sandbox in some dev environments blocks the binary's network access** (the native engine times out at 30 s, while curl and git work). Real-host runs need it off.
- **A repository is hostile until proven otherwise.** Anything read from a tree (a name, a mode, a link target) is someone else's input. A new place that writes files from a tree goes through `push::left_alone` and `pull::inside`, and gets a case in `tests/security.rs`.
- **Property tests find what examples don't.** `sync::props`, `target::props` and `tests/props.rs` run random cases (`PROPTEST_CASES=200 cargo test props` for more). A failure prints the smallest input that still fails: turn it into an ordinary test next to the fix (that's where `a_path_through_a_file_is_refused` came from).
- **Failure injection** lives in `tests/common/http.rs` (`Fault`): add a fault there before adding a retry or a recovery path, and assert three things: an honest exit code, nothing half done, and that running again puts it right.
- **Compare with real git.** `tests/fidelity.rs` builds the tree git (and git-lfs) would commit in a clone and checks soru pushes exactly that. Keep new file-handling behaviour under such a comparison.
- **Tests that run git must be hermetic.** Use the helpers in `tests/common/mod.rs`: no global or system config, a fixed identity, and no login prompts (`GIT_TERMINAL_PROMPT=0`, empty `GIT_ASKPASS`). git asks for a login on the terminal when a host wants one, so `cargo test` in a terminal would wait there, and CI, which has no terminal, never shows it.
- **Run the binary,** not only the tests. Try `just soru push --dry-run …` and a real push against a local bare remote, and check the exit code.
- **Keep the docs true too.** `docs/src/docs/` describes the behaviour for users (and the README summarizes it): a change in behaviour updates the page that covers it. The docs' version comes from `Cargo.toml` and the changelog page from `CHANGELOG.md`.
- **A new check in `soru doctor`** gets a stable name, a case in `tests/doctor.rs` on both engines, and a row in `docs/src/docs/guides/doctor.md`. Anything it asks the remote must not change it.
- **The release workflow has to keep matching `[package.metadata.binstall]`** in `Cargo.toml`: the archive is `soru-<target>.tar.gz` with a `soru-<target>/` folder inside, and `cargo binstall` finds it by that name.
- **A new or changed flag goes in `docs/src/_data/cli.json`.** Its `about` is the line `--help` prints, word for word, and `tests/docs.rs` fails until the two agree. `detail` is the longer explanation (markdown). `outputs` are real output, most specific case first (`when` lists the rows that must be on, `--mode=add` for a value): run the command against a test remote and paste what it prints.
- **The agent skill** (`skills/soru/SKILL.md`) is read by agents that may have an older soru: use only what a release has. `tests/skill.rs` checks its flags and codes, not its advice, so a change to modes, conflicts or credentials needs a look there too.
- **The site's layout:** `layouts/base.njk` (head, top bar, search) is under everything. `page.njk` is for pages without the docs tree (landing, web terminal, 404), `docs.njk` adds the tree and "on this page", `doc.njk` an article. Every page but the web terminal ends with `partials/footer.njk`. The landing page and 404 get it in full (brand, link columns, socials, the fonts' credit). Docs pages set `thinFooter`: one row (brand on the left, the credit and socials on the right) as the last row of the `.shell` grid, under the page and "on this page", with the tree beside it. Shared pieces are shortcodes (`{% terminal %}`, `{% window %}`, `{% command %}`, `{% icon %}`) from `docs/lib/`. Styles are one file per part in `src/assets/css/`, scripts one module per part in `src/assets/ts/`.
- **The landing page is a story in four acts** (`index.njk`), told in exploded views: things drawn as their pieces, lifted apart in depth with CSS 3D (`css/depth.css`), leaning towards the pointer and drifting as you scroll (`ts/depth.ts`). Act one is what soru is: the repository (`partials/stack.njk`: files, folder listings, your folder, a commit) comes apart as you scroll and the wordmark's particles fly into the folder's place (`ts/field.ts`). Act two is the usual way against soru's two engines, a race on three such repositories side by side (`ts/race.ts`): the system git lane lights every folder listing, the built-in lane only the path's. Act three is why now, what a day of runs downloads (`ts/story.ts`). Act four is the proof, each way's download as a shot on an exploded target (`lib/bullseye.ts`). Every number comes from `src/_data/bench.json`, which repeats the benchmarks page: change them together. Text on a tilted piece stands up through `.face`, which undoes the view's turn, so nothing between a `.stack` and a `.face` may flatten 3D (no `opacity`, `overflow` or `filter`). Scroll, pointer and dial input are eased through `ts/motion.ts` (`follower`, `count`) and never applied raw, and pieces change state with colour transitions (see "smoothness" in the CSS). The footer's icons (GitHub and the socials) come from `site.socials`: the top bar has only the version, `cli`, `docs`, search and the theme switch.
- **The web terminal works without scripts:** `cli.njk` renders every command, explanation and sample into the page, and `ts/cli.ts` only shows and hides them and builds the command line. Keep it that way: search and no-script readers use the same markup.
- **Docs fonts** are self-hosted (OFL 1.1, licenses served next to them): Pixelspace (`docs/src/fonts/`, from `anistark/pixelspace`) for the brand (wordmark line, page titles, tree lines, stats), JetBrains Mono (`@fontsource-variable/jetbrains-mono`) for everything else. Pixelspace has one weight and is 6/7 em wide; the tree's glyphs are set at 0.7em to keep JetBrains Mono's 0.6em columns.
- **Docs pages** live at `/docs/<section>/<page>/`: front matter has `title`, `description` (quoted: a `: ` breaks YAML), `section` and `order`. Links between them start with `/docs/`. A ```` ```console ```` block is a terminal session (`$ ` lines are the commands copied). `{{` in a page is Nunjucks: wrap literal `${{ }}` in `{% raw %}`. No hard wraps, no max widths in the CSS.
- **Keep this file true.** If it describes something that no longer matches the code, fix it in the same change.
- **Report what you checked and what you didn't.**
