#!/bin/sh
# Frees the build (over 1 GB). A landed free patch keeps its worktree until the
# PR merges; worktree-setup.sh rebuilds if it is needed again. Safe to run twice.
set -eu
cd "$(git rev-parse --show-toplevel)"
if [ "$(git rev-parse --path-format=absolute --git-dir)" = "$(git rev-parse --path-format=absolute --git-common-dir)" ]; then
  echo "refused: this is the main checkout, not a linked worktree" >&2
  exit 1
fi
rm -rf target
