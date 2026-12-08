# soru

[![CI](https://github.com/anistark/soru/actions/workflows/ci.yml/badge.svg)](https://github.com/anistark/soru/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![MSRV](https://img.shields.io/badge/rust-1.85%2B-orange.svg)](https://www.rust-lang.org)
![Status: pre-alpha](https://img.shields.io/badge/status-pre--alpha-red.svg)

**Push a folder into any Git repo at an exact path, without cloning it.**

> *Soru* (剃): move so fast you vanish here and appear there.

```sh
soru push ./reports anistark/soru@main:data/reports
```

soru fetches the tip commit's trees (never the files), grafts your folder in at the path you name, and pushes a single commit on top. If someone else changed that path in the meantime, it stops and tells you. If they changed something else, it retries on the new tip. It never force-pushes.

> **Status: pre-alpha.** `soru push` isn't working yet. v0.1, the first release on crates.io, is in progress.

## Why

You have a folder (generated docs, a report, an agent's output, one package of a monorepo) and you want it at `some/path` in a repo you can push to. Today that means cloning the whole repo, copying the folder in, committing and pushing. For a big repo, or a CI job, or an agent in a throwaway sandbox, that's a lot of downloading for one folder.

## How it works

A Git commit is a tree of trees addressed by hash. To replace one folder you only need the trees on the path to it. Everything else is referenced by hash and never leaves the server.

## Usage

```
soru push <dir> <target> [-m <message>] [--mode replace|overlay|add] [--dry-run] [-y]
```

| Mode | What happens at the target path |
|---|---|
| `replace` (default) | Becomes exactly your folder, deletions included |
| `overlay` | Your files are added or overwritten; nothing is deleted |
| `add` | Fails if the path already exists |

## Target syntax

```
<remote>[@<branch>]:<path>
```

`anistark/soru:docs` · `anistark/soru@main:docs/api` · `git@github.com:o/r.git@release/1.x:site` · `https://gitlab.com/g/p@dev:data` · `ssh://git@host:2222/t/r.git:out`

`owner/repo` is shorthand for GitHub. Use `./path` or `file://` for local repositories. Without `@<branch>`, soru uses the remote's default branch.

## Limitations in v0.1

- Needs `git` on the machine
- No Git LFS, and no submodules inside the pushed folder
- The branch must accept direct pushes
- Downloads every tree of the tip commit, though no file contents

## License

[MIT](LICENSE)
