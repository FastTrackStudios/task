#!/usr/bin/env bash
# The Apple half of a Task release (.github/workflows/task-ios.yml): the
# version an upload carries, its build number, the tag guard, and the line it
# adds to the tag's GitHub Release. Ported from old Task's script of the same
# name; the rewrite has no scripts/release.sh, so the workspace version is read
# from Cargo.toml here.
#
#   scripts/apple-release.sh version        the marketing version (CFBundleShortVersionString):
#                                           the workspace version, checked to be one Apple takes
#   scripts/apple-release.sh build-number   the build number (CFBundleVersion) for an upload now
#   scripts/apple-release.sh check-build N  refuse a build number App Store Connect would reject
#   scripts/apple-release.sh tag-guard      the ref is a release tag, and it is the workspace version
#   scripts/apple-release.sh note APP VER BUILD
#                                           add "APP: VER (build BUILD), <run>" to the
#                                           tag's GitHub Release notes (CI, after an upload)
#
# MARKETING VERSION = the release tag's version = `[workspace.package] version`.
#
# BUILD NUMBER: the UTC unix time, in seconds, at which the workflow computed
# it. Global and ever-increasing across versions, so several uploads a day (and
# a rebuild of the same tag) just work, and above every build App Store Connect
# already holds (every Task upload so far, old and new, used `date +%s`).
# It fits in 32 bits until 2106.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

die() { echo "apple-release: $*" >&2; exit 1; }

# Digits and dots only (Apple), three fields, no zero padding (Cargo):
# 26.12.0 yes; 26.01.0, 26.12.0-rc.1, 26.12 no.
is_apple_version() { [[ "$1" =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]]; }

# The workspace version, as Cargo.toml's [workspace.package] has it.
workspace_version() {
    awk '/^\[workspace.package\]/{p=1;next} /^\[/{p=0} p && /^version *=/{gsub(/[" ]/,"",$0); sub(/version=/,"",$0); print; exit}' Cargo.toml
}

# 2026-01-01T00:00:00Z: every Task upload so far used unix seconds, so a build
# number at or below this floor can only be a mistake (a clock reset, or a
# counter from some other scheme).
BUILD_FLOOR=1767225600

cmd_version() {
    local v
    v="$(workspace_version)"
    [ -n "$v" ] || die "no [workspace.package] version in Cargo.toml"
    is_apple_version "$v" || die "workspace version '$v' is not an Apple marketing version (X.Y.Z, digits only, no leading zeros)"
    echo "$v"
}

cmd_build_number() {
    local n
    n="$(date -u +%s)"
    [ "$n" -gt "$BUILD_FLOOR" ] || die "clock says $n, below the last builds App Store Connect holds: fix the clock"
    echo "$n"
}

# Called by the build scripts on an explicit BUILD_NO override.
cmd_check_build() {
    local n="${1:?check-build needs a number}"
    [[ "$n" =~ ^[1-9][0-9]*$ ]] || die "BUILD_NO '$n' is not a positive integer"
    [ "$n" -gt "$BUILD_FLOOR" ] || die "BUILD_NO $n is below the unix-time builds already in App Store Connect; use scripts/apple-release.sh build-number"
}

# An upload comes only from a release tag, and the tag is the workspace version.
cmd_tag_guard() {
    local v
    v="$(cmd_version)"
    case "${GITHUB_REF:-}" in
        refs/tags/v*) [ "${GITHUB_REF#refs/tags/}" = "v$v" ] || die "tag ${GITHUB_REF#refs/tags/} but the workspace version is $v" ;;
        *) die "an upload comes only from a release tag (ref is '${GITHUB_REF:-none}')" ;;
    esac
    echo "apple-release: tag ${GITHUB_REF#refs/tags/} is the workspace version"
}

# One line per app per upload in the tag's Release. `gh release edit` replaces
# the whole body: write, wait, re-read, and write again if the line was lost to
# a concurrent writer.
cmd_note() {
    local app="${1:?note APP VERSION BUILD}" ver="${2:?}" build="${3:?}"
    local tag repo run line body tries waited=0 wait="${NOTE_WAIT:-600}"
    case "${GITHUB_REF:-}" in
        refs/tags/v*) tag="${GITHUB_REF#refs/tags/}" ;;
        *) die "note runs on a v* tag (ref is '${GITHUB_REF:-none}')" ;;
    esac
    repo="${GITHUB_REPOSITORY:-FastTrackStudios/task}"
    run="${GITHUB_SERVER_URL:-https://github.com}/$repo/actions/runs/${GITHUB_RUN_ID:-0}"
    line="- $app: $ver (build $build), $run"

    until gh release view "$tag" --repo "$repo" >/dev/null 2>&1; do
        if [ "$waited" -ge "$wait" ]; then
            echo "::warning::no GitHub Release $tag after ${wait}s; add this line to its notes by hand: $line"
            [ -z "${GITHUB_STEP_SUMMARY:-}" ] || echo "Release $tag missing; its line: \`$line\`" >> "$GITHUB_STEP_SUMMARY"
            return 0
        fi
        sleep 60; waited=$((waited + 60))
    done

    for tries in 1 2 3; do
        body="$(gh release view "$tag" --repo "$repo" --json body -q .body)"
        if grep -qxF -- "$line" <<<"$body"; then
            echo "apple-release: $tag notes carry: $line"
            return 0
        fi
        grep -qx '### Apple builds' <<<"$body" || body+=$'\n\n### Apple builds'
        printf '%s\n%s\n' "$body" "$line" > "${RUNNER_TEMP:-/tmp}/apple-note.md"
        gh release edit "$tag" --repo "$repo" --notes-file "${RUNNER_TEMP:-/tmp}/apple-note.md" >/dev/null
        sleep $((${NOTE_SETTLE:-5} + RANDOM % 10 + tries))
    done
    body="$(gh release view "$tag" --repo "$repo" --json body -q .body)"
    grep -qxF -- "$line" <<<"$body" || die "could not keep '$line' in the $tag notes"
    echo "apple-release: $tag notes carry: $line"
}

case "${1:-}" in
    version) shift; cmd_version ;;
    build-number) shift; cmd_build_number ;;
    check-build) shift; cmd_check_build "$@" ;;
    tag-guard) shift; cmd_tag_guard ;;
    note) shift; cmd_note "$@" ;;
    *) echo "usage: scripts/apple-release.sh version | build-number | check-build N | tag-guard | note APP VERSION BUILD" >&2; exit 2 ;;
esac
