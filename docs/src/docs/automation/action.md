---
title: "GitHub Action"
description: "Publish a folder from a workflow in one step, with the result as step outputs."
section: automation
order: 2
home: true
---

## Usage

{% raw %}
```yaml
- uses: actions/checkout@v4
- run: make docs
- uses: anistark/soru@v0.6.0
  with:
    folder: site
    target: anistark/docs@main:soru
    message: "docs: publish soru"
    token: ${{ secrets.DOCS_TOKEN }}
```
{% endraw %}

The action installs soru with `cargo install` (cached between runs) and runs `soru --json push`. The step fails with soru's exit code, and the outputs say what happened.

## Inputs

| Input | Default | What it does |
|---|---|---|
| `folder` | (required) | The local folder |
| `target` | (required) | `<remote>[@<branch>]:<path>` |
| `message` | `soru: update <path>` | Commit message |
| `mode` | `replace` | `replace`, `overlay` or `add` |
| `yes` | `false` | Allow deleting more than 10 files |
| `branch` | | Push to this branch instead |
| `pr` | `false` | Push to a branch and open a pull request (needs `pull-requests: write`) |
| `dry-run` | `false` | Report, push nothing |
| `engine` | `native` | `native` (uses `token`) or `git` (the runner's git and its credentials) |
| `token` | `github.token` | For HTTPS pushes and pull requests |
| `author` | the github-actions bot | Commit author and committer |
| `version` | `latest` | soru version from crates.io |
| `skip-install` | `false` | Use the soru already on `PATH` |

## Outputs

| Output | What it holds |
|---|---|
| `ok` | `true` when the push (and pull request) worked |
| `status` | `pushed`, `up-to-date` or `dry-run` |
| `commit` | The new commit's id |
| `pull-request-url` | The pull request's link, with `pr` |
| `error-code` | The [error code](/reference/errors/) on failure |
| `result` | The full JSON result |

## Tokens and permissions

- **The default `github.token`** can push to the workflow's own repository (give the job `contents: write`).
- **Another repository** needs a token that can write to it: a fine-grained personal access token or a GitHub App token, in `token`.
- The action defaults to the native engine because the checkout action's credentials live only in the checked-out repository's config, which soru never sees.

## Branch on the result

{% raw %}
```yaml
- id: publish
  uses: anistark/soru@v0.6.0
  continue-on-error: true
  with:
    folder: reports
    target: me/data@main:reports
- if: steps.publish.outputs.error-code == 'protected-branch'
  uses: anistark/soru@v0.6.0
  with:
    folder: reports
    target: me/data@main:reports
    pr: true
```
{% endraw %}

Linux and macOS runners.
