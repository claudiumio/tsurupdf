#!/bin/bash
# Publica o nightly do TsuruPDF: monta os assets, escreve a nota e cria a release.
#
# Saiu do `nightly.yml` para poder ser executado por teste: o publish real e o
# teste (`scripts/install-tsuro/nightly.test.ts`) rodam este mesmo script, então
# um teste que quebra o publish de verdade quebra aqui.
#
# Cada build é um tag e uma release próprios (`v0.9.1-nightly.20261212.42`),
# marcados `--prerelease` e nunca `--latest`: o canal estável continua sendo
# `/releases/latest`. A release nasce como draft e só vira pública no fim, com
# todos os assets no lugar — um nightly pela metade não aparece para o instalador.
#
# Ambiente: GH_TOKEN, GITHUB_REPOSITORY, GITHUB_SHA, TAG, NAME, VERSION e
# PREVIOUS_TAG (opcional, base das notas).
# Uso: bash scripts/publish-nightly.sh [--dry-run] [<pasta dos artefatos> [<pasta de saída>]]
#
# `--dry-run` monta os assets, o SHA256SUMS e a nota e imprime tudo, sem criar
# tag nem release: é assim que o PR que mexe no workflow prova o publish antes
# da main, onde a escrita de verdade acontece.
set -euo pipefail

: "${GH_TOKEN:?GH_TOKEN}"
: "${GITHUB_REPOSITORY:?GITHUB_REPOSITORY}"
: "${GITHUB_SHA:?GITHUB_SHA}"
: "${TAG:?TAG}"
: "${NAME:?NAME}"
: "${VERSION:?VERSION}"
PREVIOUS_TAG="${PREVIOUS_TAG:-}"
REPO=(-R "$GITHUB_REPOSITORY")

DRY_RUN=false
if [ "${1:-}" = "--dry-run" ]; then
  DRY_RUN=true
  shift
fi

WORKSPACE="${GITHUB_WORKSPACE:-$(pwd)}"
ARTIFACTS="${1:-$WORKSPACE/artifacts}"
OUT="${2:-$(mktemp -d)}"
mkdir -p "$OUT"

find "$ARTIFACTS" -type f \( -name '*.dmg' -o -name '*.exe' -o -name '*.tar.xz' -o -name '*.deb' -o -name '*.rpm' \) -not -path '*unsigned*' -exec cp {} "$OUT/" \;
# `nightly-nsis-unsigned` é só a entrada da SignPath e carrega o mesmo nome de
# arquivo do assinado; copiar por basename deixaria o último do find vencer e
# poderia publicar o instalador sem assinatura dizendo que está assinado.
# O nightly sai para os três sistemas; release faltando um é release quebrada.
test "$(find "$OUT" -name '*.dmg' | wc -l)" -ge 1
test "$(find "$OUT" -name '*.exe' | wc -l)" -ge 1
test "$(find "$OUT" -name '*.tar.xz' | wc -l)" -ge 1
test "$(find "$OUT" -name '*.deb' | wc -l)" -ge 1
test "$(find "$OUT" -name '*.rpm' | wc -l)" -ge 1
( cd "$OUT" && sha256sum * > SHA256SUMS )

NOTES="$(mktemp)"
cat >"$NOTES" <<EOF
> [!WARNING]
> **Unstable build from \`main\` at ${GITHUB_SHA:0:7}.** Nightly is a rolling
> prerelease for testing: it can be broken, receives no fixes, and is not
> supported. It never becomes the stable release — \`/releases/latest\` still
> points at the stable channel.
>
> **Build instável da \`main\` no commit ${GITHUB_SHA:0:7}.** O nightly é uma
> prerelease rolante para teste: pode quebrar, não recebe correção e não tem
> suporte. Ele nunca vira a release estável — \`/releases/latest\` continua no
> canal estável.
EOF
{
  echo ""
  ARGS=(-f "tag_name=$TAG" -f "target_commitish=$GITHUB_SHA")
  if [ -n "$PREVIOUS_TAG" ]; then ARGS+=(-f "previous_tag_name=$PREVIOUS_TAG"); fi
  gh api "repos/${GITHUB_REPOSITORY}/releases/generate-notes" "${ARGS[@]}" --jq .body \
    | grep -v '^\*\*Full Changelog\*\*' \
    || echo "_Lista de PRs indisponível._"
  if [ -n "$PREVIOUS_TAG" ]; then
    echo ""
    echo "**Full Changelog**: https://github.com/${GITHUB_REPOSITORY}/compare/$PREVIOUS_TAG...$TAG"
  fi
} >>"$NOTES"
cat >>"$NOTES" <<EOF

Versão: \`$VERSION\` (patch seguinte ao Cargo.toml da main + data UTC + run number).

Instalação (opt-in):

\`\`\`bash
bun run install:tsuro -- --nightly --install
\`\`\`

O canal estável continua o padrão: \`bun run install:tsuro -- --install\`.
O nightly não se atualiza sozinho — rode o instalador de novo para pegar o
próximo build.

SHA-256 em \`SHA256SUMS\`. Code signing policy:
https://github.com/${GITHUB_REPOSITORY}/blob/main/docs/code-signing.md
EOF

if [ "$DRY_RUN" = "true" ]; then
  echo "dry run: $TAG não foi publicada"
  echo "assets:"
  ( cd "$OUT" && ls -1 )
  echo "--- nota ---"
  cat "$NOTES"
  exit 0
fi

# Um rerun do mesmo run_number cai no mesmo tag: atualiza os assets em vez de
# recriar tag ou release. Publicar, só no fim, com tudo no lugar.
if gh release list "${REPO[@]}" --limit 100 --json tagName --jq '.[].tagName' | grep -qx "$TAG"; then
  gh release upload "${REPO[@]}" "$TAG" "$OUT"/* --clobber
  gh release edit "${REPO[@]}" "$TAG" --title "$NAME" --notes-file "$NOTES" --prerelease --latest=false
else
  gh release create "${REPO[@]}" "$TAG" --target "$GITHUB_SHA" --title "$NAME" \
    --notes-file "$NOTES" --prerelease --draft --latest=false "$OUT"/*
fi
gh release edit "${REPO[@]}" "$TAG" --draft=false --prerelease --latest=false
