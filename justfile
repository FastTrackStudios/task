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

# The app's stylesheet: Tailwind over every screen's classes, from the kit's one input. Checked in (apps/task/assets/tailwind.css) so `dx build` needs no Tailwind; run this after adding a class
css:
    tailwindcss -i features/ui/kit/kit/assets/tailwind.css -o apps/task/assets/tailwind.css --minify

# Task for iPhone: `just bundle-ios sim` (simulator), `device` (for TestFlight's signing). On a Mac with Xcode
bundle-ios mode="sim":
    scripts/bundle/ios.sh {{mode}}

# The web release as the site serves it: `dist/task-web-TAG.tar.gz` (built for /app/, index.html at the top, hashed files under assets/, a .br and .gz beside each) and `dist/SHA256SUMS`. `just web-bundle v26.12.1`
web-bundle tag="dev":
    scripts/bundle/web.sh {{tag}}

# The always-on peer as the infra site installs it: `dist/task-peer-TAG-x86_64-unknown-linux-gnu.tar.gz` (the stripped binary, the settings example, the unit) and its `.sha256` line. `just peer-bundle v26.12.3`
peer-bundle tag="dev":
    scripts/bundle/peer.sh {{tag}}

# Task in a browser: `dx build` (or `bundle`) of the `web` feature. dx needs the wasm-bindgen-cli the lockfile names (0.2.130 today)
web:
    cd apps/task && dx build --platform web --package task --bin task-app --no-default-features --features web
