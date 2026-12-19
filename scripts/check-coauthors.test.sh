#!/usr/bin/env sh
# Proves scripts/check-coauthors.sh judges only what the PR adds and stays on:
# main's own commits (even with a trailer nobody issued) are not judged, the
# identity GitHub appends on squash-merge is allowed, near-misses of it and
# invented addresses are red, and an unusable checkout fails closed.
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

# main: an old point, two squash merges carrying the App identity, and a legacy
# commit with a trailer nobody issued (history from before this gate existed).
git commit -q --allow-empty -m "feat: old point"
old=$(git rev-parse HEAD)
git commit -q --allow-empty -m "refactor: squash one (#307)" -m "$app"
git commit -q --allow-empty -m "refactor: squash two (#313)" -m "$app"
git commit -q --allow-empty -m "chore: legacy trailer" -m 'Co-authored-by: legacy <legacy@example.org>'
git push -q origin main

failed=0
check() {
  name=$1 expected=$2 base=$3
  if sh "$gate" "$base" >"$tmp/out" 2>"$tmp/err"; then actual=pass; else actual=fail; fi
  if [ "$actual" = "$expected" ]; then
    printf 'ok - %s\n' "$name"
  else
    printf 'FAIL - %s: expected %s, got %s\n' "$name" "$expected" "$actual"
    sed 's/^/    /' "$tmp/out" "$tmp/err"
    failed=1
  fi
}

# Main's legacy trailer is outside the range of a PR branched from main.
git checkout -q -b clean origin/main
git commit -q --allow-empty -m "feat: clean work"
check "main trailer outside the range is ignored" pass origin/main

# The identity GitHub appends on squash-merge passes when a PR carries it.
git checkout -q -b app-tip origin/main
git commit -q --allow-empty -m "feat: app identity" -m "$app"
check "App identity in the range passes" pass origin/main

# The gate is on: an invented address inside the range is red.
git checkout -q -b invented-tip origin/main
git commit -q --allow-empty -m "feat: invented identity" -m "$invented"
check "invented address in the range fails" fail origin/main

# A stacked PR whose base predates the squashes: main's commits are in the
# range, including the legacy trailer that only "--not origin/main" drops.
git checkout -q -b stacked "$old"
git commit -q --allow-empty -m "feat: stacked work"
git merge -q --no-edit origin/main >/dev/null
check "stacked base with main's commits passes" pass "$old"

# Near-misses of the allowed identities stay red.
n=0
near_miss() {
  name=$1 trailer=$2
  n=$((n + 1))
  git checkout -q -b "nm-$n" origin/main
  git commit -q --allow-empty -m "feat: $name" -m "$trailer"
  check "near miss ($name) fails" fail origin/main
}
near_miss "app id off by one" 'Co-authored-by: claudiumio <275856368+claudiumio@users.noreply.github.com>'
near_miss "app login swapped" 'Co-authored-by: outro <275856367+outro@users.noreply.github.com>'
near_miss "app domain .io" 'Co-authored-by: claudiumio <275856367+claudiumio@users.noreply.github.com.io>'
near_miss "app id prefixed" 'Co-authored-by: claudiumio <1275856367+claudiumio@users.noreply.github.com>'
near_miss "app login suffixed" 'Co-authored-by: claudiumio <275856367+claudiumio2@users.noreply.github.com>'
near_miss "no email" 'Co-authored-by: nobody'
near_miss "empty email" 'Co-authored-by: <>'
near_miss "lowercase key" 'co-authored-by: invented <robot@made-up.test>'
near_miss "mixed case key" 'Co-Authored-By: invented <robot@made-up.test>'
near_miss "allowed and invented in one block" 'Co-authored-by: capy-ai[bot] <230910855+capy-ai[bot]@users.noreply.github.com>
Co-authored-by: invented <robot@made-up.test>'

# Checks that cannot see the range fail closed instead of passing silently.
check "unresolved base fails closed" fail no-such-ref
git clone -q --depth 1 "file://$tmp/origin.git" "$tmp/shallow" 2>/dev/null
cd "$tmp/shallow"
git checkout -q -b work
git commit -q --allow-empty -m "feat: shallow work"
check "shallow checkout fails closed" fail origin/main

if [ "$failed" -ne 0 ]; then
  exit 1
fi
echo "all cases passed"
