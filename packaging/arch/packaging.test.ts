import { describe, expect, test } from "bun:test";
import {
  chmodSync,
  copyFileSync,
  lstatSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readlinkSync,
  readdirSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { basename, dirname, join, resolve } from "node:path";

// Testes de comportamento do PKGBUILD Arch: executam `package()` de verdade
// contra um tarball sintético com o mesmo formato da release e conferem o
// resultado como um usuário do pacote o veria (arquivos instalados, Exec,
// NEEDED, sha). `TSURU_RELEASE_TARBALL=<arquivo>` troca a fixture pelo
// tarball publicado e fecha o laço com o artefato real; sem ele (caminho
// normal, sem rede) a fixture é o contrato do bundle-linux.sh.
const REPO = resolve(import.meta.dir, "../..");
const PKGBUILD = process.env.TSURU_PKGBUILD ?? join(REPO, "packaging", "arch", "PKGBUILD");
const FIXTURES = join(import.meta.dir, "fixtures", "release");
const RELEASE_TARBALL = process.env.TSURU_RELEASE_TARBALL;
const PLACEHOLDER_SHA = "REPLACE_WITH_RELEASE_SHA256";

// Membros que bundle-linux.sh põe no tarball dentro de TsuruPDF-<versão>/.
const ARCHIVE_FILES = ["TsuruPDF", "libpdfium.so", "tsurupdf.desktop", "tsurupdf.png", "LICENSE"];

// soname -> pacote Arch que o fornece (dono do arquivo em /usr/lib). glibc e
// libgcc estão no base e são implicitamente satisfeitos (namcap os lista como
// "implicitly satisfied"); libcups NÃO é — precisa constar em depends.
const PACKAGE_BY_SONAME: Record<string, string> = {
  "libc.so.6": "glibc",
  "libm.so.6": "glibc",
  "libpthread.so.0": "glibc",
  "ld-linux-x86-64.so.2": "glibc",
  "libgcc_s.so.1": "libgcc",
  "libcups.so.2": "libcups",
};
const BASE_PACKAGES = new Set(["glibc", "libgcc"]);

const linux = process.platform === "linux";
const hasBash = Bun.which("bash") !== null;
const hasReadelf = Bun.which("readelf") !== null;
const hasDesktopValidate = Bun.which("desktop-file-validate") !== null;

function sh(args: string[], cwd = REPO): string {
  const run = Bun.spawnSync(args, { cwd });
  if (run.exitCode !== 0) {
    throw new Error(`${args.join(" ")} falhou (${run.exitCode}): ${run.stderr.toString().trim()}`);
  }
  return run.stdout.toString();
}

function pkgbuildEval(script: string, file = PKGBUILD): string {
  const run = Bun.spawnSync(
    ["bash", "--noprofile", "--norc", "-c", `set -euo pipefail\n. "$1"\n${script}`, "pkgbuild", file],
    { cwd: REPO },
  );
  if (run.exitCode !== 0) {
    throw new Error(`PKGBUILD não carregou: ${run.stderr.toString().trim()}`);
  }
  return run.stdout.toString();
}

function pkgbuildScalar(name: string, file = PKGBUILD): string {
  return pkgbuildEval(`printf '%s' "\${${name}}"`, file);
}

function pkgbuildArray(name: string, file = PKGBUILD): string[] {
  return pkgbuildEval(`printf '%s\\n' "\${${name}[@]}"`, file)
    .split("\n")
    .filter((line) => line !== "");
}

function assertNeededCovered(sonames: string[], depends: string[]): void {
  const unknown = sonames.filter((soname) => !(soname in PACKAGE_BY_SONAME));
  // Um soname novo exige uma linha nova no mapa e em depends, nunca um
  // "not found" na máquina do usuário.
  if (unknown.length > 0) {
    throw new Error(
      `soname sem pacote Arch mapeado: ${unknown.join(", ")}. ` +
        `Descubra o dono com \`pacman -F <soname>\` e acrescente ao mapa e a depends.`,
    );
  }
  const missing = sonames
    .map((soname) => ({ soname, pkg: PACKAGE_BY_SONAME[soname] }))
    .filter(({ pkg }) => !depends.includes(pkg) && !BASE_PACKAGES.has(pkg));
  if (missing.length > 0) {
    throw new Error(
      `depends não declara o provedor direto: ${missing
        .map(({ soname, pkg }) => `${soname} -> ${pkg}`)
        .join(", ")} (namcap: "Dependency ... detected and not included").`,
    );
  }
}

function walkFiles(dir: string, prefix = ""): string[] {
  const out: string[] = [];
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const rel = prefix === "" ? entry.name : `${prefix}/${entry.name}`;
    if (entry.isDirectory()) out.push(...walkFiles(join(dir, entry.name), rel));
    else out.push(rel);
  }
  return out;
}

// Linha do array sha256sums: a única que updpkgsums (e o procedimento
// documentado) reescreve. Trocar o marcador sem âncora também reescrevia
// a linha do guarda em package() — foi o achado 1 da revisão TSUR-72.
const SHA_ARRAY_LINE = /^sha256sums=\('REPLACE_WITH_RELEASE_SHA256'\)$/m;

/** Cópia do PKGBUILD com um sha válido qualquer: o gate de marcador é
 * testado à parte; os demais testes exercitam o package() de verdade. */
function pkgbuildWithSha(): string {
  const src = readFileSync(PKGBUILD, "utf8");
  const digest = "a".repeat(64);
  const text = SHA_ARRAY_LINE.test(src)
    ? src.replace(SHA_ARRAY_LINE, `sha256sums=('${digest}')`)
    : src;
  const dir = mkdtempSync(join(tmpdir(), "tsuro-arch-pkgbuild-"));
  const copy = join(dir, "PKGBUILD");
  writeFileSync(copy, text);
  return copy;
}

function spawnPackage(file: string, srcdir: string, pkgdir: string) {
  return Bun.spawnSync(
    [
      "bash",
      "--noprofile",
      "--norc",
      "-c",
      'set -euo pipefail\nmsg2() { printf "%s\\n" "$*"; }\n. "$1"\nsrcdir="$2"\npkgdir="$3"\ncd "$srcdir"\npackage',
      "pkgbuild",
      file,
      srcdir,
      pkgdir,
    ],
    { cwd: REPO },
  );
}

/** Roda package() com $srcdir já contendo TsuruPDF-<pkgver>. */
function runPackage(file: string, srcdir: string): string {
  const pkgdir = join(dirname(srcdir), "pkg");
  mkdirSync(pkgdir, { recursive: true });
  const run = spawnPackage(file, srcdir, pkgdir);
  if (run.exitCode !== 0) {
    throw new Error(`package() falhou: ${run.stderr.toString().trim()}`);
  }
  return pkgdir;
}

/** Monta $root/src/TsuruPDF-<pkgver> com os membros da release; omit/extra
 * montam o tarball fora do contrato para exercitar a recusa do package(). */
function stageFixture(root: string, opts: { omit?: string; extra?: string } = {}): string {
  const version = pkgbuildScalar("pkgver");
  const srcdir = join(root, "src");
  const staged = join(srcdir, `TsuruPDF-${version}`);
  mkdirSync(staged, { recursive: true });
  for (const name of ARCHIVE_FILES) {
    if (name === opts.omit) continue;
    const source = name === "LICENSE" ? join(REPO, "LICENSE") : join(FIXTURES, name);
    copyFileSync(source, join(staged, name));
  }
  if (opts.extra) writeFileSync(join(staged, opts.extra), "extra\n");
  if (opts.omit !== "TsuruPDF") chmodSync(join(staged, "TsuruPDF"), 0o755);
  return srcdir;
}

/** Monta o tarball sintético (mesmo layout da release) e roda package(). */
function buildFromFixture(): { root: string; pkgdir: string } {
  const root = mkdtempSync(join(tmpdir(), "tsuro-arch-"));
  return { root, pkgdir: runPackage(pkgbuildWithSha(), stageFixture(root)) };
}

function withFixture<T>(fn: (built: { root: string; pkgdir: string }) => T): T {
  const built = buildFromFixture();
  try {
    return fn(built);
  } finally {
    rmSync(built.root, { recursive: true, force: true });
  }
}

function needed(elf: string): string[] {
  const dynamic = sh(["readelf", "-d", elf]);
  return [...dynamic.matchAll(/\(NEEDED\)\s+Shared library: \[([^\]]+)\]/g)].map((m) => m[1]);
}

describe.skipIf(!linux || !hasBash)("PKGBUILD Arch", () => {
  test("instala exatamente os membros do tarball nos caminhos que o pacote promete", () => {
    withFixture(({ pkgdir }) => {
      // Lista literal do contrato do pacote (spec do README/PKGBUILD).
      expect(walkFiles(pkgdir).sort()).toEqual([
        "usr/bin/tsurupdf",
        "usr/lib/tsurupdf/TsuruPDF",
        "usr/lib/tsurupdf/libpdfium.so",
        "usr/share/applications/tsurupdf.desktop",
        "usr/share/icons/hicolor/512x512/apps/tsurupdf.png",
        "usr/share/licenses/tsurupdf-bin/LICENSE",
      ]);
      expect(statSync(join(pkgdir, "usr/lib/tsurupdf/TsuruPDF")).mode & 0o777).toBe(0o755);
      expect(statSync(join(pkgdir, "usr/lib/tsurupdf/libpdfium.so")).mode & 0o777).toBe(0o644);
      const link = join(pkgdir, "usr/bin/tsurupdf");
      expect(lstatSync(link).isSymbolicLink()).toBe(true);
      expect(readlinkSync(link)).toBe("/usr/lib/tsurupdf/TsuruPDF");
    });
  });

  test.skipIf(!hasReadelf)("cada NEEDED dos ELFs tem pacote declarado em depends", () => {
    const depends = pkgbuildArray("depends");
    assertNeededCovered(
      [...needed(join(FIXTURES, "TsuruPDF")), ...needed(join(FIXTURES, "libpdfium.so"))],
      depends,
    );
    expect(new Set(depends).size).toBe(depends.length);
  });

  test("pkgver é semver e source aponta para a release v<pkgver>", () => {
    // makepkg recusa hífen em pkgver; a forma nightly (-nightly.…) seria
    // inválida aqui — o pacote só nasce de release estável publicada.
    expect(pkgbuildScalar("pkgname")).toBe("tsurupdf-bin");
    const pkgver = pkgbuildScalar("pkgver");
    expect(pkgver).toMatch(/^\d+\.\d+\.\d+$/);
    expect(pkgbuildArray("source")).toEqual([
      `https://github.com/claudiumio/tsurupdf/releases/download/v${pkgver}/TsuruPDF-${pkgver}-x86_64-unknown-linux-gnu.tar.xz`,
    ]);
  });

  // O pacote é preparatório até a primeira release com tarball Linux:
  // com o marcador, o teste é pulado COM MOTIVO (o gate de verdade é o
  // package() recusar o marcador e o sha bater no modo artefato real).
  // Assim que o sha for real, este teste passa a exigir o formato.
  test("sha256sums é um sha real quando o pacote sai do marcador", () => {
    const sums = pkgbuildArray("sha256sums");
    expect(sums).toHaveLength(1);
    const [sum] = sums;
    if (sum === PLACEHOLDER_SHA) {
      console.log(
        `SKIP sha: marcador ${PLACEHOLDER_SHA} ativo (pré-release); ` +
          `o gate é package() recusar o marcador e TSURU_RELEASE_TARBALL no publish.`,
      );
      return;
    }
    expect(sum).toMatch(/^[0-9a-f]{64}$/);
  });

  test("o .desktop instalado tem [Desktop Entry] e Exec absoluto que existe no pacote", () => {
    withFixture(({ pkgdir }) => {
      const desktop = readFileSync(
        join(pkgdir, "usr/share/applications/tsurupdf.desktop"),
        "utf8",
      );
      const firstLine = desktop
        .split("\n")
        .map((line) => line.trim())
        .find((line) => line !== "" && !line.startsWith("#"));
      expect(firstLine).toBe("[Desktop Entry]");

      const exec = /^Exec=(.+)$/m.exec(desktop)?.[1];
      expect(exec).toBe("/usr/lib/tsurupdf/TsuruPDF %F");
      const executable = exec!.split(/\s+/)[0];
      expect(executable.startsWith("/")).toBe(true);
      expect(statSync(join(pkgdir, executable)).isFile()).toBe(true);

      expect(desktop).toMatch(/^Icon=tsurupdf$/m);
      expect(desktop).toMatch(/^Type=Application$/m);
      expect(desktop).toMatch(/^MimeType=application\/pdf;$/m);
      expect(
        statSync(join(pkgdir, "usr/share/icons/hicolor/512x512/apps/tsurupdf.png")).isFile(),
      ).toBe(true);
      expect(desktop).not.toMatch(/^Exec=TsuruPDF\b/m);

      if (hasDesktopValidate) {
        const check = Bun.spawnSync(["desktop-file-validate", join(pkgdir, "usr/share/applications/tsurupdf.desktop")]);
        expect(`${check.exitCode}:${check.stderr.toString().trim()}`).toBe("0:");
      }
    });
  });

  test.skipIf(RELEASE_TARBALL === undefined)(
    "o tarball publicado tem exatamente os membros que package() reparte",
    () => {
      const pkgver = pkgbuildScalar("pkgver");
      const tarball = RELEASE_TARBALL!;
      expect(basename(tarball)).toBe(
        `TsuruPDF-${pkgver}-x86_64-unknown-linux-gnu.tar.xz`,
      );
      const members = sh(["tar", "-tJf", tarball])
        .trim()
        .split("\n")
        .map((line) => line.replace(/\/$/, ""));
      expect(members.sort()).toEqual(
        [`TsuruPDF-${pkgver}`, ...ARCHIVE_FILES.map((name) => `TsuruPDF-${pkgver}/${name}`)].sort(),
      );

      const root = mkdtempSync(join(tmpdir(), "tsuro-arch-real-"));
      try {
        const srcdir = join(root, "src");
        mkdirSync(srcdir, { recursive: true });
        sh(["tar", "-xJf", tarball, "-C", srcdir]);
        const pkgdir = runPackage(pkgbuildWithSha(), srcdir);
        const executable = join(pkgdir, "usr/lib/tsurupdf/TsuruPDF");
        expect(statSync(executable).isFile()).toBe(true);
        const desktop = readFileSync(
          join(pkgdir, "usr/share/applications/tsurupdf.desktop"),
          "utf8",
        );
        expect(desktop).toMatch(/^Exec=\/usr\/lib\/tsurupdf\/TsuruPDF %F$/m);
        expect(desktop).toMatch(/^Icon=tsurupdf$/m);
        // O .desktop do tarball é o mesmo contrato que o instalador Bun exige:
        // Exec=TsuruPDF; os dois consumidores reescrevem para caminho absoluto.
        expect(
          readFileSync(join(srcdir, `TsuruPDF-${pkgver}`, "tsurupdf.desktop"), "utf8"),
        ).toMatch(/^Exec=TsuruPDF %F$/m);
        if (hasReadelf) {
          assertNeededCovered(
            [
              ...needed(join(srcdir, `TsuruPDF-${pkgver}`, "TsuruPDF")),
              ...needed(join(srcdir, `TsuruPDF-${pkgver}`, "libpdfium.so")),
            ],
            pkgbuildArray("depends"),
          );
        }
      } finally {
        rmSync(root, { recursive: true, force: true });
      }
    },
  );

  // Achado do TSUR-121 no #291: o StartupWMClass apontava para o nome do
  // binário (`TsuruPDF`), mas o app publica `WM_CLASS = "tsurupdf"` — o
  // iced_winit usa o mesmo `application_id` no X11 e no Wayland. O launcher
  // então nunca agrupava a janela pela entrada.
  test("StartupWMClass do .desktop é o application_id que o app publica", () => {
    const main = readFileSync(join(REPO, "crates/tsuro/src/main.rs"), "utf8");
    const appId = main.match(/application_id:\s*"([^"]+)"/)?.[1];
    expect(appId).toBe("tsurupdf");
    const pattern = new RegExp(`^StartupWMClass=${appId}$`, "m");
    expect(readFileSync(join(FIXTURES, "tsurupdf.desktop"), "utf8")).toMatch(pattern);
    expect(readFileSync(join(REPO, "scripts", "bundle-linux.sh"), "utf8")).toMatch(pattern);
  });

  test("package() recusa o sha marcador com mensagem legível", () => {
    // PKGBUILD real (marcador): package() tem de abortar nomeando o motivo.
    const root = mkdtempSync(join(tmpdir(), "tsuro-arch-guard-"));
    try {
      const version = pkgbuildScalar("pkgver");
      const srcdir = join(root, "src");
      const staged = join(srcdir, `TsuruPDF-${version}`);
      mkdirSync(staged, { recursive: true });
      for (const name of ARCHIVE_FILES) {
        const source = name === "LICENSE" ? join(REPO, "LICENSE") : join(FIXTURES, name);
        copyFileSync(source, join(staged, name));
      }
      chmodSync(join(staged, "TsuruPDF"), 0o755);
      const pkgdir = join(root, "pkg");
      mkdirSync(pkgdir, { recursive: true });
      const run = Bun.spawnSync(
        [
          "bash", "--noprofile", "--norc", "-c",
          'set -euo pipefail\nmsg2() { printf "%s\\n" "$*"; }\n. "$1"\nsrcdir="$2"\npkgdir="$3"\ncd "$srcdir"\npackage',
          "pkgbuild", PKGBUILD, srcdir, pkgdir,
        ],
        { cwd: REPO },
      );
      expect(run.exitCode).not.toBe(0);
      const out = `${run.stdout.toString()}${run.stderr.toString()}`;
      expect(out).toContain("sha256sums ainda e marcador");
      expect(readdirSync(pkgdir)).toEqual([]);
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });

  // Achados 1 e 3 da revisão TSUR-72 (request-changes em 17ec43d):
  // 1) o procedimento documentado (updpkgsums) tem de trocar só o array
  //    sha256sums — nunca a linha do guarda em package(); depois dele,
  //    package() tem de funcionar sobre a cópia.
  // 3) o guarda de conteúdo tem de recusar (exit != 0) um membro faltando
  //    E um membro extra, também fora do modo artefato real.

  test("o procedimento documentado troca so o array sha256sums e package() funciona", () => {
    const root = mkdtempSync(join(tmpdir(), "tsuro-arch-doc-"));
    try {
      const src = readFileSync(PKGBUILD, "utf8");
      // A regex do array casa EXATAMENTE uma vez, e o marcador continua
      // presente na comparação do guarda: e isso que o fallback sed
      // antigo destruia (trocava as duas ocorrencias).
      expect(src.match(SHA_ARRAY_LINE)).toHaveLength(1);
      const guardLines = src.split("\n").filter((l) => l.includes(PLACEHOLDER_SHA));
      expect(guardLines).toHaveLength(2);
      const digest = "b".repeat(64);
      const updated = src.replace(SHA_ARRAY_LINE, `sha256sums=('${digest}')`);
      expect(updated.split("\n").filter((l) => l.includes(PLACEHOLDER_SHA))).toHaveLength(1);
      expect(updated).toContain('[ "${sha256sums[0]}" = "' + PLACEHOLDER_SHA + '" ]');

      const copy = join(root, "PKGBUILD");
      writeFileSync(copy, updated);
      const srcdir = stageFixture(root);
      const pkgdir = join(root, "pkg");
      mkdirSync(pkgdir, { recursive: true });
      const run = spawnPackage(copy, srcdir, pkgdir);
      if (run.exitCode !== 0) {
        throw new Error(`package() apos o procedimento documentado falhou: ${run.stderr.toString().trim()}`);
      }
      expect(statSync(join(pkgdir, "usr/lib/tsurupdf/TsuruPDF")).isFile()).toBe(true);
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });

  test("package() recusa um membro faltando do tarball", () => {
    const root = mkdtempSync(join(tmpdir(), "tsuro-arch-missing-"));
    try {
      const srcdir = stageFixture(root, { omit: "libpdfium.so" });
      const pkgdir = join(root, "pkg");
      mkdirSync(pkgdir, { recursive: true });
      const run = spawnPackage(pkgbuildWithSha(), srcdir, pkgdir);
      expect(run.exitCode).not.toBe(0);
      const out = `${run.stdout.toString()}${run.stderr.toString()}`;
      expect(out).toContain("tarball mudou");
      expect(Bun.file(join(pkgdir, "usr/lib/tsurupdf/TsuruPDF")).size).toBe(0);
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });

  test("package() recusa um membro extra do tarball", () => {
    const root = mkdtempSync(join(tmpdir(), "tsuro-arch-extra-"));
    try {
      const srcdir = stageFixture(root, { extra: "surpresa.txt" });
      const pkgdir = join(root, "pkg");
      mkdirSync(pkgdir, { recursive: true });
      const run = spawnPackage(pkgbuildWithSha(), srcdir, pkgdir);
      expect(run.exitCode).not.toBe(0);
      const out = `${run.stdout.toString()}${run.stderr.toString()}`;
      expect(out).toContain("tarball mudou");
      expect(Bun.file(join(pkgdir, "usr/lib/tsurupdf/TsuruPDF")).size).toBe(0);
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });


  test.skipIf(RELEASE_TARBALL === undefined)(
    "sha256sums bate com o tarball publicado e com o nome da release",
    () => {
      const sums = pkgbuildArray("sha256sums");
      const digest = new Bun.CryptoHasher("sha256").update(readFileSync(RELEASE_TARBALL!)).digest("hex");
      expect(digest).toBe(sums[0]);
      expect(basename(RELEASE_TARBALL!)).toBe(
        `TsuruPDF-${pkgbuildScalar("pkgver")}-x86_64-unknown-linux-gnu.tar.xz`,
      );
    },
  );
});
