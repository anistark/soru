---
title: "Agent skill"
description: "Teach a coding agent when to use soru, and how to do it safely."
section: automation
order: 3
---

## What it is

An [Agent Skill](https://agentskills.io) is a short file of instructions that a coding agent loads when a task calls for it. soru's is [`skills/soru/SKILL.md`](https://github.com/anistark/soru/blob/main/skills/soru/SKILL.md). It tells the agent:

- when soru fits (one folder, a repository that isn't checked out) and when plain git is the better tool
- which mode to use, so adding a file never deletes the others
- what to do for each [error code](/docs/reference/errors/), conflicts above all

## Install it

With the [`skills`](https://github.com/vercel-labs/skills) command, for Claude Code, Codex, Cursor and other agents:

```console
$ npx skills add anistark/soru
```

Add `-g` to install it for all your projects. Or copy the file yourself, for example for Claude Code:

```console
$ mkdir -p ~/.claude/skills/soru
$ curl -fsSL https://raw.githubusercontent.com/anistark/soru/main/skills/soru/SKILL.md -o ~/.claude/skills/soru/SKILL.md
```

The skill uses the `soru` command, so [install soru](/docs/start/install/) too.

## Skill or MCP server?

An agent that can run commands needs only the skill. For one that can't, or that you'd rather limit to soru's own tools, use the [MCP server](/docs/automation/mcp/).
