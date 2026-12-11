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

# Live sync through a real Drive node: starts Drive's isolated dev stack (its own folder and port, never the live Drive), runs the ignored test against it, and stops the stack. `just live-documents`
live-documents drive="/run/media/Development/fasttrackstudio/drive" root="/run/media/Development/task/dev-drive-documents" port="18110":
    #!/usr/bin/env bash
    set -euo pipefail
    export DRIVE_DEV_ROOT={{root}} DRIVE_DEV_PORT={{port}}
    trap '{{drive}}/scripts/dev.sh down' EXIT
    (cd {{drive}} && scripts/dev.sh up)
    cargo test -p drive-documents --test dev_stack -- --ignored --nocapture
