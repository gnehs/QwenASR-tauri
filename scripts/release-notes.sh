#!/usr/bin/env bash
# Prints a version's GitHub release notes: docs/release-notes/<version>.md,
# then the shared install instructions. Fails when the version has no notes.
set -euo pipefail

version="${1:?usage: scripts/release-notes.sh <version>}"
dir="$(cd "$(dirname "$0")/../docs/release-notes" && pwd)"
notes="$dir/$version.md"

if [[ ! -s "$notes" ]]; then
  echo "::error file=docs/release-notes/$version.md::Write the release notes for $version in docs/release-notes/$version.md before tagging." >&2
  exit 1
fi

cat "$notes"
printf '\n---\n\n'
cat "$dir/install.md"
