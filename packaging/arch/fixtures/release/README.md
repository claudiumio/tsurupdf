# Fixtures dos testes do PKGBUILD

`packaging.test.ts` executa o `package()` real do `../PKGBUILD` contra esta
árvore, que imita o que `scripts/bundle-linux.sh` põe dentro de
`TsuruPDF-<versão>/` no tarball da release. Nada aqui é o produto.

- `TsuruPDF` e `libpdfium.so`: ELFs mínimos com os mesmos `DT_NEEDED` do
  binário publicado (`libcups.so.2`, `libgcc_s.so.1`, `libm.so.6`,
  `libc.so.6`). O `libpdfium.so` fixture adiciona `libpthread.so.0`. Gerados com:
  - `gcc -O0 -s -o TsuruPDF main.c -Wl,--no-as-needed -l:libcups.so.2 -l:libm.so.6 -l:libgcc_s.so.1`
  - `gcc -shared -fPIC -O0 -s -o libpdfium.so lib.c -Wl,--no-as-needed -l:libpthread.so.0 -l:libm.so.6 -l:libgcc_s.so.1`
- `tsurupdf.desktop`: cópia do `.desktop` que o bundle gera (`Exec=TsuruPDF %F`).
- `tsurupdf.png`: PNG 1x1; o pacote só copia o arquivo.

`LICENSE` não é duplicado: o teste copia o `LICENSE` da raiz, como o bundle faz.

Sem rede, o teste roda só com estas fixtures. Para fechar o laço com o artefato
publicado (nomes, `sha256sums` e `DT_NEEDED` reais), rode:

```sh
TSURU_RELEASE_TARBALL=dist/TsuruPDF-<versão>-x86_64-unknown-linux-gnu.tar.xz \
  bun test packaging/arch
```

O `.gitignore` da raiz ignora `libpdfium.*`; o `.gitignore` local re-inclui o
fixture para que ele viaje no commit dos testes.
