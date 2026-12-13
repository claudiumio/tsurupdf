import { describe, expect, test } from "bun:test";
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { installLinux, linuxVersionFromAsset } from "../install-tsuro.ts";

const hasTar = Bun.spawnSync(["tar", "--version"]).exitCode === 0;

function fakeTarball(root: string, version: string): string {
  const stage = join(root, `stage-${version}`);
  const dir = join(stage, `TsuruPDF-${version}`);
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, "TsuruPDF"), `bin-${version}`);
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
        expect(desktop).toContain(`Exec=${join(dest, `TsuruPDF-${v2}`, "TsuruPDF")} %F`);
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

  test("versão sai do nome do asset, não do readdir", () => {
    expect(
      linuxVersionFromAsset(
        "TsuruPDF-0.9.1-nightly.20261213.7-x86_64-unknown-linux-gnu.tar.xz",
      ),
    ).toBe("0.9.1-nightly.20261213.7");
    expect(linuxVersionFromAsset("TsuruPDF-0.9.0-aarch64-apple-darwin.dmg")).toBeNull();
  });
});

const repo = join(dirname(fileURLToPath(import.meta.url)), "../..");
void repo;
