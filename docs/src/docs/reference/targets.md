---
title: "Target syntax"
description: "Where a folder goes, as one string."
section: reference
order: 2
---

## The shape

```
<remote>[@<branch>]:<path>
```

| Target | Means |
|---|---|
| `anistark/soru:docs` | `docs` on the default branch of `https://github.com/anistark/soru.git` |
| `anistark/soru@main:docs/api` | `docs/api` on `main` |
| `git@github.com:o/r.git@release/1.x:site` | SSH remote, a branch with a slash |
| `https://gitlab.com/g/p@dev:data` | Any HTTPS remote |
| `ssh://git@host:2222/t/r.git:out` | SSH with a port |
| `file:///srv/git/repo.git:out` | A repository on disk |
| `../repos/site.git@main:out` | A repository on disk, relative to where you run soru |

## Rules

- **The path** is everything after the **last** `:`, without surrounding `/`. It can't be empty or contain `.`, `..` or `.git` segments, backslashes or control characters.
- **The branch** starts at the first `@` whose text before it (without any `scheme://`) contains a `/`. So `git@` and `user@` are never mistaken for a branch, and branches can contain `/`. Without `@<branch>`, soru uses the remote's default branch.
- **`owner/repo`** (no scheme, user or host) means `https://<host>/owner/repo.git`, where `<host>` is `SORU_DEFAULT_HOST` (default `github.com`).
- **A forgotten path** (`git@github.com:owner/repo`) is reported as a missing path, not misread.
- **A relative path** as the remote (`./site.git`, `../repos/site.git`) is taken from the folder you run soru in, and a tracked folder saves it as an absolute path. A bare `name/repo` is the `owner/repo` shorthand, so start a local one with `./`.

## Saved targets

After a push or pull, a folder remembers its target in `.soru/config.toml`, so commands inside it can leave the target out. That file is meant to be edited if the repository moves.
