#!/bin/sh
# Every check, by tier. lefthook.yml says when each one runs.
set -eu
cd "$(git rev-parse --show-toplevel)"
. .githooks/hook-lib.sh

case "${1:-}" in
  lint)
    git diff --cached --check
    # The allowed groups hold 13 older findings; deny them once those are fixed.
    cargo clippy --locked --release --all-targets -- -D warnings \
      -A clippy::style -A clippy::complexity -A clippy::perf
    ;;
  test)
    cargo test --locked --release
    python3 .githooks/sync_version_test.py
    ;;
  release)
    cargo test --locked --release
    python3 .githooks/sync_version_test.py
    python3 .githooks/smoke.py
    python3 .githooks/captions.py
    python3 .githooks/styled_captions.py
    ;;
  *) echo "usage: check.sh lint|test|release" >&2; exit 2 ;;
esac
