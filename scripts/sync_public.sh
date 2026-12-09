#!/usr/bin/env bash
# Brings an existing clone of the public repo up to date with HEAD of this repo.
# Reuses export_public.sh (same denylist and leak check) into a temporary dir, mirrors that tree
# into the clone (deleting files that no longer exist) and commits it there with <message>.
# Usage: scripts/sync_public.sh <public-clone> "<commit message>" [--push]
# Without --push nothing leaves the machine.
set -euo pipefail

[ $# -ge 2 ] || { echo "usage: $0 <public-clone> \"<commit message>\" [--push]" >&2; exit 2; }
clone=$(cd "$1" && pwd)
message=$2
push=${3:-}
[ -d "$clone/.git" ] || { echo "not a git clone: $clone" >&2; exit 2; }
[ -z "$(git -C "$clone" status --porcelain)" ] || { echo "public clone has local changes: $clone" >&2; exit 2; }

root=$(git rev-parse --show-toplevel)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
"$root/scripts/export_public.sh" "$tmp/tree" >/dev/null

rsync -a --delete --exclude=.git "$tmp/tree/" "$clone/"
cd "$clone"
git add -A
if git diff --cached --quiet; then
  echo "public clone already up to date"
  exit 0
fi
git -c user.name="Daniel Alfocea (cr0hn)" -c user.email="daniel@danielalfocea.com" commit -q \
  --author="Daniel Alfocea (cr0hn) <daniel@danielalfocea.com>" -m "$message"
git show --stat --format='%h %s' HEAD | tail -1
if [ "$push" = "--push" ]; then
  git push -q origin HEAD
  echo "pushed"
else
  echo "committed in $clone; not pushed (add --push)"
fi
