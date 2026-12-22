---
title: "When something is off: doctor"
description: "soru doctor checks everything a push depends on, and says what to do about what it finds."
section: guides
order: 6
---

## What it's for

`soru doctor` looks at everything a push depends on and prints one line per check. Run it before the first push to a new repository, when a push fails and the reason isn't clear, or in a CI job that should stop early with a useful message.

It only reads and asks. Nothing is committed, pushed or written to your folder, so it's safe to run anywhere. It never stops to ask you for a login either: it checks the one you have saved, and a missing one is a failed check with the way to set it up.

```console
$ soru doctor anistark/site@main:docs
soru: asking https://github.com/anistark/site.git
soru: checked https://github.com/anistark/site.git@main:docs
  ok    soru           {{ site.version }}, the newest release
  ok    git            2.47.1
  ok    engine         git (the default)
  ok    identity       commits as Ani <ani@example.com>
  ok    remote         the remote answers, and its default branch is main
  ok    branch         main is at 9241cbf79190
  ok    filters        the host sends folder listings without file contents
  ok    path           docs is a folder on main
  ok    push access    the host lets this login push
  ok    protection     no rule found against pushing to main
  ok    pull requests  gh is ready, so --pr works here
  nothing stands in the way of a push
```

## What to give it

| You run | It checks |
|---|---|
| `soru doctor <remote>[@<branch>]:<path>` | This machine and that target. Nothing has to exist on your side yet |
| `soru doctor` in a tracked folder | This machine, the folder's `.soru/` record and its saved target |
| `soru doctor <dir>` | The same, for a tracked folder somewhere else |
| `soru doctor` anywhere else | This machine only: soru, git, the engine and who commits |

`--engine native` checks the built-in engine instead of your git, with the login it would use.

## The checks

| Check | What it tells you |
|---|---|
| `soru` | This version, and whether a newer release is out (skipped with `SORU_NO_UPDATE_CHECK=1`) |
| `git` | The git on your `PATH`. The git engine needs 2.34 or newer. The native engine only needs it for `pull --merge`, `--sign` and `file://` remotes |
| `engine` | Which engine runs, and whether that came from `--engine`, `SORU_ENGINE` or the default |
| `identity` | Who the commit will say you are (`user.name` and `user.email`) |
| `signing` | Shown when `commit.gpgsign` is on, because commits will then be signed |
| `folder` | For a tracked folder: its saved target, the commit it last synced at, and files still in conflict from a pull |
| `credentials` | Native engine over HTTPS: where the token comes from (a variable's name, or `gh` / `glab`), never the token itself. On the git engine, only when a token variable is set: git uses it when it has no saved login |
| `remote` | That the repository answers, and its default branch |
| `branch` | That the branch exists, and where it is |
| `filters` | Whether the host sends folder listings without file contents. If it doesn't, soru still works and each run downloads one snapshot |
| `path` | What's at the path: a folder, nothing yet (a push creates it), or a file a push would replace. A path that runs through a file is a failure |
| `push access` | Whether the host lets this login push. soru opens the same conversation a push opens and leaves before sending anything |
| `protection` | What the host's API says about the branch's rules, asked through `gh` or `glab` |
| `pull requests` | Whether the host's CLI is installed and logged in, which `--pr` needs |

## Reading a line

- **`ok`** is fine.
- **`warn`** means soru works, and there's something you'd want to know first: a protected branch, a host that ignores filters, a file at the path that a push would replace.
- **`fail`** means a push would fail. The lines under it are what git or the host said, and the hint is what to do.
- **`note`** isn't a problem: something couldn't be checked from here, or an extra such as `--pr` isn't set up.

```console
$ soru doctor anistark/site@main:docs
soru: asking https://github.com/anistark/site.git
soru: checked https://github.com/anistark/site.git@main:docs
  ok    soru           {{ site.version }}, the newest release
  ok    git            2.47.1
  ok    engine         git (the default)
  ok    identity       commits as Ani <ani@example.com>
  ok    remote         the remote answers, and its default branch is main
  ok    branch         main is at 9241cbf79190
  ok    filters        the host sends folder listings without file contents
  ok    path           docs is a folder on main
  fail  push access    https://github.com/anistark/site.git refused to let soru push
                       fatal: could not read Username for 'https://github.com': Device not configured
                       hint: git has no saved login for this host and couldn't ask for one: set up a credential helper (for GitHub, `gh auth setup-git`), use the SSH address, or use --engine native, which reads SORU_TOKEN and the gh or glab login itself
  ok    protection     no rule found against pushing to main
  ok    pull requests  gh is ready, so --pr works here
  1 check failed
soru: 1 check failed
hint: fix what the failed lines say, then run `soru doctor` again
```

Checks that depend on a failed one are left out instead of guessed at. If the remote doesn't answer, there are no lines about the branch or the path.

## Exit code and JSON

doctor exits `0` when no check failed (warnings and notes included), and `1` when one did.

`soru --json doctor` prints one object: `version`, `engine`, `remote`, `branch`, `path`, `dir` and `checks`, each check being `{"name", "status", "found", "details", "hint"}`. `status` is `ok`, `warning`, `failed` or `note`, and the names are the ones in the table above with a hyphen for the space (`push-access`, `pull-requests`). A failed check gives `"ok": false` and the [error code](/docs/reference/errors/) `checks-failed`.

```bash
soru --json doctor me/reports@main:weekly | jq -r '.checks[] | select(.status == "failed") | "\(.name): \(.found)"'
```

## What it can't see

- **A rule that only fires on a real push.** A server hook, or a branch rule the host's API doesn't show, refuses the push itself. That comes back as exit 4 with the host's own message.
- **Branch rules without the host's CLI.** `protection` needs `gh` or `glab`, installed and logged in. Forgejo and Gitea aren't asked.
- **What changes later.** A token can expire and a branch can be protected a minute after the check.
