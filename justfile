set shell := ["bash", "-cu"]
set positional-arguments

# List recipes
default:
    @just --list

# Build the release binary into target/release/soru
build:
    cargo build --release

# Run soru from source, exactly like the installed command: `just soru --help`, `just soru push …`
[no-exit-message]
soru *args:
    @cargo run -q -- "$@"

# Run the tests (pass a filter to run some, e.g. `just test target`)
test *args:
    cargo test {{args}}

# Run the end-to-end tests on the native engine (pass a filter to run some)
test-native *args:
    SORU_ENGINE=native cargo test --test cli --test sync --test review --test fidelity --test json --test mcp --test security --test failures --test hosts --test props {{args}}

# Serve the docs site with live reload on http://localhost:8080 (needs pnpm)
docs:
    cd docs && pnpm install && pnpm dev

# Build the docs site into docs/_site, as the Pages workflow does
docs-build:
    cd docs && pnpm install --frozen-lockfile && pnpm run check && pnpm run build

# Format the code
format:
    cargo fmt

# What CI runs: format check, clippy with warnings as errors, tests on both engines
check:
    cargo fmt --check
    cargo clippy --all-targets -- -D warnings
    cargo test
    just test-native

# Publish this version to crates.io from this machine, after the checks, then tag it (try `just publish --dry-run`)
[no-exit-message]
publish *args: check
    cargo publish --locked "$@"
    if [[ " $* " != *" --dry-run "* ]]; then just gh-tag; fi

# Tag this version (v<version> from Cargo.toml) and push the tag to GitHub
gh-tag:
    #!/usr/bin/env bash
    set -euo pipefail
    version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
    tag="v$version"
    if git rev-parse -q --verify "refs/tags/$tag" >/dev/null; then
        echo "$tag already exists"; exit 1
    fi
    if [ -n "$(git status --porcelain --untracked-files=no)" ]; then
        echo "commit your changes before tagging $tag"; exit 1
    fi
    git tag -a "$tag" -m "soru $version"
    git push origin "refs/tags/$tag"
    echo "tagged and pushed $tag"
