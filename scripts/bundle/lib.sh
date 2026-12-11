# What the bundle scripts share (sourced, not run).
#
# The app builds are `dx bundle`, configured in apps/task/Dioxus.toml; these
# scripts only add what dx doesn't do. dx is dioxus-cli 0.8.0-alpha.3, the
# version of the dioxus the workspace locks: $DX if set, else `dx` on PATH
# when it is that version.

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
DX_VERSION="0.8.0-alpha.3"

# Re-run the calling script inside the checkout's dev shell (Rust, kache),
# unless it already is.
enter_dev_shell() {
    if [ "${DEVENV_ROOT:-}" != "$ROOT" ]; then
        command -v devenv >/dev/null || { echo "no devenv on this host" >&2; exit 1; }
        exec devenv --quiet shell -- bash "$0" "$@"
    fi
}

# The dx to bundle with, on stdout.
find_dx() {
    local candidate
    for candidate in "${DX:-}" "$(command -v dx || true)"; do
        [ -n "$candidate" ] && [ -x "$candidate" ] || continue
        if "$candidate" --version 2>/dev/null | grep -q "^dioxus $DX_VERSION"; then
            echo "$candidate"
            return 0
        fi
    done
    echo "no dioxus-cli $DX_VERSION: set DX to one" >&2
    return 1
}

# [workspace.package] version, as the app shows it.
app_version() {
    if [ -n "${VERSION:-}" ]; then echo "$VERSION"
    else awk '/^\[workspace.package\]/{p=1;next} /^\[/{p=0} p && /^version *=/{gsub(/[" ]/,"",$0); sub(/version=/,"",$0); print; exit}' "$ROOT/Cargo.toml"
    fi
}
