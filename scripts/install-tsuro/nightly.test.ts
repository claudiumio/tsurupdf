import { describe, expect, test } from "bun:test";
import {
  chmodSync,
  copyFileSync,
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
import {
  compareSemver,
  isNewer,
  noNightlyError,
  pickNightlyRelease,
  planFromRelease,
  type GhRelease,
} from "./plan.ts";
import {
  applyManifestVersion,
  compareNightlies,
  decideNightly,
  manifestVersion,
  nextBaseVersion,
  nightlyMeta,
  nightlyVersion,
  previousTag,
} from "../nightly-release.ts";

const here = dirname(fileURLToPath(import.meta.url));
const repo = join(here, "../..");
const fixtures = join(here, "../fixtures/releases");
const resolver = join(repo, "scripts/nightly-release.ts");
const publishScript = join(repo, "scripts/publish-nightly.sh");
const hasBash = Bun.spawnSync(["bash", "--version"]).exitCode === 0;
// O `gh` de mentira é um script bash sem extensão: o `Bun.spawn` do runner
// Windows não o executa e cairia no `gh` de verdade (401). Os testes que
// chamam o resolver direto ficam fora do Windows; o publish, que roda o stub
// de dentro do bash, continua coberto lá.
const canSpawnStubGh = hasBash && process.platform !== "win32";

const mac = { ok: true as const, triple: "aarch64-apple-darwin" as const, os: "macos" as const };
const win = { ok: true as const, triple: "x86_64-pc-windows-msvc" as const, os: "windows" as const };
const linux = { ok: true as const, triple: "x86_64-unknown-linux-gnu" as const, os: "linux" as const };

const nightlyList = JSON.parse(
  readFileSync(join(fixtures, "list-nightly.json"), "utf8"),
) as GhRelease[];

function nightlyRelease(): GhRelease {
  const release = pickNightlyRelease(nightlyList);
  if (!release) throw new Error("o fixture precisa de um nightly");
  return release;
}

describe("versão do nightly", () => {
  test("base é o patch seguinte ao Cargo.toml", () => {
    expect(nextBaseVersion("0.9.0")).toBe("0.9.1");
    expect(nextBaseVersion("0.9.0-nightly.20261212.1")).toBe("0.9.1");
    expect(() => nextBaseVersion("0.9")).toThrow();
  });

  test("versão, tag e nome carregam data UTC e run number", () => {
    const meta = nightlyMeta("0.9.1", "20261213", 49, "a1b2c3d4e5f6");
    expect(meta.version).toBe("0.9.1-nightly.20261213.49");
    expect(meta.tag).toBe("v0.9.1-nightly.20261213.49");
    expect(meta.name).toBe("TsuruPDF Nightly 0.9.1-nightly.20261213.49 (a1b2c3d)");
  });

  test("nightly nunca colide com um tag estável", () => {
    const stable = "v0.9.1";
    const meta = nightlyMeta("0.9.1", "20261213", 49, "a1b2c3d");
    expect(meta.tag).not.toBe(stable);
    expect(compareSemver(meta.tag, stable)).toBeLessThan(0);
    expect(isNewer(meta.tag, "0.9.1")).toBe(false);
    expect(isNewer("v0.9.1", meta.version)).toBe(true);
  });

  test("ordem entre nightlies usa data e run number", () => {
    const a = nightlyVersion("v0.9.1-nightly.20261212.42")!;
    const b = nightlyVersion("v0.9.1-nightly.20261213.49")!;
    expect(compareNightlies(a, b)).toBeLessThan(0);
    expect(compareNightlies(b, a)).toBeGreaterThan(0);
    expect(compareNightlies(a, a)).toBe(0);
    expect(nightlyVersion("v0.9.1")).toBeNull();
    expect(nightlyVersion("v0.9.1-preview.20261212.1")).toBeNull();
  });

  test("apply troca só a linha do pacote", () => {
    const source = readFileSync(join(repo, "crates/tsuro/Cargo.toml"), "utf8");
    expect(manifestVersion(source)).toMatch(/^\d+\.\d+\.\d+$/);
    const patched = applyManifestVersion(source, "0.9.1-nightly.20261213.49");
    expect(manifestVersion(patched)).toBe("0.9.1-nightly.20261213.49");
    expect(applyManifestVersion(patched, "0.9.1-nightly.20261213.49")).toBe(patched);
    expect(() => applyManifestVersion("# sem versão\n", "0.9.1-nightly.20261213.49")).toThrow();
  });

  test("notas partem do estável quando ele já é mais novo que o último nightly", () => {
    const nightly = releaseSummary("v0.9.1-nightly.20261212.42", "2026-12-12T18:00:00Z");
    const stable = releaseSummary("v0.9.1", "2026-12-12T20:00:00Z", false);
    expect(previousTag([nightly, stable])).toBe("v0.9.1");
    expect(previousTag([nightly])).toBe("v0.9.1-nightly.20261212.42");
    expect(previousTag([stable])).toBe("v0.9.1");
    expect(previousTag([])).toBe("");
  });
});

describe("gate do nightly", () => {
  const base = { event: "schedule", dryRun: false, paused: false, hasNightly: true, inGap: false, status: "ahead" };

  test("agendado e merge na main publicam só com commit novo e 6 h de intervalo", () => {
    expect(decideNightly(base).run).toBe(true);
    expect(decideNightly({ ...base, inGap: true }).run).toBe(false);
    expect(decideNightly({ ...base, status: "identical" }).run).toBe(false);
    expect(decideNightly({ ...base, status: "diverged" }).run).toBe(false);
    expect(decideNightly({ ...base, hasNightly: false }).run).toBe(true);
    expect(decideNightly({ ...base, paused: true }).run).toBe(false);
  });

  test("push na main passa pelo mesmo gate da agenda", () => {
    expect(decideNightly({ ...base, event: "push" }).run).toBe(true);
    expect(decideNightly({ ...base, event: "push", inGap: true }).run).toBe(false);
    expect(decideNightly({ ...base, event: "push", status: "identical" }).run).toBe(false);
    expect(decideNightly({ ...base, event: "push", paused: true }).run).toBe(false);
  });

  test("dry run e dispatch manual constroem sempre; outros eventos não", () => {
    expect(decideNightly({ ...base, event: "pull_request", dryRun: true }).run).toBe(true);
    expect(decideNightly({ ...base, event: "workflow_dispatch", dryRun: true, inGap: true }).run).toBe(true);
    expect(decideNightly({ ...base, event: "workflow_dispatch", dryRun: false }).run).toBe(true);
    expect(decideNightly({ ...base, event: "workflow_run" }).run).toBe(false);
  });
});

type Stub = {
  root: string;
  bin: string;
  ghLog: string;
  releasesFile: string;
  notesCopy: string;
};

/** `gh` de mentira: lista releases e responde compare/generate-notes sem rede. */
function stubGh(): Stub {
  const root = mkdtempSync(join(tmpdir(), "tsuro-nightly-"));
  const bin = join(root, "bin");
  mkdirSync(bin, { recursive: true });
  const ghLog = join(root, "gh.log");
  const releasesFile = join(root, "releases.json");
  const notesCopy = join(root, "notes.md");
  writeFileSync(ghLog, "");
  writeFileSync(
    join(bin, "gh"),
    [
      "#!/bin/bash",
      `echo "$*" >>"${ghLog.replaceAll("\\", "/")}"`,
      'prev=""',
      'for a in "$@"; do',
      '  if [ "$prev" = "--notes-file" ]; then cp "$a" "$NOTES_COPY"; fi',
      '  prev="$a"',
      "done",
      'case "$*" in',
      '  *"releases/generate-notes"*)',
      '    echo "## What\'s Changed"',
      '    echo "* feat: algo por @alguem in #1"',
      '    echo ""',
      '    echo "**Full Changelog**: https://example/compare" ;;',
      '  *"/compare/"*) printf "%s\\n" "${COMPARE_STATUS:-ahead}" ;;',
      '  *"release list"*"tagName,isPrerelease,isDraft,publishedAt"*) cat "$RELEASES_FILE" ;;',
      '  *"release list"*)',
      '    if [ "${RELEASE_EXISTS:-false}" = "true" ]; then echo "$TAG"; fi ;;',
      "esac",
      "exit 0",
      "",
    ].join("\n"),
  );
  chmodSync(join(bin, "gh"), 0o755);
  return { root, bin, ghLog, releasesFile, notesCopy };
}

function stubEnv(stub: Stub, extra: Record<string, string> = {}): Record<string, string> {
  const env: Record<string, string> = {};
  for (const [key, value] of Object.entries(process.env)) {
    if (value !== undefined) env[key] = value;
  }
  env.PATH = `${stub.bin}${process.platform === "win32" ? ";" : ":"}${process.env.PATH ?? ""}`;
  env.GH_TOKEN = "stub";
  env.GITHUB_REPOSITORY = "claudiumio/tsurupdf";
  env.GITHUB_SHA = "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678";
  env.GITHUB_RUN_NUMBER = "49";
  env.TSURU_NIGHTLY_DATE = "20261213";
  env.RELEASES_FILE = stub.releasesFile;
  env.NOTES_COPY = stub.notesCopy;
  return { ...env, ...extra };
}

function releaseSummary(tagName: string, publishedAt: string, isPrerelease = true) {
  return { tagName, isPrerelease, isDraft: false, publishedAt };
}

describe("resolver no Actions", () => {
  test.skipIf(!canSpawnStubGh)("plan publica com commit novo e grava os outputs", () => {
    const stub = stubGh();
    try {
      writeFileSync(
        stub.releasesFile,
        JSON.stringify([
          releaseSummary("v0.9.1-nightly.20261212.42", "2026-12-12T18:08:31Z"),
          releaseSummary("v0.9.0", "2026-12-04T13:07:05Z", false),
        ]),
      );
      const output = join(stub.root, "output.txt");
      writeFileSync(output, "");
      const run = Bun.spawnSync([process.execPath, resolver, "plan"], {
        cwd: repo,
        env: stubEnv(stub, {
          GITHUB_EVENT_NAME: "schedule",
          GITHUB_REF: "refs/heads/main",
          GITHUB_OUTPUT: output,
          DRY_RUN: "false",
        }),
      });
      expect(run.stderr.toString()).toBe("");
      expect(run.exitCode).toBe(0);
      const lines = readFileSync(output, "utf8").trim().split("\n");
      // A base sai do manifesto real, não de um literal: o bump de versão de
      // cada release estável não pode quebrar este teste (ele roda no pr.yml e
      // no job macOS do nightly) e parar o canal.
      const manifest = readFileSync(join(repo, "crates/tsuro/Cargo.toml"), "utf8");
      const base = nextBaseVersion(manifestVersion(manifest));
      expect(lines).toContain("run=true");
      expect(lines).toContain(`version=${base}-nightly.20261213.49`);
      expect(lines).toContain(`tag=v${base}-nightly.20261213.49`);
      expect(lines).toContain("previous_tag=v0.9.1-nightly.20261212.42");
      expect(lines).toContain("dry_run=false");
    } finally {
      rmSync(stub.root, { recursive: true, force: true });
    }
  });

  test.skipIf(!canSpawnStubGh)("plan pula quando não há commit novo", () => {
    const stub = stubGh();
    try {
      writeFileSync(
        stub.releasesFile,
        JSON.stringify([releaseSummary("v0.9.1-nightly.20261212.42", "2026-12-12T18:08:31Z")]),
      );
      const output = join(stub.root, "output.txt");
      writeFileSync(output, "");
      Bun.spawnSync([process.execPath, resolver, "plan"], {
        cwd: repo,
        env: stubEnv(stub, {
          GITHUB_EVENT_NAME: "schedule",
          GITHUB_REF: "refs/heads/main",
          GITHUB_OUTPUT: output,
          DRY_RUN: "false",
          COMPARE_STATUS: "identical",
        }),
      });
      const lines = readFileSync(output, "utf8").trim().split("\n");
      expect(lines).toContain("run=false");
      expect(lines.join("\n")).toContain("identical");
    } finally {
      rmSync(stub.root, { recursive: true, force: true });
    }
  });

  test.skipIf(!canSpawnStubGh)("dry run em branch não exige a main", () => {
    const stub = stubGh();
    try {
      writeFileSync(stub.releasesFile, JSON.stringify([]));
      const output = join(stub.root, "output.txt");
      writeFileSync(output, "");
      const run = Bun.spawnSync([process.execPath, resolver, "plan"], {
        cwd: repo,
        env: stubEnv(stub, {
          GITHUB_EVENT_NAME: "workflow_dispatch",
          GITHUB_REF: "refs/heads/capy/nightly",
          GITHUB_OUTPUT: output,
          DRY_RUN: "true",
        }),
      });
      expect(run.exitCode).toBe(0);
      const lines = readFileSync(output, "utf8").trim().split("\n");
      expect(lines).toContain("run=true");
      expect(lines).toContain("dry_run=true");
    } finally {
      rmSync(stub.root, { recursive: true, force: true });
    }
  });

  test.skipIf(!canSpawnStubGh)("dispatch real fora da main é recusado", () => {
    const stub = stubGh();
    try {
      writeFileSync(stub.releasesFile, JSON.stringify([]));
      const run = Bun.spawnSync([process.execPath, resolver, "plan"], {
        cwd: repo,
        env: stubEnv(stub, {
          GITHUB_EVENT_NAME: "workflow_dispatch",
          GITHUB_REF: "refs/heads/capy/nightly",
          DRY_RUN: "false",
        }),
      });
      expect(run.exitCode).not.toBe(0);
      expect(run.stderr.toString()).toContain("main");
    } finally {
      rmSync(stub.root, { recursive: true, force: true });
    }
  });

  test.skipIf(!canSpawnStubGh)("assert-order recusa publicar mais velho", () => {
    const stub = stubGh();
    try {
      writeFileSync(
        stub.releasesFile,
        JSON.stringify([releaseSummary("v0.9.1-nightly.20261213.49", "2026-12-13T12:08:44Z")]),
      );
      const older = Bun.spawnSync(
        [process.execPath, resolver, "assert-order", "--tag", "v0.9.1-nightly.20261212.42"],
        { cwd: repo, env: stubEnv(stub, {}) },
      );
      expect(older.exitCode).not.toBe(0);
      expect(older.stderr.toString()).toContain("já é mais novo");

      const newer = Bun.spawnSync(
        [process.execPath, resolver, "assert-order", "--tag", "v0.9.1-nightly.20261214.50"],
        { cwd: repo, env: stubEnv(stub, {}) },
      );
      expect(newer.exitCode).toBe(0);
    } finally {
      rmSync(stub.root, { recursive: true, force: true });
    }
  });

  test.skipIf(!hasBash)("apply grava a versão no manifesto indicado", () => {
    const root = mkdtempSync(join(tmpdir(), "tsuro-apply-"));
    try {
      const manifest = join(root, "Cargo.toml");
      copyFileSync(join(repo, "crates/tsuro/Cargo.toml"), manifest);
      const run = Bun.spawnSync(
        [
          process.execPath,
          resolver,
          "apply",
          "--version",
          "0.9.1-nightly.20261213.49",
          "--manifest",
          manifest,
        ],
        { cwd: repo },
      );
      expect(run.exitCode).toBe(0);
      expect(manifestVersion(readFileSync(manifest, "utf8"))).toBe("0.9.1-nightly.20261213.49");
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });
});

describe("publish do nightly", () => {
  function fixture(): { root: string; artifacts: string; out: string; stub: Stub } {
    const stub = stubGh();
    const artifacts = join(stub.root, "artifacts");
    const out = join(stub.root, "out");
    mkdirSync(artifacts, { recursive: true });
    writeFileSync(
      join(artifacts, "TsuruPDF-0.9.1-nightly.20261213.49-aarch64-apple-darwin.dmg"),
      "dmg",
    );
    writeFileSync(
      join(artifacts, "TsuruPDF-0.9.1-nightly.20261213.49-x86_64-pc-windows-msvc-setup.exe"),
      "exe",
    );
    writeFileSync(
      join(artifacts, "TsuruPDF-0.9.1-nightly.20261213.49-x86_64-unknown-linux-gnu.tar.xz"),
      "tarball",
    );
    writeFileSync(
      join(artifacts, "TsuruPDF-0.9.1-nightly.20261213.49-x86_64.deb"),
      "deb",
    );
    writeFileSync(
      join(artifacts, "TsuruPDF-0.9.1-nightly.20261213.49-x86_64.rpm"),
      "rpm",
    );
    return { root: stub.root, artifacts, out, stub };
  }

  function publish(f: ReturnType<typeof fixture>, extra: Record<string, string> = {}) {
    return Bun.spawnSync(["bash", publishScript, f.artifacts, f.out], {
      cwd: f.root,
      env: stubEnv(f.stub, {
        GITHUB_SHA: "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678",
        TAG: "v0.9.1-nightly.20261213.49",
        NAME: "TsuruPDF Nightly 0.9.1-nightly.20261213.49 (a1b2c3d)",
        VERSION: "0.9.1-nightly.20261213.49",
        PREVIOUS_TAG: "v0.9.1-nightly.20261212.42",
        GITHUB_WORKSPACE: f.root,
        ...extra,
      }),
    });
  }

  test.skipIf(!hasBash)("cria draft, sobe os três sistemas e publica por último", () => {
    const f = fixture();
    try {
      const run = publish(f);
      expect(run.stderr.toString()).toBe("");
      expect(run.exitCode).toBe(0);
      expect(readdirSync(f.out).sort()).toEqual([
        "SHA256SUMS",
        "TsuruPDF-0.9.1-nightly.20261213.49-aarch64-apple-darwin.dmg",
        "TsuruPDF-0.9.1-nightly.20261213.49-x86_64-pc-windows-msvc-setup.exe",
        "TsuruPDF-0.9.1-nightly.20261213.49-x86_64-unknown-linux-gnu.tar.xz",
        "TsuruPDF-0.9.1-nightly.20261213.49-x86_64.deb",
        "TsuruPDF-0.9.1-nightly.20261213.49-x86_64.rpm",
      ]);
      const sums = readFileSync(join(f.out, "SHA256SUMS"), "utf8").trim().split("\n");
      expect(sums).toHaveLength(5);

      const log = readFileSync(f.stub.ghLog, "utf8");
      expect(log).toContain("release create");
      expect(log).toContain("--prerelease --draft --latest=false");
      expect(log).toContain("--target a1b2c3d4e5f60718293a4b5c6d7e8f9012345678");
      expect(log).toContain("edit");
      expect(log).toContain("--draft=false --prerelease --latest=false");
      expect(log).not.toContain("release delete");
      expect(log).not.toContain("--force");

      const notes = readFileSync(f.stub.notesCopy, "utf8");
      expect(notes).toContain("0.9.1-nightly.20261213.49");
      expect(notes).toContain("Unstable build");
      expect(notes).toContain("install:tsuro -- --nightly --install");
      expect(notes).toContain("What's Changed");
      expect(notes).toContain("compare/v0.9.1-nightly.20261212.42...v0.9.1-nightly.20261213.49");
    } finally {
      rmSync(f.root, { recursive: true, force: true });
    }
  });

  test.skipIf(!hasBash)("dry run monta os assets e imprime a nota sem tocar no GitHub", () => {
    const f = fixture();
    try {
      const run = Bun.spawnSync(["bash", publishScript, "--dry-run", f.artifacts, f.out], {
        cwd: f.root,
        env: stubEnv(f.stub, {
          GITHUB_SHA: "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678",
          TAG: "v0.9.1-nightly.20261213.49",
          NAME: "TsuruPDF Nightly 0.9.1-nightly.20261213.49 (a1b2c3d)",
          VERSION: "0.9.1-nightly.20261213.49",
          PREVIOUS_TAG: "v0.9.1-nightly.20261212.42",
          GITHUB_WORKSPACE: f.root,
        }),
      });
      expect(run.stderr.toString()).toBe("");
      expect(run.exitCode).toBe(0);
      const log = readFileSync(f.stub.ghLog, "utf8");
      expect(log).not.toContain("release create");
      expect(log).not.toContain("release upload");
      expect(log).not.toContain("release edit");
      const stdout = run.stdout.toString();
      expect(stdout).toContain("dry run: v0.9.1-nightly.20261213.49");
      expect(stdout).toContain("TsuruPDF-0.9.1-nightly.20261213.49-aarch64-apple-darwin.dmg");
      expect(stdout).toContain("SHA256SUMS");
      expect(readdirSync(f.out)).toContain("SHA256SUMS");
    } finally {
      rmSync(f.root, { recursive: true, force: true });
    }
  });

  test.skipIf(!hasBash)("rerun do mesmo tag atualiza os assets sem recriar a release", () => {
    const f = fixture();
    try {
      const run = publish(f, {
        RELEASE_EXISTS: "true",
        TAG: "v0.9.1-nightly.20261213.49",
      });
      expect(run.exitCode).toBe(0);
      const log = readFileSync(f.stub.ghLog, "utf8");
      expect(log).not.toContain("release create");
      expect(log).toContain("release upload");
      expect(log).toContain("--clobber");
      expect(log).toContain("--draft=false");
    } finally {
      rmSync(f.root, { recursive: true, force: true });
    }
  });

  test.skipIf(!hasBash)("sem o exe dos dois sistemas não publica", () => {
    const f = fixture();
    try {
      rmSync(join(f.artifacts, "TsuruPDF-0.9.1-nightly.20261213.49-x86_64-pc-windows-msvc-setup.exe"));
      const run = publish(f);
      expect(run.exitCode).not.toBe(0);
      expect(readFileSync(f.stub.ghLog, "utf8")).not.toContain("release create");
    } finally {
      rmSync(f.root, { recursive: true, force: true });
    }
  });

  test.skipIf(!hasBash)("ignora o artefato sem assinatura da SignPath", () => {
    const f = fixture();
    try {
      // `nightly-nsis-unsigned` é só entrada da SignPath e traz um arquivo com
      // o mesmo basename do assinado: o que publica é o de `nightly-nsis`.
      const unsigned = join(f.artifacts, "nightly-nsis-unsigned");
      mkdirSync(unsigned, { recursive: true });
      writeFileSync(
        join(unsigned, "TsuruPDF-0.9.1-nightly.20261213.49-x86_64-pc-windows-msvc-setup.exe"),
        "unsigned",
      );
      const run = publish(f);
      expect(run.exitCode).toBe(0);
      const exe = readFileSync(
        join(f.out, "TsuruPDF-0.9.1-nightly.20261213.49-x86_64-pc-windows-msvc-setup.exe"),
        "utf8",
      );
      expect(exe).toBe("exe");
    } finally {
      rmSync(f.root, { recursive: true, force: true });
    }
  });
});

describe("instalador no canal nightly", () => {
  test("escolhe a maior versão nightly publicada", () => {
    const release = nightlyRelease();
    expect(release.tag_name).toBe("v0.9.1-nightly.20261213.49");
    // preview sem o sufixo -nightly. não é canal
    expect(pickNightlyRelease(nightlyList)?.tag_name).not.toContain("preview");
    expect(pickNightlyRelease([nightlyList[3]!])).toBeNull();
    expect(pickNightlyRelease([])).toBeNull();
  });

  test("plano nightly usa o DMG, o NSIS e o tarball da própria versão", () => {
    const release = nightlyRelease();
    for (const [host, name] of [
      [mac, "TsuruPDF-0.9.1-nightly.20261213.49-aarch64-apple-darwin.dmg"],
      [win, "TsuruPDF-0.9.1-nightly.20261213.49-x86_64-pc-windows-msvc-setup.exe"],
      [linux, "TsuruPDF-0.9.1-nightly.20261213.49-x86_64-unknown-linux-gnu.tar.xz"],
    ] as const) {
      const result = planFromRelease(release, host);
      if (!("plan" in result)) throw new Error("nightly ficou sem plano");
      expect(result.plan.tag).toBe("v0.9.1-nightly.20261213.49");
      expect(result.plan.assetName).toBe(name);
      expect(result.plan.digest).toHaveLength(64);
    }
  });

  test("canal vazio tem erro próprio, não o do clone", () => {
    const error = noNightlyError();
    expect(error.code).toBe("no-nightly");
    expect(error.message).toContain("install:tsuro -- --install");
    expect(error.message).not.toContain("git clone");
  });

  test("--check compara a versão instalada com a do nightly", () => {
    expect(isNewer("v0.9.1-nightly.20261213.49", "0.9.1-nightly.20261212.42")).toBe(true);
    expect(isNewer("v0.9.1-nightly.20261212.42", "0.9.1-nightly.20261213.49")).toBe(false);
    expect(isNewer("v0.9.1-nightly.20261213.49", "0.9.1-nightly.20261213.49")).toBe(false);
    expect(isNewer("v0.9.2-nightly.20261213.50", "0.9.1-nightly.20261213.49")).toBe(true);
  });
});
