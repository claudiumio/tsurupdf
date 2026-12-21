import { describe, expect, test } from "bun:test";
import {
  chmodSync,
  copyFileSync,
  existsSync,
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
import { dirname, join, resolve } from "node:path";

// Testes do empacotamento .deb/.rpm: executam scripts/bundle-linux-packages.sh
// de verdade sobre um tarball sintético com o mesmo formato da release
// (fixtures de packaging/arch) e conferem o resultado como quem instala o
// vê: arquivos no payload, Depends/Requires cobrindo os NEEDED diretos,
// .desktop instalável e nada setuid. Sem rede, sem pacote real.
const REPO = resolve(import.meta.dir, "..");
const FIXTURES = join(import.meta.dir, "arch", "fixtures", "release");
const SCRIPT = join(REPO, "scripts", "bundle-linux-packages.sh");
// X.Y.Z sem sufixo: é o único formato com canal nos dois pacotes (um
// `-rc1` ordenaria acima da final no dpkg e dividiria a NEVRA final no rpm).
const VERSION = "9.9.9";

// Membros que bundle-linux.sh põe no tarball dentro de TsuruPDF-<versão>/.
const ARCHIVE_FILES = ["TsuruPDF", "libpdfium.so", "tsurupdf.desktop", "tsurupdf.png", "LICENSE"];

// Lista literal do contrato dos dois pacotes (a mesma do PKGBUILD do Arch).
const EXPECTED_PAYLOAD = [
  "usr/bin/tsurupdf",
  "usr/lib/tsurupdf/TsuruPDF",
  "usr/lib/tsurupdf/libpdfium.so",
  "usr/share/applications/tsurupdf.desktop",
  "usr/share/icons/hicolor/512x512/apps/tsurupdf.png",
  "usr/share/licenses/tsurupdf-bin/LICENSE",
].sort();

// Diretórios que o %files declara com %dir (L03: remoção sem sobras).
const DIRS = ["usr/lib/tsurupdf", "usr/share/licenses/tsurupdf-bin"];

// soname -> pacote Debian que o fornece (glibc/libgcc são base, mas ficam
// explícitos: libc6 carrega o piso de glibc do binário).
const DEB_PACKAGE_BY_SONAME: Record<string, string> = {
  "libc.so.6": "libc6",
  "libm.so.6": "libc6",
  "libpthread.so.0": "libc6",
  "ld-linux-x86-64.so.2": "libc6",
  "libgcc_s.so.1": "libgcc-s1",
  "libcups.so.2": "libcups2t64",
};
const DEB_ALTERNATIVES: Record<string, string[]> = {
  libcups2t64: ["libcups2t64", "libcups2"],
};

// soname -> como o Requires do rpm o declara (o rpmbuild também gera os
// versionados; aqui só o soname cru importa como contrato mínimo).
const RPM_SONAME_BY_SONAME: Record<string, string> = {
  "libc.so.6": "libc.so.6()(64bit)",
  "libm.so.6": "libm.so.6()(64bit)",
  "libpthread.so.0": "libpthread.so.0()(64bit)",
  "libgcc_s.so.1": "libgcc_s.so.1()(64bit)",
  "libcups.so.2": "libcups.so.2()(64bit)",
};

const linux = process.platform === "linux";
const hasBash = Bun.which("bash") !== null;
const hasDpkgDeb = Bun.which("dpkg-deb") !== null;
const hasDpkg = Bun.which("dpkg") !== null;
const hasRpmbuild = Bun.which("rpmbuild") !== null;
const hasRpm = Bun.which("rpm") !== null;
const hasReadelf = Bun.which("readelf") !== null;
const hasDesktopValidate = Bun.which("desktop-file-validate") !== null;
const hasTar = Bun.which("tar") !== null;

function sh(args: string[], cwd = REPO): string {
  const run = Bun.spawnSync(args, { cwd });
  if (run.exitCode !== 0) {
    throw new Error(`${args.join(" ")} falhou (${run.exitCode}): ${run.stderr.toString().trim()}`);
  }
  return run.stdout.toString();
}

/** Monta um tarball sintético no formato da release dentro de root/src-pin. */
function buildTarball(
  root: string,
  opts: { omit?: string; extra?: string; version?: string } = {},
): string {
  const version = opts.version ?? VERSION;
  const stage = join(root, "stage", `TsuruPDF-${version}`);
  mkdirSync(stage, { recursive: true });
  for (const name of ARCHIVE_FILES) {
    if (name === opts.omit) continue;
    const source = name === "LICENSE" ? join(REPO, "LICENSE") : join(FIXTURES, name);
    copyFileSync(source, join(stage, name));
  }
  if (opts.extra) writeFileSync(join(stage, opts.extra), "extra\n");
  chmodSync(join(stage, "TsuruPDF"), 0o755);
  const tarball = join(root, `TsuruPDF-${version}-x86_64-unknown-linux-gnu.tar.xz`);
  sh(["tar", "-cJf", tarball, "-C", join(root, "stage"), `TsuruPDF-${version}`]);
  return tarball;
}

function buildPackages(
  root: string,
  tarball: string,
  version = VERSION,
  only: "--deb-only" | "--rpm-only" | null = null,
): { deb: string; rpm: string; out: string } {
  const out = join(root, "out");
  mkdirSync(out, { recursive: true });
  const args = ["bash", SCRIPT, tarball, out];
  if (only) args.push(only);
  const run = Bun.spawnSync(args, { cwd: REPO });
  if (run.exitCode !== 0) {
    throw new Error(`bundle-linux-packages.sh falhou: ${run.stderr.toString().trim()}`);
  }
  return {
    deb: join(out, `TsuruPDF-${version}-x86_64.deb`),
    rpm: join(out, `TsuruPDF-${version}-x86_64.rpm`),
    out,
  };
}

function withPackages<T>(
  fn: (p: { deb: string; rpm: string }) => T,
  tarballOpts: Parameters<typeof buildTarball>[1] = {},
  only: "--deb-only" | "--rpm-only" | null = null,
): T {
  const root = mkdtempSync(join(tmpdir(), "tsuro-pkg-"));
  try {
    return fn(buildPackages(root, buildTarball(root, tarballOpts), tarballOpts.version ?? VERSION, only));
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
}

/** Maior versão de símbolo GLIBC exigida de forma FORTE (weak não conta). */
function strongGlibcFloor(elves: string[]): string {
  const versions = elves.flatMap((elf) =>
    [...sh(["readelf", "--version-info", elf]).matchAll(/Name: GLIBC_([0-9.]+)\s+Flags: ([A-Za-z]+)/g)]
      .filter((m) => m[2].toLowerCase() !== "weak")
      .map((m) => m[1]),
  );
  return versions.sort((a, b) => a.localeCompare(b, undefined, { numeric: true })).at(-1)!;
}

/**
 * Copia o empacotador e os templates para um root temporário e roda a cópia:
 * é como se prova que um guarda morde sem editar o repositório (o script
 * deriva o ROOT do próprio caminho).
 */
function runMutatedBundler(
  root: string,
  tarball: string,
  mutate: (tree: { control: string; spec: string }) => void,
  only: "--deb-only" | "--rpm-only" | null = null,
): { code: number; output: string } {
  const tree = join(root, "tree");
  mkdirSync(join(tree, "scripts"), { recursive: true });
  mkdirSync(join(tree, "packaging", "debian"), { recursive: true });
  mkdirSync(join(tree, "packaging", "rpm"), { recursive: true });
  copyFileSync(SCRIPT, join(tree, "scripts", "bundle-linux-packages.sh"));
  const control = join(tree, "packaging", "debian", "control.in");
  const spec = join(tree, "packaging", "rpm", "tsurupdf.spec.in");
  copyFileSync(join(REPO, "packaging/debian/control.in"), control);
  copyFileSync(join(REPO, "packaging/rpm/tsurupdf.spec.in"), spec);
  mutate({ control, spec });
  const out = join(root, "out-mutated");
  mkdirSync(out, { recursive: true });
  const args = ["bash", join(tree, "scripts", "bundle-linux-packages.sh"), tarball, out];
  if (only) args.push(only);
  const run = Bun.spawnSync(args, { cwd: tree });
  return {
    code: run.exitCode ?? -1,
    output: `${run.stdout.toString()}${run.stderr.toString()}`,
  };
}

function needed(elf: string): string[] {
  const dynamic = sh(["readelf", "-d", elf]);
  return [...dynamic.matchAll(/\(NEEDED\)\s+Shared library: \[([^\]]+)\]/g)].map((m) => m[1]);
}

function debControl(deb: string): Record<string, string> {
  const out: Record<string, string> = {};
  let last = "";
  for (const line of sh(["dpkg-deb", "-f", deb]).split("\n")) {
    const m = /^([A-Za-z-]+):\s*(.*)$/.exec(line);
    if (m) {
      last = m[1];
      out[last] = m[2];
    } else if (line.startsWith(" ") && last) {
      out[last] += "\n" + line;
    }
  }
  return out;
}

function debPayload(deb: string): string[] {
  // dpkg-deb -c imprime "caminho -> alvo" no symlink: fica o caminho.
  return sh(["dpkg-deb", "-c", deb])
    .split("\n")
    .filter((l) => l.trim() !== "")
    .map((l) => l.trim().split(/\s+/).slice(5).join(" ").split(" -> ")[0]);
}

function assertPayloadCommon(root: string): void {
  expect(statSync(join(root, "usr/lib/tsurupdf/TsuruPDF")).mode & 0o777).toBe(0o755);
  expect(statSync(join(root, "usr/lib/tsurupdf/libpdfium.so")).mode & 0o777).toBe(0o644);
  const link = join(root, "usr/bin/tsurupdf");
  expect(lstatSync(link).isSymbolicLink()).toBe(true);
  expect(readlinkSync(link)).toBe("/usr/lib/tsurupdf/TsuruPDF");
  const desktop = readFileSync(join(root, "usr/share/applications/tsurupdf.desktop"), "utf8");
  expect(desktop).toMatch(/^Exec=\/usr\/lib\/tsurupdf\/TsuruPDF %F$/m);
  expect(desktop).toMatch(/^Icon=tsurupdf$/m);
  expect(desktop).not.toMatch(/^Exec=TsuruPDF\b/m);
  expect(statSync(join(root, "usr/share/icons/hicolor/512x512/apps/tsurupdf.png")).isFile()).toBe(true);
  if (hasDesktopValidate) {
    const check = Bun.spawnSync([
      "desktop-file-validate",
      join(root, "usr/share/applications/tsurupdf.desktop"),
    ]);
    expect(`${check.exitCode}:${check.stderr.toString().trim()}`).toBe("0:");
  }
}

describe.skipIf(!linux || !hasBash)("pacotes Linux .deb/.rpm", () => {
  test.skipIf(!hasDpkgDeb)("o .deb instala exatamente o payload do Arch, com Depends cobrindo os NEEDED", () => {
    withPackages(({ deb }) => {
      const files = debPayload(deb)
        .filter((p) => !p.endsWith("/"))
        .map((p) => p.replace(/^\.\//, ""))
        .sort();
      expect(files).toEqual(EXPECTED_PAYLOAD);

      const root = mkdtempSync(join(tmpdir(), "tsuro-deb-"));
      try {
        sh(["dpkg-deb", "-x", deb, root]);
        assertPayloadCommon(root);
        const bin = join(root, "usr/lib/tsurupdf/TsuruPDF");
        expect(statSync(bin).mode & 0o4000).toBe(0);
        expect(statSync(bin).mode & 0o2000).toBe(0);

        const control = debControl(deb);
        expect(control.Package).toBe("tsurupdf-bin");
        expect(control.Version).toBe(VERSION);
        expect(control.Architecture).toBeTruthy();
        const depends = (control.Depends ?? "").split(",").map((s) => s.trim());
        if (hasReadelf) {
          for (const soname of [...new Set([...needed(bin), ...needed(join(root, "usr/lib/tsurupdf/libpdfium.so"))])]) {
            const pkg = DEB_PACKAGE_BY_SONAME[soname];
            if (!pkg) throw new Error(`soname sem pacote Debian mapeado: ${soname}`);
            const alternatives = DEB_ALTERNATIVES[pkg] ?? [pkg];
            const declared = depends.some((d) => alternatives.some((a) => d === a || d.startsWith(`${a} `) || d.startsWith(`${a} (`)));
            expect(declared).toBe(true);
          }
        }
        // O piso de glibc é derivado do símbolo FORTE, não do weak: declarar
        // 2.39 recusava Debian 12/Ubuntu 22.04 onde o app roda (L02).
        if (hasReadelf) {
          const floor = strongGlibcFloor([bin, join(root, "usr/lib/tsurupdf/libpdfium.so")]);
          expect(depends).toContain(`libc6 (>= ${floor})`);
          expect(depends.some((d) => /^libc6 \(>= 2\.(3[6-9]|[4-9]\d)\)$/.test(d))).toBe(false);
        }
        // libxkbcommon-x11 só chega por dlopen: sem ela o app aborta no X11
        // nas quatro famílias testadas (L01), então é Depends, não Recommends.
        expect(depends).toContain("libxkbcommon-x11-0");
        // O servidor CUPS não é dependência de ler: Suggests, não Recommends
        // (286 pacotes num Debian limpo, L05).
        expect(control.Recommends ?? "").not.toContain("cups");
        expect(control.Suggests ?? "").toContain("cups");
      } finally {
        rmSync(root, { recursive: true, force: true });
      }
    }, {}, "--deb-only");
  });

  test.skipIf(!hasRpmbuild || !hasRpm)("o .rpm instala exatamente o payload do Arch, com Requires cobrindo os NEEDED", () => {
    withPackages(({ rpm }) => {
      const listed = sh(["rpm", "-qlp", rpm]).trim().split("\n").map((p) => p.replace(/^\//, ""));
      const files = listed.filter((p) => !DIRS.includes(p)).sort();
      expect(files).toEqual(EXPECTED_PAYLOAD);
      // %dir nos dois caminhos: sem isso `dnf remove` deixa diretórios vazios (L03).
      for (const dir of DIRS) expect(listed).toContain(dir);

      const requires = sh(["rpm", "-qp", "--requires", rpm]);
      if (hasReadelf) {
        for (const soname of [...new Set([...needed(join(FIXTURES, "TsuruPDF")), ...needed(join(FIXTURES, "libpdfium.so"))])]) {
          const req = RPM_SONAME_BY_SONAME[soname];
          if (!req) throw new Error(`soname sem Requires mapeado: ${soname}`);
          expect(requires).toContain(req);
        }
        // Piso forte explícito e o auto-require do weak filtrado (L02): o
        // rpmbuild sozinho exigiria GLIBC_2.39 e barraria glibc 2.36/2.38.
        const floor = strongGlibcFloor([join(FIXTURES, "TsuruPDF"), join(FIXTURES, "libpdfium.so")]);
        expect(requires).toContain(`libc.so.6(GLIBC_${floor})(64bit)`);
        expect(requires).not.toMatch(/libc\.so\.6\(GLIBC_2\.(3[6-9]|[4-9]\d)\)/);
      }
      expect(requires).toContain("libxkbcommon-x11.so.0()(64bit)");
    }, {}, "--rpm-only");
  });

  // L06: o guarda de drift antigo só olhava NEEDED, e por isso publicou um
  // pacote sem libxkbcommon-x11 (dlopen) que instalava e panicava. Agora a
  // lista curada morde.
  test.skipIf(!hasDpkgDeb)("sem libxkbcommon-x11 no Depends o bundle falha", () => {
    const root = mkdtempSync(join(tmpdir(), "tsuro-pkg-dlopen-"));
    try {
      const tarball = buildTarball(root);
      const run = runMutatedBundler(root, tarball, ({ control }) => {
        writeFileSync(
          control,
          readFileSync(control, "utf8").replace(", libxkbcommon-x11-0", ""),
        );
      }, "--deb-only");
      expect(run.code).not.toBe(0);
      expect(run.output).toContain("Depends nao declara libxkbcommon-x11-0");
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });

  test.skipIf(!hasRpmbuild || !hasRpm)("sem o piso de glibc no spec o bundle falha", () => {
    const root = mkdtempSync(join(tmpdir(), "tsuro-pkg-floor-"));
    try {
      const tarball = buildTarball(root);
      const run = runMutatedBundler(root, tarball, ({ spec }) => {
        writeFileSync(
          spec,
          readFileSync(spec, "utf8").replace(/^Requires:\s+libc\.so\.6\(GLIBC_@GLIBC@\)\(64bit\)\n/m, ""),
        );
      }, "--rpm-only");
      expect(run.code).not.toBe(0);
      expect(run.output).toContain("Requires nao declara libc.so.6()(64bit)");
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });

  // L11: Release só aceita [A-Za-z0-9._+~]; um nightly sem data/run viraria
  // um Release inválido em silêncio.
  test.skipIf(!hasDpkgDeb)("versão nightly sem data/run é recusada com mensagem", () => {
    const root = mkdtempSync(join(tmpdir(), "tsuro-pkg-badnightly-"));
    try {
      const tarball = buildTarball(root, { version: "9.9.9-nightly" });
      const out = join(root, "out");
      mkdirSync(out, { recursive: true });
      const run = Bun.spawnSync(["bash", SCRIPT, tarball, out, "--deb-only"], { cwd: REPO });
      expect(run.exitCode).not.toBe(0);
      expect(`${run.stdout.toString()}${run.stderr.toString()}`).toContain("sem data/run reconhecivel");
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });

  // O contrato é UMA raiz TsuruPDF-<versão>/: com duas entradas no topo o
  // `head -n 1` antigo escolhia uma e o resto sumia do pacote em silêncio.
  test("o empacotador recusa tarball com mais de uma entrada no topo", () => {
    const root = mkdtempSync(join(tmpdir(), "tsuro-pkg-toptwo-"));
    try {
      const tarball = buildTarball(root);
      const stage = join(root, "stage");
      writeFileSync(join(stage, "solta.txt"), "solta\n");
      const two = join(root, "TsuruPDF-two.tar.xz");
      sh(["tar", "-cJf", two, "-C", stage, `TsuruPDF-${VERSION}`, "solta.txt"]);
      const out = join(root, "out");
      mkdirSync(out, { recursive: true });
      const run = Bun.spawnSync(["bash", SCRIPT, two, out, "--deb-only"], { cwd: REPO });
      expect(run.exitCode).not.toBe(0);
      expect(`${run.stdout.toString()}${run.stderr.toString()}`).toContain("mais de uma entrada no topo");
      expect(readdirSync(out)).toEqual([]);
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });

  // A versão sai do nome da pasta do tarball, não de um `git describe`: sem
  // validação, um nome torto viraria o Version do .deb e o nome do arquivo.
  // `1.2` é versão Debian válida (`dpkg --compare-versions 1.2 lt 1.2.0`), então
  // o teste morde pela guarda e não pelo erro do `dpkg-deb`.
  test("versão estável fora do semver é recusada com mensagem", () => {
    const root = mkdtempSync(join(tmpdir(), "tsuro-pkg-badversion-"));
    try {
      const tarball = buildTarball(root, { version: "1.2" });
      const out = join(root, "out");
      mkdirSync(out, { recursive: true });
      const run = Bun.spawnSync(["bash", SCRIPT, tarball, out, "--deb-only"], { cwd: REPO });
      expect(run.exitCode).not.toBe(0);
      expect(`${run.stdout.toString()}${run.stderr.toString()}`).toContain("versao semver esperada");
      expect(readdirSync(out)).toEqual([]);
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });

  // Um sufixo de pré-release é semver, mas os dois formatos não têm canal para
  // ele: `1.2.3-rc1` fica ACIMA de `1.2.3` no dpkg e divide a NEVRA final do
  // rpm, então quem instala o rc nunca sobe para a final por `apt upgrade`.
  test.skipIf(!hasDpkg)("versão de pré-release é recusada: não há canal nos dois formatos", () => {
    const root = mkdtempSync(join(tmpdir(), "tsuro-pkg-prerelease-"));
    try {
      const above = Bun.spawnSync(["dpkg", "--compare-versions", "1.2.3-rc1", "gt", "1.2.3"]);
      expect(above.exitCode).toBe(0);
      const tarball = buildTarball(root, { version: "1.2.3-rc1" });
      const out = join(root, "out");
      mkdirSync(out, { recursive: true });
      const run = Bun.spawnSync(["bash", SCRIPT, tarball, out], { cwd: REPO });
      expect(run.exitCode).not.toBe(0);
      expect(`${run.stdout.toString()}${run.stderr.toString()}`).toContain("versao semver esperada");
      expect(readdirSync(out)).toEqual([]);
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });

  // Os valores entram em `s|||` via sed: `&` expande para o match inteiro e
  // `|`/`\` fecham o comando. O helper tem de devolver o literal intacto.
  test("o substituidor de template escapa & | e \\ do valor", () => {
    const script = readFileSync(SCRIPT, "utf8");
    const start = script.indexOf("sed_value() {");
    expect(start).toBeGreaterThan(-1);
    const helper = script.slice(start, script.indexOf("\n}", start) + 2);
    const run = Bun.spawnSync([
      "bash",
      "-c",
      `${helper}\nprintf '%s\\n' '@V@' | sed -e "s|@V@|$(sed_value '1.0.0&x|y\\z')|g"`,
    ]);
    expect(run.exitCode).toBe(0);
    expect(run.stdout.toString().trim()).toBe("1.0.0&x|y\\z");
  });

  // rpmbuild lê $HOME/.rpmmacros: o do runner (ou de quem empacota) não pode
  // reescrever o build. HOME próprio no script é o que isola isso.
  test.skipIf(!hasRpmbuild)("o rpmbuild não herda o ~/.rpmmacros de quem empacota", () => {
    const root = mkdtempSync(join(tmpdir(), "tsuro-pkg-home-"));
    try {
      const tarball = buildTarball(root);
      const home = join(root, "home");
      mkdirSync(home, { recursive: true });
      writeFileSync(join(home, ".rpmmacros"), "%_buildshell /bin/false\n");
      const out = join(root, "out");
      mkdirSync(out, { recursive: true });
      const run = Bun.spawnSync(["bash", SCRIPT, tarball, out, "--rpm-only"], {
        cwd: REPO,
        env: { ...process.env, HOME: home },
      });
      expect(`${run.stdout.toString()}${run.stderr.toString()}`).not.toContain("/bin/false");
      expect(run.exitCode).toBe(0);
      expect(existsSync(join(out, `TsuruPDF-${VERSION}-x86_64.rpm`))).toBe(true);
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });

  test("o empacotador recusa um membro faltando do tarball", () => {
    const root = mkdtempSync(join(tmpdir(), "tsuro-pkg-missing-"));
    try {
      const tarball = buildTarball(root, { omit: "libpdfium.so" });
      const out = join(root, "out");
      mkdirSync(out, { recursive: true });
      const run = Bun.spawnSync(["bash", SCRIPT, tarball, out], { cwd: REPO });
      expect(run.exitCode).not.toBe(0);
      expect(`${run.stdout.toString()}${run.stderr.toString()}`).toContain("libpdfium.so");
      expect(readdirSync(out)).toEqual([]);
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });

  test("o empacotador recusa um membro extra do tarball", () => {
    const root = mkdtempSync(join(tmpdir(), "tsuro-pkg-extra-"));
    try {
      const tarball = buildTarball(root, { extra: "surpresa.txt" });
      const out = join(root, "out");
      mkdirSync(out, { recursive: true });
      const run = Bun.spawnSync(["bash", SCRIPT, tarball, out], { cwd: REPO });
      expect(run.exitCode).not.toBe(0);
      expect(`${run.stdout.toString()}${run.stderr.toString()}`).toContain("surpresa.txt");
      expect(readdirSync(out)).toEqual([]);
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });

  // Achado 2 da revisão TSUR-122: o nightly tem de ordenar ABAIXO do estável
  // que ele precede, senão quem instalou o canal instável nunca sobe para o
  // estável com `apt upgrade`/`dnf upgrade`.
  test.skipIf(!hasDpkgDeb || !hasRpmbuild || !hasRpm)(
    "versão nightly ordena abaixo do estável nos dois formatos",
    () => {
      const nightly = "9.9.9-nightly.20261213.22";
      const root = mkdtempSync(join(tmpdir(), "tsuro-pkg-order-"));
      try {
        const built = buildPackages(root, buildTarball(root, { version: nightly }), nightly);
        const debVersion = debControl(built.deb).Version;
        expect(debVersion).toBe("9.9.9~nightly.20261213.22");
        // dpkg: nightly < estável da mesma versão, e o contrário é falso.
        expect(Bun.spawnSync(["dpkg", "--compare-versions", debVersion, "lt", "9.9.9"]).exitCode).toBe(0);
        expect(Bun.spawnSync(["dpkg", "--compare-versions", "9.9.9", "lt", debVersion]).exitCode).not.toBe(0);

        const nevra = sh(["rpm", "-qp", "--queryformat", "%{VERSION}-%{RELEASE}", built.rpm]).trim();
        expect(nevra).toBe("9.9.9-0.1.2026121322nightly");
        const evalCmp = (a: string, b: string) =>
          sh(["rpm", "--eval", `%{lua: print(rpm.vercmp("${a}", "${b}"))}`]).trim();
        expect(evalCmp("9.9.9-1", "9.9.9-0.1.2026121322nightly")).toBe("1");
        expect(evalCmp("9.9.9-0.1.2026121322nightly", "9.9.9-1")).toBe("-1");
      } finally {
        rmSync(root, { recursive: true, force: true });
      }
    },
  );

  // Achado 3 da revisão TSUR-122: ` Homepage:` indentado vira continuação da
  // Description e o .deb sai sem o campo.
  test.skipIf(!hasDpkgDeb)("o .deb carrega Homepage e Description como campos distintos", () => {
    withPackages(({ deb }) => {
      const control = debControl(deb);
      expect(control.Homepage).toBe("https://github.com/claudiumio/tsurupdf");
      expect(control.Description).toContain("TsuruPDF");
      expect(control.Description).not.toContain("Homepage");
    }, {}, "--deb-only");
  });

  test("control.in e tsurupdf.spec.in declaram nome e sufixo -bin", () => {
    const control = readFileSync(join(REPO, "packaging", "debian", "control.in"), "utf8");
    expect(control).toMatch(/^Package: tsurupdf-bin$/m);
    expect(control).toMatch(/^Architecture: @ARCH@$/m);
    const spec = readFileSync(join(REPO, "packaging", "rpm", "tsurupdf.spec.in"), "utf8");
    expect(spec).toMatch(/^Name:\s+tsurupdf-bin$/m);
    expect(spec).toMatch(/^ExclusiveArch:\s+x86_64$/m);
    expect(existsSync(join(REPO, "packaging", "arch", "PKGBUILD"))).toBe(true);
    expect(dirname(SCRIPT)).toContain("scripts");
  });
});

describe.skipIf(!linux || !hasBash || !hasTar)("receita manual de sistemas imutáveis", () => {
  test("a receita do README grava X-TsuruPDF-Version e o --check lê a versão", async () => {
    const root = mkdtempSync(join(tmpdir(), "tsuro-immutable-"));
    const home = join(root, "home");
    const prevHome = process.env.HOME;
    const prevData = process.env.XDG_DATA_HOME;
    try {
      const readme = readFileSync(join(REPO, "packaging", "README.md"), "utf8");
      const section = readme.slice(readme.indexOf("## SteamOS"));
      const block = /```sh\n([\s\S]*?)```/.exec(section);
      if (!block?.[1]) throw new Error("a receita do README não está num bloco ```sh");
      // O bloco documentado roda literalmente: é ele que o usuário copia.
      const stage = join(root, "stage", `TsuruPDF-${VERSION}`);
      mkdirSync(stage, { recursive: true });
      for (const file of ARCHIVE_FILES) {
        const src = join(FIXTURES, file);
        // O fixture não traz LICENSE; a receita não o usa, mas o formato do
        // tarball é o da release.
        if (file === "LICENSE" && !existsSync(src)) writeFileSync(join(stage, file), "MIT\n");
        else copyFileSync(src, join(stage, file));
      }
      chmodSync(join(stage, "TsuruPDF"), 0o755);
      const tarball = join(
        root,
        `TsuruPDF-${VERSION}-x86_64-unknown-linux-gnu.tar.xz`,
      );
      const tar = Bun.spawnSync(["tar", "-cJf", tarball, "-C", join(root, "stage"), `TsuruPDF-${VERSION}`]);
      if (tar.exitCode !== 0) throw new Error(`tar falhou: ${tar.stderr.toString()}`);

      const recipe = Bun.spawnSync(["bash", "-e", "-c", block[1]], {
        cwd: root,
        env: { ...process.env, HOME: home, XDG_DATA_HOME: join(home, ".local", "share") },
      });
      expect(recipe.exitCode).toBe(0);

      const entry = readFileSync(join(home, ".local", "share", "applications", "tsurupdf.desktop"), "utf8");
      expect(entry).toContain(`X-TsuruPDF-Version=${VERSION}`);
      expect(entry).toContain(`Exec="${join(home, ".local", "share", "tsurupdf", `TsuruPDF-${VERSION}`, "TsuruPDF")}" %F`);

      // `installedOnLinux` lê o XDG_DATA_HOME do processo: o mesmo que a
      // receita usou, para o teste olhar a instalação que ela criou.
      process.env.XDG_DATA_HOME = join(home, ".local", "share");
      const { installedOnLinux } = await import("../scripts/install-tsuro.ts");
      expect(await installedOnLinux()).toEqual({ state: "installed", version: VERSION });
    } finally {
      if (prevHome === undefined) delete process.env.HOME;
      else process.env.HOME = prevHome;
      if (prevData === undefined) delete process.env.XDG_DATA_HOME;
      else process.env.XDG_DATA_HOME = prevData;
      rmSync(root, { recursive: true, force: true });
    }
  });
});

describe.skipIf(!linux || !hasBash || !hasDpkgDeb || !hasReadelf)(
  "piso de glibc: só símbolo FORTE conta, sem depender do caixa do readelf",
  () => {
    // O readelf real imprime `Flags: WEAK` em maiúsculo nas linhas weak; um
    // filtro [a-z] deixava essas linhas vazias e o piso saía por acidente.
    // O stub devolve a saída do readelf real em tudo, menos no --version-info
    // do binário, onde entra o caso pedido.
    const cases: Array<{ name: string; lines: string[]; floor: string }> = [
      {
        name: "WEAK maiúsculo 2.39 ao lado de forte 2.35",
        lines: [
          " 0x0010:   Name: GLIBC_2.32  Flags: none  Version: 3",
          " 0x0038:   Name: GLIBC_2.35  Flags: none  Version: 5",
          " 0x0050:   Name: GLIBC_2.39  Flags: WEAK  Version: 6",
        ],
        floor: "2.35",
      },
      {
        name: "weak minúsculo 2.38 acima do forte 2.20",
        lines: [
          " 0x0010:   Name: GLIBC_2.20  Flags: none  Version: 3",
          " 0x0038:   Name: GLIBC_2.38  Flags: weak  Version: 5",
        ],
        floor: "2.20",
      },
      {
        name: "só símbolos fortes",
        lines: [
          " 0x0010:   Name: GLIBC_2.17  Flags: none  Version: 3",
          " 0x0038:   Name: GLIBC_2.28  Flags: none  Version: 5",
        ],
        floor: "2.28",
      },
    ];
    for (const item of cases) {
      test(item.name, () => {
      const root = mkdtempSync(join(tmpdir(), "tsuro-floor-"));
      try {
        const tarball = buildTarball(root, { version: VERSION });
        const bin = join(root, "bin");
        mkdirSync(bin, { recursive: true });
        const stub = join(bin, "readelf");
        writeFileSync(
          stub,
          [
            "#!/bin/sh",
            `REAL="${Bun.which("readelf")}"`,
            'if [ "$1" = "--version-info" ]; then',
            '  case "$2" in',
            "    */TsuruPDF)",
            "      echo \"Version needs section '.gnu.version_r' contains 3 entries:\"",
            ...item.lines.map((line) => `      echo '${line}'`),
            "      exit 0",
            "      ;;",
            "  esac",
            "fi",
            'exec "$REAL" "$@"',
            "",
          ].join("\n"),
        );
        chmodSync(stub, 0o755);
        const out = join(root, "out");
        mkdirSync(out, { recursive: true });
        const run = Bun.spawnSync(["bash", SCRIPT, tarball, out, "--deb-only"], {
          cwd: REPO,
          env: { ...process.env, PATH: `${bin}:${process.env.PATH ?? ""}` },
        });
        if (run.exitCode !== 0) throw new Error(run.stderr.toString().trim());
        const depends = (debControl(join(out, `TsuruPDF-${VERSION}-x86_64.deb`)).Depends ?? "")
          .split(",")
          .map((d) => d.trim());
        expect(depends).toContain(`libc6 (>= ${item.floor})`);
        for (const other of ["2.36", "2.38", "2.39"]) {
          if (other === item.floor) continue;
          expect(depends).not.toContain(`libc6 (>= ${other})`);
        }
      } finally {
        rmSync(root, { recursive: true, force: true });
      }
      });
    }
  },
);
