#!/usr/bin/env bash
# The always-on peer, as the infra site installs it: `cargo build --release
# --locked -p task-peer`, then one archive. `just peer-bundle [TAG]`.
#
#   dist/task-peer-<TAG>-x86_64-unknown-linux-gnu.tar.gz
#       one folder, task-peer-<TAG>-x86_64-unknown-linux-gnu/, holding `task-peer`
#       (stripped), and the settings example and the unit it is run by
#       (deploy/), for whoever reads the archive
#   dist/task-peer-<TAG>-x86_64-unknown-linux-gnu.tar.gz.sha256
#       one line, `<hex>  <archive>`: not SHA256SUMS, which the web bundle's
#       job writes to the same Release
#
# The binary is linked against the build host's glibc (the devenv's); infra
# relinks it against its own (packages/task-peer-release). TAG defaults to
# `dev`. Prints the archive's path last.
set -euo pipefail
# shellcheck source=lib.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
enter_dev_shell "$@"

tag="${1:-dev}"
triple="x86_64-unknown-linux-gnu"
[ "$(uname -s)-$(uname -m)" = "Linux-x86_64" ] || { echo "the peer's release is built on x86_64 Linux" >&2; exit 1; }

cd "$ROOT"
cargo build --release --locked -p task-peer
bin="$(cargo metadata --format-version 1 --no-deps | jq -r .target_directory)/release/task-peer"
[ -x "$bin" ] || { echo "no $bin" >&2; exit 1; }

name="task-peer-$tag-$triple"
dist="$ROOT/dist"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/$name" "$dist"
install -m 0755 "$bin" "$stage/$name/task-peer"
strip "$stage/$name/task-peer"
install -m 0644 "$ROOT/deploy/config.example.toml" "$ROOT/deploy/task-peer.service" "$stage/$name/"

# The binary must start: it prints its usage and exits 0.
OTEL_SDK_DISABLED=true "$stage/$name/task-peer" help >/dev/null

archive="$name.tar.gz"
rm -f "$dist/$archive" "$dist/$archive.sha256"
tar --owner=0 --group=0 --numeric-owner --sort=name -czf "$dist/$archive" -C "$stage" "$name"
(cd "$dist" && sha256sum "$archive" > "$archive.sha256")
echo "$dist/$archive"
