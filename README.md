<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo/soru-wordmark-dark.svg">
    <img src="assets/logo/soru-wordmark-light.svg" alt="soru" height="120">
  </picture>
</h1>

[![Crates.io](https://img.shields.io/crates/v/soru.svg)](https://crates.io/crates/soru)
[![Downloads](https://img.shields.io/crates/d/soru.svg)](https://crates.io/crates/soru)
[![CI](https://github.com/anistark/soru/actions/workflows/ci.yml/badge.svg)](https://github.com/anistark/soru/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![MSRV](https://img.shields.io/badge/rust-1.95%2B-orange.svg)](https://www.rust-lang.org)
![Status: alpha](https://img.shields.io/badge/status-alpha-orange.svg)
[![Docs](https://img.shields.io/badge/docs-anistark.github.io%2Fsoru-5fd787.svg)](https://anistark.github.io/soru/)

**Push a folder into any Git repo at an exact path, without cloning it.**

> *Soru* (剃): move so fast you vanish here and appear there.

```sh
soru push ./reports anistark/soru@main:data/reports
```

soru fetches the tip commit's trees (never the files), grafts your folder in at the path you name, and pushes a single commit on top. If someone else changed that path in the meantime, it stops and tells you. If they changed something else, it retries on the new tip. It never force-pushes.

**Documentation:** [anistark.github.io/soru](https://anistark.github.io/soru/) · every command and option in the [web terminal](https://anistark.github.io/soru/cli/)

## Why

You have a folder (generated docs, a report, an agent's output, one package of a monorepo) and you want it at `some/path` in a repo you can push to. Today that means cloning the whole repo, copying the folder in, committing and pushing. For a big repo, or a CI job, or an agent in a throwaway sandbox, that's a lot of downloading for one folder.

On the Linux kernel repository (97k files), soru gets ready to push in about 3 seconds after downloading 3 MB, or 25 KB with the native engine. A `git clone --depth=1` downloads 300 MB and takes minutes.

## Install

**From crates.io (recommended):**

```sh
cargo install soru
```

**As a prebuilt binary,** from 0.8.0 on (macOS and Linux, Intel and ARM), with [cargo-binstall](https://github.com/cargo-bins/cargo-binstall) or from the [latest release](https://github.com/anistark/soru/releases/latest):

```sh
cargo binstall soru
```

**From GitHub,** for the latest unreleased changes on `main`:

```sh
cargo install --git https://github.com/anistark/soru
```

Building it needs Rust 1.95 or newer.

Shell completions and man pages come from soru itself: `soru completions zsh > ~/.zfunc/_soru` (also bash, fish, elvish and powershell) and `soru man --dir ~/.local/share/man/man1`. The release archives carry both.

In a terminal, `soru --version` shows the pixel wordmark with the version, and tells you when a newer release is out. Piped, it prints only the `soru <version>` line. `SORU_NO_UPDATE_CHECK=1` turns the check off.

`soru self update` (or `soru self upgrade`) installs the newest release the way soru was installed: with `cargo binstall` or `cargo install --locked` when it's in cargo's bin folder, otherwise by replacing it with this machine's release archive, checked against its sha256. `--check` only says whether one is out.

By default soru runs git 2.34 or newer from your `PATH`, with your git credentials (SSH keys, credential helpers), or a token variable such as `GH_TOKEN` when git has no login for the host. With `--engine native` it doesn't need git at all: see [Engines](#engines).

## Usage

```
soru push [<dir>] [<target>] [options]    # send a folder to <target>
soru pull [<target>] [<dir>] [--merge]    # download a folder, or update one
soru status [<dir>]                       # what a push or pull would do
soru doctor [<target> | <dir>]            # check that a push can work, and what's in the way
soru mcp                                  # serve push, pull and status as MCP tools, for AI agents
soru completions <shell>                  # print a completion script
soru man [<command>] [--dir <dir>]        # print a man page, or write them all into a folder
```

Global options: `--engine git|native` (see [Engines](#engines)) and `--json` (see [Automation](#automation)).

`soru doctor` only looks: it checks git, who commits, that the repository and branch answer, what's at the path, whether your login may push (without pushing), and what the host says about the branch's rules. Every line is `ok`, `warn`, `fail` or `note`, with a hint for what to do. It exits 1 when a check failed.

After the first push or pull, a folder remembers its target, so inside it a bare `soru push`, `soru pull` or `soru status` is enough.

### Push options

| Option | What it does |
|---|---|
| `--mode replace` | Default. The target path becomes exactly your folder, deletions included |
| `--mode overlay` | Add and overwrite files, never delete |
| `--mode add` | Only create the path; fail if it already exists |
| `--dry-run` | Show what would change, push nothing |
| `-m, --message <msg>` | Commit message (default `soru: update <path>`) |
| `--author "Name <email>"` | Commit author (default: your git identity) |
| `-y, --yes` | Don't ask before deleting more than 10 files upstream |
| `--branch <name>` | Push to this branch instead, starting it from the target branch if it doesn't exist |
| `--pr` | Push to a branch (`--branch`, or `soru/<path>`) and open a pull request |
| `--sign`, `--no-sign` | Sign the commit, or don't (default: follow git's `commit.gpgsign`) |
| `--signoff` | Add a `Signed-off-by:` trailer |
| `--co-author "Name <email>"` | Add a `Co-authored-by:` trailer (repeatable) |
| `-o, --push-option <opt>` | Pass a push option to the server, like `git push -o` (repeatable) |

Examples:

```sh
# Publish generated docs into a subfolder of another repo
soru push ./target/doc git@github.com:me/site.git@gh-pages:api

# See what would change first
soru push --dry-run ./reports anistark/soru:data/reports

# Drop files into a shared folder without removing anyone else's
soru push --mode overlay ./results https://gitlab.com/team/data@main:runs/2026-12

# From CI or an agent: no prompts, a fixed author
soru push -y --author "Report Bot <bot@example.com>" -m "weekly report" ./out me/reports:weekly
```

A push prints what changed and where it went:

```
soru: pushed 1dcc2abe268f to main:data/reports (on top of ebb101e4c75e)
  2 added
  https://github.com/<username>/<repo>/tree/main/data/reports
```

`.gitignore` files inside your folder are honoured. The executable bit and symlinks are kept (a symlink is pushed as a link, never followed). Nested git repositories inside the folder are left out with a warning.

### What gets committed

soru commits what a careful clone, edit and commit would have:

- **`.gitattributes` in your folder apply:** `text`, `eol`, `binary` and the rest, plus your `core.autocrlf`. A pull writes files with the line endings those rules ask for. Rules in `.gitattributes` files above the folder (say, the repository root) aren't read, since that would mean downloading files outside the folder; soru notes when there are any.
- **Git LFS works without git-lfs.** Files your folder's `.gitattributes` mark `filter=lfs` are committed as LFS pointers, and their content goes to the LFS store first (HTTPS, or SSH through `git-lfs-authenticate`). A pull downloads them. If the upload fails, nothing is pushed.
- **Submodules inside the target path are kept** as they are upstream, even in replace mode. soru doesn't check them out.
- **A pull never writes through a symlink** in your folder, so it can't change files outside it.
- **Names that differ only in case** (`notes.txt` and `NOTES.txt`) can't both exist on a case-insensitive file system (macOS and Windows by default). There, soru leaves them alone with a warning: not written by a pull, not pushed, never deleted upstream.
- **SHA-256 repositories** aren't supported yet; soru says so and stops.

In replace mode, soru asks before deleting more than 10 files upstream. Without a terminal (CI, agents) it refuses instead, until you pass `-y`. Fewer deletions go ahead: when a first push deletes files that weren't in your folder, the summary names them. Use `--mode overlay` to add to a path that already has files.

## Track and sync

soru remembers what each folder last synced with, in a `.soru/` folder inside it (never pushed). That's how it tells "you deleted this" from "someone else added this":

```sh
soru pull anistark/soru:data/reports     # downloads just that folder into ./reports
cd reports
# ...edit, add, delete files...
soru status                              # to push, to pull, conflicts
soru push                                # sends your changes, keeps everyone else's
```

- **Your changes go up, theirs stay.** A file someone else added or changed since your last sync is kept upstream, not overwritten, and `soru pull` brings it down.
- **Both sides changed a file:** `soru push` stops with exit code 3. Run `soru pull --merge`: text files are merged, with conflict markers where the edits overlap. For binary files, upstream's copy is put in `.soru/theirs/`. Resolve, then push again. soru won't push a file that still has conflict markers.
- **`.soruignore`** (same syntax as `.gitignore`) lists files that stay local: never pushed, never overwritten by a pull.
- A folder soru hasn't pushed or pulled yet behaves as described above under replace, overlay and add. Pushing a tracked folder to a different target works like that too, and leaves its tracking alone.

## Review flows

For branches you can't push to directly, or changes that should be reviewed:

```sh
soru push --pr ./reports anistark/soru:data/reports
```

This pushes to a `soru/data/reports` branch (started from the target branch) and opens a pull request into the target branch. Running it again updates the same branch and the same pull request. Pass `--branch <name>` to pick the branch yourself, with or without `--pr`.

- Pull requests are opened with the host's own CLI: [`gh`](https://cli.github.com) for GitHub, [`glab`](https://gitlab.com/gitlab-org/cli) for GitLab, [`tea`](https://gitea.com/gitea/tea) for Gitea and Forgejo (Codeberg). It must be installed and logged in. soru itself only talks git.
- For a self-hosted instance whose name doesn't say what it runs, set `SORU_FORGE=github`, `gitlab` or `forgejo`.
- If the host refuses a push because the branch is protected, soru says so and prints the same command with `--pr` added.
- In a tracked folder, a review push compares with what's on that branch. A reviewer's fixup there is kept, never overwritten. The folder's sync with the target branch doesn't change until the change lands there.

## Engines

soru talks to Git in one of two ways, picked with `--engine` (or `SORU_ENGINE`):

- **`git`** (the default) runs the git on your `PATH`. It downloads the tip commit and every folder listing in it, but no file contents: 3 MB for the Linux kernel.
- **`native`** is built into soru (on [gitoxide](https://github.com/GitoxideLabs/gitoxide)), so push, pull and status work on a machine without git. It downloads only the folder listings on the way to your path, so the download depends on how deep the path is, not on how big the repository is:

  | Linux kernel, path depth | 1 | 2 | 4 | 6 |
  |---|---|---|---|---|
  | `--engine git` | 3 MB | 3 MB | 3 MB | 3 MB |
  | `--engine native` | 3 KB | 6 KB | 12 KB | 25 KB |

```sh
soru --engine native push ./reports anistark/soru:data/reports
export SORU_ENGINE=native                # or for every command
```

With the native engine:

- **HTTPS credentials** come from `SORU_TOKEN`, then the host's usual variable (`GH_TOKEN` or `GITHUB_TOKEN`, `GITLAB_TOKEN` or `CI_JOB_TOKEN`, `FORGEJO_TOKEN` or `GITEA_TOKEN`), then the login of `gh` or `glab` if they're installed. soru never sends a token over plain `http://`.
- **SSH remotes** use your `ssh` command, keys and agent.
- **`pull --merge` and `--sign` still need git.** soru says so if it's missing.
- **Not read from git config:** credential helpers and `url.<base>.insteadOf` rewrites.

The native engine will become the default in a later release.

## Automation

soru is built to be called from CI jobs, scripts and AI agents: no prompts without a terminal, explicit exit codes, and structured results.

### JSON output

`--json` prints one JSON object on stdout, for success and failure alike, and never asks a question, not even git's question for a login (it fails with `auth` instead). Progress stays on stderr.

```sh
soru --json push ./site anistark/soru@main:docs
```

```json
{"ok":true,"command":"push","status":"pushed","commit":"1dcc2abe…","remote":"https://github.com/anistark/soru.git","branch":"main","path":"docs","base":"ebb101e4…","changes":[{"kind":"added","path":"index.html"}],"to_pull":[],"replaces":null,"into":null,"branch_exists":true,"unseen_deletions":[]}
```

`status` is `pushed`, `up-to-date` or `dry-run`. A failure looks like:

```json
{"ok":false,"command":"push","error":{"code":"conflict","exit":3,"message":"conflict: docs changed on main since …","details":["M  docs/index.html"],"hint":"bring those changes into your folder, then push again"}}
```

### Error codes

`error.code` is stable: scripts can branch on it. Each code belongs to one exit code.

| Exit | Codes |
|---|---|
| 1 | `error`, `network`, `git-missing`, `identity`, `missing-branch`, `missing-path`, `path-not-folder`, `gave-up`, `cancelled`, `delete-refused`, `empty-folder`, `state`, `sign-failed`, `pr-failed`, `lfs`, `symlink`, `sha256-unsupported`, `unsupported-server`, `checks-failed`, `update-failed` |
| 2 | `usage`, `invalid-target`, `no-target`, `not-a-folder`, `not-empty`, `tracks-elsewhere`, `unknown-forge`, `insecure-http` |
| 3 | `conflict`, `unresolved`, `unmerged`, `path-exists`, `path-blocked` |
| 4 | `refused`, `auth`, `protected-branch` |

### GitHub Action

```yaml
- uses: anistark/soru@v0.9.1
  with:
    folder: site
    target: anistark/docs@main:soru
    message: "docs: publish soru"
    token: ${{ secrets.DOCS_TOKEN }}   # the default github.token can push to this repository only
```

Inputs: `folder`, `target`, `message`, `mode`, `yes`, `branch`, `pr`, `dry-run`, `engine` (default `native`), `token`, `author` (default the github-actions bot), `version` (default `latest`). Outputs: `ok`, `status`, `commit`, `pull-request-url`, `error-code` and the full `result` JSON. The step fails with soru's exit code. It installs soru with `cargo install` and caches it. Linux and macOS runners.

### Agent skill

[`skills/soru/SKILL.md`](skills/soru/SKILL.md) teaches a coding agent when to use soru, when plain git is better, and how to add files without deleting others. For Claude Code, Codex, Cursor and [others](https://github.com/vercel-labs/skills):

```sh
npx skills add anistark/soru
```

### MCP server

`soru mcp` serves three tools over stdio, so an AI agent can push, pull or check a folder in one call: `soru_push`, `soru_pull` and `soru_status`. It speaks the current MCP protocol (2026-07-28) and the older handshake-based versions. For example, with Claude Code:

```sh
claude mcp add soru -- soru mcp
```

Tools never ask questions (a push that would delete more than 10 files needs `yes: true`). Results carry the same JSON as `--json`, and a failure is a tool error with its code.

### Library

The command is a thin layer over the `soru` crate: `soru::push`, `soru::pull`, `soru::status` and `soru::doctor` take options and return reports, or a `Failure` with the same codes. The library isn't covered by the [stability promise](#stability) and can change in any minor release, so pin an exact version.

```rust
let mut options = soru::PushOptions::new("./site");
options.target = Some("anistark/soru@main:docs".parse()?);
let pushed = soru::push(&options, &mut soru::Quiet)?;
```

## Target syntax

```
<remote>[@<branch>]:<path>
```

`anistark/soru:docs` · `anistark/soru@main:docs/api` · `git@github.com:o/r.git@release/1.x:site` · `https://gitlab.com/g/p@dev:data` · `ssh://git@host:2222/t/r.git:out` · `file:///srv/git/repo.git:out`

- Without `@<branch>`, soru uses the remote's default branch.
- `owner/repo` is shorthand for `https://github.com/owner/repo.git`. Set `SORU_DEFAULT_HOST=gitlab.com` (or any host) to point the shorthand elsewhere.
- Use `./path` or `file://` for repositories on disk.

## Conflicts

soru never overwrites a change it hasn't seen. For a tracked folder that's decided file by file (see above). Every push is fast-forward only, so it lands only if the branch hasn't moved since soru looked. If it has moved, a tracked folder is checked again file by file. For a folder that isn't tracked yet:

- **Someone changed another path:** soru rebuilds its commit on the new tip and tries again (up to 3 times).
- **Someone changed your path:** soru stops with exit code 3, lists their changes and pushes nothing.

## Exit codes

| Code | Meaning |
|---|---|
| 0 | Pushed, or nothing to push |
| 1 | Error (network, git missing, refused deletion, a pull request that couldn't be opened, anything unexpected) |
| 2 | Usage error (bad arguments or target) |
| 3 | Conflict: changed on both sides, or exists in `add` mode, or a pull left files to resolve |
| 4 | The host refused (auth, permissions, protected branch, server hook) |

`--json`, MCP and the library also give a finer, stable [error code](#error-codes). Every error ends with a `hint:` line that says what to do next.

## Stability

From 0.9.0 on, the commands, their arguments and flags, the target syntax, the environment variables, the exit and error codes, the `--json` fields, the MCP tools, the Action's inputs and outputs, and the files in `.soru/` are frozen: later 0.9 and 1.x releases only add to them. The text soru prints for people and the Rust library aren't covered. Folders tracked by any 0.x release keep working with nothing to do. The [stability page](https://anistark.github.io/soru/docs/reference/stability/) has the full list, and `tests/contract.rs` holds soru to it.

## How it works

A Git commit is a tree of trees addressed by hash. To replace one folder you only need the trees on the path to it. soru fetches the tip commit and its trees into a temporary bare repository (no file contents), hashes your folder, grafts it in at the path, and pushes the one new commit. Everything else is referenced by hash and never leaves the server.

The git engine fetches every tree of the tip commit and builds the commit with `git fast-import`. The native engine fetches one tree per level of the path, builds the commit itself, and sends it to the server as a compare-and-swap against the commit it built on, so a branch that moved in the meantime is never overwritten.

## Limitations

- The default engine needs `git` on the machine. The native engine needs it only for `pull --merge`, `--sign` and `file://` remotes
- Only the folder's own `.gitattributes` apply (LFS and line-ending rules at the repository root don't); submodules are kept but never checked out
- No SHA-256 repositories yet
- The target branch must already exist (use `--pr` or `--branch` for protected ones)
- The git engine downloads every tree of the tip commit (no file contents). The native engine downloads only the trees on the path
- Built and tested on Linux and macOS; Windows isn't supported yet

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[MIT](LICENSE)
