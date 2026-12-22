---
title: "Stability"
description: "What soru promises to keep working from 0.9 on: commands, flags, JSON, codes and the files in .soru/."
section: reference
order: 1
nav: stability
---

## The promise

From 0.9.0 on, the parts below are frozen. Scripts, CI jobs and agents that use them keep working on every later 0.9 and 1.x release. Adding is fine (a new flag, a new JSON field, a new error code), but nothing listed here is renamed, removed or changed in meaning before a 2.0. 1.0 follows after four weeks of 0.9 with no breaking change needed.

The tests in `tests/contract.rs` hold soru to this list. A change that breaks one of them can't be released as a 0.9 or 1.x.

## What's frozen

### Commands and flags

- **The commands:** `push`, `pull`, `status`, `doctor`, `mcp`, `completions`, `man` and `self update` (also `self upgrade`).
- **Their arguments, in their order:** `push [DIR] [TARGET]`, `pull [TARGET] [DIR]`, `status [DIR]`, `doctor [TARGET]`, `completions <SHELL>`, `man [COMMAND]`. A new argument can only come after these.
- **Every flag, with its short form:** see the [web terminal](/cli/) for the full list. The values of `--engine` (`git`, `native`) and `--mode` (`replace`, `overlay`, `add`) are frozen too.
- **The [target syntax](/docs/reference/targets/):** `<remote>[@<branch>]:<path>`, and `owner/repo` as GitHub shorthand.
- **The [environment variables](/docs/reference/environment/)** soru reads, except `SORU_SCRATCH_DIR`, which is for debugging.

### Exit codes and error codes

The five [exit codes](/docs/reference/errors/) (`0` to `4`) and every error code keep their name and their exit code. New codes may be added, so a script should treat a code it doesn't know by its exit code.

### JSON

The fields below, with their types, are frozen for `--json` and for the MCP tools' results. New fields may appear, so a script should ignore fields it doesn't know.

| Output | Fields |
|---|---|
| Every object | `ok` (bool), `command` (string, or null when no command was given) |
| `push` | `status` (`pushed`, `up-to-date`, `dry-run`), `remote`, `branch`, `path`, `base`, `commit` (when pushed), `changes`, `to_pull`, `replaces`, `into`, `branch_exists`, `unseen_deletions`, `pull_request` (with `--pr`) |
| `pull` | `remote`, `branch`, `path`, `dir`, `tip`, `fresh`, `changes`, `merged`, `conflicts`, `unmerged`, `kept`, `restored`, `skipped`, `to_push` (a count) |
| `status` | `remote`, `branch`, `path`, `dir`, `tip`, `base`, `to_push`, `to_pull`, `conflicts`, `unresolved` |
| `doctor` | `version`, `engine`, `remote`, `branch`, `path`, `dir`, `checks` |
| A change | `kind` (`added`, `modified`, `deleted`), `path` |
| A pull request | `noun`, `from`, `into`, `state` (`opened`, `already-open`, `would-open`, `not-needed`, `failed`), `url` (when there is one) |
| A check | `name`, `status` (`ok`, `warning`, `failed`, `note`), `found`, `details`, `hint` |
| A failure | `ok: false`, `command`, `error`: `code`, `exit`, `message`, `details`, `hint` |

The names of `soru doctor`'s checks are frozen as well: `soru`, `git`, `engine`, `identity`, `signing`, `folder`, `credentials`, `remote`, `branch`, `filters`, `path`, `push-access`, `protection` and `pull-requests`.

### The MCP tools and the GitHub Action

- **MCP:** the tools `soru_push`, `soru_pull` and `soru_status`, and their arguments. No argument that's optional today becomes required.
- **The Action:** its inputs (`folder`, `target`, `message`, `mode`, `yes`, `branch`, `pr`, `dry-run`, `engine`, `token`, `author`, `version`, `skip-install`) and outputs (`ok`, `status`, `commit`, `pull-request-url`, `error-code`, `result`).

### The files in .soru/

`config.toml` (`remote`, `branch`, `path`) and `state.toml` (format version 1). A later soru reads every folder an earlier one tracked.

## What isn't

These can change in any release, so don't parse them:

- **The text soru prints for people:** summaries, progress lines, warnings, error messages and hints, and the layout of `--help`. Use `--json` and the error codes instead.
- **The library** (`soru::push` and the rest, used from Rust). It works and is documented, but it can change in any minor release. Pin an exact version if you use it.
- **The temporary repository** soru works in, and what `SORU_SCRATCH_DIR` leaves behind.
- **What gets downloaded, and how.** soru keeps finding ways to fetch less.

## Upgrading from 0.x

**Tracked folders:** nothing to do. `state.toml` has been format version 1 since tracking arrived in 0.2.0, and the one addition since, a `branches` table for review branches in 0.3.0, is optional. A folder tracked by any 0.x release works with 0.9 as it is, and its record is kept up to date from the next push or pull.

**Going back:** a soru older than the folder's record still reads it, as long as the format version is the same (it ignores what it doesn't know). If a later release ever needs a format version 2, an older soru stops with the error code `state` and says to update, instead of guessing.

**Scripts:** two changes since 0.6.0 touch what a script might check.

- A usage error under `--json` now has `command` like every other object (the command named in the arguments, or null), and its hint names that command's help.
- `soru doctor` and the code `checks-failed` are new in 0.8.0, and `path-blocked` came with the 0.7 work. Both are additions.
- `soru self update` and the code `update-failed` are new in 0.9.1. Both are additions.

Nothing else a script could rely on has changed since 0.6.0, when `--json` arrived.
