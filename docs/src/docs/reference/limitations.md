---
title: "Limitations"
description: "What soru doesn't do yet."
section: reference
order: 8
---

- **Windows** isn't supported yet ([issue #2](https://github.com/anistark/soru/issues/2)). soru is built and tested on Linux and macOS.
- **SHA-256 repositories** aren't supported yet ([issue #1](https://github.com/anistark/soru/issues/1)).
- **Only the folder's own `.gitattributes`** apply: LFS and line-ending rules at the repository root don't.
- **Submodules** are kept, but never checked out.
- **The target branch must exist.** Use `--branch` or `--pr` to start a new one from it.
- **The git engine can't push around names git refuses** (`.git/…` or `..` inside the path upstream). It stops, and the native engine does it: see [security](/docs/reference/security/).
- **The git engine needs git** on the machine. The native engine needs it only for `pull --merge`, signing and `file://` remotes.
- **On the native engine,** git credential helpers and `insteadOf` URL rewrites don't apply.
