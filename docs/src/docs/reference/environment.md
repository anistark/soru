---
title: "Environment variables"
description: "Everything soru reads from the environment."
section: reference
order: 4
---

## soru's own

| Variable | What it does |
|---|---|
| `SORU_ENGINE` | `git` or `native`, when `--engine` isn't given |
| `SORU_DEFAULT_HOST` | The host `owner/repo` expands to (default `github.com`) |
| `SORU_FORGE` | `github`, `gitlab` or `forgejo`, for `--pr` and web links when the host name doesn't say |
| `SORU_TOKEN` | An HTTPS token, for both engines and the LFS store |
| `SORU_NO_UPDATE_CHECK` | Set to `1` to stop `soru --version` checking crates.io for a newer release |
| `SORU_SCRATCH_DIR` | Keep the temporary repository in this folder and don't delete it (debugging) |

## Host tokens

Tried after `SORU_TOKEN`, by host:

| Host | Variables |
|---|---|
| GitHub | `GH_TOKEN`, `GITHUB_TOKEN` (GitHub Enterprise: `GH_ENTERPRISE_TOKEN`, `GITHUB_ENTERPRISE_TOKEN`) |
| GitLab | `GITLAB_TOKEN`, `CI_JOB_TOKEN` |
| Gitea, Forgejo | `FORGEJO_TOKEN`, `GITEA_TOKEN` |

The native engine then tries the login of `gh` or `glab`, if installed. The git engine uses these variables only when git has no saved login for the host: see [Engines](/docs/guides/engines/#credentials-on-the-git-engine).

## git's

Both engines honour git's identity and config variables: `GIT_AUTHOR_NAME`, `GIT_AUTHOR_EMAIL`, `GIT_COMMITTER_NAME`, `GIT_COMMITTER_EMAIL`, `GIT_AUTHOR_DATE`, `GIT_COMMITTER_DATE`, `GIT_CONFIG_GLOBAL`, `GIT_CONFIG_NOSYSTEM` and `GIT_CONFIG_COUNT` / `GIT_CONFIG_KEY_n` / `GIT_CONFIG_VALUE_n`.
