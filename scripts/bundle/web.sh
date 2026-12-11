#!/usr/bin/env bash
# Task in a browser, as the site serves it: `dx bundle --platform web --release`
# (apps/task/Dioxus.toml: base_path "app", so everything is under /app/), then
# the archive the infra site unpacks into /app/. `just web-bundle [TAG]`.
#
#   dist/task-web-<TAG>.tar.gz   index.html at the top, the hashed files under
#                                assets/ (the .wasm among them), a .br and a .gz
#                                beside every file. No config.json: the site
#                                writes /app/config.json beside index.html.
#   dist/SHA256SUMS              one line, for that archive
#
# TAG defaults to `dev`. Prints the archive's path last.
set -euo pipefail
# shellcheck source=lib.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
enter_dev_shell "$@"

tag="${1:-dev}"
dx="$(find_dx)"
# dx refuses a wasm-bindgen that is not the lockfile's.
locked="$(grep -A1 '^name = "wasm-bindgen"$' "$ROOT/Cargo.lock" | sed -n 's/^version = "\(.*\)"$/\1/p' | head -1)"
have="$(wasm-bindgen --version | awk '{print $2}')"
[ "$locked" = "$have" ] || { echo "wasm-bindgen $have on PATH, Cargo.lock has $locked: devenv.nix's fleet.dioxus.wasmBindgen" >&2; exit 1; }

cd "$ROOT/apps/task"
"$dx" bundle --platform web --release --package task --bin task-app --no-default-features --features web
public="$ROOT/target/dx/task-app/release/web/public"

[ -s "$public/index.html" ] || { echo "no index.html in $public" >&2; exit 1; }
find "$public/assets" -maxdepth 1 -name '*.wasm' -print -quit | grep -q . || { echo "no .wasm under assets/" >&2; exit 1; }

# A brotli and a gzip copy beside every file, the same bytes the server sends
# as they are (made afresh, so none is stale or missing).
find "$public" -type f \( -name '*.br' -o -name '*.gz' \) -delete
while IFS= read -r file; do
    brotli --best --force --keep "$file"
    gzip --best --force --keep --no-name "$file"
done < <(find "$public" -type f)

dist="$ROOT/dist"
archive="task-web-$tag.tar.gz"
mkdir -p "$dist"
rm -f "$dist/$archive" "$dist/SHA256SUMS"
# The members are at the archive's top (index.html, assets/...), no directory.
(cd "$public" && find . -mindepth 1 -maxdepth 1 -printf '%P\n' | sort | tar --owner=0 --group=0 --numeric-owner -czf "$dist/$archive" -T -)
(cd "$dist" && sha256sum "$archive" > SHA256SUMS)
echo "$dist/$archive"
