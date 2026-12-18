# TsuruPDF no Arch / Omarchy

O tarball Linux é a fonte única: um único binário glibc-linked e a
`libpdfium.so` ao lado, sem rpath (o `pdfium_candidates_for` em
`crates/tsuro/src/engine.rs` carrega a lib por caminho absoluto ao
lado do `current_exe`). Este diretório só reparte esse artefato como
pacote Arch — nada é compilado aqui.

## Estado: preparatório até a primeira release Linux (corte 1.0)

O `PKGBUILD` deste diretório aponta para a release `v${pkgver}`
publicada e falha fechado (404 + sha marcador recusado) enquanto ela
não existir. **O comando que funciona hoje:**

```sh
# 1. baixe o artefato do branch/CI e coloque o .tar.xz NESTE diretório
gh run download <run-do-branch> -n nightly-tarball -D .
# 2. gere o sha real a partir do arquivo local
updpkgsums          # so isto: reescreve so o array sha256sums
# 3. construa e instale
makepkg -si
```

## Corte da 1.0 (o que quem publica faz)

A primeira release Linux é a 1.0 e é ela que dá ao `source` do
`PKGBUILD` um alvo real. Na ordem, depois do tag `v1.0.0`:

```sh
pkgver=1.0.0                                    # 1. PKGBUILD, versão sem o 'v'
updpkgsums                                      # 2. sha256 real do tarball da release
makepkg --printsrcinfo > .SRCINFO               # 3. o mesmo .SRCINFO que vai ao AUR
makepkg -si                                     # 4. prova numa Arch limpa
git add PKGBUILD .SRCINFO                       # 5. commit neste repo
```

O push no AUR (`tsurupdf-bin`) é da conta/SSH do Claudio: o `.SRCINFO`
gerado aqui é o arquivo que sobe, e o `pkgver` dele tem de casar com o
`PKGBUILD`. Antes do publish, `omarchy pkg aur add tsurupdf-bin` não
existe — a RPC do AUR devolve `resultcount: 0`.

O `.SRCINFO` **está commitado** neste diretório desde o começo, gerado
de um `PKGBUILD` cujo `sha256sums` é o marcador
`REPLACE_WITH_RELEASE_SHA256`. Isso não atrapalha nada: `makepkg`
ignora o `.SRCINFO` (ele serve à RPC do AUR e a quem lê o metadado sem
baixar o pacote) e só lê o `PKGBUILD`. No corte os dois são regerados
juntos — `updpkgsums` muda o `sha256sums` do `PKGBUILD` e
`makepkg --printsrcinfo > .SRCINFO` reescreve o metadado com o sha
real, no mesmo commit.

## arm64 (aarch64): não publicado

`arch=('x86_64')` é intencional. O bundle só monta x86_64, o
instalador recusa `linux/arm64` dizendo isso, e o `.deb`/`.rpm` também
saem só x86_64. Publicar arm64 pede triple parametrizado nos três
bundles e hardware (ou runner `ubuntu-24.04-arm`) para provar que
abre — nada disso entra antes da 1.0.

## Omarchy (depois do publish no AUR)

```sh
omarchy pkg aur add tsurupdf-bin
```

O pacote AUR nasce do `PKGBUILD` daqui (+ `.SRCINFO` gerado, commitado
neste diretório). Nome `-bin` porque é um entregável pré-compilado
cuja fonte está neste repo.

O Omarchy é Arch + Hyprland/Wayland. O binário usa o backend Wayland
do winit quando `WAYLAND_DISPLAY` está presente (Wayland primeiro, X11
depois, ver `winit-0.30.13/src/platform_impl/linux/mod.rs`); sem
Wayland, cai para X11. O caminho X11 exige `libxkbcommon-x11`,
`libxcursor` e `libxi` (todos no `depends`, provados por remoção num
container Arch limpo); o caminho Wayland, `libwayland-client`/`-egl`
e `libxkbcommon`. `mesa` no Arch não traz ICD Vulkan (o software é o
`vulkan-swrast`, não declarado): sem driver Vulkan o wgpu cai para
GL/llvmpipe, que é o caminho provado. XWayland foi **um** caso
observado de falha (`Surface::configure: Invalid surface` no labwc)
— declarado, não prometido.

## Coexistência com a instalação por usuário (instalador Bun)

O instalador Bun (`bun run install:tsuro -- --install`) instala na
casa do usuário (`$XDG_DATA_HOME/tsurupdf`) e grava um
`tsurupdf.desktop` **por usuário** com o mesmo desktop ID. Pela spec
freedesktop, o `.desktop` do usuário sombreia o do sistema — é ele
que abre no menu sempre que existe os dois. `command -v tsurupdf`
continua sendo o do pacote (`/usr/bin`), porque por usuário não entra
no PATH. Remova um dos dois para voltar ao outro (a remoção do pacote
é `pacman -R tsurupdf-bin`; a do instalador é apagar a pasta e o
`.desktop` do usuário).

## Prova (Arch limpa)

Container `archlinux:base` (glibc 2.44; o binário pede no máximo
GLIBC_2.39) com o artefato do PR #291, sessão **Wayland nativa**
(`WAYLAND_DISPLAY=wayland-0` presente, `DISPLAY` ausente, labwc
headless + mesa llvmpipe): o app abriu `guia-folio.pdf`, rendeu sem
`PDFIUM_MISSING`, paginou (PageDown, diff 12,35%), zoom/abas/atalhos
medidos, HiDPI 1.25/1.5/2 medido, reinstall/upgrade/`pacman -R` sem
sobras. Matriz completa em `reports/TSUR-65-arch-audit.md` (drive do
Captain). O pacote foi construído com `makepkg` a partir do mesmo
`package()` e o `ldd` do instalado fechou sem "not found".

## O que segue não provado

- **Omarchy completo e AUR fim a fim** (Quickshell, tema,
  `omarchy pkg aur add`): substituído por Arch + Wayland; o comando
  AUR só existe depois do primeiro publish.
- **GPU/Vulkan real**: prova em llvmpipe (software).
- **Impressão física via CUPS**: sem impressora na bancada; o diálogo
  mostra "Nenhuma impressora encontrada" e o `libcups` resolve.
  Imprimir-para-PDF não tem caminho no app.
- **Tema pelo portal**: `theme=system` no Linux é sempre escuro (o
  portal não é consultado) — registrado, fora deste escopo.
- **glibc mais nova que a do runner (2.39)**: binário antigo roda em
  glibc mais nova (o Arch 2.44 provou); o risco é o contrário —
  runner futuro pedir glibc maior que a do Arch — mitigado pelo
  tarball refeito a cada release.
