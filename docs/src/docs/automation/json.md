---
title: "JSON output"
description: "One JSON object per command, with a stable error code, for scripts and CI."
section: automation
order: 1
---

## --json

`--json` works with `push`, `pull`, `status` and `doctor`. soru prints one JSON object on stdout, for success and failure alike, and never asks a question. That includes git's: a host that wants a login you haven't saved gives the code `auth` instead of a username prompt. Progress stays on stderr.

```console
$ soru --json push ./site anistark/soru@main:docs
{"ok":true,"command":"push","status":"pushed","commit":"1dcc2abe268f…","remote":"https://github.com/anistark/soru.git","branch":"main","path":"docs","base":"ebb101e4c75e…","changes":[{"kind":"added","path":"index.html"}],"to_pull":[],"replaces":null,"into":null,"branch_exists":true,"unseen_deletions":[]}
```

## Push

| Field | What it holds |
|---|---|
| `ok` | `true` when everything worked |
| `command` | `push` |
| `status` | `pushed`, `up-to-date` or `dry-run` |
| `commit` | The new commit, when one was pushed |
| `remote`, `branch`, `path` | Where it went (`branch` is the review branch with `--branch` / `--pr`) |
| `base` | The tip the change sits on |
| `changes` | `[{"kind": "added" \| "modified" \| "deleted", "path"}]`, relative to `path` |
| `to_pull` | Upstream changes a tracked folder doesn't have yet |
| `unseen_deletions` | Files deleted (or that would be) only because an untracked folder doesn't have them, relative to `path`. Worth checking after a first push |
| `into` | With `--branch`: the target branch |
| `pull_request` | With `--pr`: `{"noun", "from", "into", "state", "url"}`, `state` being `opened`, `already-open`, `would-open`, `not-needed` or `failed` |

## Pull and status

`soru --json pull` gives `dir`, `tip`, `fresh`, `changes`, `merged`, `conflicts`, `unmerged` (`[{"path", "how"}]`), `kept`, `restored`, `skipped` and `to_push`. `soru --json status` gives `tip`, `base`, `to_push`, `to_pull`, `conflicts` and `unresolved`.

## Doctor

`soru --json doctor` gives `version`, `engine`, `remote`, `branch`, `path`, `dir` and `checks`: `[{"name", "status", "found", "details", "hint"}]`, with `status` being `ok`, `warning`, `failed` or `note`. A failed check makes it `ok: false` with the code `checks-failed` and exit 1. See [doctor](/docs/guides/doctor/).

## Self update

`soru --json self update` gives `status` (`newest`, `available` with `--check`, or `updated`), `current` (the version that ran), `latest` (the newest release), `how` (`cargo-binstall`, `cargo-install` or `release-archive`) and `path` (the soru it replaces). cargo's own output goes to stderr, so stdout stays the one object. See [updating](/docs/start/install/#updating).

## Failures

```json
{"ok":false,"command":"push","error":{"code":"conflict","exit":3,"message":"conflict: docs changed on main since ebb101e4c75e (now 9e0b41c27d20), so nothing was pushed","details":["M  docs/index.html"],"hint":"bring those changes into your folder, then push again"}}
```

`error.code` is stable, so scripts can branch on it: see [Exit and error codes](/docs/reference/errors/). When the main work succeeded but something after it didn't (a pull request that couldn't be opened, files a pull left in conflict), the object has both the report and the `error`, with `ok: false`.

## In a script

```bash
result=$(soru --json push ./out me/reports:weekly)
case $(jq -r '.error.code // .status' <<<"$result") in
  pushed|up-to-date) echo "done" ;;
  conflict) echo "someone changed the report: pull first" ;;
  protected-branch) soru push --pr ./out me/reports:weekly ;;
  *) echo "$result" >&2; exit 1 ;;
esac
```
