# TsuruPDF no Linux — matriz de instalação por família

O tarball Linux é a fonte única em todas elas: um único binário
glibc-linked e a `libpdfium.so` ao lado, sem rpath (o
`pdfium_candidates_for` em `crates/tsuro/src/engine.rs` carrega a lib por
caminho absoluto ao lado do `current_exe`). Os pacotes só repartem esse
artefato — nada é compilado neles. O payload é idêntico nas três
famílias:

- `/usr/lib/tsurupdf/TsuruPDF` (0755) + `/usr/lib/tsurupdf/libpdfium.so`
  (0644), lado a lado
- `/usr/bin/tsurupdf` → symlink para o binário
- `/usr/share/applications/tsurupdf.desktop` com
  `Exec=/usr/lib/tsurupdf/TsuruPDF %F`
- `/usr/share/icons/hicolor/512x512/apps/tsurupdf.png`
- `/usr/share/licenses/tsurupdf-bin/LICENSE`

## Estado: preparatório até a 1.0

**A primeira release Linux é a 1.0.** As v0.9.x publicam só DMG e NSIS
(decisão do Claudio, 2026-12-14) — enquanto isso, o `PKGBUILD`, o
`.deb` e o `.rpm` falham fechado ou apontam para um asset que ainda não
existe nas releases estáveis. O comando que funciona **hoje** é o do
tarball do branch/CI (ver cada família abaixo); depois do corte da 1.0,
o bump por release é `pkgver`/`Version` novo + `updpkgsums` (Arch) ou
rebuild pelo `scripts/bundle-linux-packages.sh` (deb/rpm), feito por
quem publica a tag.

## Arch / Omarchy — `packaging/arch/` (PR #292)

```sh
# hoje: artefato do branch/CI neste diretório + sha real
gh run download <run-do-branch> -n nightly-tarball -D packaging/arch
cd packaging/arch && updpkgsums && makepkg -si
# depois do publish no AUR (só pós-1.0):
omarchy pkg aur add tsurupdf-bin
```

Detalhe, coexistência com o instalador por usuário e o que segue não
provado: [packaging/arch/README.md](arch/README.md).

## Debian / Ubuntu — `packaging/debian/` + `scripts/bundle-linux-packages.sh` (este PR)

```sh
# hoje: empacote o tarball do branch/CI
./scripts/bundle-linux-packages.sh dist/TsuruPDF-*-x86_64-unknown-linux-gnu.tar.xz dist
sudo apt install ./dist/TsuruPDF-*-x86_64.deb
```

- `Depends` vem do `readelf -d` real: `libc6 (>= 2.39)` (o piso de glibc
  do binário), `libcups2t64 | libcups2` (Debian 13/Ubuntu 24.04+
  renomearam o pacote do CUPS), `libgcc-s1`, `libglvnd0`, `libgl1`,
  `libxkbcommon0`, `libwayland-client0`, `libwayland-egl1`, `libx11-6`,
  `libxcursor1`, `libxi6`.
- `Recommends` (não `Depends`): drivers mesa (`mesa-libgallium |
  libgl1-mesa-glx`), `libegl1`, o próprio `libcups2*` e `cups` — o app
  abre sem stack de GPU; paginação e renderização caem para GL/llvmpipe.
- **Debian 12 (glibc 2.36) recusa limpo**: `apt` para em
  `Depends: libc6 (>= 2.39) but 2.36 is to be installed` — provado em
  container. O piso é do runner de build (glibc 2.39), não chute.

## Fedora / openSUSE — `packaging/rpm/tsurupdf.spec.in` (este PR)

```sh
./scripts/bundle-linux-packages.sh dist/TsuruPDF-*-x86_64-unknown-linux-gnu.tar.xz dist
sudo dnf install ./dist/TsuruPDF-*-x86_64.rpm        # Fedora
sudo zypper install --no-gpg-checks ./dist/TsuruPDF-*-x86_64.rpm   # openSUSE
```

- Um único `.rpm` para as duas famílias: os `Requires` diretos são
  sonames (`libcups.so.2()(64bit)`, `libgcc_s.so.1()(64bit)`,
  `libGL.so.1()(64bit)`, `libwayland-client.so.0()(64bit)`, …), que o
  Fedora resolve para `cups-libs` e o openSUSE para `libcups2`.
  `libglvnd.so.0` **não** é capability nas duas (provado em container)
  — o binário liga `libGL.so.1`, o dispatch.
- O `rpmbuild` recusa `-` no `Version`: versão nightly vira
  `Version` base + `Release` com data/run; a estável fica inteira.
- **O nightly ordena abaixo do estável** da mesma versão nos dois
  formatos: `.deb` sai com `Version: 1.0.1~nightly.…` e o `.rpm` com
  `Release: 0.1.…nightly`, então quem instalou o canal instável sobe
  para o estável com `apt upgrade`/`dnf upgrade` em vez de ficar preso.
  O nome do arquivo continua carregando a versão crua, igual ao asset
  da release.
- RPM local não assinado: o `zypper` exige `--no-gpg-checks` (o `dnf`
  avisa e instala). Assinatura de pacote é trabalho pós-1.0.

## Prova em container limpo (artefato `0.9.1-nightly.20261213.22`)

| Família | Imagem | Instala | `ldd` | Wayland nativa | Paginação |
|---|---|---|---|---|---|
| Debian 13 | `debian:13` (glibc 2.41) | apt OK | limpo | OK, 0 `PDFIUM_MISSING` | diff 12,35% |
| Ubuntu 24.04 | `ubuntu:24.04` | apt OK | limpo | OK, 0 `PDFIUM_MISSING` | diff 12,35% |
| Debian 12 | `debian:12` (glibc 2.36) | **recusa** (`libc6 >= 2.39`) — esperado | — | — | — |
| Fedora | `fedora:latest` | dnf OK | limpo | OK, 0 `PDFIUM_MISSING` | **0,00%** (ver nota) |
| openSUSE | `opensuse/tumbleweed` | zypper OK (`--no-gpg-checks`) | limpo | OK, 0 `PDFIUM_MISSING` | diff 12,35% |

Nota da perna Fedora: a página renderizou (centro `(247,243,236)`,
chrome escuro) e o app ficou vivo, mas o Page_Down sintético (`wtype`)
não paginou nessa captura (p1 == p2 byte a byte). O mapeamento
Espaço/PageDown → próxima página está travado por teste unitário
permanente (`keyboard_message`); a entrega sintética via `wtype` sob
labwc headless é o elo não provado nessa perna — o mesmo evento
paginou nas outras três pernas da matriz.

## O que segue não provado

- **Primeira release Linux (corte 1.0)** — até lá, tudo aqui é
  preparatório e o artefato de prova é o tarball do branch/CI.
- **Omarchy completo e AUR fim a fim**, GPU/Vulkan real (provas em
  llvmpipe), spool físico via CUPS (sem impressora), tema claro/escuro
  via portal (`theme=system` no Linux é sempre escuro), XWayland.
- **Debian 12 e derivados com glibc < 2.39** (ex.: Mint antigo):
  recusados pelo piso — o caminho neles hoje é o tarball + instalador
  por usuário, que não declara piso.
- **Assinatura dos pacotes** (`.deb`/`.rpm` unsigned; o SHA256SUMS da
  release cobre a integridade, não a proveniência).

## Flatpak: avaliado, não construído

A família imutável (Bazzite/Aurora/Bluefin, SteamOS) e o NixOS só
instalam bem via Flatpak/portais. Custo real estimado, para o Claudio
decidir com número:

- **Runtime**: `org.freedesktop.Platform` 24.08 ≈ **1,5–2 GB** baixados
  por máquina (mais o SDK `org.freedesktop.Sdk` de ~2,5 GB só para
  construir). Contra a missão "app leve" (tarball de 9,6 MB), é duas
  ordens de magnitude.
- **Manifest**: `app-id`/`runtime`/`modules` + build do pdfium dentro
  do sandbox (o `libpdfium.so` pré-compilado não pode ser reutilizado
  como está: o runtime tem glibc própria e a lib precisa casar com
  ela) + `finish-args` (`--socket=wayland`/`x11?`, `--device=dri`,
  `--filesystem=` para PDFs fora do home).
- **Portais**: impressão via `org.freedesktop.Flatpak` printing portal
  (CUPS no host), abrir/salvar via FileChooser portal — o app hoje chama
  o backend direto (`printers`/`rfd`); portar é trabalho novo, não um
  reempacotamento.
- **Atualização**: Flatpak tem o próprio canal (Flathub/remoto), então
  seriam três canais para manter (tarball+instalador, PACOTES de
  sistema, Flatpak) por release.

**Recomendação**: não construir Flatpak nesta rodada. Os `.deb`/`.rpm`
cobrem a maior parte do mapa (Debian/Fedora/openSUSE + Arch já tinha);
a família imutável roda o tarball hoje pelo instalador por usuário
(`bun run install:tsuro -- --install`, sem sudo) — que é justamente o
modelo que casa com sistema imutável, sem sandbox novo nem runtime de
2 GB. Reavaliar Flatpak só se virar alvo de release com canal próprio.
