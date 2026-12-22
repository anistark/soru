# Changelog

All notable changes to soru are listed here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added
- An [agent skill](https://anistark.github.io/soru/docs/automation/skill/), `npx skills add anistark/soru`: it teaches coding agents when soru is the right tool, which mode to push with and what to do about each error.
- The default git engine works with just a token in the environment, as CI jobs and agents' sandboxes have: when git has no saved login for an HTTPS host, soru uses `SORU_TOKEN` or the host's own variable (`GH_TOKEN`, `GITLAB_TOKEN`, …), as the native engine does. Saved logins still come first. The token goes to that host only, never over plain `http://`, and git's credential helpers don't get to save it.
- When a folder's first push deletes files that weren't in the folder (replace mode, the default), the summary says so and names them, and `--json` and MCP list them in `unseen_deletions`. The MCP tools' descriptions now tell agents to use `overlay` for adding files to a path that already has some.

### Fixed
- A relative path as the remote (`soru push ./reports ./site.git@main:data/reports`) works on the default git engine too. It's taken from the folder you run soru in, as the native engine already did, and a tracked folder saves it as an absolute path, so later commands work from anywhere.

## [0.9.1] - 2026-12-15

soru can now update itself. Everything here only adds to what 0.9.0 froze.

### Added
- `soru self update` (or `soru self upgrade`) installs the newest release the way soru was installed: `cargo binstall` or `cargo install --locked` in cargo's bin folder, otherwise this machine's release archive, checked against its sha256 and tried before it replaces the old soru. `--check` only says whether a newer release is out. A failure leaves the old soru in place, with the new error code `update-failed`.

### Changed
- The update notice after `soru --version`, and `soru doctor`, now say to run `soru self update`.
- `soru --version` in a terminal shows the pixel wordmark with the version, like the top of `soru --help`. Piped or captured, it's still the one `soru <version>` line.

## [0.9.0] - 2026-12-10

The release candidate for 1.0. From this release on, the commands, flags, `--json` output, error codes and the other parts on the stability page only grow. 1.0 follows after four weeks with no breaking change needed.

### Added
- A [stability](https://anistark.github.io/soru/docs/reference/stability/) page: what's frozen from 0.9 on (commands, flags, environment variables, exit and error codes, `--json` fields, MCP tools, the Action's inputs and outputs, the files in `.soru/`), what isn't (text for people, the Rust library), and upgrading from 0.x: tracked folders need nothing.

### Changed
- A usage error under `--json` has `command` like every other object (the command named in the arguments, or `null`), and its hint names that command's help (`run soru push --help`).

### Fixed
- The GitHub Action's `yes` input is quoted, so YAML parsers that read a bare `yes` as `true` see the input's name.

## [0.8.0] - 2026-12-09

0.7.0 wasn't published: its hardening work ships here, together with 0.8's.

### Security
- A pull no longer writes `.git/…` entries that a repository supplies (the native engine did, and git would act on such a folder), or upstream's `.soru/…` over soru's own record. Such paths, and `..`, are left alone in every direction, with a warning.
- A password in the remote's address (`https://you:token@host/…`) is no longer shown in progress lines, errors, summaries or `--json`, and the copy saved in `.soru/config.toml` is readable only by you.
- The temporary folder is always new and readable only by you. On a shared `/tmp` it used to be readable by others, and one prepared in advance would have been used.

### Fixed
- `--json`, the MCP server and the library could stop and wait for a login on the terminal: with the git engine, a host that wanted one made git ask for a username. They now fail with the code `auth` instead. The command in a terminal still lets git ask, as git does.
- Pushing to a path that runs through a file upstream (`notes/x` where `notes` is a file) deleted that file. It's refused now, with exit 3 and the new error code `path-blocked`.
- The git engine stops instead of silently deleting entries it can't hold (`.git/…` or `..` inside the path upstream). The native engine keeps them.

### Changed
- Every error now ends with a `hint:` saying what to do next. A git that has no saved login, an SSH key the host didn't take and a repository that isn't there each get their own.
- A folder that doesn't exist and a file given where a folder belongs are told apart (`... doesn't exist`, `... is a file, not a folder`). The code is still `not-a-folder`.
- `soru --help` (and bare `soru`) opens with a pixel wordmark and colours its headings, commands and flags on a terminal, and ends with a link to the docs. Piped help stays plain, `NO_COLOR` turns the colours off, and `--version` is still one line.

### Added
- `soru doctor`: checks what a push depends on (git, who commits, the remote and branch, what's at the path, whether your login may push, the host's branch rules) and says what to do about anything that's off. It asks the host without pushing anything, and never stops to ask you for a login. Exit 1 and the new code `checks-failed` when a check fails, and `--json` gives the list.
- `soru completions <shell>` prints a completion script for bash, zsh, fish, elvish and powershell.
- `soru man` prints a man page (`soru man push` for a command's), and `soru man --dir <dir>` writes them all into a folder.
- Prebuilt binaries: from this release on, each release on GitHub has archives for macOS and Linux (Apple silicon, Intel, ARM64) with the binary, completions and man pages. `cargo binstall soru` installs from them.
- A [security and testing](https://anistark.github.io/soru/docs/reference/security/) page: what soru refuses to do with someone else's repository, how it treats secrets, and how it's tested (every transport, random cases, failures on purpose, hostile repositories).
- The site has a landing page, and a web terminal at [/cli/](https://anistark.github.io/soru/cli/): click a command together from its arguments and options, and see what each one means and what soru prints. The docs moved under `/docs/`.
- `soru --version` in a terminal says when a newer release is on crates.io, with the command to update. It gives up after two seconds and stays quiet offline. Piped, it prints only the version line. `SORU_NO_UPDATE_CHECK=1` turns it off.

## [0.6.0] - 2026-12-09

### Added
- `--json`: one JSON object on stdout per command (the result, or the error), and never a prompt.
- Stable error codes (`conflict`, `protected-branch`, `delete-refused`, ...) next to the exit codes, in `--json`, MCP and the library. The README lists them all.
- `soru mcp`: an MCP server with `soru_push`, `soru_pull` and `soru_status` tools, for AI agents. Works with clients on the current (2026-07-28) and older protocol versions.
- A GitHub Action in this repository (`uses: anistark/soru@v0.6.0`): push a folder from a workflow, with the result as step outputs.
- A documentation site: [anistark.github.io/soru](https://anistark.github.io/soru/).
- soru is now a library too: `soru::push`, `soru::pull` and `soru::status`, with the command as a thin layer over them.

### Changed
- Releases are tagged on GitHub (`v0.6.0` onwards).

## [0.5.0] - 2026-12-09

### Added
- Git LFS without git-lfs: files your folder's `.gitattributes` mark `filter=lfs` are committed as pointers (byte for byte as git-lfs writes them), and their content is uploaded to the LFS store first, over HTTPS or SSH. `soru pull` downloads them. Both engines.
- soru notes when `.gitattributes` files above the folder exist, since only the folder's own rules apply.

### Changed
- The native engine now applies the folder's `.gitattributes` (`text`, `eol`, `binary`, filter drivers) and `core.autocrlf` like git does, when pushing and when pulling.
- A pull applies the folder's `.gitattributes` to every file it writes, even when the `.gitattributes` file itself didn't change.
- SHA-256 repositories are refused with a clear message instead of a confusing fetch error.

### Fixed
- A replace-mode push no longer deletes submodules inside the target path, and a tracked folder no longer keeps reporting submodules as "to pull".
- `soru pull` no longer writes or deletes through a symlinked folder inside the folder (which could change files outside it).
- On a case-insensitive file system (macOS and Windows by default), files whose names differ only in case (`notes.txt` and `NOTES.txt`) were pulled over each other, and the next push deleted one upstream. soru now leaves them alone, with a warning.

## [0.4.0] - 2026-12-09

### Added
- `--engine native` (or `SORU_ENGINE=native`): a Git implementation built into soru, so `push`, `pull` and `status` work on a machine without git. It downloads only the folder listings on the way to the target path: 25 KB instead of 3 MB, six folders deep in the Linux kernel. The git engine stays the default for now.
- With the native engine, HTTPS credentials come from `SORU_TOKEN`, the host's token variable (`GH_TOKEN`/`GITHUB_TOKEN`, `GITLAB_TOKEN`/`CI_JOB_TOKEN`, `FORGEJO_TOKEN`/`GITEA_TOKEN`), or the `gh`/`glab` login. SSH remotes use your `ssh` setup.

### Changed
- Building soru needs Rust 1.95 or newer (was 1.85), for gitoxide.

## [0.3.0] - 2026-12-08

### Added
- `--pr` pushes to a `soru/<path>` branch and opens a pull request (GitHub, GitLab, Gitea/Forgejo) through `gh`, `glab` or `tea`. Re-running updates the same branch and pull request.
- `--branch <name>` pushes to another branch, starting it from the target branch when it doesn't exist yet. In a tracked folder, a reviewer's changes on that branch are kept.
- Commits are signed when git's `commit.gpgsign` says so (GPG or SSH), and `--sign` / `--no-sign` override it.
- `--signoff` and `--co-author "Name <email>"` add `Signed-off-by:` and `Co-authored-by:` trailers.
- `-o, --push-option` passes push options to the server.
- `SORU_FORGE` tells soru what a self-hosted host runs.

### Changed
- When the host refuses a push to a protected branch, soru says so and prints the same command with `--pr`.

## [0.2.0] - 2026-12-08

### Added
- `soru pull <target> [dir]` downloads just one folder of a repository, without cloning it (one batched download of that folder's files).
- Folders are now tracked: every pull and push records, in `<dir>/.soru/`, where the folder goes and what it last synced with. Inside a tracked folder, a bare `soru push`, `soru pull` or `soru status` is enough.
- Pushing a tracked folder sends only your changes since the last sync and keeps everyone else's: a file someone else added or changed is no longer overwritten or deleted.
- `soru status` shows what a push would send, what a pull would bring and what conflicts, from tree listings only.
- `soru pull --merge` merges files changed on both sides: text with conflict markers where edits overlap, binary files by putting upstream's copy in `.soru/theirs/`. soru won't push a file until its conflict is resolved.
- `.soruignore` lists files that stay local: never pushed, never overwritten by a pull.
- `soru push` with no arguments pushes the current folder; a single argument can be the folder or the target.

### Changed
- A push to a tracked folder that conflicts now reports it file by file, and retries file by file when the branch moves.
- Pushing a tracked folder to a different target works as before and leaves the folder's tracking alone.
- `.soru/` is never pushed, even from untracked folders.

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
