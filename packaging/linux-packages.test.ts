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
const VERSION = "9.9.9-test";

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
const hasRpmbuild = Bun.which("rpmbuild") !== null;
const hasRpm = Bun.which("rpm") !== null;
const hasReadelf = Bun.which("readelf") !== null;
const hasDesktopValidate = Bun.which("desktop-file-validate") !== null;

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
): { deb: string; rpm: string; out: string } {
  const out = join(root, "out");
  mkdirSync(out, { recursive: true });
  const run = Bun.spawnSync(["bash", SCRIPT, tarball, out], { cwd: REPO });
  if (run.exitCode !== 0) {
    throw new Error(`bundle-linux-packages.sh falhou: ${run.stderr.toString().trim()}`);
  }
  return {
    deb: join(out, `TsuruPDF-${version}-x86_64.deb`),
    rpm: join(out, `TsuruPDF-${version}-x86_64.rpm`),
    out,
  };
}

function withPackages<T>(fn: (p: { deb: string; rpm: string }) => T, tarballOpts: Parameters<typeof buildTarball>[1] = {}): T {
  const root = mkdtempSync(join(tmpdir(), "tsuro-pkg-"));
  try {
    return fn(buildPackages(root, buildTarball(root, tarballOpts)));
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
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
        // O piso de glibc é parte do contrato (Debian 12 recusa limpo).
        expect(depends.some((d) => d.startsWith("libc6 (>= 2.39)"))).toBe(true);
      } finally {
        rmSync(root, { recursive: true, force: true });
      }
    });
  });

  test.skipIf(!hasRpmbuild || !hasRpm)("o .rpm instala exatamente o payload do Arch, com Requires cobrindo os NEEDED", () => {
    withPackages(({ rpm }) => {
      const files = sh(["rpm", "-qlp", rpm]).trim().split("\n").map((p) => p.replace(/^\//, "")).sort();
      expect(files).toEqual(EXPECTED_PAYLOAD);
      const requires = sh(["rpm", "-qp", "--requires", rpm]);
      if (hasReadelf) {
        for (const soname of [...new Set([...needed(join(FIXTURES, "TsuruPDF")), ...needed(join(FIXTURES, "libpdfium.so"))])]) {
          const req = RPM_SONAME_BY_SONAME[soname];
          if (!req) throw new Error(`soname sem Requires mapeado: ${soname}`);
          expect(requires).toContain(req);
        }
      }
    });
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
  test.skipIf(!hasDpkgDeb || !hasRpm)(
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
    });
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
