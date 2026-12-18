#!/usr/bin/env bun
/**
 * Nightly do TsuruPDF: versão, tag e gate de publicação.
 *
 * Um subcomando para cada ponto do workflow:
 *   plan          decide se o build sai e escreve versão/tag/nome no GITHUB_OUTPUT
 *   apply         grava a versão nightly no Cargo.toml do viewer (fonte única)
 *   assert-order  recusa publicar um nightly mais antigo que o último publicado
 *
 * O desenho é o do t3code: a versão é o patch seguinte ao Cargo.toml, a data UTC
 * e o run_number (`0.9.1-nightly.20261212.42`), a tag é `v<versão>` por build e
 * só sai um build quando passaram 6 h e a main está à frente do último nightly.
 * O mesmo gate vale para o tick da agenda e para o merge na main: o agendador do
 * host não cria runs `on.schedule`, então o push é o que faz o canal andar.
 */
import { appendFileSync, readFileSync, writeFileSync } from "node:fs";

/** Mesmo intervalo do t3code: no máximo ~4 builds por dia. */
export const GAP_MS = 6 * 60 * 60 * 1000;

const MANIFEST = "crates/tsuro/Cargo.toml";
const NIGHTLY_TAG = /^v?(\d+)\.(\d+)\.(\d+)-nightly\.(\d{8})\.(\d+)$/;

export type Release = {
  tagName: string;
  isPrerelease: boolean;
  isDraft: boolean;
  publishedAt: string;
};

export type Decision = { run: boolean; reason: string };

/** `0.9.0` → `0.9.1`: o nightly precede o próximo estável, nunca o atual. */
export function nextBaseVersion(version: string): string {
  const core = version
    .trim()
    .replace(/^v/i, "")
    .replace(/[-+].*$/, "");
  const match = /^(\d+)\.(\d+)\.(\d+)$/.exec(core);
  if (!match) {
    throw new Error(`versão inválida em ${MANIFEST}: ${version}`);
  }
  return `${match[1]}.${match[2]}.${Number(match[3]) + 1}`;
}

/** `v0.9.1-nightly.20261212.42` → `[0, 9, 1, 20261212, 42]`; `null` fora do formato. */
export function nightlyVersion(tag: string): number[] | null {
  const match = NIGHTLY_TAG.exec(tag.trim());
  return match ? match.slice(1).map(Number) : null;
}

export function compareNightlies(left: number[], right: number[]): number {
  for (let i = 0; i < Math.max(left.length, right.length); i++) {
    const difference = (left[i] ?? 0) - (right[i] ?? 0);
    if (difference !== 0) return difference;
  }
  return 0;
}

export function nightlyMeta(base: string, date: string, runNumber: number, sha: string) {
  if (!/^\d{8}$/.test(date)) throw new Error(`data do nightly fora de YYYYMMDD: ${date}`);
  if (!Number.isInteger(runNumber) || runNumber < 1) {
    throw new Error(`run_number inválido: ${runNumber}`);
  }
  if (!/^[0-9a-f]{7,40}$/i.test(sha)) throw new Error(`sha inválido: ${sha}`);
  const shortSha = sha.slice(0, 7);
  const version = `${base}-nightly.${date}.${runNumber}`;
  return {
    version,
    tag: `v${version}`,
    name: `TsuruPDF Nightly ${version} (${shortSha})`,
    shortSha,
  };
}

export function manifestVersion(source: string): string {
  const match = /^version = "([^"]*)"$/m.exec(source);
  if (!match) throw new Error(`${MANIFEST} sem uma linha \`version = "…"\``);
  return match[1]!;
}

/** Troca só a linha do pacote; o resto do manifesto fica idêntico. */
export function applyManifestVersion(source: string, version: string): string {
  if (!/^version = "[^"]*"$/m.test(source)) {
    throw new Error(`${MANIFEST} sem uma linha \`version = "…"\``);
  }
  return source.replace(/^version = "[^"]*"$/m, `version = "${version}"`);
}

/**
 * Decide se esta execução publica. `status` é o resultado de `compareCommits`
 * entre o último nightly e o head da main (`ahead`, `identical`, `behind`,
 * `diverged`). Agenda e push na main passam pelo mesmo gate.
 */
export function decideNightly(input: {
  event: string;
  dryRun: boolean;
  paused: boolean;
  hasNightly: boolean;
  inGap: boolean;
  status: string | null;
}): Decision {
  if (input.event === "pull_request" || input.dryRun) {
    return { run: true, reason: "dry run: constrói e guarda artefatos, sem release" };
  }
  if (input.event === "workflow_dispatch") {
    return { run: true, reason: "dispatch manual" };
  }
  if (input.event !== "schedule" && input.event !== "push") {
    return { run: false, reason: `evento ${input.event} não publica nightly` };
  }
  if (input.paused) {
    return { run: false, reason: "PAUSE_NIGHTLY=true: nightly pausado" };
  }
  if (!input.hasNightly) {
    return { run: true, reason: "nenhum nightly publicado ainda" };
  }
  if (input.inGap) {
    return { run: false, reason: "último nightly publicado há menos de 6 h" };
  }
  if (input.status !== "ahead") {
    return { run: false, reason: `main está ${input.status ?? "sem comparação"} em relação ao último nightly` };
  }
  return { run: true, reason: "há commits novos e o intervalo de 6 h passou" };
}

/** Maior versão publicada, não a mais recente por data: um rerun publica atrasado. */
export function latestNightly(releases: Release[]): Release | null {
  let latest: Release | null = null;
  let latestVersion: number[] | null = null;
  for (const release of releases) {
    if (release.isDraft) continue;
    const version = nightlyVersion(release.tagName);
    if (!version) continue;
    if (!latestVersion || compareNightlies(version, latestVersion) > 0) {
      latest = release;
      latestVersion = version;
    }
  }
  return latest;
}

export function latestStable(releases: Release[]): Release | null {
  return releases.find((release) => !release.isDraft && !release.isPrerelease) ?? null;
}

function stableVersion(tag: string): number[] | null {
  const match = /^v?(\d+)\.(\d+)\.(\d+)$/.exec(tag.trim());
  return match ? match.slice(1).map(Number) : null;
}

/**
 * Base das notas: a maior release publicada. Depois de um estável, o nightly
 * seguinte parte dele — não do último nightly, que já está dentro do estável.
 */
export function previousTag(releases: Release[]): string {
  const latest = latestNightly(releases);
  const stable = latestStable(releases);
  if (!stable) return latest?.tagName ?? "";
  if (!latest) return stable.tagName;
  const stableCore = stableVersion(stable.tagName);
  const nightlyCore = nightlyVersion(latest.tagName)?.slice(0, 3) ?? null;
  if (stableCore && nightlyCore && compareNightlies(stableCore, nightlyCore) >= 0) {
    return stable.tagName;
  }
  return latest.tagName;
}

const RELEASE_FIELDS = "tagName,isPrerelease,isDraft,publishedAt";

function gh(args: string[]): string {
  const result = Bun.spawnSync(["gh", ...args], { stdout: "pipe", stderr: "pipe" });
  if (result.exitCode !== 0) {
    throw new Error(
      `gh ${args.join(" ")} saiu com ${result.exitCode}: ${new TextDecoder().decode(result.stderr).trim()}`,
    );
  }
  return new TextDecoder().decode(result.stdout);
}

function listReleases(repo: string): Release[] {
  const raw = gh([
    "release",
    "list",
    "-R",
    repo,
    "--limit",
    "100",
    "--json",
    RELEASE_FIELDS,
  ]);
  return JSON.parse(raw) as Release[];
}

function compareStatus(repo: string, base: string, head: string): string {
  return gh([
    "api",
    `repos/${repo}/compare/${encodeURIComponent(base)}...${encodeURIComponent(head)}`,
    "--jq",
    ".status",
  ]).trim();
}

function utcToday(): string {
  return new Date().toISOString().slice(0, 10).replaceAll("-", "");
}

function requireEnv(name: string): string {
  const value = process.env[name];
  if (!value) throw new Error(`falta a variável ${name}`);
  return value;
}

function writeOutputs(entries: [string, string][]) {
  const text = entries.map(([key, value]) => `${key}=${value}\n`).join("");
  const path = process.env.GITHUB_OUTPUT;
  if (path) appendFileSync(path, text);
  else process.stdout.write(text);
}

function plan() {
  const event = requireEnv("GITHUB_EVENT_NAME");
  const sha = requireEnv("GITHUB_SHA");
  const repo = requireEnv("GITHUB_REPOSITORY");
  const ref = process.env.GITHUB_REF ?? "";
  const runNumber = Number(requireEnv("GITHUB_RUN_NUMBER"));
  const dryRun = process.env.DRY_RUN === "true" || event === "pull_request";
  const paused = process.env.PAUSE_NIGHTLY === "true";

  if (event === "workflow_dispatch" && !dryRun && ref !== "refs/heads/main") {
    throw new Error(
      `nightly publica só a partir da main; este dispatch veio de ${ref}. Use dry_run=true para build de branch.`,
    );
  }

  const releases = listReleases(repo);
  const latest = latestNightly(releases);
  const inGap = releases.some(
    (release) =>
      !release.isDraft &&
      nightlyVersion(release.tagName) !== null &&
      Date.now() - Date.parse(release.publishedAt) < GAP_MS,
  );
  const status =
    (event === "schedule" || event === "push") && latest
      ? compareStatus(repo, latest.tagName, sha)
      : null;
  const decision = decideNightly({
    event,
    dryRun,
    paused,
    hasNightly: latest !== null,
    inGap,
    status,
  });

  const manifest = process.env.TSURU_NIGHTLY_MANIFEST ?? MANIFEST;
  const base = nextBaseVersion(manifestVersion(readFileSync(manifest, "utf8")));
  const meta = nightlyMeta(
    base,
    process.env.TSURU_NIGHTLY_DATE ?? utcToday(),
    runNumber,
    sha,
  );
  const previous = previousTag(releases);

  console.log(decision.reason);
  writeOutputs([
    ["run", String(decision.run)],
    ["reason", decision.reason],
    ["dry_run", String(dryRun)],
    ["version", meta.version],
    ["tag", meta.tag],
    ["name", meta.name],
    ["short_sha", meta.shortSha],
    ["previous_tag", previous],
    ["base_version", base],
  ]);
}

function apply(args: string[]) {
  const version = flag(args, "--version") ?? `v${manifestVersion(readFileSync(MANIFEST, "utf8"))}`;
  const clean = version.trim().replace(/^v/i, "");
  const expected = new RegExp(`^\\d+\\.\\d+\\.\\d+-nightly\\.\\d{8}\\.\\d+$`);
  if (!expected.test(clean)) throw new Error(`não é uma versão nightly: ${version}`);
  const manifest = flag(args, "--manifest") ?? MANIFEST;
  writeFileSync(manifest, applyManifestVersion(readFileSync(manifest, "utf8"), clean));
  console.log(`${manifest}: version = "${clean}"`);
}

function assertOrder(args: string[]) {
  const tag = flag(args, "--tag");
  if (!tag) throw new Error("falta --tag");
  const repo = requireEnv("GITHUB_REPOSITORY");
  const candidate = nightlyVersion(tag);
  if (!candidate) throw new Error(`tag não é nightly: ${tag}`);
  const latest = latestNightly(listReleases(repo));
  const latestVersion = latest ? nightlyVersion(latest.tagName) : null;
  if (latest && latestVersion && compareNightlies(candidate, latestVersion) < 0) {
    throw new Error(`recusando publicar ${tag}: ${latest.tagName} já é mais novo`);
  }
  console.log(`ordem ok: ${tag}${latest ? ` depois de ${latest.tagName}` : ""}`);
}

function flag(args: string[], name: string): string | undefined {
  const index = args.indexOf(name);
  if (index === -1) return undefined;
  return args[index + 1];
}

function usage(): string {
  return [
    "Uso: bun scripts/nightly-release.ts <plan|apply|assert-order>",
    "  plan [--manifest <caminho>]                   lê o ambiente do Actions e escreve os outputs",
    "  apply --version <X.Y.Z-nightly.…>            grava a versão no Cargo.toml do viewer",
    "  assert-order --tag <v…-nightly.…>            recusa publicar mais velho que o último nightly",
  ].join("\n");
}

if (import.meta.main) {
  const [command, ...rest] = process.argv.slice(2);
  try {
    if (command === "plan") plan();
    else if (command === "apply") apply(rest);
    else if (command === "assert-order") assertOrder(rest);
    else {
      console.error(usage());
      process.exit(2);
    }
  } catch (error) {
    console.error(error instanceof Error ? error.message : String(error));
    process.exit(1);
  }
}
