---
title: "MCP server"
description: "Let an AI agent push, pull and check a folder in one tool call."
section: automation
order: 4
---

## soru mcp

`soru mcp` serves three [Model Context Protocol](https://modelcontextprotocol.io) tools over stdio:

| Tool | What it does |
|---|---|
| `soru_push` | Push a folder: the same options as `soru push` (`dir`, `target`, `mode`, `message`, `dry_run`, `yes`, `branch`, `pr`, ...) |
| `soru_pull` | Pull a folder, or update a tracked one (`target`, `dir`, `merge`) |
| `soru_status` | What a push would send and a pull would bring (`dir`) |

Every tool takes an optional `engine` (`git` or `native`).

## Add it to your agent

With Claude Code:

```console
$ claude mcp add soru -- soru mcp
```

Any client that runs stdio servers takes the same command, for example in a JSON config:

```json
{
  "mcpServers": {
    "soru": { "command": "soru", "args": ["mcp"] }
  }
}
```

Paths in tool calls are relative to the server's working directory.

## How results look

- A result has a short summary as text and the same JSON as [`--json`](/docs/automation/json/) as structured content.
- A failure is a tool error (`isError: true`) with the error's stable [code](/docs/reference/errors/), so the agent can tell a conflict from a missing token.
- Tools never ask questions: a push that would delete more than 10 files needs `yes: true`.
- A first push that deletes files the folder never had lists them in `unseen_deletions`. To add files to a path that already has some, pass `mode: "overlay"`.

## Protocol versions

soru speaks the current protocol (2026-07-28: `server/discover`, the version in each request's `_meta`) and the older ones that start with `initialize` (2025-11-25 and before), so new and old clients both work.

## Credentials

The server runs with the environment it was started in: git's credentials for the git engine, then a token variable such as `GH_TOKEN`; token variables or your `gh` / `glab` login for the native engine. See [Engines](/docs/guides/engines/#credentials-on-the-git-engine).
