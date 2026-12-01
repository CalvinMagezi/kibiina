#!/usr/bin/env bash
# Warn or stop when the disk is nearly full. This laptop fills up.
# Usage: ./scripts/disk-check.sh            (default minimum 20 GB free)
#        KIBIINA_MIN_FREE_GB=10 ./scripts/disk-check.sh
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
min_gb="${KIBIINA_MIN_FREE_GB:-20}"

free_kb="$(df -Pk "$root" | awk 'NR==2 {print $4}')"
free_gb=$((free_kb / 1024 / 1024))

echo "disk: ${free_gb} GB free (minimum ${min_gb} GB)"

if [ -d "$root/target" ]; then
  echo "target/: $(du -sh "$root/target" 2>/dev/null | cut -f1)"
fi

if [ "$free_gb" -lt "$min_gb" ]; then
  echo "STOP: less than ${min_gb} GB free. Clean up before building." >&2
  echo "Hint: cargo clean -p <crate>, or remove target/debug, or delete a spike's build output." >&2
  exit 1
fi
