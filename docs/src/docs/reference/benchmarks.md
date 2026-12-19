---
title: "Benchmarks"
description: "What soru downloads, against a shallow clone, by engine and path depth."
section: reference
order: 7
---

## Against a shallow clone

`torvalds/linux` at `master` (97,399 files in 6,336 folders), GitHub over HTTPS, on a home network. soru runs `push --dry-run` to a new path: the fetch, folder hash and plan (the push itself adds only the new objects).

| Method | Time | Downloaded | Disk with checkout |
|---|---|---|---|
| `soru push --dry-run` (git engine) | 3.0 to 3.5 s | 3.3 MB | none |
| `git clone --depth=1` | 139 s | 301 MB | 2.1 GB |
| `git clone --depth=1 --filter=blob:none --no-checkout` | about 3 s | 3.3 MB | none |

## By engine and path depth

Same repository, `push --dry-run` of a one-file folder. Bytes are the packs received.

| Path | Depth | git engine | native engine |
|---|---|---|---|
| `soru-bench` (new) | 1 | 3,070 KB | **2.6 KB** |
| `drivers/soru-bench` | 2 | 3,068 KB | **6.4 KB** |
| `drivers/gpu/soru-bench` | 3 | 3,068 KB | **6.8 KB** |
| `drivers/gpu/drm/soru-bench` | 4 | 3,070 KB | **11.7 KB** |
| `drivers/gpu/drm/i915/soru-bench` | 5 | 3,070 KB | **16.2 KB** |
| `drivers/gpu/drm/i915/display/soru-bench` | 6 | 3,069 KB | **25.0 KB** |
| `drivers/gpu/drm/i915/display` (existing, replaced) | 5 | 3,070 KB | **34.0 KB** |

## Down one of the deepest paths

Linux's deepest folders are 10 levels down. The same measurement along one of them, with soru 0.9.1, a new folder at each level of `drivers/gpu/drm/amd/display/dc/dml2_0/dml21/src`:

| Depth | Path | git engine | native engine |
|---|---|---|---|
| 1 | `soru-bench` | 3,069 KB | **2.6 KB** |
| 2 | `drivers/soru-bench` | 3,068 KB | **6.4 KB** |
| 3 | `drivers/gpu/soru-bench` | 3,068 KB | **6.7 KB** |
| 4 | `drivers/gpu/drm/soru-bench` | 3,068 KB | **11.6 KB** |
| 5 | `drivers/gpu/drm/amd/soru-bench` | 3,068 KB | **11.9 KB** |
| 6 | `…/amd/display/soru-bench` | 3,068 KB | **12.1 KB** |
| 7 | `…/amd/display/dc/soru-bench` | 3,069 KB | **14.3 KB** |
| 8 | `…/display/dc/dml2_0/soru-bench` | 3,070 KB | **14.9 KB** |
| 9 | `…/dc/dml2_0/dml21/soru-bench` | 3,068 KB | **15.0 KB** |
| 10 | `…/dml2_0/dml21/src/soru-bench` | 3,069 KB | **15.3 KB** |

Depth 10 here costs less than depth 6 through `i915/display` above: those two folders have long listings. What the native engine downloads is the listings on the way, so it depends on how many folders the path goes through and how long each one's listing is, not on depth alone.

For scale, on soru's own small repository the native engine downloads 0.8 KB at depth 2. Linux has about 1,500 times as many folders, and the native engine downloads 8 times as much: the size of the trees on the path, not of the repository.

## Time

The native engine makes one round trip per path level, so on a fast network it was about a second slower than the git engine at depth 6 (3.6 s against 2.1 s), for a hundredth of the bytes. On a slow link, or a monorepo whose tree set is hundreds of megabytes, the bytes dominate.
