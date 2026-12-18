#!/usr/bin/env sh
# Proves scripts/check-coauthors.sh judges only what the PR adds: main's own
# squash commits (with the identity GitHub appends) are not judged, the App
# identity is allowed when a PR carries it, and an invented address is still
# red in the range.
#
# Usage: sh scripts/check-coauthors.test.sh

set -eu

here=$(cd "$(dirname "$0")" && pwd)
gate="$here/check-coauthors.sh"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

export GIT_AUTHOR_NAME=Tester GIT_AUTHOR_EMAIL=tester@example.com
export GIT_COMMITTER_NAME=Tester GIT_COMMITTER_EMAIL=tester@example.com
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1

app='Co-authored-by: claudiumio <275856367+claudiumio@users.noreply.github.com>'
invented='Co-authored-by: invented <robot@made-up.test>'

git init -q --bare -b main "$tmp/origin.git"
git clone -q "$tmp/origin.git" "$tmp/w" 2>/dev/null
cd "$tmp/w"

# main: an old point, then two squash merges carrying the App identity.
git commit -q --allow-empty -m "feat: old point" -m "$invented"
old=$(git rev-parse HEAD)
git commit -q --allow-empty -m "refactor: squash one (#307)" -m "$app"
git commit -q --allow-empty -m "refactor: squash two (#313)" -m "$app"
git push -q origin main

failed=0
check() {
  name=$1 expected=$2 base=$3
  if sh "$gate" "$base" >"$tmp/out" 2>&1; then actual=pass; else actual=fail; fi
  if [ "$actual" = "$expected" ]; then
    printf 'ok - %s\n' "$name"
  else
    printf 'FAIL - %s: expected %s, got %s\n' "$name" "$expected" "$actual"
    sed 's/^/    /' "$tmp/out"
    failed=1
  fi
}

# A commit on main outside the range is not judged.
git checkout -q -b clean origin/main
git commit -q --allow-empty -m "feat: clean work"
check "main commit outside the range is ignored" pass origin/main

# The identity GitHub appends on squash-merge passes when the PR carries it.
git checkout -q -b app-tip origin/main
git commit -q --allow-empty -m "feat: app identity" -m "$app"
check "App identity in the range passes" pass origin/main

# The gate is still on: an invented address inside the range is red.
git checkout -q -b invented-tip origin/main
git commit -q --allow-empty -m "feat: invented identity" -m "$invented"
check "invented address in the range fails" fail origin/main

# Stacked PR whose base predates the squashes: main's commits are in the range.
git checkout -q -b stacked "$old"
git commit -q --allow-empty -m "feat: stacked work"
git merge -q --no-edit origin/main >/dev/null
check "stacked base with main's commits passes" pass "$old"

if [ "$failed" -ne 0 ]; then
  exit 1
fi
echo "all cases passed"
