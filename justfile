# Task (the rewrite): every command you need. Run `just` to list them.
# The devenv shell (direnv, or `devenv shell`) gives the toolchain, mold and kache.

default:
    @just --list --unsorted

# Every test (seconds once built)
test:
    cargo test --workspace

# Clippy for every target, warnings as errors, and the crate layout rules
check:
    cargo clippy --workspace --all-targets -- -D warnings
    cargo xtask layout

# Formatting, as CI checks it
fmt:
    cargo fmt --all -- --check

# What CI runs, in its order
ci: fmt check test

# Add a crate: `just new contract tempo project/tempo`, `just new impl task-document inbox/tasks`
new kind name feature="":
    cargo xtask new {{kind}} {{name}} {{feature}}

# How many crates recompile when each crate is edited, widest first
rebuilds:
    cargo xtask layout --rebuilds
