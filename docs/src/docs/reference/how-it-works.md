---
title: "How it works"
description: "Trees, a scratch repository, one commit, and a compare-and-swap."
section: reference
order: 5
---

## Only the trees on the path

A Git commit points to a tree of trees, each addressed by its hash. To put a folder at `a/b/c`, you only need the trees for the root, `a` and `a/b`: everything else is referenced by hash and never leaves the server.

## A push, step by step

1. **Fetch.** soru works in a temporary bare repository. It fetches the tip of the branch without file contents: the git engine fetches every tree of the commit, the native engine only the trees on the path (one request per level).
2. **Hash.** Your folder becomes a tree, the way `git add` would store it: ignore rules, the executable bit, symlinks, `.gitattributes`, LFS pointers.
3. **Decide.** For a tracked folder, each file is compared three ways (yours, your last sync, upstream). For an untracked one, the mode decides.
4. **Commit.** One commit on top of the tip, with your tree grafted in at the path.
5. **Push.** The push is a compare-and-swap on the branch: it lands only if the branch is still at the commit soru built on. If it moved, soru checks whether your path changed and either retries or stops.

Git LFS objects are uploaded before step 5, so a pointer never reaches the branch without its content.

## Never losing work

- No force pushes, ever.
- A change upstream that soru hasn't seen is never overwritten: when unsure, it stops with exit code 3.
- No file contents outside your folder are downloaded.

## A pull

A first pull fetches the trees, then every file of the folder in one batch, and writes them into an empty folder. A tracked pull brings only upstream's changes and keeps yours. Both apply the folder's `.gitattributes` and download LFS files.
