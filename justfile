set shell := ["bash", "-cu"]

# List recipes
default:
    @just --list

# Build the binary
build:
    cargo build

# Run the CLI, e.g. `just run push ./dir owner/repo@main:path`
run *args:
    cargo run -q -- {{args}}

# Run the tests (pass a filter to run some, e.g. `just test target`)
test *args:
    cargo test {{args}}

# Format the code
format:
    cargo fmt

# What CI runs: format check, clippy with warnings as errors, tests
check:
    cargo fmt --check
    cargo clippy --all-targets -- -D warnings
    cargo test
