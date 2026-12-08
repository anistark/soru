# Changelog

All notable changes to soru are listed here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.1.0] - 2026-12-08

First release.

### Added
- `soru push <dir> <remote>[@<branch>]:<path>` pushes a folder into a repository at an exact path without cloning it: one commit on top of the branch tip, fast-forward only, never forced.
- Only the tip commit and its trees are downloaded, never file contents.
- Three modes: `replace` (default; the path becomes exactly the folder), `overlay` (add and overwrite, never delete) and `add` (only create the path).
- Race-safe: if the branch moved but the path didn't, soru retries on the new tip (up to 3 times); if the path changed upstream, it stops with exit code 3 and lists the changes.
- `--dry-run` lists the files that would be added, modified and deleted.
- Replace mode asks before deleting more than 10 files upstream; without a terminal it refuses unless `-y` is given.
- `-m` sets the commit message (default `soru: update <path>`); `--author "Name <email>"` sets the author.
- Without `@<branch>`, the remote's default branch is used.
- `owner/repo` is shorthand for GitHub; `SORU_DEFAULT_HOST` points it at another host.
- `.gitignore` files inside the folder are honoured, and the executable bit and symlinks are kept. Nested git repositories are left out with a warning. Folders with Git LFS files are refused.
- Servers that don't support filtered fetches still work: soru downloads one snapshot and says so.
- A summary of what changed, with a web link for GitHub, GitLab and Codeberg.
- Exit codes: 0 pushed or nothing to push, 1 error, 2 usage, 3 conflict, 4 refused by the host.
