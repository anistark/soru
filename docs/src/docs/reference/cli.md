---
title: "CLI"
description: "Every command and option."
section: reference
order: 1
---

## Global options

| Option | What it does |
|---|---|
| `--engine git\|native` | Which Git implementation to use (default `SORU_ENGINE`, else `git`). See [Engines](/guides/engines/) |
| `--json` | One JSON object on stdout instead of the summary, never a prompt. See [JSON output](/automation/json/) |
| `-h, --help` | Help for soru or a command |
| `-V, --version` | The version |

## soru push

```console
$ soru push [<dir>] [<target>] [options]
```

| Option | What it does |
|---|---|
| `<dir>` | The local folder (default the current folder) |
| `<target>` | `<remote>[@<branch>]:<path>` (default the folder's saved target) |
| `--mode replace\|overlay\|add` | How the folder combines with what's at the path (default `replace`) |
| `--dry-run` | Show what would change, push nothing |
| `-m, --message <msg>` | Commit message (default `soru: update <path>`) |
| `--author "Name <email>"` | Commit author (default your git identity) |
| `-y, --yes` | Don't ask before deleting more than 10 files |
| `--branch <name>` | Push to this branch, starting it from the target branch |
| `--pr` | Push to a branch (`--branch`, or `soru/<path>`) and open a pull request |
| `--sign`, `--no-sign` | Sign the commit or not (default git's `commit.gpgsign`) |
| `--signoff` | Add `Signed-off-by:` for you |
| `--co-author "Name <email>"` | Add `Co-authored-by:` (repeatable) |
| `-o, --push-option <opt>` | Push option for the server (repeatable) |

## soru pull

```console
$ soru pull [<target>] [<dir>] [--merge]
```

| Option | What it does |
|---|---|
| `<target>` | Where from (default the folder's saved target) |
| `<dir>` | Where to (default the path's last segment, or the current folder when it tracks the target) |
| `--merge` | Merge files changed on both sides (conflict markers for text, `.soru/theirs/` for binary) |

## soru status

```console
$ soru status [<dir>]
```

What a push would send, what a pull would bring, and what conflicts, for a folder with a saved target. Reads trees only.

## soru mcp

```console
$ soru mcp
```

Serves the push, pull and status tools over MCP on stdio. See [MCP server](/automation/mcp/).
