#!/bin/sh
# `xp.py release stamp` can only edit JSON manifests, so its commit carries the
# version into Cargo here. Both files change, or every --locked build fails.
set -eu
cd "$(git rev-parse --show-toplevel)"
. .githooks/hook-lib.sh

refuse() {
    printf 'refused: %s\n' "$*" >&2
    exit 1
}

git diff --cached --quiet -- CHANGELOG.md && exit 0

changelog=$(git show :CHANGELOG.md) || refuse "cannot read staged CHANGELOG.md"
heading=$(printf '%s\n' "$changelog" | sed -n '/^## /{p;q;}')
version=$(printf '%s\n' "$heading" | sed -nE 's/^## v?([0-9]+\.[0-9]+\.[0-9]+)([[:space:]].*)?$/\1/p')
[ -n "$version" ] || refuse "CHANGELOG.md's first heading '$heading' names no X.Y.Z"

for path in Cargo.toml Cargo.lock; do
    git diff --quiet -- "$path" || refuse "$path has unstaged edits; stage or stash them before retrying"
done

manifest=$(mktemp "${TMPDIR:-/tmp}/land2port-manifest.XXXXXX")
trap 'rm -f "$manifest"' EXIT
trap 'exit 1' HUP INT TERM
sed -E "/^\\[package\\]/,/^\\[/ s/^version = \".*\"\$/version = \"$version\"/" Cargo.toml > "$manifest"
if ! cmp -s "$manifest" Cargo.toml; then
    cat "$manifest" > Cargo.toml
fi
cargo update --offline --package land2port || refuse "Cargo.lock update failed"

# A locked build would also accept an unchanged pair if the manifest edit missed.
package=$(cargo pkgid --offline) || refuse "cannot read the Cargo package version"
case "$package" in
    *"#${version}"|*"@${version}") ;;
    *) refuse "Cargo package version is not $version ($package)" ;;
esac
git add -- Cargo.toml Cargo.lock
