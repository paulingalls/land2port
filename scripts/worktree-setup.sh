#!/bin/sh
# Makes a fresh checkout or worktree ready to work in. Safe to run again.
set -eu
cd "$(git rev-parse --show-toplevel)"
. .githooks/hook-lib.sh

missing=
for tool in cargo ffmpeg ffprobe pkg-config python3 lefthook gitleaks; do
  command -v "$tool" >/dev/null 2>&1 || missing="$missing $tool"
done
if [ -n "$missing" ]; then
  echo "refused: not installed:$missing" >&2
  exit 1
fi

lefthook install

# Sample clips are private and shared by every clone, beside the main checkout.
main=$(dirname "$(git rev-parse --path-format=absolute --git-common-dir)")
media=$(dirname "$main")/land2port-media
if [ -d "$media" ] && [ ! -e video ]; then
  ln -s "$media" video
fi

# Build here so the first commit hook stays under a minute.
cargo test --locked --release --no-run
cargo build --locked --release

# Downloads any uncached model weights and proves the converter runs.
python3 .githooks/smoke.py
