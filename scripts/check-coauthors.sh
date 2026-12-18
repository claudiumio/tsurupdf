#!/usr/bin/env sh
# Fails when a commit carries a Co-authored-by trailer with an email nobody
# issued. Agents and coding CLIs commit with the identity the platform gives
# them - <Name> <noreply@agentes.chat>, <CLI> <noreply@anthropic.com> - so an
# invented address (an agent's own domain, a person's real mail) would credit
# the wrong account. History rewriting is not allowed on main: catch it on the
# PR instead.
#
# Only what the PR adds is judged: a base older than a squash on main leaves
# main's own commits in "$base..HEAD", and the GitHub squash appends
# "Co-authored-by: claudiumio <275856367+claudiumio@users.noreply.github.com>"
# to them, so those are dropped and that identity is allowed.
#
# Usage: scripts/check-coauthors.sh [base-ref]   (default: origin/main)

set -eu

base="${1:-origin/main}"
allowed='^(noreply@agentes\.chat|noreply@anthropic\.com|noreply@openai\.com|[0-9]+\+capy-ai\[bot\]@users\.noreply\.github\.com|275856367\+claudiumio@users\.noreply\.github\.com)$'
failed=0

# Without a base the range is empty and the gate would pass silently.
if ! git rev-parse --verify --quiet "$base^{commit}" >/dev/null; then
  printf 'base ref %s does not resolve: cannot judge the range of the PR\n' "$base" >&2
  exit 2
fi

# A shallow clone hides history, so the range would miss commits.
if [ "$(git rev-parse --is-shallow-repository)" = "true" ]; then
  printf 'shallow clone: the range would miss history; check out the full history (fetch-depth: 0)\n' >&2
  exit 2
fi

exclude=''
if git rev-parse --verify --quiet 'origin/main^{commit}' >/dev/null; then
  exclude='--not origin/main'
else
  printf 'warning: origin/main does not resolve; judging %s..HEAD without excluding main\n' "$base" >&2
fi

commits=$(git rev-list "$base..HEAD" $exclude) || {
  printf 'cannot list the commits of %s..HEAD\n' "$base" >&2
  exit 2
}

for sha in $commits; do
  while IFS= read -r author; do
    [ -n "$author" ] || continue
    email=$(printf '%s' "$author" | sed -n 's/.*<\(.*\)>.*/\1/p')
    if printf '%s' "$email" | grep -Eq "$allowed"; then
      continue
    fi
    printf 'commit %s has an invented co-author identity: %s\n' \
      "$(git log -1 --format='%h' "$sha")" "$author"
    failed=1
  done <<EOF
$(git log -1 --format='%(trailers:key=Co-authored-by,valueonly)' "$sha")
EOF
done

if [ "$failed" -ne 0 ]; then
  cat <<'MSG'

Use only the identity the platform adds on commit:
  Co-authored-by: <Agent> <noreply@agentes.chat>
  Co-authored-by: <Coding CLI> <noreply@anthropic.com>
  Co-authored-by: claudiumio <275856367+claudiumio@users.noreply.github.com>
Never type a co-author by hand: an address you make up credits a real account.
MSG
  exit 1
fi
