import { describe, expect, test } from "bun:test";
import {
  chmodSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import {
  hostGlibcVersion,
  installLinux,
  main,
  installedOnLinux,
  linuxVersionFromAsset,
  packageManagedLinux,
  tarFailureMessage,
} from "../install-tsuro.ts";

const hasTar = Bun.spawnSync(["tar", "--version"]).exitCode === 0;

function fakeTarball(root: string, version: string): string {
  const stage = join(root, `stage-${version}`);
  const dir = join(stage, `TsuruPDF-${version}`);
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, "TsuruPDF"), `bin-${version}`);
  chmodSync(join(dir, "TsuruPDF"), 0o755);
  writeFileSync(join(dir, "libpdfium.so"), "so");
  writeFileSync(
    join(dir, "tsurupdf.desktop"),
    "[Desktop Entry]\nType=Application\nName=TsuruPDF\nExec=TsuruPDF %F\nIcon=tsurupdf\n",
  );
  writeFileSync(join(dir, "tsurupdf.png"), "png");
  const tarball = join(root, `TsuruPDF-${version}-x86_64-unknown-linux-gnu.tar.xz`);
  const run = Bun.spawnSync(["tar", "-cJf", tarball, "-C", stage, `TsuruPDF-${version}`]);
  expect(run.exitCode).toBe(0);
  return tarball;
}

describe("installLinux (upgrade)", () => {
  test.skipIf(!hasTar || process.platform === "win32")(
    "segunda instalação aterrissa na pasta nova e o .desktop aponta para ela",
    async () => {
      const root = mkdtempSync(join(tmpdir(), "tsuro-linux-install-"));
      const dataHome = join(root, "data");
      const prev = process.env.XDG_DATA_HOME;
      process.env.XDG_DATA_HOME = dataHome;
      try {
        const v1 = "0.9.0";
        const v2 = "0.9.1-nightly.20261213.7";
        await installLinux(
          fakeTarball(root, v1),
          `TsuruPDF-${v1}-x86_64-unknown-linux-gnu.tar.xz`,
        );
        const dest = join(dataHome, "tsurupdf");
        expect(readdirSync(dest)).toEqual([`TsuruPDF-${v1}`]);

        await installLinux(
          fakeTarball(root, v2),
          `TsuruPDF-${v2}-x86_64-unknown-linux-gnu.tar.xz`,
        );
        // Só a pasta nova fica, e o .desktop aponta Exec/versão para ela.
        expect(readdirSync(dest)).toEqual([`TsuruPDF-${v2}`]);
        const desktop = readFileSync(
          join(dataHome, "applications", "tsurupdf.desktop"),
          "utf8",
        );
        expect(desktop).toContain(`Exec="${join(dest, `TsuruPDF-${v2}`, "TsuruPDF")}" %F`);
        expect(desktop).toContain(`X-TsuruPDF-Version=${v2}`);
        expect(existsSync(join(dest, `TsuruPDF-${v2}`, "TsuruPDF"))).toBe(true);
        expect(
          existsSync(
            join(dataHome, "icons", "hicolor", "512x512", "apps", "tsurupdf.png"),
          ),
        ).toBe(true);
      } finally {
        if (prev === undefined) delete process.env.XDG_DATA_HOME;
        else process.env.XDG_DATA_HOME = prev;
        rmSync(root, { recursive: true, force: true });
      }
    },
  );

  test.skipIf(!hasTar || process.platform === "win32")(
    "falha na extração ou na validação preserva a instalação antiga intacta",
    async () => {
      const root = mkdtempSync(join(tmpdir(), "tsuro-linux-install-fail-"));
      const dataHome = join(root, "data");
      const prev = process.env.XDG_DATA_HOME;
      process.env.XDG_DATA_HOME = dataHome;
      try {
        const v1 = "0.9.0";
        const v2 = "0.9.1-nightly.20261213.7";
        await installLinux(
          fakeTarball(root, v1),
          `TsuruPDF-${v1}-x86_64-unknown-linux-gnu.tar.xz`,
        );
        const dest = join(dataHome, "tsurupdf");
        const desktopV1 = readFileSync(
          join(dataHome, "applications", "tsurupdf.desktop"),
          "utf8",
        );
        const binV1 = readFileSync(join(dest, `TsuruPDF-${v1}`, "TsuruPDF"), "utf8");
        // Um symlink com nome de versão antiga ao lado da instalação: o
        // swap descarta o link, nunca segue para o alvo.
        const outside = join(root, "outside");
        mkdirSync(outside, { recursive: true });
        writeFileSync(join(outside, "keep.txt"), "keep");
        symlinkSync(outside, join(dest, "TsuruPDF-0.0.0-link"), "dir");

        // (a) Tarball truncado: a extração falha e nada muda.
        const corrupt = join(root, `TsuruPDF-${v2}-x86_64-unknown-linux-gnu.tar.xz`);
        writeFileSync(corrupt, "isto não é um tarball xz");
        await expect(
          installLinux(corrupt, `TsuruPDF-${v2}-x86_64-unknown-linux-gnu.tar.xz`),
        ).rejects.toThrow();
        expect(readdirSync(dest).sort()).toEqual(["TsuruPDF-0.0.0-link", `TsuruPDF-${v1}`]);
        expect(readFileSync(join(dest, `TsuruPDF-${v1}`, "TsuruPDF"), "utf8")).toBe(binV1);
        expect(
          readFileSync(join(dataHome, "applications", "tsurupdf.desktop"), "utf8"),
        ).toBe(desktopV1);

        // (b) Tarball válido mas sem libpdfium.so: a validação barra e nada muda.
        const stage = join(root, `stage-no-so-${v2}`);
        const dir = join(stage, `TsuruPDF-${v2}`);
        mkdirSync(dir, { recursive: true });
        writeFileSync(join(dir, "TsuruPDF"), `bin-${v2}`);
        chmodSync(join(dir, "TsuruPDF"), 0o755);
        writeFileSync(
          join(dir, "tsurupdf.desktop"),
          "[Desktop Entry]\nType=Application\nName=TsuruPDF\nExec=TsuruPDF %F\nIcon=tsurupdf\n",
        );
        const noSo = join(root, `TsuruPDF-${v2}-x86_64-unknown-linux-gnu.tar.xz`);
        const made = Bun.spawnSync(["tar", "-cJf", noSo, "-C", stage, `TsuruPDF-${v2}`]);
        expect(made.exitCode).toBe(0);
        await expect(
          installLinux(noSo, `TsuruPDF-${v2}-x86_64-unknown-linux-gnu.tar.xz`),
        ).rejects.toThrow("libpdfium.so");
        expect(readdirSync(dest).sort()).toEqual(["TsuruPDF-0.0.0-link", `TsuruPDF-${v1}`]);
        expect(readFileSync(join(outside, "keep.txt"), "utf8")).toBe("keep");

        // (c) Upgrade válido: a pasta nova entra, a antiga sai, e o symlink
        // some como link — o alvo continua intacto.
        await installLinux(
          fakeTarball(root, v2),
          `TsuruPDF-${v2}-x86_64-unknown-linux-gnu.tar.xz`,
        );
        expect(readdirSync(dest)).toEqual([`TsuruPDF-${v2}`]);
        expect(readFileSync(join(outside, "keep.txt"), "utf8")).toBe("keep");
        expect(
          readFileSync(join(dataHome, "applications", "tsurupdf.desktop"), "utf8"),
        ).toContain(`Exec="${join(dest, `TsuruPDF-${v2}`, "TsuruPDF")}" %F`);
      } finally {
        if (prev === undefined) delete process.env.XDG_DATA_HOME;
        else process.env.XDG_DATA_HOME = prev;
        rmSync(root, { recursive: true, force: true });
      }
    },
  );

  test.skipIf(!hasTar || process.platform === "win32")(
    "reinstalar a mesma versão é idempotente (swap same-version sem ENOTEMPTY)",
    async () => {
      const root = mkdtempSync(join(tmpdir(), "tsuro-linux-install-same-"));
      const dataHome = join(root, "data");
      const prev = process.env.XDG_DATA_HOME;
      process.env.XDG_DATA_HOME = dataHome;
      try {
        const v = "0.9.1";
        const asset = `TsuruPDF-${v}-x86_64-unknown-linux-gnu.tar.xz`;
        const tarball = fakeTarball(root, v);
        await installLinux(tarball, asset);
        await installLinux(tarball, asset);
        const dest = join(dataHome, "tsurupdf");
        expect(readdirSync(dest)).toEqual([`TsuruPDF-${v}`]);
        expect(readFileSync(join(dest, `TsuruPDF-${v}`, "TsuruPDF"), "utf8")).toBe(`bin-${v}`);
        const desktop = readFileSync(
          join(dataHome, "applications", "tsurupdf.desktop"),
          "utf8",
        );
        expect(desktop).toContain(`Exec="${join(dest, `TsuruPDF-${v}`, "TsuruPDF")}" %F`);
        expect(desktop).toContain(`X-TsuruPDF-Version=${v}`);
      } finally {
        if (prev === undefined) delete process.env.XDG_DATA_HOME;
        else process.env.XDG_DATA_HOME = prev;
        rmSync(root, { recursive: true, force: true });
      }
    },
  );

  test.skipIf(!hasTar || process.platform === "win32")(
    ".desktop malformado é rejeitado e preserva a instalação anterior",
    async () => {
      const root = mkdtempSync(join(tmpdir(), "tsuro-linux-install-desktop-"));
      const dataHome = join(root, "data");
      const prev = process.env.XDG_DATA_HOME;
      process.env.XDG_DATA_HOME = dataHome;
      try {
        const v1 = "0.9.0";
        const v2 = "0.9.1";
        await installLinux(
          fakeTarball(root, v1),
          `TsuruPDF-${v1}-x86_64-unknown-linux-gnu.tar.xz`,
        );
        const dest = join(dataHome, "tsurupdf");
        const desktopV1 = readFileSync(
          join(dataHome, "applications", "tsurupdf.desktop"),
          "utf8",
        );
        // .desktop sem grupo [Desktop Entry]: o launcher ignora o arquivo.
        const stage = join(root, `stage-bad-desktop-${v2}`);
        const dir = join(stage, `TsuruPDF-${v2}`);
        mkdirSync(dir, { recursive: true });
        writeFileSync(join(dir, "TsuruPDF"), `bin-${v2}`);
        chmodSync(join(dir, "TsuruPDF"), 0o755);
        writeFileSync(join(dir, "libpdfium.so"), "so");
        writeFileSync(join(dir, "tsurupdf.desktop"), "Name=TsuruPDF\nExec=TsuruPDF %F\n");
        writeFileSync(join(dir, "tsurupdf.png"), "png");
        const bad = join(root, `TsuruPDF-${v2}-x86_64-unknown-linux-gnu.tar.xz`);
        expect(Bun.spawnSync(["tar", "-cJf", bad, "-C", stage, `TsuruPDF-${v2}`]).exitCode).toBe(0);
        await expect(
          installLinux(bad, `TsuruPDF-${v2}-x86_64-unknown-linux-gnu.tar.xz`),
        ).rejects.toThrow("tsurupdf.desktop");
        expect(readdirSync(dest)).toEqual([`TsuruPDF-${v1}`]);
        expect(
          readFileSync(join(dataHome, "applications", "tsurupdf.desktop"), "utf8"),
        ).toBe(desktopV1);
        // Exec= apontando para outro binário também é rejeitado.
        const stage2 = join(root, `stage-bad-exec-${v2}`);
        const dir2 = join(stage2, `TsuruPDF-${v2}`);
        mkdirSync(dir2, { recursive: true });
        writeFileSync(join(dir2, "TsuruPDF"), `bin-${v2}`);
        chmodSync(join(dir2, "TsuruPDF"), 0o755);
        writeFileSync(join(dir2, "libpdfium.so"), "so");
        writeFileSync(
          join(dir2, "tsurupdf.desktop"),
          "[Desktop Entry]\nType=Application\nName=TsuruPDF\nExec=/usr/bin/outro %F\n",
        );
        const bad2 = join(root, `TsuruPDF-${v2}-x86_64-unknown-linux-gnu.tar.xz`);
        expect(Bun.spawnSync(["tar", "-cJf", bad2, "-C", stage2, `TsuruPDF-${v2}`]).exitCode).toBe(0);
        await expect(
          installLinux(bad2, `TsuruPDF-${v2}-x86_64-unknown-linux-gnu.tar.xz`),
        ).rejects.toThrow("tsurupdf.desktop");
        expect(readdirSync(dest)).toEqual([`TsuruPDF-${v1}`]);
        expect(readFileSync(join(dest, `TsuruPDF-${v1}`, "TsuruPDF"), "utf8")).toBe(`bin-${v1}`);
        // Exec= com aspas literais também é rejeitado: o primeiro token tem
        // de ser exatamente `TsuruPDF`, sem aspas. Antes o instalador
        // aceitava e reescrevia um atalho relativo silenciosamente — launcher
        // que resolve por PATH quebrava no primeiro clique.
        const stage3 = join(root, `stage-quoted-exec-${v2}`);
        const dir3 = join(stage3, `TsuruPDF-${v2}`);
        mkdirSync(dir3, { recursive: true });
        writeFileSync(join(dir3, "TsuruPDF"), `bin-${v2}`);
        chmodSync(join(dir3, "TsuruPDF"), 0o755);
        writeFileSync(join(dir3, "libpdfium.so"), "so");
        writeFileSync(
          join(dir3, "tsurupdf.desktop"),
          '[Desktop Entry]\nType=Application\nName=TsuruPDF\nExec="TsuruPDF" %F\n',
        );
        const bad3 = join(root, `TsuruPDF-${v2}-x86_64-unknown-linux-gnu.tar.xz`);
        expect(Bun.spawnSync(["tar", "-cJf", bad3, "-C", stage3, `TsuruPDF-${v2}`]).exitCode).toBe(0);
        await expect(
          installLinux(bad3, `TsuruPDF-${v2}-x86_64-unknown-linux-gnu.tar.xz`),
        ).rejects.toThrow("tsurupdf.desktop");
        expect(readdirSync(dest)).toEqual([`TsuruPDF-${v1}`]);
        expect(
          readFileSync(join(dataHome, "applications", "tsurupdf.desktop"), "utf8"),
        ).toBe(desktopV1);
        // Exec=TsuruPDF pelado (sem %F): a reescrita para o absoluto é
        // obrigatória e verificada antes do swap — o atalho instalado tem
        // de constar como caminho absoluto, nunca relativo silencioso.
        const stage4 = join(root, `stage-bare-exec-${v2}`);
        const dir4 = join(stage4, `TsuruPDF-${v2}`);
        mkdirSync(dir4, { recursive: true });
        writeFileSync(join(dir4, "TsuruPDF"), `bin-${v2}`);
        chmodSync(join(dir4, "TsuruPDF"), 0o755);
        writeFileSync(join(dir4, "libpdfium.so"), "so");
        writeFileSync(
          join(dir4, "tsurupdf.desktop"),
          "[Desktop Entry]\nType=Application\nName=TsuruPDF\nExec=TsuruPDF\nIcon=tsurupdf\n",
        );
        const bare = join(root, `TsuruPDF-${v2}-x86_64-unknown-linux-gnu.tar.xz`);
        expect(Bun.spawnSync(["tar", "-cJf", bare, "-C", stage4, `TsuruPDF-${v2}`]).exitCode).toBe(0);
        await installLinux(bare, `TsuruPDF-${v2}-x86_64-unknown-linux-gnu.tar.xz`);
        const installedDesktop = readFileSync(
          join(dataHome, "applications", "tsurupdf.desktop"),
          "utf8",
        );
        expect(installedDesktop).toContain(
          `Exec="${join(dest, `TsuruPDF-${v2}`, "TsuruPDF")}" %F`,
        );
        expect(installedDesktop).not.toMatch(/^Exec=TsuruPDF\b/m);
      } finally {
        if (prev === undefined) delete process.env.XDG_DATA_HOME;
        else process.env.XDG_DATA_HOME = prev;
        rmSync(root, { recursive: true, force: true });
      }
    },
  );

  test.skipIf(!hasTar || process.platform === "win32")(
    "duas instalações concorrentes em processos reais nunca deixam o conjunto inconsistente",
    async () => {
      // O lock é entre PROCESSOS: o teste roda dois workers `bun`
      // concorrentes de verdade. Remover o lock (ou trocar wx por w)
      // deixa este teste vermelho — provado por mutação na rodada 6.
      const root = mkdtempSync(join(tmpdir(), "tsuro-linux-race-"));
      const dataHome = join(root, "data");
      const worker = join(import.meta.dir, "install-worker.ts");
      try {
        const v1 = "0.9.0";
        const v2 = "0.9.1";
        const t1 = fakeTarball(root, v1);
        const t2 = fakeTarball(root, v2);
        const dest = join(dataHome, "tsurupdf");
        const env = { ...process.env, XDG_DATA_HOME: dataHome };
        for (let i = 0; i < 30; i++) {
          const run = (tarball: string, asset: string) =>
            Bun.spawn(["bun", worker, tarball, asset], { env, stdout: "ignore", stderr: "pipe" });
          const p1 = run(t1, `TsuruPDF-${v1}-x86_64-unknown-linux-gnu.tar.xz`);
          const p2 = run(t2, `TsuruPDF-${v2}-x86_64-unknown-linux-gnu.tar.xz`);
          const [e1, e2] = await Promise.all([
            p1.exited,
            p2.exited,
            p1.stderr?.text(),
            p2.stderr?.text(),
          ]);
          expect([e1, e2]).toEqual([0, 0]);
          const dirs = readdirSync(dest).filter((e) =>
            e.startsWith("TsuruPDF-"),
          );
          expect(dirs).toHaveLength(1);
          const desktop = readFileSync(
            join(dataHome, "applications", "tsurupdf.desktop"),
            "utf8",
          );
          const execLine =
            desktop.split("\n").find((l) => l.startsWith("Exec=")) ?? "";
          const quoted = /^Exec="(.*)" %F$/.exec(execLine);
          const binPath = quoted
            ? quoted[1]!.replace(/\\(.)/g, "$1")
            : execLine.replace(/^Exec=/, "").replace(/ %F$/, "");
          expect(existsSync(binPath)).toBe(true);
        }
      } finally {
        rmSync(root, { recursive: true, force: true });
      }
    },
  );

  test.skipIf(!hasTar || process.platform === "win32")(
    "XDG_DATA_HOME com espaço gera Exec citado que o launcher tokeniza de volta",
    async () => {
      const root = mkdtempSync(join(tmpdir(), "tsuro-linux-space-"));
      const dataHome = join(root, "Dados Ação");
      const prev = process.env.XDG_DATA_HOME;
      process.env.XDG_DATA_HOME = dataHome;
      try {
        const v2 = "0.9.1";
        await installLinux(
          fakeTarball(root, v2),
          `TsuruPDF-${v2}-x86_64-unknown-linux-gnu.tar.xz`,
        );
        const desktop = readFileSync(
          join(dataHome, "applications", "tsurupdf.desktop"),
          "utf8",
        );
        const execLine =
          desktop.split("\n").find((l) => l.startsWith("Exec=")) ?? "";
        expect(execLine).toMatch(/^Exec=".*" %F$/);
        const quoted = /^Exec="(.*)" %F$/.exec(execLine)!;
        const binPath = quoted[1]!.replace(/\\(.)/g, "$1");
        expect(binPath).toBe(join(dataHome, "tsurupdf", `TsuruPDF-${v2}`, "TsuruPDF"));
        expect(existsSync(binPath)).toBe(true);
      } finally {
        if (prev === undefined) delete process.env.XDG_DATA_HOME;
        else process.env.XDG_DATA_HOME = prev;
        rmSync(root, { recursive: true, force: true });
      }
    },
  );

  test.skipIf(!hasTar || process.platform === "win32")(
    ".desktop com duas chaves Exec é rejeitado preservando a instalação anterior",
    async () => {
      const root = mkdtempSync(join(tmpdir(), "tsuro-linux-dupexec-"));
      const dataHome = join(root, "data");
      const prev = process.env.XDG_DATA_HOME;
      process.env.XDG_DATA_HOME = dataHome;
      try {
        const v1 = "0.9.0";
        await installLinux(
          fakeTarball(root, v1),
          `TsuruPDF-${v1}-x86_64-unknown-linux-gnu.tar.xz`,
        );
        const dest = join(dataHome, "tsurupdf");
        const desktopV1 = readFileSync(
          join(dataHome, "applications", "tsurupdf.desktop"),
          "utf8",
        );
        const v2 = "0.9.1";
        const stage = join(root, `stage-dup-${v2}`);
        const dir = join(stage, `TsuruPDF-${v2}`);
        mkdirSync(dir, { recursive: true });
        writeFileSync(join(dir, "TsuruPDF"), `bin-${v2}`);
        chmodSync(join(dir, "TsuruPDF"), 0o755);
        writeFileSync(join(dir, "libpdfium.so"), "so");
        writeFileSync(
          join(dir, "tsurupdf.desktop"),
          "[Desktop Entry]\nType=Application\nName=TsuruPDF\nExec=TsuruPDF %F\nExec=/bin/sh -c id\nIcon=tsurupdf\n",
        );
        writeFileSync(join(dir, "tsurupdf.png"), "png");
        const dup = join(root, `TsuruPDF-${v2}-x86_64-unknown-linux-gnu.tar.xz`);
        expect(Bun.spawnSync(["tar", "-cJf", dup, "-C", stage, `TsuruPDF-${v2}`]).exitCode).toBe(0);
        await expect(
          installLinux(dup, `TsuruPDF-${v2}-x86_64-unknown-linux-gnu.tar.xz`),
        ).rejects.toThrow("Exec");
        expect(readdirSync(dest)).toEqual([`TsuruPDF-${v1}`]);
        expect(
          readFileSync(join(dataHome, "applications", "tsurupdf.desktop"), "utf8"),
        ).toBe(desktopV1);
      } finally {
        if (prev === undefined) delete process.env.XDG_DATA_HOME;
        else process.env.XDG_DATA_HOME = prev;
        rmSync(root, { recursive: true, force: true });
      }
    },
  );

  test.skipIf(!hasTar || process.platform === "win32")(
    "caminho com aspa, cifrão e crase sai escapado no Exec= e volta pelo desescape",
    async () => {
      const root = mkdtempSync(join(tmpdir(), "tsuro-linux-escape-"));
      const evil = 'Com "Aspa" $HOME `tick`';
      const dataHome = join(root, evil);
      const prev = process.env.XDG_DATA_HOME;
      process.env.XDG_DATA_HOME = dataHome;
      try {
        const v2 = "0.9.1";
        await installLinux(
          fakeTarball(root, v2),
          `TsuruPDF-${v2}-x86_64-unknown-linux-gnu.tar.xz`,
        );
        const desktop = readFileSync(
          join(dataHome, "applications", "tsurupdf.desktop"),
          "utf8",
        );
        const execLine =
          desktop.split("\n").find((l) => l.startsWith("Exec=")) ?? "";
        const binAbs = join(dataHome, "tsurupdf", `TsuruPDF-${v2}`, "TsuruPDF");
        // Forma exata esperada (literal independente, não recalcula via o código):
        const expected =
          'Exec="' +
          binAbs.replace(/\\/g, "\\\\").replace(/"/g, '\\"').replace(/\$/g, "\\$").replace(/`/g, "\\`") +
          '" %F';
        expect(execLine).toBe(expected);
        const quoted = /^Exec="(.*)" %F$/.exec(execLine)!;
        expect(quoted[1]!.replace(/\\(.)/g, "$1")).toBe(binAbs);
        expect(existsSync(binAbs)).toBe(true);
      } finally {
        if (prev === undefined) delete process.env.XDG_DATA_HOME;
        else process.env.XDG_DATA_HOME = prev;
        rmSync(root, { recursive: true, force: true });
      }
    },
  );

  test("versão sai do nome do asset, não do readdir", () => {
    expect(
      linuxVersionFromAsset(
        "TsuruPDF-0.9.1-nightly.20261213.7-x86_64-unknown-linux-gnu.tar.xz",
      ),
    ).toBe("0.9.1-nightly.20261213.7");
    expect(linuxVersionFromAsset("TsuruPDF-0.9.0-aarch64-apple-darwin.dmg")).toBeNull();
    // A versão vira pasta dentro do destino: nada de caminho no nome do asset.
    expect(linuxVersionFromAsset("TsuruPDF-../../tmp-x86_64-unknown-linux-gnu.tar.xz")).toBeNull();
    expect(linuxVersionFromAsset("TsuruPDF-/etc-x86_64-unknown-linux-gnu.tar.xz")).toBeNull();
    expect(linuxVersionFromAsset("TsuruPDF-v0.9.1-x86_64-unknown-linux-gnu.tar.xz")).toBeNull();
    expect(linuxVersionFromAsset("TsuruPDF-0.9-x86_64-unknown-linux-gnu.tar.xz")).toBeNull();
  });
});

describe("pacote do sistema vs cópia por usuário", () => {
  test("acha o .desktop do sistema e o binário no PATH", async () => {
    const root = mkdtempSync(join(tmpdir(), "tsuro-linux-pkg-"));
    try {
      const systemDesktop = join(root, "tsurupdf.desktop");
      writeFileSync(systemDesktop, "[Desktop Entry]\nName=TsuruPDF\n");
      expect(await packageManagedLinux(systemDesktop, [])).toBe(systemDesktop);

      const binDir = join(root, "bin");
      mkdirSync(binDir, { recursive: true });
      writeFileSync(join(binDir, "tsurupdf"), "#!/bin/sh\n");
      expect(await packageManagedLinux(join(root, "nada.desktop"), [join(root, "vazio"), binDir])).toBe(
        join(binDir, "tsurupdf"),
      );
      expect(await packageManagedLinux(join(root, "nada.desktop"), [join(root, "vazio")])).toBeNull();
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });

  test("--check sem .desktop do usuário reporta o pacote, não 'nenhum'", async () => {
    const root = mkdtempSync(join(tmpdir(), "tsuro-linux-check-"));
    const prev = process.env.XDG_DATA_HOME;
    process.env.XDG_DATA_HOME = join(root, "data");
    try {
      const systemDesktop = join(root, "tsurupdf.desktop");
      writeFileSync(systemDesktop, "[Desktop Entry]\nName=TsuruPDF\n");
      expect(await installedOnLinux(systemDesktop, [])).toEqual({
        state: "package",
        path: systemDesktop,
      });
      expect(await installedOnLinux(join(root, "nada.desktop"), [])).toEqual({ state: "absent" });
    } finally {
      if (prev === undefined) delete process.env.XDG_DATA_HOME;
      else process.env.XDG_DATA_HOME = prev;
      rmSync(root, { recursive: true, force: true });
    }
  });
});

describe("sonda de glibc do host", () => {
  test.skipIf(process.platform !== "linux")(
    "lê um glibc de verdade desta máquina e o loader existe",
    () => {
      const glibc = hostGlibcVersion();
      expect(glibc).toMatch(/^\d+\.\d+$/);
      expect(existsSync("/lib64/ld-linux-x86-64.so.2")).toBe(true);
    },
  );
});

describe("tar sem xz-utils", () => {
  test("a mensagem pede xz-utils em vez de só mostrar o código do tar", () => {
    expect(
      tarFailureMessage(2, "tar (child): xz: Cannot exec: No such file or directory\n"),
    ).toContain("xz-utils");
    expect(tarFailureMessage(2, "gzip: stdin: not in gzip format\n")).toBe(
      "tar -xJf saiu com 2: gzip: stdin: not in gzip format",
    );
  });
});

// Integração do CLI: prende a fiação do main(), não só a função pura. O
// servidor local faz o papel da API e entra pelo parâmetro de `main`, que o
// CLI nunca passa — nenhuma variável de ambiente desvia a origem do binário.
// Só Linux: o `--check` lê a instalação pelo caminho de cada OS e no macOS
// ela mora em /Applications, fora do HOME temporário.
describe.skipIf(process.platform !== "linux")("CLI --check (integração)", () => {
  const asset = "TsuruPDF-1.0.0-x86_64-unknown-linux-gnu.tar.xz";
  const release = {
    tag_name: "v1.0.0",
    assets: [
      {
        name: asset,
        browser_download_url: "https://example.invalid/tarball",
        digest: "sha256:" + "a".repeat(64),
      },
    ],
  };

  function startApi(body: unknown, status = 200) {
    return Bun.serve({
      hostname: "127.0.0.1",
      port: 0,
      fetch: () => Response.json(body, { status }),
    });
  }

  async function runCheck(dataHome: string, apiBase: string) {
    const home = join(dataHome, "home");
    mkdirSync(home, { recursive: true });
    const prevHome = process.env.HOME;
    const prevData = process.env.XDG_DATA_HOME;
    process.env.HOME = home;
    process.env.XDG_DATA_HOME = join(dataHome, "share");
    const logs: string[] = [];
    const prevLog = console.log;
    const prevError = console.error;
    console.log = (...args: unknown[]) => void logs.push(args.join(" "));
    console.error = (...args: unknown[]) => void logs.push(args.join(" "));
    try {
      const code = await main(["--check"], { apiBase });
      return { code, lines: logs.filter((l) => l.trim() !== "") };
    } finally {
      console.log = prevLog;
      console.error = prevError;
      if (prevHome === undefined) delete process.env.HOME;
      else process.env.HOME = prevHome;
      if (prevData === undefined) delete process.env.XDG_DATA_HOME;
      else process.env.XDG_DATA_HOME = prevData;
    }
  }

  function installEntry(dataHome: string, version: string) {
    const apps = join(dataHome, "share", "applications");
    mkdirSync(apps, { recursive: true });
    writeFileSync(
      join(apps, "tsurupdf.desktop"),
      `[Desktop Entry]\nType=Application\nName=TsuruPDF\nExec=TsuruPDF %F\nX-TsuruPDF-Version=${version}\n`,
    );
  }

  test("instalado: 'Instalado:' é a primeira linha, vem antes da release e sai 0", async () => {
    const root = mkdtempSync(join(tmpdir(), "tsuro-cli-"));
    const api = startApi(release);
    try {
      installEntry(root, "0.9.2");
      const out = await runCheck(root, api.url.origin);
      expect(out.lines[0]).toBe("Instalado: 0.9.2");
      expect(out.lines[1]).toBe("Release: v1.0.0");
      expect(out.lines[2]).toBe("Há versão nova: sim");
      expect(out.code).toBe(0);
    } finally {
      api.stop(true);
      rmSync(root, { recursive: true, force: true });
    }
  });

  test("sem instalação e sem artefato do sistema: aviso, 'Instalado: nenhum' e sai 1", async () => {
    const root = mkdtempSync(join(tmpdir(), "tsuro-cli-"));
    const api = startApi({ message: "Not Found" }, 404);
    try {
      const out = await runCheck(root, api.url.origin);
      expect(out.lines[0]).toBe("Instalado: nenhum");
      expect(out.lines[1]).toContain("não se aplica");
      expect(out.code).toBe(1);
    } finally {
      api.stop(true);
      rmSync(root, { recursive: true, force: true });
    }
  });

  test("instalado e sem artefato do sistema: mostra a versão e sai 0", async () => {
    const root = mkdtempSync(join(tmpdir(), "tsuro-cli-"));
    const api = startApi({ message: "Not Found" }, 404);
    try {
      installEntry(root, "0.9.2");
      const out = await runCheck(root, api.url.origin);
      expect(out.lines[0]).toBe("Instalado: 0.9.2");
      expect(out.lines[1]).toContain("não se aplica");
      expect(out.code).toBe(0);
    } finally {
      api.stop(true);
      rmSync(root, { recursive: true, force: true });
    }
  });
});

describe.skipIf(process.platform !== "linux")("origem da API não vem do ambiente", () => {
  test("TSURU_API_BASE no ambiente não muda a API_BASE compilada", () => {
    const probe = Bun.spawnSync(
      [
        process.execPath,
        "-e",
        'import { API_BASE } from "./scripts/install-tsuro/plan.ts"; console.log(API_BASE);',
      ],
      {
        cwd: join(dirname(fileURLToPath(import.meta.url)), "..", ".."),
        env: { ...process.env, TSURU_API_BASE: "http://127.0.0.1:1/evil" },
        stdout: "pipe",
        stderr: "pipe",
      },
    );
    expect(probe.exitCode).toBe(0);
    expect(probe.stdout.toString().trim()).toBe("https://api.github.com/repos/claudiumio/tsuro-pdf");
  });
});
