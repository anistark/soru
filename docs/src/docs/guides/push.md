---
title: "Push"
description: "Put a folder at an exact path in a repository, as one commit, without a clone."
section: guides
order: 1
---

## The basics

```console
$ soru push [<dir>] [<target>] [options]
```

- `<dir>` is the local folder, the current folder by default.
- `<target>` is `<remote>[@<branch>]:<path>`. A folder that was pushed or pulled before remembers it, so you can leave it out.
- One argument is enough when it's clear which one it is: an existing folder is the folder, anything else that parses as a target is the target.

soru fetches the tip of the branch (no file contents), hashes your folder, builds one commit with your folder at the path, and pushes it. Everything else in the repository stays exactly as it is.

## Modes

| Mode | What happens at the path |
|---|---|
| `replace` (default) | The path becomes exactly your folder, deletions included |
| `overlay` | Your files are added or updated, nothing is deleted |
| `add` | The path is created, and the push fails (exit 3) if anything is already there |

```console
# drop files into a shared folder without removing anyone else's
$ soru push --mode overlay ./results https://gitlab.com/team/data@main:runs/2026-12
```

## Options

| Option | What it does |
|---|---|
| `--dry-run` | Show what would change, push nothing |
| `-m, --message <msg>` | Commit message (default `soru: update <path>`) |
| `--author "Name <email>"` | Commit author (default your git identity) |
| `-y, --yes` | Don't ask before deleting more than 10 files upstream |
| `--branch <name>` | Push to this branch instead, see [Review flows](/docs/guides/review/) |
| `--pr` | Push to a branch and open a pull request |
| `--sign`, `--no-sign` | Sign the commit or not (default git's `commit.gpgsign`) |
| `--signoff` | Add a `Signed-off-by:` trailer |
| `--co-author "Name <email>"` | Add a `Co-authored-by:` trailer (repeatable) |
| `-o, --push-option <opt>` | Pass a push option to the server, like `git push -o` |

Global options work with `push`, `pull`, `status` and `doctor`: `--engine git|native` and `--json`.

## What a push prints

```console
$ soru push ./reports <username>/<repo>:data/reports
soru: fetching main from https://github.com/<username>/<repo>.git
soru: pushed 1dcc2abe268f to main:data/reports (on top of ebb101e4c75e)
  2 added
  https://github.com/<username>/<repo>/tree/main/data/reports
```

The summary goes to stdout, progress and warnings to stderr. Nothing to push is not an error: soru says the path is already up to date and exits 0.

## Deleting files

In replace mode, soru asks before deleting more than 10 files upstream. Without a terminal (CI, scripts, agents) it doesn't ask: it refuses with exit 1 (`delete-refused`) until you pass `-y`.

Up to 10 deletions go ahead without a question. When a folder's first push deletes files that weren't in the folder, the summary says so (`--json` lists them in `unseen_deletions`):

```console
$ soru push ./notes <username>/<repo>:docs
soru: fetching main from https://github.com/<username>/<repo>.git
soru: pushed 7e659c511f57 to main:docs (on top of 9241cbf79190)
  1 added, 2 deleted
  deleted 2 files that weren't in your folder (guide.md, index.md); --mode overlay keeps them
  https://github.com/<username>/<repo>/tree/main/docs
```

To add files to a path that already has some, use `--mode overlay`. Once a folder is tracked, a push deletes only what you deleted.

## What goes in

- `.gitignore` files inside your folder are honoured, and so is a `.soruignore` (files that stay local).
- The executable bit and symlinks are kept. A symlink is pushed as a link, never followed.
- Nested git repositories inside the folder are left out with a warning.
- The folder's `.gitattributes` apply (line endings, Git LFS). See [What gets committed](/docs/guides/fidelity/).

## When the branch moves

Every push is a compare-and-swap: it lands only if the branch is still where soru found it. If someone pushed in the meantime:

- **They changed another path:** soru rebuilds its commit on the new tip and tries again, up to 3 times.
- **They changed your path:** soru stops with exit code 3 and lists their changes. Nothing is pushed.

A tracked folder is checked again file by file instead, see [Track and sync](/docs/guides/sync/).
