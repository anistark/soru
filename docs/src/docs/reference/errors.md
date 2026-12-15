---
title: "Exit and error codes"
description: "What each exit code and stable error code means."
section: reference
order: 3
---

## Exit codes

| Exit | Meaning |
|---|---|
| `0` | Done, or nothing to do |
| `1` | Error: network, git missing, a refused deletion, a pull request that couldn't be opened, anything unexpected |
| `2` | Usage: bad arguments, target or folder |
| `3` | Conflict: changed on both sides, the path exists in `add` mode, or a pull left files to resolve |
| `4` | The host refused: auth, permissions, protected branch, a server hook |

## Error codes

`--json`, the [MCP server](/docs/automation/mcp/) and the [library](/docs/automation/library/) also give a finer code. Codes are stable: new ones may be added, existing ones keep their name and exit code.

### Exit 1

| Code | Meaning |
|---|---|
| `error` | Anything without a more specific code |
| `network` | The remote couldn't be reached, or answered unexpectedly |
| `git-missing` | git isn't installed or is too old (the git engine, `--merge` and `--sign`) |
| `identity` | No committer identity (`user.name` / `user.email`) |
| `missing-branch` | The branch doesn't exist, or the remote has no default branch |
| `missing-path` | The path doesn't exist on the branch (pull) |
| `path-not-folder` | The path is a file or submodule upstream (pull) |
| `gave-up` | The branch kept moving: soru gave up after 3 retries |
| `cancelled` | You answered no at a prompt |
| `delete-refused` | A replace would delete more than 10 files and nobody confirmed (pass `-y`) |
| `empty-folder` | Nothing to push: the folder, or the result, would be empty |
| `state` | `.soru/` can't be read, or is from a newer soru |
| `sign-failed` | Signing the commit failed |
| `pr-failed` | Pushed, but the pull request couldn't be opened |
| `lfs` | A Git LFS transfer failed (nothing was pushed) |
| `symlink` | A pull would write through a symlink |
| `sha256-unsupported` | The repository uses SHA-256 object ids |
| `unsupported-server` | The server lacks something the native engine needs (protocol v2) |
| `checks-failed` | [`soru doctor`](/docs/guides/doctor/) found something a push would fail on |
| `update-failed` | [`soru self update`](/docs/start/install/#updating) couldn't replace soru: no release build for this machine (yet), a download that didn't match its checksum, a folder it can't write, or cargo failed. The old soru is still there |

### Exit 2

| Code | Meaning |
|---|---|
| `usage` | Bad arguments |
| `invalid-target` | The target doesn't parse |
| `no-target` | No target given, and none saved for the folder |
| `not-a-folder` | The local folder doesn't exist or isn't a folder |
| `not-empty` | A first pull into a folder that isn't empty |
| `tracks-elsewhere` | The folder tracks a different target than the one given (pull) |
| `unknown-forge` | `--pr` on a host soru can't identify (set `SORU_FORGE`) |
| `insecure-http` | A token would have to go over plain `http://` |

### Exit 3

| Code | Meaning |
|---|---|
| `conflict` | Changed on both sides, nothing was pushed |
| `unresolved` | Conflicts from your last pull are still unresolved |
| `unmerged` | A pull left files changed on both sides alone (run `soru pull --merge`) |
| `path-exists` | The path already exists (`--mode add`) |
| `path-blocked` | A folder on the way to the path is a file upstream: the path can't be made without deleting it |

### Exit 4

| Code | Meaning |
|---|---|
| `refused` | The host refused the push |
| `auth` | The host refused the credentials, or there were none |
| `protected-branch` | The branch is protected: push with `--pr` instead |

## Every error says what to do next

An error is one line saying what happened, the lines git or the host sent back, and a `hint:` line with the next step. In `--json` those are `message`, `details` and `hint`.

```console
$ soru push ./site anistark/docs@main:README.md/site
soru: fetching main from https://github.com/anistark/docs.git
soru: README.md is a file upstream, so README.md/site can't be made without deleting it
hint: push to a path that doesn't go through README.md, or remove README.md upstream first
```

When the reason isn't clear from one error, [`soru doctor`](/docs/guides/doctor/) checks the whole setup and lists everything that's in the way.
