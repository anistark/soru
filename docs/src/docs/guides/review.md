---
title: "Review flows"
description: "Push to a branch, open a pull request, sign commits, add trailers."
section: guides
order: 3
home: true
---

## Open a pull request

For branches you can't push to directly, or changes someone should review:

```console
$ soru push --pr ./reports anistark/soru:data/reports
soru: soru/data/reports doesn't exist yet; starting it from main
soru: pushed 39ab803e7a62 to soru/data/reports:data/reports (on top of 612a035f56bc)
  on branch soru/data/reports, for main
  1 modified
  opened a pull request: https://github.com/anistark/soru/pull/12
```

This pushes to a `soru/<path>` branch, started from the target branch, and opens a pull request into the target branch. Running it again pushes on top of the same branch and finds the request already open.

- Pull requests are opened with the host's own CLI: [`gh`](https://cli.github.com) for GitHub, [`glab`](https://gitlab.com/gitlab-org/cli) for GitLab, [`tea`](https://gitea.com/gitea/tea) for Gitea and Forgejo (Codeberg). It must be installed and logged in.
- For a self-hosted instance whose name doesn't say what it runs, set `SORU_FORGE=github`, `gitlab` or `forgejo`.
- If the push works but the request can't be opened, soru exits 1 (`pr-failed`) with a link to open it by hand.

## Push to a branch

`--branch <name>` picks the branch, with or without `--pr`. A new branch starts from the target branch. An existing one is pushed on top of.

In a tracked folder, a branch push compares with what this folder last pushed there, so a reviewer's fixup on the branch is kept. The folder's sync with the target branch doesn't change until the change lands there.

## Protected branches

If the host refuses a push because the branch is protected, soru exits 4 (`protected-branch`) and prints the same command with `--pr` added.

## Signing

Commits are signed when git's `commit.gpgsign` says so, with GPG or SSH (`gpg.format`). `--sign` and `--no-sign` override it. Signing uses `git commit-tree -S`, so it needs git even on the native engine.

## Trailers and push options

```console
$ soru push --signoff --co-author "Ada <ada@example.com>" ./notes me/team:notes
$ soru push -o merge_request.create ./out https://gitlab.com/g/p:out
```

- `--signoff` adds `Signed-off-by:` for you.
- `--co-author "Name <email>"` adds `Co-authored-by:` (repeatable).
- `-o, --push-option` passes options to the server, like GitLab's merge request options.
