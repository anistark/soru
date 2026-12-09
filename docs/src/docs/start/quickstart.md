---
title: "Quickstart"
description: "Push a folder, pull it back, and keep it in sync, in five minutes."
section: start
order: 2
---

## Push a folder

Pick a folder and a place for it: a repository, an optional branch, and a path inside it.

```console
$ soru push ./site anistark/docs@main:soru
soru: fetching main from https://github.com/anistark/docs.git
soru: pushed 1dcc2abe268f to main:soru (on top of ebb101e4c75e)
  2 added
  https://github.com/anistark/docs/tree/main/soru
```

The path `soru` in the repository now holds exactly your folder: one new commit on top of `main`, nothing else touched. `anistark/docs` is shorthand for `https://github.com/anistark/docs.git`. Any URL git understands works, see [Target syntax](/docs/reference/targets/).

## Look before you push

`soru doctor` checks the setup without touching anything: git, who commits, whether the repository answers and whether your login may push to it.

```console
$ soru doctor anistark/docs:soru
```

And a dry run shows what a push would change:

```console
$ soru push --dry-run ./site anistark/docs:soru
soru: dry run, nothing pushed. Pushing would change main:soru (tip 1dcc2abe268f):
  M  soru/index.html
  D  soru/old.html
  1 modified, 1 deleted
```

## Push again: the folder remembers

After its first push or pull, a folder remembers its target in a `.soru/` folder inside it (never pushed). From then on, inside it, a bare command is enough:

```console
$ cd site
$ soru status
$ soru push
```

## Pull one folder down

```console
$ soru pull anistark/docs:soru
soru: pulled 14 files from main:soru (1dcc2abe268f) into soru
```

Only that folder's files are downloaded. The folder is tracked too, so a later `soru pull` brings upstream's changes and keeps yours.

## Share a folder with other people

Two people (or a person and a CI job) can push to the same path. soru sends only your changes since your last sync and keeps everyone else's. If you both changed the same file, the push stops with exit code 3, and `soru pull --merge` brings their side in. See [Track and sync](/docs/guides/sync/).

## Next

- [Push](/docs/guides/push/): modes, messages, authors, deletions
- [doctor](/docs/guides/doctor/): what to run when something is off
- [Review flows](/docs/guides/review/): push to a branch and open a pull request
- [Automation](/docs/automation/json/): `--json`, the GitHub Action, the MCP server
