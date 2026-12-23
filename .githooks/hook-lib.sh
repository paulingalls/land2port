# Shared by the scaffolded hooks. The scanners refuse rather than warn: a hook
# that passes having scanned nothing makes the commit look scanned.

# Agents and GUI git clients start shells whose PATH lacks rustup's directory.
command -v cargo >/dev/null 2>&1 || PATH="$HOME/.cargo/bin:$PATH"
export PATH

# Apple's git sets these for its hooks. Cargo sees a changed environment and
# rebuilds every native crate, about 30 seconds, each time a hook follows a
# build from a normal shell.
unset SDKROOT CPATH LIBRARY_PATH

secrets_require_gitleaks() {
  if ! command -v gitleaks >/dev/null 2>&1; then
    echo "refused: gitleaks is not installed, so nothing scanned this — install it (brew install gitleaks), then retry" >&2
    return 1
  fi
}

secrets_scan_index() {
  secrets_require_gitleaks || return 1
  if ! gitleaks protect --staged --no-banner --redact; then
    echo "refused: a secret is staged — remove it, re-stage, then retry" >&2
    return 1
  fi
}

secrets_scan_push() {
  secrets_require_gitleaks || return 1
  # gitleaks splits --log-opts on spaces and passes when git then fails, so a
  # path or URL with a space would go unscanned. "?" is git's one-character glob.
  push_remote="$(printf '%s' "$1" | tr ' ' '?')"
  refs=0
  while read -r local_ref local_sha remote_ref remote_sha; do
    refs=$((refs + 1))
    case "$local_sha" in
      ""|*[!0]*) ;;
      *) continue;;
    esac
    if [ -z "$push_remote" ]; then
      echo "refused: the pre-push remote name did not reach secrets_scan_push — pass \"\$1\" to it, then retry" >&2
      return 1
    fi
    case "$remote_sha" in
      ""|*[!0]*)
        # gitleaks exits 0 on a range git cannot resolve, so prove it resolves here.
        if ! git rev-parse --quiet --verify "$remote_sha^{commit}" >/dev/null 2>&1; then
          echo "refused: $remote_ref is at $remote_sha, which this clone lacks, so nothing was scanned — run git fetch, then retry" >&2
          return 1
        fi
        scan_range="$local_sha --not $remote_sha --remotes=$push_remote";;
      *)
        scan_range="$local_sha --not --remotes=$push_remote";;
    esac
    if ! gitleaks git --log-opts="$scan_range" --no-banner --redact --verbose </dev/null; then
      echo "refused: an outgoing commit carries a secret — rewrite that history, then retry" >&2
      return 1
    fi
  done
  # No ref lines means nothing to push, or stdin never reached this hook; say which could be true.
  [ "$refs" -gt 0 ] || echo "xp hooks: git sent no ref updates — nothing to push, or stdin never reached this hook" >&2
}
