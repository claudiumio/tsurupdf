# TsuruPDF no Arch / Omarchy

O tarball Linux é a fonte única: um único binário glibc-linked e a
`libpdfium.so` ao lado, sem rpath (o engine carrega a lib por caminho
absoluto ao lado do `current_exe`). Este diretório só reparte esse
artefato como pacote Arch — nada é compilado aqui.

## Omarchy (comando exato)

```sh
omarchy pkg aur add tsurupdf   # após o primeiro publish no AUR
# ou, do PKGBUILD deste diretório:
makepkg -si
```

O Omarchy é Arch + Hyprland/Wayland. O binário usa o backend Wayland
do winit quando `WAYLAND_DISPLAY` está presente (Wayland primeiro, X11
depois, ver `winit-0.30.13/src/platform_impl/linux/mod.rs`); sem
Wayland, cai para X11/XWayland. O caminho X11 exige
`libxkbcommon-x11`; o caminho Wayland, `libwayland-client`/`-egl` e o
loader Vulkan/mesa — tudo declarado nos `depends`.

## Por que PKGBUILD no repo, e não só AUR

O PKGBUILD aqui é a fonte revisada do pacote. Publicar no AUR é um
push do mesmo arquivo (com o sha da release); o custo recorrente é o
bump por release: `pkgver`, `updpkgsums` e `.SRCINFO` — três linhas,
feitas por quem publica a tag. Sem o bump, o `makepkg` recusa o sha
velho em vez de instalar um artefato errado, o que é o comportamento
querido.

## Prova (Arch limpa, artefato do branch)

Container `archlinux:base` com o tarball deste PR, GLIBC 2.44 do Arch
(o binário exige no máximo GLIBC_2.39), sessão **Wayland nativa**
(`WAYLAND_DISPLAY=wayland-0` presente, `DISPLAY` ausente, compositor
headless via labwc/wlroots com mesa llvmpipe): o app abriu
`guia-folio.pdf`, rendeu a página sem `PDFIUM_MISSING` e paginou
(PageDown, diff 12,35%) na mesma sessão. O `makepkg` do PKGBUILD
gerou o pacote, o `pacman -U` instalou e o `ldd` do instalado fechou
sem "not found". Captura medida em
`renders/TSUR-65/arch-wayland-native.png` (drive do Captain).

## O que ficou sem provar

- **Omarchy completo** (Quickshell, tema, `omarchy pkg aur add` fim a
  fim): substituído por Arch + Wayland, como combinado. O comando AUR
  só existe depois do primeiro publish do PKGBUILD.
- **GPU real / driver**: a prova foi llvmpipe (software). Mesa real e
  ICDs de vendor não foram exercitados.
- **Impressão física via CUPS**: nenhuma impressora nesta bancada; a
  dependência `libcups.so.2` resolve, o spool não foi provado.
- **glibc mais nova que a do runner Ubuntu (2.39)**: o pedido máximo
  do binário é GLIBC_2.39; Arch atual (2.44) roda. Rolling muito à
  frente pode exigir rebuild do artefato no runner — o tarball é
  reconstruído a cada release, então o risco é de uma release, não
  permanente.
