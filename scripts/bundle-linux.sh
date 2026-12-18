#!/bin/bash
# Empacota o viewer nativo como tarball Linux (binário + libpdfium extraída ao lado).
# Uso: ./scripts/bundle-linux.sh
# Saída:
#   dist/TsuruPDF-{versão}-x86_64-unknown-linux-gnu.tar.xz
#   (dentro: TsuruPDF-{versão}/TsuruPDF, TsuruPDF-{versão}/libpdfium.so,
#    TsuruPDF-{versão}/tsurupdf.desktop, TsuruPDF-{versão}/tsurupdf.png,
#    TsuruPDF-{versão}/LICENSE)
#
# O engine procura a lib ao lado do binário por caminho absoluto ao
# current_exe (pdfium_candidates_for), então nenhuma lib entra no loader do
# sistema e nenhum rpath é necessário: dlopen(3) com caminho contendo "/"
# abre exatamente aquele arquivo, sem LD_LIBRARY_PATH nem RUNPATH.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PDFIUM_RELEASE="chromium/8179"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/crates/tsuro/Cargo.toml" | head -1)"
TRIPLE="x86_64-unknown-linux-gnu"
STAGE="$ROOT/dist/TsuruPDF-$VERSION"
OUT="$ROOT/dist/TsuruPDF-${VERSION}-${TRIPLE}.tar.xz"

# 1. Pdfium para dev (ao lado do binário de teste, como nos outros bundles).
if [ ! -f "$ROOT/libpdfium.so" ]; then
  case "$(uname -m)" in
    x86_64) ASSET="pdfium-linux-x64.tgz" ;;
    *) echo "arquitetura não suportada: $(uname -m)" >&2; exit 1 ;;
  esac
  echo "Baixando Pdfium ($ASSET)..."
  TMP="$(mktemp -d)"
  trap 'rm -rf "$TMP"' EXIT
  curl -sSL --max-time 180 -o "$TMP/pdfium.tgz" \
    "https://github.com/bblanchon/pdfium-binaries/releases/download/${PDFIUM_RELEASE}/${ASSET}"
  tar xzf "$TMP/pdfium.tgz" -C "$TMP"
  cp "$TMP/lib/libpdfium.so" "$ROOT/libpdfium.so"
  trap - EXIT
fi

# 2. Binário release. O diretório de saída vem do cargo (mesmo cuidado do
# bundle-macos.sh: a máquina de dev pode redirecionar pelo .cargo/config.toml).
cargo build --release -p tsuro --manifest-path "$ROOT/Cargo.toml"
TARGET_DIR="$(cargo metadata --no-deps --format-version 1 --manifest-path "$ROOT/Cargo.toml" \
  | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"

# 3. Stage limpa e tarball reproduzível o bastante para o smoke test conferir.
rm -rf "$STAGE"
mkdir -p "$STAGE"
cp "$TARGET_DIR/release/TsuruPDF" "$STAGE/TsuruPDF"
cp "$ROOT/libpdfium.so" "$STAGE/libpdfium.so"
cp "$ROOT/LICENSE" "$STAGE/LICENSE"
# Ícone temático: hicolor/512x512 é o caminho que o PKGBUILD, o .deb/.rpm e o
# instalador usam, então o PNG do tarball TEM de sair 512x512. Sem Pillow o
# bundle falha em vez de copiar o mestre 1024 para um diretório que declara
# 512 (o diretório mentiria sobre o tamanho).
python3 -c "import PIL.Image" 2>/dev/null \
  || { echo "python3-pil ausente: sem ele o icone de 512 nao e gerado" >&2; exit 1; }
python3 - "$ROOT/public/tsuru-app-icon-1024.png" "$STAGE/tsurupdf.png" <<'PY_EOF'
import sys
from PIL import Image
Image.open(sys.argv[1]).resize((512, 512)).save(sys.argv[2])
PY_EOF
SIZE="$(python3 -c "import sys; from PIL import Image; print('%dx%d' % Image.open(sys.argv[1]).size)" "$STAGE/tsurupdf.png")"
[ "$SIZE" = "512x512" ] || { echo "icone saiu $SIZE, esperado 512x512" >&2; exit 1; }
cat >"$STAGE/tsurupdf.desktop" <<DESKTOP_EOF
[Desktop Entry]
Type=Application
Version=1.0
Name=TsuruPDF
GenericName=PDF Viewer
GenericName[pt_BR]=Leitor de PDF
Comment=Fast PDF reader (read, annotate, mark, print)
Comment[pt_BR]=Leitor de PDF rápido (ler, anotar, marcar, imprimir)
Exec=TsuruPDF %F
Icon=tsurupdf
Terminal=false
Categories=Office;Graphics;
Keywords=pdf;reader;viewer;document;leitor;documento;
Keywords[pt_BR]=pdf;leitor;visualizador;documento;
MimeType=application/pdf;
StartupNotify=true
StartupWMClass=tsurupdf
DESKTOP_EOF

rm -f "$OUT"
tar -cJf "$OUT" -C "$ROOT/dist" "TsuruPDF-$VERSION"
echo "Pronto: $OUT"
tar -tJf "$OUT"
