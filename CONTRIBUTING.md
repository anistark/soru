# Contributing to soru

Thanks for helping. Bug reports, fixes and ideas are all welcome.

## Before you start

For anything bigger than a small fix, open an issue first so we can agree on the approach. soru has a few rules no change may break:

- Never force-push.
- Never overwrite an upstream change to the target path that soru hasn't seen. When unsure, stop with exit code 3.
- Never download file contents outside the pushed folder.
- One linear commit on top of the branch tip, no merge commits.

## Setup

You need Rust 1.95 or newer, git 2.34 or newer, and [`just`](https://github.com/casey/just).

```sh
just check     # what CI runs: format check, clippy with warnings as errors, tests
just test      # tests only; pass a filter, e.g. `just test conflict`
just format    # format the code
just soru push ./some-dir owner/repo@main:some/path   # soru from source, like the installed command
```

`just --list` shows every command.

## Docs

The documentation site lives in `docs/` (Eleventy, Tailwind and TypeScript, with pnpm). Pages are Markdown in `docs/src/docs/<section>/`. Run `just docs` for a live preview on http://localhost:8080, or `just docs-build` for what the Pages workflow builds. A change in behaviour updates the docs page that describes it in the same pull request.

## Tests

- Unit tests live next to the code. End-to-end tests of the binary are in `tests/cli.rs`.
- Tests that run git must be hermetic: no global or system config, a fixed identity. The helpers in `tests/common/mod.rs` do this; use them.
- Test remotes are bare repositories reached over `file://` with `uploadpack.allowFilter` on, so they behave like a real host.

To run the push scenarios against a real host, point them at a throwaway repository you can push to. They work on a fresh `soru-test/…` branch and delete it at the end:

```sh
SORU_TEST_REMOTE=git@github.com:you/throwaway.git cargo test real_host -- --ignored
```

## Pull requests

- `just check` passes.
- User-facing changes go in `CHANGELOG.md` under `[Unreleased]`.
- Error messages say what went wrong and what to do next.
- Keep dependencies few; explain any new one in the pull request.

## Labels

- **Type:** `bug`, `enhancement`, `documentation`, `performance`, `security`, `breaking change`, `accessibility`, `question`, `dependencies`
- **Area:** `area: cli`, `area: push`, `area: engine`, `area: automation`, `area: ci`, `area: tests`
- **Where it happens:** `host: github`, `host: gitlab`, `host: codeberg`, `host: self-hosted`, `platform: windows`
- **Status:** `needs triage` (new issues start here), `needs info`, `needs decision`, `blocked`
- **Want to help?** Look for `good first issue` and `help wanted`.

## Supported Rust versions

soru builds on Rust 1.95 and newer (CI checks it). Raising the minimum is done in a minor release and noted in the changelog.
