#!/bin/sh
# Sub2API provider password login only. Not a solving service.
# Pinned solver: https://github.com/proofofbots/cloudflare-challenge-solver
# commit 84219bf8d694798de6c668184b69a22099e5557a
# That repository publishes no license. This script does not copy its source.
# Set ZAKO_CF_SOLVE_BIN to a cf-solve binary built from that commit.
# Optional ZAKO_CF_SOLVE_SRC must be a checkout of that same commit.
# Stdout is only a COOKIE line for the parent process. Stderr is a fixed code.
set -eu

PIN=84219bf8d694798de6c668184b69a22099e5557a
URL=
SITE_KEY=
COMMIT=
while [ $# -gt 0 ]; do
  case "$1" in
    --url)
      URL=${2-}
      shift 2
      ;;
    --site-key)
      SITE_KEY=${2-}
      shift 2
      ;;
    --commit)
      COMMIT=${2-}
      shift 2
      ;;
    *)
      echo solver-bad-args >&2
      exit 2
      ;;
  esac
done

if [ "$COMMIT" != "$PIN" ] || [ -z "$URL" ] || [ -z "$SITE_KEY" ]; then
  echo solver-bad-args >&2
  exit 2
fi

case "$URL" in
  http://*|https://*) ;;
  *)
    echo solver-bad-args >&2
    exit 2
    ;;
esac

if [ -n "${ZAKO_CF_SOLVE_SRC:-}" ]; then
  head=$(git -C "$ZAKO_CF_SOLVE_SRC" rev-parse HEAD)
  if [ "$head" != "$PIN" ]; then
    echo solver-commit-mismatch >&2
    exit 2
  fi
fi

if [ -z "${ZAKO_CF_SOLVE_BIN:-}" ] || [ ! -x "$ZAKO_CF_SOLVE_BIN" ]; then
  echo solver-not-configured >&2
  exit 2
fi

# This commit solves an interstitial and prints clearance headers. It does not
# emit a Turnstile widget token. Discard its stderr so cookie names stay out of logs.
tmp=$(mktemp)
trap 'rm -f "$tmp"' EXIT
if ! "$ZAKO_CF_SOLVE_BIN" "$URL" --clearance --wait 20 >"$tmp" 2>/dev/null; then
  echo solver-failed >&2
  exit 1
fi

cookie=$(awk 'BEGIN{IGNORECASE=1} /^cookie:[[:space:]]*/ { sub(/^[^:]*:[[:space:]]*/, ""); print; exit }' "$tmp")
rm -f "$tmp"
trap - EXIT
if [ -z "$cookie" ]; then
  echo turnstile-token-unavailable >&2
  exit 3
fi
printf 'COOKIE %s\n' "$cookie"
