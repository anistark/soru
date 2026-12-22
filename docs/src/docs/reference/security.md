---
title: "Security and testing"
description: "What soru refuses to do with someone else's repository, how it treats secrets, and how it's tested."
section: reference
order: 6
nav: security
---

A repository is someone else's data, and a folder may be yours alone. This page says what soru guards on both sides, and how those guards are tested.

## Names a repository can't use against you

A tree in a repository can name anything, including things no honest repository holds. soru leaves these paths alone on every side: a pull never writes them, a push never sends or deletes them, and `status` doesn't count them. It warns each time.

| Path | Why it's left alone |
|---|---|
| `.git/…`, at any depth | git acts on a `.git` folder: its config can run commands. Every spelling counts (`.GIT`, `.git ` with a trailing space or dot, with invisible characters, `GIT~1`), as git's own protections do |
| `..`, `.`, an empty name | They would leave the folder |
| `.soru/…` at the top | It's soru's own record of the folder: where it pushes to, and what it last saw |

```console
$ soru pull someone/repo:docs
soru: fetching main from https://github.com/someone/repo.git
soru: warning: left alone, because writing them wouldn't be safe: .git/config (it's inside a .git folder, which git would act on)
soru: pulled 12 files from main:docs (7e659c511f57) into docs
```

If the path upstream already holds such entries and you push there, the native engine builds the new tree around them, so they stay exactly as they were. The git engine can't hold names that git itself refuses, so it stops and says so, where it could only have pushed by deleting them:

```console
$ soru push ./docs someone/repo:docs
soru: fetching main from https://github.com/someone/repo.git
soru: warning: left alone, because writing them wouldn't be safe: .git/config (it's inside a .git folder, which git would act on)
soru: main:docs holds names git refuses to handle, so the git engine can't push there without deleting them: .git/config
hint: push with --engine native, which keeps them as they are
```

A pull also never writes through a symbolic link ([exit code](/docs/reference/errors/) `symlink`), and a push never makes a path by deleting a file that's in the way (`path-blocked`).

## Secrets

- **A password in the remote's address** (`https://you:token@host/owner/repo.git`) is used, and never shown: not in progress lines, errors, summaries or `--json`. The address appears as `https://you@host/owner/repo.git`.
- **The saved copy** of such an address, in `.soru/config.toml`, is readable only by you. A token variable or git's credential helper keeps it out of files altogether: see [credentials](/docs/guides/engines/#credentials-on-the-native-engine).
- **The native engine never sends a token over plain `http://`.** It stops instead (`insecure-http`).
- **On the git engine,** a token variable is used only when git has no login for the host. It's given to git for that one host, never in a command line, and never to your credential helpers to save.
- **`.soru/` is never pushed,** and it ignores itself in any git repository the folder sits in.

## The temporary folder

Every run works in a temporary folder that holds your folder's files as git objects. soru makes it new each time (it never uses one that already exists, which someone else could have prepared), readable only by you, and removes it at the end. `SORU_SCRATCH_DIR` is the one exception: a folder you name is yours to protect.

## How it's tested

Every push and pull scenario runs on both engines. Beyond the ordinary tests:

- **Every way in.** The same round trip (push, push again, pull someone else's change, be stopped by a conflict) runs over a local path, smart HTTP, the git protocol and SSH on every change. A weekly workflow is set up to run the push scenarios against a real SSH server and against real hosts (GitHub, GitLab, Codeberg and Bitbucket), each once its test repository is configured.
- **Random cases.** Property tests push random folders to random paths in random repositories and check that only the path changed. They check that the three-way decision never sends over an upstream change or takes over a local one, and that the target parser answers every input.
- **Things going wrong on purpose.** The connection drops before a push lands, and after it landed but before soru hears back. A login stops working between the fetch and the push. A server's hook says no. Each time the exit code is honest, nothing is half done, and running soru again puts things right.
- **Hostile repositories.** Trees with the names above are built by hand (git refuses to make them) and pulled, pushed to and checked.
- **Against real git.** The commit soru makes is compared with the one git and git-lfs make in a clone: see [repo fidelity](/docs/guides/fidelity/).

If you find a way around any of this, please report it privately through [GitHub's security advisories](https://github.com/anistark/soru/security/advisories/new).
