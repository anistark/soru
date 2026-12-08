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
    SORU_ENGINE=native cargo test --test cli --test sync --test review --test fidelity {{args}}

# Format the code
format:
    cargo fmt

# What CI runs: format check, clippy with warnings as errors, tests on both engines
check:
    cargo fmt --check
    cargo clippy --all-targets -- -D warnings
    cargo test
    just test-native

# Publish this version to crates.io from this machine, after the checks (try `just publish --dry-run`)
[no-exit-message]
publish *args: check
    cargo publish --locked "$@"
