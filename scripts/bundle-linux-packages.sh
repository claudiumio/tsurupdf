#!/bin/bash
# Empacota o tarball Linux em .deb (Debian/Ubuntu) e .rpm (Fedora/openSUSE).
# Uso: ./scripts/bundle-linux-packages.sh <tarball.tar.xz> [pasta de saída]
#
# Os dois pacotes repartem o MESMO payload do PKGBUILD do Arch
# (packaging/arch/): binário + libpdfium.so em /usr/lib/tsurupdf, symlink
# /usr/bin/tsurupdf, .desktop com Exec absoluto, ícone hicolor e LICENSE.
# Nada é compilado aqui — o pacote só abre o tarball e o reparte.
#
# Dependências derivadas do `readelf -d` do binário real (diretos:
# libcups.so.2, libgcc_s.so.1, libm.so.6, libc.so.6; libpdfium.so soma
# libpthread.so.0 e ld-linux). Onde o nome do pacote muda entre releases,
# vai a alternativa: libcups2t64 | libcups2 (Debian 13/Ubuntu 24.04+
# renomearam). As libs de GPU que o app só carrega via dlopen (GL/EGL,
# drivers mesa) vão em Recommends — sem elas o app cai para X11/sem GL em
# vez de não abrir. As libs só-dlopen que são obrigatórias têm lista própria
# (DLOPEN_SONAMES) porque um NEEDED nunca as revela: foi assim que
# libxkbcommon-x11 passou e o pacote panicou em 4 de 4 famílias.
# No .rpm, os Requisitos diretos são sonames (libcups.so.2()(64bit)),
# que o Fedora resolve para cups-libs e o openSUSE para libcups2: um
# único .rpm serve às duas famílias sem chute de nome de pacote.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TARBALL="${1:?uso: bundle-linux-packages.sh <tarball.tar.xz> [saída] [--deb-only|--rpm-only]}"
OUTDIR="${2:-$ROOT/dist}"
# Os testes e a CI precisam construir um formato sem exigir o outro: um
# runner sem rpmbuild não deve fazer a suíte falhar por causa do rpm.
ONLY="both"
case "${3:-}" in
  --deb-only) ONLY="deb" ;;
  --rpm-only) ONLY="rpm" ;;
  "") ;;
  *) echo "opcao desconhecida: $3 (use --deb-only ou --rpm-only)" >&2; exit 1 ;;
esac
case "${2:-}" in
  --deb-only|--rpm-only) OUTDIR="$ROOT/dist"; ONLY="${2#--}"; ONLY="${ONLY%-only}" ;;
esac
mkdir -p "$OUTDIR"

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT

# O tarball é a fonte única: extrai e confere o contrato de membros
# (o mesmo que packaging/arch/PKGBUILD e o instalador Bun exigem).
tar -xJf "$TARBALL" -C "$STAGE"
# Uma raiz só: com duas entradas no topo, pegar a primeira com `head -n 1`
# empacotaria a pasta e deixaria o resto de fora sem avisar.
TOP_ENTRIES="$(find "$STAGE" -mindepth 1 -maxdepth 1)"
[ "$(printf '%s\n' "$TOP_ENTRIES" | wc -l)" -eq 1 ] \
  || { echo "tarball com mais de uma entrada no topo: $TARBALL" >&2; exit 1; }
SRCDIR="$TOP_ENTRIES"
[ -n "$SRCDIR" ] && [ -f "$SRCDIR/TsuruPDF" ] || { echo "tarball sem a pasta TsuruPDF-<versão>/TsuruPDF: $TARBALL" >&2; exit 1; }
VERSION="$(basename "$SRCDIR" | sed 's/^TsuruPDF-//')"
for f in TsuruPDF libpdfium.so tsurupdf.desktop tsurupdf.png LICENSE; do
  [ -f "$SRCDIR/$f" ] || { echo "membro faltando no tarball: $f" >&2; exit 1; }
done
EXTRA="$(find "$SRCDIR" -mindepth 1 -maxdepth 1 ! -name TsuruPDF ! -name libpdfium.so ! -name tsurupdf.desktop ! -name tsurupdf.png ! -name LICENSE | head -n 1)"
[ -z "$EXTRA" ] || { echo "membro extra no tarball: $EXTRA" >&2; exit 1; }

# Payload idêntico nos dois pacotes, com o Exec reescrito uma vez.
PAYLOAD="$STAGE/payload"
mkdir -p "$PAYLOAD/usr/lib/tsurupdf" "$PAYLOAD/usr/share/applications" \
         "$PAYLOAD/usr/share/icons/hicolor/512x512/apps" \
         "$PAYLOAD/usr/share/licenses/tsurupdf-bin" "$PAYLOAD/usr/bin"
install -Dm755 "$SRCDIR/TsuruPDF" "$PAYLOAD/usr/lib/tsurupdf/TsuruPDF"
install -Dm644 "$SRCDIR/libpdfium.so" "$PAYLOAD/usr/lib/tsurupdf/libpdfium.so"
install -Dm644 "$SRCDIR/LICENSE" "$PAYLOAD/usr/share/licenses/tsurupdf-bin/LICENSE"
install -Dm644 "$SRCDIR/tsurupdf.png" "$PAYLOAD/usr/share/icons/hicolor/512x512/apps/tsurupdf.png"
install -Dm644 "$SRCDIR/tsurupdf.desktop" "$PAYLOAD/usr/share/applications/tsurupdf.desktop"
ln -sf /usr/lib/tsurupdf/TsuruPDF "$PAYLOAD/usr/bin/tsurupdf"
sed -i "s|^Exec=TsuruPDF|Exec=/usr/lib/tsurupdf/TsuruPDF|" "$PAYLOAD/usr/share/applications/tsurupdf.desktop"
grep -qx 'Exec=/usr/lib/tsurupdf/TsuruPDF %F' "$PAYLOAD/usr/share/applications/tsurupdf.desktop" \
  || { echo "Exec do tsurupdf.desktop nao conferiu depois da reescrita" >&2; exit 1; }

# soname -> pacote Debian / require cru do rpm. É a lista que o guarda de
# drift confere contra o ELF real: um NEEDED novo sem entrada aqui falha o
# build em vez de publicar um pacote que instala e quebra na primeira
# execução (achado 4 da revisão TSUR-122).
deb_pkg_for() {
  case "$1" in
    libc.so.6|libm.so.6|libpthread.so.0|ld-linux-x86-64.so.2) echo "libc6" ;;
    libgcc_s.so.1) echo "libgcc-s1" ;;
    libcups.so.2) echo "libcups2t64" ;;
    libxkbcommon-x11.so.0) echo "libxkbcommon-x11-0" ;;
    *) return 1 ;;
  esac
}
rpm_req_for() {
  case "$1" in
    # glibc/ld-linux são dependidas pelo rpmbuild a partir do ELF.
    libc.so.6|libm.so.6|libpthread.so.0|ld-linux-x86-64.so.2) echo "" ;;
    libgcc_s.so.1) echo "libgcc_s.so.1()(64bit)" ;;
    libcups.so.2) echo "libcups.so.2()(64bit)" ;;
    libxkbcommon-x11.so.0) echo "libxkbcommon-x11.so.0()(64bit)" ;;
    *) return 1 ;;
  esac
}

# Sonames obrigatórios que o ELF nunca declara: só chegam por dlopen.
# Entra aqui apenas o que a matriz de containers provou necessário — hoje o
# libxkbcommon-x11 (sem ele o app aborta no X11 em Debian, Ubuntu, Fedora e
# openSUSE); libXrandr foi testado isolado e não é preciso.
DLOPEN_SONAMES="libxkbcommon-x11.so.0"

# Piso de glibc = maior versão de símbolo FORTE exigida pelo payload. O
# binário pede GLIBC_2.39 apenas como WEAK, então declarar 2.39 recusa
# Debian 12 e Ubuntu 22.04 onde o app roda.
glibc_floor() {
  local elf floor
  floor=""
  for elf in "$@"; do
    local one
    # readelf imprime `Flags: WEAK` (maiusculo) nas linhas weak e `Flags:
    # none` nas fortes: casar so [a-z] deixava a linha weak vazia e o piso
    # saia certo por acidente (string vazia ordena antes de tudo).
    one="$(readelf --version-info "$elf" 2>/dev/null \
      | sed -n 's/.*Name: GLIBC_\([0-9.]*\)[[:space:]]*Flags: \([A-Za-z]*\).*/\2 \1/p' \
      | awk 'NF == 2 && tolower($1) != "weak" {print $2}' | sort -V | tail -n 1)"
    if [ -n "$one" ] && { [ -z "$floor" ] || [ "$(printf '%s\n%s\n' "$floor" "$one" | sort -V | tail -n 1)" = "$one" ]; }; then
      floor="$one"
    fi
  done
  printf '%s' "$floor"
}

# Sonames que o binário e a lib realmente ligam (`readelf -d`), ordenados.
needed_sonames() {
  { readelf -d "$PAYLOAD/usr/lib/tsurupdf/TsuruPDF"
    readelf -d "$PAYLOAD/usr/lib/tsurupdf/libpdfium.so"; } \
    | sed -n 's/.*(NEEDED).*\[\(.*\)\]/\1/p' | sort -u
}

# Campo Depends do control, com as linhas de continuacao, e SÓ ele: procurar
# no arquivo inteiro dava verde falso porque o mesmo pacote aparece em
# Recommends (provado removendo libcups2t64 do Depends).
deb_depends_field() {
  awk '/^Depends:/{f=1} f&&/^[^ ]/&&!/^Depends:/{f=0} f' "$1"
}

assert_deb_depends() {
  local control="$1" so pkg field
  field="$(deb_depends_field "$control")"
  for so in $(needed_sonames) $DLOPEN_SONAMES; do
    pkg="$(deb_pkg_for "$so")" || { echo "soname sem pacote Debian mapeado: $so (veja deb_pkg_for)" >&2; exit 1; }
    printf '%s\n' "$field" | grep -q -- "$pkg" \
      || { echo "Depends nao declara $pkg (NEEDED $so)" >&2; exit 1; }
  done
}

assert_rpm_requires() {
  local spec="$1" so req requires
  # Só as linhas Requires: as mesmas libs aparecem em Recommends.
  requires="$(grep -E '^Requires:' "$spec")"
  # O piso de glibc explícito é o único Require que o rpmbuild não sabe
  # gerar sozinho com o valor certo (o auto-require usa o weak 2.39).
  printf '%s\n' "$requires" | grep -qE '^Requires:[[:space:]]+libc\.so\.6\(GLIBC_[0-9.]+\)\(64bit\)$' \
    || { echo "Requires nao declara libc.so.6()(64bit)" >&2; exit 1; }
  for so in $(needed_sonames) $DLOPEN_SONAMES; do
    req="$(rpm_req_for "$so")" || { echo "soname sem Require rpm mapeado: $so (veja rpm_req_for)" >&2; exit 1; }
    if [ -n "$req" ]; then
      printf '%s\n' "$requires" | grep -qF -- "$req" \
        || { echo "Requires nao declara $req (NEEDED $so)" >&2; exit 1; }
    fi
  done
}

# Os valores vão para dentro de `s|||`: sem escape, `&` expande para o match
# inteiro e `|`/`\` fecham o comando sed.
sed_value() { printf '%s' "$1" | sed -e 's/[\\&|]/\\&/g'; }

control_template() {
  local tmpl="$1"
  sed \
    -e "s|@VERSION@|$(sed_value "$DEB_VERSION")|g" \
    -e "s|@ARCH@|$(sed_value "$(dpkg --print-architecture 2>/dev/null || echo amd64)")|g" \
    -e "s|@GLIBC@|$(sed_value "$GLIBC_FLOOR")|g" \
    "$tmpl"
}

# O nightly tem de ordenar ABAIXO do estável que ele precede: quem instalou
# 1.0.1-nightly precisa subir para 1.0.1 com `apt upgrade`/`dnf upgrade`.
# No Debian isso é o `~` (1.0.1~nightly.x < 1.0.1); no rpm, Version base
# igual e Release 0.1.x < 1 (achado 2 da revisão TSUR-122).
BASE_VERSION="${VERSION%%-*}"
case "$VERSION" in
  *"-nightly."*)
    NIGHTLY_SUFFIX="${VERSION#*-nightly.}"
    # Release do rpm só aceita [A-Za-z0-9._+~]: uma sufixo vazio ou com
    # traço viraria Release inválido (0.1.nightly) em vez de falhar aqui.
    [[ "$NIGHTLY_SUFFIX" =~ ^[0-9]{8}\.[0-9]+$ ]] \
      || { echo "versao nightly sem data/run reconhecivel: $VERSION" >&2; exit 1; }
    DEB_VERSION="${BASE_VERSION}~nightly.${NIGHTLY_SUFFIX}"
    RPM_RELEASE="0.1.${NIGHTLY_SUFFIX//./}nightly"
    ;;
  *)
    case "$VERSION" in
      *nightly*)
        echo "versao nightly sem data/run reconhecivel: $VERSION" >&2
        exit 1
        ;;
    esac
    # A versão vem do nome da pasta do tarball. Só X.Y.Z tem canal nos dois
    # formatos: um `1.2.3-rc1` viraria `Version: 1.2.3-rc1`, que o dpkg ordena
    # ACIMA da 1.2.3 final, e o mesmo NEVRA `1.2.3-1` do rpm — quem instala o
    # rc nunca sobe para a final. Sem canal, recusa explícita (o nightly tem o
    # dele: `~nightly` no Debian e `Release 0.1` no rpm).
    [[ "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] \
      || { echo "versao semver esperada no tarball (X.Y.Z sem sufixo): $VERSION" >&2; exit 1; }
    DEB_VERSION="$VERSION"; RPM_RELEASE="1"
    ;;
esac

GLIBC_FLOOR="$(glibc_floor "$PAYLOAD/usr/lib/tsurupdf/TsuruPDF" "$PAYLOAD/usr/lib/tsurupdf/libpdfium.so")"
[ -n "$GLIBC_FLOOR" ] || { echo "nao consegui derivar o piso de glibc do payload (readelf --version-info)" >&2; exit 1; }

# --- .deb -------------------------------------------------------------------
if [ "$ONLY" != "rpm" ]; then
DEBROOT="$STAGE/deb"
mkdir -p "$DEBROOT/DEBIAN"
cp -a "$PAYLOAD/." "$DEBROOT/"
control_template "$ROOT/packaging/debian/control.in" > "$DEBROOT/DEBIAN/control"
# Todo NEEDED do ELF real tem de aparecer no Depends gerado. Sem isto, um
# soname novo no binário publica um pacote que instala e quebra na primeira
# execução (achado 4 da revisão TSUR-122).
assert_deb_depends "$DEBROOT/DEBIAN/control"
DEBOUT="$OUTDIR/TsuruPDF-${VERSION}-x86_64.deb"
if command -v dpkg-deb >/dev/null 2>&1; then
  dpkg-deb --root-owner-group --build "$DEBROOT" "$DEBOUT"
else
  dpkg-deb --build "$DEBROOT" "$DEBOUT"
fi
echo "Pronto: $DEBOUT"
fi

# --- .rpm -------------------------------------------------------------------
if [ "$ONLY" != "deb" ]; then
# rpmbuild roda com HOME próprio: um ~/.rpmmacros do runner (ou de quem
# empacota) não pode injetar macro no build (o erro clássico é %_topdir).
export HOME="$STAGE/home"
mkdir -p "$HOME"
RPMROOT="$STAGE/rpm"
mkdir -p "$RPMROOT"/{BUILD,RPMS,SOURCES,SPECS,SRPMS}
# rpmbuild recusa '-' no Version (era o mesmo motivo de o PKGBUILD não
# nascer de nightly): a versão nightly vira Version base + Release com a
# data e o run; a estável fica Version=versão, Release=1. O spec extrai
# o tarball no %prep e reparte o payload — o BUILD nasce do %setup.
cp "$TARBALL" "$RPMROOT/SOURCES/TsuruPDF-$BASE_VERSION-x86_64.tar.xz"
sed -e "s|@VERSION@|$(sed_value "$BASE_VERSION")|g" \
  -e "s|@RELEASE@|$(sed_value "$RPM_RELEASE")|g" \
  -e "s|@GLIBC@|$(sed_value "$GLIBC_FLOOR")|g" \
  "$ROOT/packaging/rpm/tsurupdf.spec.in" > "$RPMROOT/SPECS/tsurupdf.spec"
assert_rpm_requires "$RPMROOT/SPECS/tsurupdf.spec"
RPMBUILD=(rpmbuild --define "_topdir $RPMROOT" --define "_build_id_links none" -bb)
if command -v fakeroot >/dev/null 2>&1 && [ "$(id -u)" -ne 0 ]; then
  fakeroot "${RPMBUILD[@]}" "$RPMROOT/SPECS/tsurupdf.spec"
else
  "${RPMBUILD[@]}" "$RPMROOT/SPECS/tsurupdf.spec"
fi
RPMOUT="$(find "$RPMROOT/RPMS" -name 'tsurupdf-bin-*.x86_64.rpm' | head -n 1)"
[ -n "$RPMOUT" ] && [ -f "$RPMOUT" ] || { echo "rpmbuild nao produziu o .rpm" >&2; exit 1; }
cp "$RPMOUT" "$OUTDIR/TsuruPDF-${VERSION}-x86_64.rpm"
echo "Pronto: $OUTDIR/TsuruPDF-${VERSION}-x86_64.rpm"
fi
