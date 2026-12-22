---
name: soru
description: Put a local file or folder into a remote Git repository at an exact path, or download one folder from it, without cloning. Use when files need to land in (or come from) a repository that isn't checked out here, such as publishing a report, generated docs or build output to another repo, adding a file to a folder in a remote repo, fixing or editing a file in a remote repo given only its URL or owner/name, downloading one folder of a large repo, or opening a pull request with a folder's contents from CI or a sandbox. Works with GitHub, GitLab, Codeberg and any other Git host. Not for a repository that's already checked out.
license: MIT
compatibility: Needs the soru command (macOS or Linux) and access to the Git host.
---

# soru

`soru push` puts a local folder at a path in a remote repository as one commit, and `soru pull` downloads one folder. Neither clones the repository. A push is live at once: there is no local commit to review first.

## Is it the right tool?

Use soru when the repository **isn't checked out** and the work is **one folder**.

Use plain git instead when:

- the repository is already checked out here: commit and push there as usual
- the change touches several unrelated folders, or files at the repository's root
- the task needs history, tags, merges or a new repository

If `soru --version` fails, soru isn't installed: `cargo binstall soru`, `cargo install soru`, or a binary from https://github.com/anistark/soru/releases/latest. If installing software isn't yours to decide, ask, or use git.

## Targets

```
<remote>[@<branch>]:<path>
```

`owner/repo:docs` (GitHub, default branch) · `owner/repo@main:docs/api` · `https://gitlab.com/group/project@dev:data` · `git@github.com:owner/repo.git@main:docs` · `file:///srv/git/repo.git:out`

The path is always a folder, and the branch must exist.

## Pick the mode before you push

**The default mode, `replace`, makes the path match your folder. On a first push it deletes every file there that your folder doesn't have.**

| You want to | Use |
|---|---|
| Add or update files, keep the rest | `--mode overlay` |
| Make the path exactly this folder (a rebuilt site, say) | `--mode replace` (default) |
| Create a new path, fail if it's taken | `--mode add` |

If you don't know what's at the path, run it with `--dry-run` first: it lists each file as `A` (added), `M` (modified) or `D` (deleted) and pushes nothing. A `D` you didn't intend means you want `overlay`.

## Common jobs

Publish a folder:

```sh
soru push --mode overlay -m "docs: add the weekly report" ./out owner/repo@main:reports/weekly
```

Publish one file. soru takes folders, so put the file in one:

```sh
mkdir publish && cp report.md publish/     # a new folder, with nothing else in it
soru push --mode overlay -m "docs: add report" ./publish owner/repo@main:reports
```

Fix or edit files that are already in the repository, even a single one. Pull the folder they're in:

```sh
soru pull owner/repo@main:docs ./docs     # only that folder; ./docs must be new or empty
# edit files in ./docs
soru push -m "docs: fix the install steps" ./docs
```

A folder that was pulled or pushed remembers its target (in `.soru/`, which is never pushed). From then on `soru push ./docs` sends only your changes, deletions included, and keeps everyone else's.

Ask for a review instead of pushing to the branch:

```sh
soru push --pr --mode overlay -m "docs: add report" ./out owner/repo@main:reports
```

`--pr` needs the host's CLI, logged in (`gh`, `glab` or `tea`). `--branch <name>` pushes to a branch without opening a pull request. Prefer one of these when nobody asked for a push straight to the main branch.

## When it fails

Add `--json` for one object on stdout: `ok`, then `status`, `commit` and `changes`, or `error` with a stable `code` and a `hint`. Every error says what to do next, so read the hint first.

| `error.code` | Do this |
|---|---|
| `conflict`, `unmerged` | Someone changed the same files. In a folder that was pulled or pushed: `soru pull --merge <dir>`, edit out any conflict markers so both sides' intent survives, then push again. In any other folder: pull the path into a new folder, make the change there, push that |
| `unresolved` | Conflict markers are left, or a copy in `.soru/theirs/`: decide, clean up, push again |
| `delete-refused` | The push would delete more than 10 files. Look at the dry run. Pass `-y` only if those deletions are what was asked for; otherwise use `--mode overlay` |
| `protected-branch` | Run the same command with `--pr` |
| `auth` | No login, or it can't write there. Set `SORU_TOKEN` (or `GH_TOKEN`, `GITLAB_TOKEN`) and add `--engine native`, or use an SSH address. Don't ask for a token in chat |
| `path-exists` | `--mode add` found something there: check it, then choose `overlay` or `replace` |
| `git-missing` | Add `--engine native`: it needs no git |

For anything unclear, `soru doctor <target>` checks the whole setup and changes nothing.

Never work around a conflict by deleting `.soru/`, pushing with `--mode replace`, or force-pushing with git: that overwrites someone's work.

## After a push

Report the commit and link soru prints, and any deletions. `nothing to push` with exit 0 is success: the path already matches.
