---
title: "Track and sync"
description: "Pull a folder down, keep it in sync, and resolve changes made on both sides."
section: guides
order: 2
home: true
---

## Tracked folders

Every successful push or pull writes a `.soru/` folder inside your folder: where it goes (`config.toml`) and what it last synced with (`state.toml`). It's never pushed. With it, soru can tell "you deleted this" from "someone else added this".

```console
$ soru pull anistark/soru:data/reports    # downloads just that folder into ./reports
$ cd reports
# ...edit, add, delete files...
$ soru status                             # to push, to pull, conflicts
$ soru push                               # sends your changes, keeps everyone else's
```

## How changes are decided

For each file, soru compares your copy, the copy at your last sync, and upstream's:

| You | Upstream | Push | Pull |
|---|---|---|---|
| changed | unchanged | sends yours | nothing |
| unchanged | changed | keeps theirs | takes theirs |
| changed | changed the same way | nothing | nothing |
| changed | changed differently | **conflict**, exit 3 | left alone, or merged with `--merge` |

A missing file counts as a change. In overlay mode, a file you deleted counts as unchanged.

## Pull

```console
$ soru pull [<target>] [<dir>] [--merge]
```

- **A first pull** goes into a new or empty folder (by default, the path's last segment). Only that folder's files are downloaded, in one batch.
- **A tracked folder** gets upstream's changes. Your local changes are kept.
- **You deleted it, they changed it:** theirs comes back. **You changed it, they deleted it:** yours is kept.
- Submodules aren't checked out.

## Status

```console
$ soru status
soru: this folder tracks main:data/reports on https://github.com/anistark/soru.git
  synced at 1dcc2abe268f, tip is 9e0b41c27d20
to push (1):
  M  data/reports/summary.md
to pull (1):
  A  data/reports/2026-12.csv
```

Status reads trees only: it never downloads file contents.

## Conflicts

When both sides changed a file, `soru push` stops with exit code 3. Bring their side in:

```console
$ soru pull --merge
```

- **Text files** are merged. Where edits overlap, the file gets conflict markers.
- **Binary files** keep your copy, and upstream's goes to `.soru/theirs/<path>`.
- soru won't push a file that still has conflict markers, or while a `.soru/theirs/` copy exists. Resolve, delete the copy, push.

`--merge` uses `git merge-file`, so it needs git even on the native engine.

## Files that stay local

A `.soruignore` file (`.gitignore` syntax, relative to the folder) lists files that are never pushed, never overwritten by a pull, and never deleted upstream.

## Pushing elsewhere

A tracked folder can still be pushed to a different target: that push runs untracked and leaves the folder's tracking alone. A pull with a different target than the saved one is refused (exit 2, `tracks-elsewhere`).
