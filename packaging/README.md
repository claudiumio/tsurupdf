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
existe nas releases estáveis. **A próxima estável publica Linux**: a
partir do corte, o `publish-release.sh` exige o `.tar.xz` **e** o
`.deb`/`.rpm` ao lado do DMG e do NSIS (SHA256SUMS com 7 linhas no
estável, 5 no nightly) — não é uma promessa futura, é o que o script já
faz quando o job Linux do `release.yml` entrega os arquivos. O comando
que funciona **hoje** é o do tarball do branch/CI (ver cada família
abaixo); depois do corte, o bump por release é `pkgver`/`Version` novo
+ `updpkgsums` (Arch) ou rebuild pelo
`scripts/bundle-linux-packages.sh` (deb/rpm), feito por quem publica a
tag.

**Ordem do corte:** os PRs entram na `main` nesta ordem — #291
(tarball, workflow e instalador) → #292 (Arch) → #295 (deb/rpm) →
#314/#315 (o app Linux: CLI, abas, energia, tema do sistema e UX,
empilhados no topo) — e só depois sai a tag `v1.0.0`. Taggear antes do
#295 publica uma release sem `.deb`/`.rpm` (o passo de empacotamento e o
`publish-release.sh` que exige os três formatos chegam no #295); taggear
antes do #291 publica um `.tar.xz` com o `.desktop` antigo; taggear
antes do #314/#315 publica um app que ignora `%F`, o tema do sistema e o
idioma do desktop. Nada disso é opcional: a release publicada é a que
estiver na `main` no instante da tag.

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

- `Depends` vem do `readelf -d` real: `libcups2t64 | libcups2`
  (Debian 13/Ubuntu 24.04+ renomearam o pacote do CUPS), `libgcc-s1`,
  `libglvnd0`, `libgl1`, `libxkbcommon0`, **`libxkbcommon-x11-0`**,
  `libwayland-client0`, `libwayland-egl1`, `libx11-6`, `libxcursor1`,
  `libxi6`.
- **`libxkbcommon-x11-0` é `Depends`, não `Recommends`.** A lib só chega
  por `dlopen` (winit), então nenhum `NEEDED` a revela — e sem ela o app
  **aborta** na primeira execução em X11 (`Library
  libxkbcommon-x11.so could not be loaded`, exit 134), nas quatro
  famílias medidas. São 2,8 MB, e com `--no-install-recommends` (comum
  em sistema mínimo) um `Recommends` publicaria de novo um pacote que
  instala e panica.
- **O piso de glibc é derivado, não chutado**: o empacotador lê
  `readelf --version-info` do binário e da `libpdfium.so` e usa a maior
  versão de símbolo **forte** — hoje `libc6 (>= 2.35)`. O `GLIBC_2.39`
  que aparece no `readelf` é **weak** e não é exigível; declarar 2.39
  recusava Debian 12 e Ubuntu 22.04 onde o app roda e pagina.
- `Recommends` (não `Depends`): drivers mesa (`mesa-libgallium |
  libgl1-mesa-glx`) e `libegl1` — o app abre sem stack de GPU;
  paginação e renderização caem para GL/llvmpipe.
- `Suggests: cups`. O servidor de impressão não é dependência de **ler**:
  `Recommends: cups` puxava 286 pacotes num Debian limpo (172 no Ubuntu
  24.04, com snapd). `libcups2` continua em `Depends` porque é `NEEDED`
  direto — imprimir precisa da biblioteca, não do daemon.

## Fedora / openSUSE — `packaging/rpm/tsurupdf.spec.in` (este PR)

```sh
./scripts/bundle-linux-packages.sh dist/TsuruPDF-*-x86_64-unknown-linux-gnu.tar.xz dist
sudo dnf install ./dist/TsuruPDF-*-x86_64.rpm        # Fedora
sudo zypper install --allow-unsigned-rpm ./dist/TsuruPDF-*-x86_64.rpm   # openSUSE
```

- Um único `.rpm` para as duas famílias: os `Requires` diretos são
  sonames (`libcups.so.2()(64bit)`, `libgcc_s.so.1()(64bit)`,
  `libGL.so.1()(64bit)`, `libwayland-client.so.0()(64bit)`, …), que o
  Fedora resolve para `cups-libs` e o openSUSE para `libcups2`.
  `libglvnd.so.0` **não** é capability nas duas (provado em container)
  — o binário liga `libGL.so.1`, o dispatch.
- **Piso de glibc explícito no spec**: `Requires:
  libc.so.6(GLIBC_2.35)(64bit)` mais `%global __requires_exclude
  ^libc[.]so[.]6[(]GLIBC_`. O `rpmbuild` gera `Requires` a partir dos
  símbolos e inclui o `GLIBC_2.39` **weak**, o que barraria glibc
  2.36/2.38 onde o app roda; o filtro derruba as versionadas e a linha
  explícita declara só o piso forte. (Backslash no `%global` é comido
  pelo rpm — o padrão usa classe de caractere de propósito.)
- `%dir /usr/lib/tsurupdf` e `%dir /usr/share/licenses/tsurupdf-bin`: sem
  isso `dnf remove`/`zypper remove` deixam os dois diretórios vazios.
- O `rpmbuild` recusa `-` no `Version`: versão nightly vira
  `Version` base + `Release` com data/run; a estável fica inteira. Um
  nightly sem `<aaaammdd>.<run>` reconhecível **falha o bundle** em vez
  de gerar um `Release` inválido em silêncio.
- **O nightly ordena abaixo do estável** da mesma versão nos dois
  formatos: `.deb` sai com `Version: 1.0.1~nightly.…` e o `.rpm` com
  `Release: 0.1.…nightly`, então quem instalou o canal instável sobe
  para o estável com `apt upgrade`/`dnf upgrade` em vez de ficar preso.
  O nome do arquivo continua carregando a versão crua, igual ao asset
  da release.
- RPM local não assinado: o `zypper` exige `--allow-unsigned-rpm` (o
  `--no-gpg-checks` é flag morta e o zypper 1.14 responde `The flag
  --no-gpg-checks is not known`); o `dnf` avisa e instala. Assinatura de
  pacote é trabalho pós-1.0.

## Prova em container limpo — X11, sem nenhuma dependência à mão

Artefato `0.9.1-nightly.20261213.22`, pacotes refeitos com o piso derivado
e o `libxkbcommon-x11` no `Depends`/`Requires`. Cada perna instala o
pacote **sem** instalar nada de XKB depois: se a lib viesse por fora, a
prova não valeria.

**Piso declarado: um só, `2.35`.** É o maior símbolo GLIBC **forte** do
payload (`readelf --version-info` sem as linhas `Flags: weak`), e é o que
sai no `libc6 (>= 2.35)` do `.deb` e no `libc.so.6(GLIBC_2.35)(64bit)` do
`.rpm` do mesmo artefato — conferido nos pacotes que o CI construiu, não
só na bancada. A coluna "glibc da distro" abaixo é a versão **da
distro**, não o requisito do pacote: Debian 12 tem 2.36 e instala um
pacote que pede 2.35.

| Família | glibc da distro (não é o piso) | Instala | XKB veio do pacote | Abre (X11) | Pagina (`AE`) | Remove sem sobras |
|---|---|---|---|---|---|---|
| Debian 12 | 2.36 | **apt OK** (antes recusava) | sim | vivo, 0 panic | 128 694 px | sim |
| Ubuntu 22.04 | 2.35 | **apt OK** (antes recusava) | sim | vivo, 0 panic | 128 694 px | sim |
| Debian 13 | 2.41 | apt OK | sim | vivo, **0 panic** (antes exit 134) | 0 | sim |
| Ubuntu 24.04 | 2.39 | apt OK | sim | vivo, **0 panic** (antes exit 134) | 0 | sim |
| Fedora | 2.44 | dnf OK | sim | vivo, 0 panic (antes exit 134) | 0 | sim, 0 diretório |
| openSUSE TW | 2.44 | zypper OK | sim (capability `libxkbcommon-x11.so.0`) | vivo, 0 panic (antes exit 134) | 0 | sim, 0 diretório |

`AE` = pixels diferentes entre a página 1 e a 2 depois de um `Page_Down`
(`compare -metric AE`). Onde deu 0, a entrega sintética do evento por
`xdotool key --window` não chegou ao app nesta captura — o mapeamento
Espaço/PageDown → próxima página está travado por teste unitário
(`keyboard_message`) e o mesmo evento paginou nas duas pernas Debian 12 /
Ubuntu 22.04. É limite da bancada, não do pacote.

## Prova anterior — Wayland nativa (labwc headless)

| Família | Imagem | Instala | `ldd` | Wayland nativa | Paginação |
|---|---|---|---|---|---|
| Debian 13 | `debian:13` (glibc 2.41) | apt OK | limpo | OK, 0 `PDFIUM_MISSING` | diff 12,35% |
| Ubuntu 24.04 | `ubuntu:24.04` | apt OK | limpo | OK, 0 `PDFIUM_MISSING` | diff 12,35% |
| Fedora | `fedora:latest` | dnf OK | limpo | OK, 0 `PDFIUM_MISSING` | **0,00%** (ver nota) |
| openSUSE | `opensuse/tumbleweed` | zypper OK (`--allow-unsigned-rpm`) | limpo | OK, 0 `PDFIUM_MISSING` | diff 12,35% |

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
- **Distros com glibc < 2.35** (Debian 11, Ubuntu 20.04, Mint antigo):
  recusadas pelo piso derivado no `.deb`/`.rpm`, e o instalador por
  usuário também recusa (sonda `getconf GNU_LIBC_VERSION` antes do
  swap). Nelas não há caminho hoje, nem por pacote nem por instalador.
- **Assinatura dos pacotes** (`.deb`/`.rpm` unsigned; o SHA256SUMS da
  release cobre a integridade, não a proveniência).

## SteamOS, Steam Deck e sistemas imutáveis — passo manual (1.0)

`/usr` é read-only nessa família, então `pacman`/AUR não é o caminho, e
o instalador por usuário (`bun run install:tsuro -- --install`) exige
Bun instalado. O caminho da 1.0 é manual, todo dentro do home, sem sudo
e sem Bun:

```sh
mkdir -p ~/.local/share/tsurupdf ~/.local/share/applications \
  ~/.local/share/icons/hicolor/512x512/apps
tar -xJf TsuruPDF-*-x86_64-unknown-linux-gnu.tar.xz -C ~/.local/share/tsurupdf
version=$(ls ~/.local/share/tsurupdf)
cp "$HOME/.local/share/tsurupdf/$version/tsurupdf.png" \
  ~/.local/share/icons/hicolor/512x512/apps/tsurupdf.png
sed "s|^Exec=TsuruPDF %F$|Exec=\"$HOME/.local/share/tsurupdf/$version/TsuruPDF\" %F|" \
  "$HOME/.local/share/tsurupdf/$version/tsurupdf.desktop" >~/.local/share/applications/tsurupdf.desktop
printf 'X-TsuruPDF-Version=%s\n' "${version#TsuruPDF-}" \
  >>~/.local/share/applications/tsurupdf.desktop
```

A receita é a mesma que o instalador faz, escrita à mão: o `.desktop`
do usuário é o que o launcher lê, o `Exec` absoluto é obrigatório porque
o tarball traz `Exec=TsuruPDF` (nome no PATH), e a linha
`X-TsuruPDF-Version` é o que `bun run install:tsuro -- --check` lê para
dizer a versão instalada. Medido num HOME temporário com o tarball real:
`desktop-file-validate` sai 0, o `Exec` aponta para binário executável e
`install:tsuro --check` imprime `Instalado: 0.9.1`. Nada é escrito fora
de `~/.local/share`.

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
a família imutável roda o tarball hoje pela receita manual da seção
acima (sem sudo, sem Bun, sem sandbox novo nem runtime de 2 GB).
Reavaliar Flatpak só se virar alvo de release com canal próprio.
