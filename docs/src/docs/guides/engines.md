---
title: "Engines"
description: "The system git, or the built-in engine that needs no git and downloads kilobytes."
section: guides
order: 4
---

## Two ways to talk to Git

soru does its Git work through one of two engines, picked with `--engine` or `SORU_ENGINE`:

- **`git`** (the default) runs the git on your `PATH` (2.34 or newer). It downloads the tip commit and every folder listing in it, but no file contents.
- **`native`** is built into soru, on [gitoxide](https://github.com/GitoxideLabs/gitoxide). Push, pull and status work on a machine without git, and it downloads only the folder listings on the way to your path.

```console
$ soru --engine native push ./reports anistark/soru:data/reports
$ export SORU_ENGINE=native     # or for every command
```

Both engines produce the same commits and the same `.soru/` state, so a folder can move between them.

## What gets downloaded

The native engine's download grows with how deep the path is, not with how big the repository is. Pushing into the Linux kernel (97,000 files):

| Path depth | 1 | 2 | 4 | 6 |
|---|---|---|---|---|
| `--engine git` | 3 MB | 3 MB | 3 MB | 3 MB |
| `--engine native` | 3 KB | 6 KB | 12 KB | 25 KB |

The native engine makes one round trip per level of the path, so on a fast network a deep path can take a second longer, for a hundredth of the bytes. See [Benchmarks](/docs/reference/benchmarks/).

## Credentials on the git engine

git's own logins come first: SSH keys and credential helpers. When git has none for an HTTPS host, soru uses a token variable: `SORU_TOKEN`, or the host's usual one from the list below. So a CI job or an agent's sandbox that only has `GH_TOKEN` needs no setup. If the host turns the token down, git asks for a login as usual, in a terminal. If you've set `GIT_ASKPASS`, git uses that instead of a token (with `--json` and over MCP nothing is asked, so the token is used).

The token goes only to the remote's own host, never over plain `http://`, and git's credential helpers aren't given it to save.

## Credentials on the native engine

HTTPS credentials are asked for only when the host wants them, in this order:

1. `SORU_TOKEN`
2. The host's usual variable: `GH_TOKEN` or `GITHUB_TOKEN` (GitHub), `GITLAB_TOKEN` or `CI_JOB_TOKEN` (GitLab), `FORGEJO_TOKEN` or `GITEA_TOKEN` (Gitea, Forgejo)
3. The login of `gh` or `glab`, if they're installed

soru never sends a token over plain `http://` (exit 2, `insecure-http`). SSH remotes use your `ssh` command, keys and agent. The same credentials reach the Git LFS store.

## What still needs git

- `soru pull --merge` (it uses `git merge-file`)
- Signed commits (`git commit-tree -S`)
- `file://` remotes (gitoxide runs `git-upload-pack` for them)

soru says so clearly when git is missing (`git-missing`).

## Not read from git's config

On the native engine, credential helpers and `url.<base>.insteadOf` rewrites don't apply. `core.autocrlf` and `.gitattributes` do.
