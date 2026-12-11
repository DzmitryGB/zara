#!/usr/bin/env bash
# Keep target/ from growing without bound. Run it after a work session (or when disk gets tight).
#
#  - Always drops the incremental caches: large, and rebuilt on demand.
#  - If target/ is still over TIDY_LIMIT_GB (default 15), drops the whole debug profile too (what
#    `cargo test` and `cargo clippy` use; the first run afterwards rebuilds it, a few minutes
#    because of the cxx-qt glue).
#  - Never touches target/release, which holds the app the launcher starts.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
[ -d target ] || { echo "no target/ directory, nothing to do"; exit 0; }
limit="${TIDY_LIMIT_GB:-15}"
size_gb() { du -sk target | awk '{printf "%d", ($1 + 1048575) / 1048576}'; }

before="$(size_gb)"
rm -rf target/*/incremental
after_incr="$(size_gb)"
if [ "$after_incr" -gt "$limit" ] && [ -d target/debug ]; then
  echo "target/ is ${after_incr} GB, over the ${limit} GB limit: removing the debug profile"
  rm -rf target/debug
fi
echo "target/: ${before} GB -> $(size_gb) GB"
