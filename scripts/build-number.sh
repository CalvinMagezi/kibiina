#!/usr/bin/env bash
# The number of this build of the apps (ADR-0057). It grows with every change that
# reaches main, so a newer build always has a bigger one. Phones refuse to install
# a smaller one, and so does Kibiina. It starts past the numbers lab builds used.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
if [ "$(git rev-parse --is-shallow-repository)" != false ]; then
  echo "build-number.sh: the whole history is needed (fetch-depth: 0)" >&2
  exit 1
fi
echo $((1000 + $(git rev-list --count HEAD)))
