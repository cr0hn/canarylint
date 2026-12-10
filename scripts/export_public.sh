#!/usr/bin/env bash
# Exports HEAD minus scripts/private-paths.txt into <target-dir> as a fresh repo with one commit,
# after a leak check over the exported tree. Usage: scripts/export_public.sh <target-dir>
# Nothing is pushed or published.
set -euo pipefail

[ $# -eq 1 ] || { echo "usage: $0 <target-dir>" >&2; exit 2; }
root=$(git rev-parse --show-toplevel)
mkdir -p "$1"
target=$(cd "$1" && pwd)
[ -z "$(ls -A "$target")" ] || { echo "target not empty: $target" >&2; exit 2; }

cd "$root"
# Only tracked files of HEAD: untracked and uncommitted changes never leak in.
git archive --format=tar HEAD | tar -x -C "$target"
while IFS= read -r line; do
  case "$line" in ''|'#'*) ;; *) rm -rf "${target:?}/$line" ;; esac
done < scripts/private-paths.txt

cd "$target"
fail=0
hit() { echo "LEAK ($1):"; sed 's/^/  /' <<<"$2"; fail=1; }
grepx() { grep -rIn "$@" . --exclude-dir=.git --exclude-dir=node_modules --exclude=Cargo.lock --exclude=package-lock.json --exclude=export_public.sh 2>/dev/null | cut -c1-200 || true; }

out=$(grepx -E '/Users/|/private/tmp')
[ -z "$out" ] || hit "absolute user path" "$out"
out=$(grepx -E '[Ss]cratchpad|\bvault/|\bDani\b|Co-Authored-By|Claude-Session')
[ -z "$out" ] || hit "internal word" "$out"
out=$(grepx -E 'github\.com/cr0hn/(agentlint|canarylint-internal|agentcanary-internal)')
[ -z "$out" ] || hit "private repo link" "$out"
out=$(grepx -E 'AKIA[0-9A-Z]{16}|ghp_[A-Za-z0-9]{36}|gh[osu]_[A-Za-z0-9]{36}|xox[baprs]-[A-Za-z0-9-]{10,}|-----BEGIN [A-Z ]*PRIVATE KEY-----|AIza[0-9A-Za-z_-]{35}' \
  | grep -vE 'AKIA9D8F7A6B5C4D3E2F|tests/cli_agl201.rs' || true) # fake key shape inside the credential-shape unit tests
[ -z "$out" ] || hit "secret pattern" "$out"
# Emails: only the author's (and example domains) are allowed; `n@x.tool` is Python decorator text.
out=$(grepx -oE '[A-Za-z0-9._+-]+@[A-Za-z0-9-]+\.[A-Za-z.]+' | grep -vE '\.tool$|@(danielalfocea\.com|example\.(com|org)|users\.noreply\.github\.com)$' || true)
[ -z "$out" ] || hit "email" "$out"
out=$(grepx -P '[\x{1F300}-\x{1FAFF}\x{2600}-\x{27BF}\x{FE0F}]')
[ -z "$out" ] || hit "emoji" "$out"
big=$(find . -type f -size +5M -not -path './.git/*' -not -path './video/node_modules/*' || true)
[ -z "$big" ] || hit "file over 5 MB" "$big"
if command -v gitleaks >/dev/null; then
  # .gitleaks.toml allowlists the deliberately fake credentials the secret rules are tested with.
  gitleaks detect --no-git --source . --no-banner >/dev/null 2>&1 || hit "gitleaks" "findings: run gitleaks in $target"
else
  echo "note: gitleaks not installed; regex secret scan only" >&2
fi
[ "$fail" -eq 0 ] || { echo "export check FAILED (tree left in $target)" >&2; exit 1; }

git init -q -b main
git add -A
git -c user.name="Daniel Alfocea (cr0hn)" -c user.email="daniel@danielalfocea.com" commit -q \
  --author="Daniel Alfocea (cr0hn) <daniel@danielalfocea.com>" -m "Initial public release"
echo "exported to $target (1 commit); nothing was pushed"
