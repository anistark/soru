---
title: "What gets committed"
description: "Line endings, Git LFS, submodules, symlinks and case: the commit a careful clone would make."
section: guides
order: 5
home: true
---

soru commits what a careful clone, edit and commit would have. The test suite checks that literally: it builds the same change in a real clone with git and git-lfs, and compares the trees.

## .gitattributes

The `.gitattributes` files **inside your folder** apply: `text`, `eol`, `binary`, filter drivers, plus your `core.autocrlf`.

- A push stores files the way `git add` would (for example, CRLF becomes LF for `text` files).
- A pull writes files the way a checkout would (`eol=crlf` files get CRLF), even when only one file changed.

Rules in `.gitattributes` files **above** your folder (say, the repository root) aren't read, since that would mean downloading files outside the folder. soru notes when there are any:

```console
soru: note: soru applies only this folder's .gitattributes, not .gitattributes (LFS or line-ending rules there don't apply to it)
```

## Git LFS

No git-lfs needed. Files your folder's `.gitattributes` mark `filter=lfs` are committed as LFS pointers, byte for byte as git-lfs writes them, and their content goes to the LFS store first:

```console
$ cat .gitattributes
*.bin filter=lfs diff=lfs merge=lfs -text
$ soru push ./models me/ml:models
soru: uploading 1 file to Git LFS (293.0 KB)
soru: pushed 782c7cd7ecc9 to main:models (on top of 6b288bd48b3e)
```

- **Stores:** HTTPS through the LFS batch API, SSH through `git-lfs-authenticate`, and git-lfs's local layout for `file://` remotes.
- **If the upload fails, nothing is pushed:** a pointer never reaches the branch without its object.
- **A pull downloads** the real files, checked against their pointers. An LFS file changed on both sides is handled like a binary one.

## Submodules

Submodules inside the target path are kept exactly as upstream has them, even in replace mode. soru doesn't check them out.

## Symlinks

A symlink in your folder is pushed as a link, never followed. A pull never writes or deletes through a symlinked folder inside yours, so it can't change files outside it (exit 1, `symlink`).

## Names that differ only in case

`notes.txt` and `NOTES.txt` can't both exist on a case-insensitive file system (macOS and Windows by default). There, soru leaves them alone with a warning: not written by a pull, not pushed, never deleted upstream. Case-sensitive file systems are unaffected.

## SHA-256 repositories

Not supported yet: soru says so and stops (`sha256-unsupported`). Support is tracked in [issue #1](https://github.com/anistark/soru/issues/1).
