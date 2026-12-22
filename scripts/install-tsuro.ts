#!/usr/bin/env bun
/**
 * Instalador provisório do TsuruPDF (Bun). Não entra no .app.
 *
 * Flags (inglês): --check  --install  --version v0.2.0  --nightly  --force  --allow-unverified
 * Mensagens: português.
 *
 * Windows, quando o NSIS existir: `setup.exe /S` (CurrentUser).
 * Linux: extrai o tarball para o XDG_DATA_HOME do usuário (sem sudo).
 */
import { existsSync } from "node:fs";
import {
  access,
  lstat,
  mkdir,
  mkdtemp,
  open,
  readFile,
  readdir,
  rename,
  rm,
  writeFile,
} from "node:fs/promises";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import {
  API_BASE,
  checkReport,
  checksumMatches,
  hostFrom,
  isNewer,
  isTranslocated,
  LINUX_APP_DEST,
  listsSubkey,
  LINUX_GLIBC_LOADER,
  linuxRuntimeError,
  MAC_APP_DEST,
  hostError,
  noNightlyError,
  parseSha256File,
  pickNightlyRelease,
  planFromRelease,
  unverifiedAssetError,
  versionFromDesktopEntry,
  versionFromInfoPlist,
  versionFromRegQuery,
  WIN_UNINSTALL_KEY,
  WIN_UNINSTALL_ROOT,
  type GhRelease,
  type InstallPlan,
  type Installed,
} from "./install-tsuro/plan.ts";

type Args = {
  check: boolean;
  install: boolean;
  version?: string;
  nightly: boolean;
  force: boolean;
  allowUnverified: boolean;
};

function parseArgs(argv: string[]): Args | { error: string } {
  const args: Args = {
    check: false,
    install: false,
    nightly: false,
    force: false,
    allowUnverified: false,
  };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i]!;
    if (a === "--check") args.check = true;
    else if (a === "--install") args.install = true;
    else if (a === "--nightly") args.nightly = true;
    else if (a === "--force") args.force = true;
    else if (a === "--allow-unverified") args.allowUnverified = true;
    else if (a === "--version" || a.startsWith("--version=")) {
      const value = a.includes("=") ? a.slice("--version=".length) : argv[++i];
      if (!value) return { error: "Passe uma tag em --version, por exemplo --version v0.2.0." };
      args.version = value;
    } else if (a === "--help" || a === "-h") {
      return { error: help() };
    } else {
      return { error: `Flag desconhecida: ${a}\n${help()}` };
    }
  }
  if (args.check && args.install) {
    return { error: "Use --check ou --install, não os dois." };
  }
  if (args.nightly && args.version) {
    return { error: "Use --nightly ou --version, não os dois: o nightly não tem tag fixa." };
  }
  return args;
}

function help(): string {
  return [
    "Uso: bun run install:tsuro -- [--check | --install] [--version vX.Y.Z | --nightly]",
    "  (padrão)   baixa o artefato estável, confere o SHA-256, não instala",
    "  --check    diz a versão instalada e se a release é mais nova (sai 0 quando há instalação)",
    "  --install  copia para /Applications (Mac), corre o NSIS /S (Windows) ou extrai o tarball (Linux)",
    "  --version  pin a uma tag em vez de /releases/latest",
    "  --nightly  canal instável: a maior versão publicada com -nightly.",
    "  --force    instala no escopo do usuário mesmo com o pacote do sistema instalado",
    "  --allow-unverified  aceita artefato sem SHA-256 na release (Linux/Windows)",
  ].join("\n");
}

async function githubJson(url: string): Promise<unknown> {
  const res = await fetch(url, {
    headers: {
      Accept: "application/vnd.github+json",
      "User-Agent": "tsuro-install",
      "X-GitHub-Api-Version": "2022-11-28",
    },
  });
  if (res.status === 404) return null;
  if (!res.ok) {
    throw new Error(`GitHub API ${res.status} em ${url}`);
  }
  return res.json();
}

function asRelease(raw: unknown): GhRelease | null {
  if (!raw || typeof raw !== "object") return null;
  const obj = raw as { tag_name?: unknown; assets?: unknown; message?: unknown };
  if (typeof obj.message === "string" && obj.message.toLowerCase().includes("not found")) {
    return null;
  }
  if (typeof obj.tag_name !== "string") return null;
  if (!Array.isArray(obj.assets)) return { tag_name: obj.tag_name, assets: [] };
  return obj as GhRelease;
}

async function fetchRelease(version?: string, apiBase = API_BASE): Promise<GhRelease | null> {
  const url = version
    ? `${apiBase}/releases/tags/${encodeURIComponent(version)}`
    : `${apiBase}/releases/latest`;
  return asRelease(await githubJson(url));
}

/** Lista aberta do canal instável: o nightly é o maior `-nightly.` da lista. */
async function listReleases(apiBase = API_BASE): Promise<GhRelease[]> {
  const raw = await githubJson(`${apiBase}/releases?per_page=30`);
  if (!Array.isArray(raw)) return [];
  return raw
    .map((entry) => asRelease(entry))
    .filter((release): release is GhRelease => release !== null);
}

async function installedVersion(os: "macos" | "windows" | "linux"): Promise<Installed> {
  if (os === "macos") return installedOnMac();
  if (os === "linux") return installedOnLinux();
  return installedOnWindows();
}

/** `$XDG_DATA_HOME` ou `~/.local/share` (base de dados XDG por usuário). */
function linuxDataDir(): string {
  return process.env.XDG_DATA_HOME || join(homedir(), ".local", "share");
}

/** `.desktop` do pacote (deb/rpm/Arch) — caminho do sistema, não do usuário. */
const LINUX_SYSTEM_DESKTOP = "/usr/share/applications/tsurupdf.desktop";

function linuxPathDirs(): string[] {
  return (process.env.PATH ?? "").split(":");
}

/**
 * Instalação de pacote: o `.desktop` do sistema ou um `tsurupdf` no PATH.
 * O instalador escreve em `$XDG_DATA_HOME`, que tem precedência no launcher:
 * instalar por cima sombreia o pacote e o usuário fica com dois TsuruPDF.
 */
export async function packageManagedLinux(
  systemDesktop = LINUX_SYSTEM_DESKTOP,
  pathDirs = linuxPathDirs(),
): Promise<string | null> {
  if (existsSync(systemDesktop)) return systemDesktop;
  for (const dir of pathDirs) {
    if (!dir) continue;
    const candidate = join(dir, "tsurupdf");
    try {
      await lstat(candidate);
      return candidate;
    } catch {
      // não está neste diretório do PATH
    }
  }
  return null;
}

/** Glibc do host (`glibc 2.39` → `2.39`), ou null quando `getconf` não responde. */
export function hostGlibcVersion(): string | null {
  try {
    const out = Bun.spawnSync(["getconf", "GNU_LIBC_VERSION"]);
    if (out.exitCode !== 0) return null;
    return /(\d+\.\d+)/.exec(out.stdout.toString())?.[1] ?? null;
  } catch {
    return null;
  }
}

export async function installedOnLinux(
  systemDesktop = LINUX_SYSTEM_DESKTOP,
  pathDirs = linuxPathDirs(),
): Promise<Installed> {
  const desktop = join(linuxDataDir(), "applications", "tsurupdf.desktop");
  let body: string;
  try {
    body = await readFile(desktop, "utf8");
  } catch (err) {
    if ((err as NodeJS.ErrnoException).code !== "ENOENT") {
      const message = err instanceof Error ? err.message : String(err);
      return { state: "unknown", reason: `Não consegui ler ${desktop} (${message})` };
    }
    const managed = await packageManagedLinux(systemDesktop, pathDirs);
    return managed ? { state: "package", path: managed } : { state: "absent" };
  }
  const version = versionFromDesktopEntry(body);
  return version
    ? { state: "installed", version }
    : { state: "unknown", reason: `${desktop} sem X-TsuruPDF-Version` };
}

async function installedOnMac(): Promise<Installed> {
  const plist = join(MAC_APP_DEST, "Contents/Info.plist");
  let xml: string;
  try {
    xml = await readFile(plist, "utf8");
  } catch (err) {
    if ((err as NodeJS.ErrnoException).code === "ENOENT") return { state: "absent" };
    const message = err instanceof Error ? err.message : String(err);
    return { state: "unknown", reason: `Não consegui ler ${plist} (${message})` };
  }
  const version = versionFromInfoPlist(xml);
  return version
    ? { state: "installed", version }
    : { state: "unknown", reason: `${plist} sem CFBundleShortVersionString` };
}

async function installedOnWindows(): Promise<Installed> {
  try {
    const key = await regQuery(WIN_UNINSTALL_KEY);
    if (key.code === 0) {
      const version = versionFromRegQuery(key.stdout);
      return version
        ? { state: "installed", version }
        : { state: "unknown", reason: `${WIN_UNINSTALL_KEY} sem DisplayVersion` };
    }
    const root = await regQuery(WIN_UNINSTALL_ROOT);
    if (root.code !== 0) {
      return { state: "unknown", reason: `Não consegui ler ${WIN_UNINSTALL_ROOT} (${regError(root)})` };
    }
    return listsSubkey(root.stdout, WIN_UNINSTALL_KEY)
      ? { state: "unknown", reason: `${WIN_UNINSTALL_KEY} existe mas o reg query falhou (${regError(key)})` }
      : { state: "absent" };
  } catch (err) {
    const message = err instanceof Error ? err.message : String(err);
    return { state: "unknown", reason: `Não consegui executar o reg query (${message})` };
  }
}

type RegResult = { code: number; stdout: string; stderr: string };

async function regQuery(key: string): Promise<RegResult> {
  const proc = Bun.spawn(["reg", "query", key], { stdout: "pipe", stderr: "pipe" });
  const [stdout, stderr, code] = await Promise.all([
    new Response(proc.stdout).text(),
    new Response(proc.stderr).text(),
    proc.exited,
  ]);
  return { code, stdout, stderr };
}

function regError(result: RegResult): string {
  const first = result.stderr.split(/\r?\n/).find((line) => line.trim());
  return first?.trim() ?? `reg saiu com ${result.code}`;
}

async function download(url: string, dest: string): Promise<Uint8Array> {
  const res = await fetch(url, { headers: { "User-Agent": "tsuro-install" }, redirect: "follow" });
  if (!res.ok || !res.body) {
    throw new Error(`Falha ao baixar (${res.status}): ${url}`);
  }
  const total = Number(res.headers.get("content-length") ?? 0);
  const chunks: Uint8Array[] = [];
  let got = 0;
  const reader = res.body.getReader();
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    if (value) {
      chunks.push(value);
      got += value.byteLength;
      const mb = (got / (1024 * 1024)).toFixed(1);
      const of = total ? ` / ${(total / (1024 * 1024)).toFixed(1)}` : "";
      process.stderr.write(`\rBaixando ${mb}${of} MB`);
    }
  }
  process.stderr.write("\n");
  const bytes = new Uint8Array(got);
  let offset = 0;
  for (const chunk of chunks) {
    bytes.set(chunk, offset);
    offset += chunk.byteLength;
  }
  await writeFile(dest, bytes);
  return bytes;
}

async function resolveDigest(plan: InstallPlan, bytes: Uint8Array): Promise<void> {
  let expected = plan.digest;
  if (!expected && plan.checksumUrl) {
    const res = await fetch(plan.checksumUrl, { headers: { "User-Agent": "tsuro-install" } });
    if (!res.ok) {
      throw new Error(`Não foi possível ler o SHA-256 (${res.status}).`);
    }
    expected = parseSha256File(await res.text(), plan.assetName);
  }
  if (!expected) {
    console.log("Release sem digest; o arquivo não foi conferido.");
    return;
  }
  if (!checksumMatches(bytes, expected)) {
    throw new Error("SHA-256 não confere. O arquivo baixado não será instalado.");
  }
  console.log("SHA-256 ok.");
}

async function run(cmd: string[], cwd?: string): Promise<void> {
  const proc = Bun.spawn(cmd, { cwd, stdout: "inherit", stderr: "inherit" });
  const code = await proc.exited;
  if (code !== 0) {
    throw new Error(`${cmd.join(" ")} saiu com ${code}`);
  }
}

/** Igual a `run`, mas sem herdar stderr: a mensagem do comando importa. */
async function runCaptured(cmd: string[]): Promise<{ code: number; stderr: string }> {
  const proc = Bun.spawn(cmd, { stdout: "pipe", stderr: "pipe" });
  const [code, stderr] = await Promise.all([proc.exited, new Response(proc.stderr).text()]);
  return { code, stderr };
}

function lastLine(text: string): string {
  const lines = text.trim().split(/\r?\n/).filter((l) => l.trim() !== "");
  return lines.at(-1) ?? "sem saída";
}

async function findApp(root: string): Promise<string> {
  const glob = new Bun.Glob("**/TsuruPDF.app");
  for await (const match of glob.scan({ cwd: root, onlyFiles: false })) {
    const path = join(root, match);
    if (isTranslocated(path)) {
      throw new Error(
        "Recusa instalar a partir de um caminho translocado (AppTranslocation). Monte o DMG com hdiutil, não a partir de Downloads isolado.",
      );
    }
    return path;
  }
  throw new Error("O DMG não contém TsuruPDF.app.");
}

async function installMac(dmg: string): Promise<void> {
  const mount = await mkdtemp(join(tmpdir(), "tsuro-dmg-"));
  try {
    await run(["hdiutil", "attach", "-nobrowse", "-readonly", "-mountpoint", mount, dmg]);
    const app = await findApp(mount);
    await rm(MAC_APP_DEST, { recursive: true, force: true });
    await run(["ditto", app, MAC_APP_DEST]);
    console.log(`Instalado em ${MAC_APP_DEST}`);
  } finally {
    await run(["hdiutil", "detach", mount]).catch(() => undefined);
    await rm(mount, { recursive: true, force: true }).catch(() => undefined);
  }
}

async function installWindows(exe: string): Promise<void> {
  await run([exe, "/S"]);
  console.log("Instalador NSIS (/S) concluído.");
}

function escapeRegExp(s: string): string {
  return s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

/**
 * Versão embutida no nome do asset (`TsuruPDF-<versão>-<triple>.tar.xz`).
 * A versão vira nome de pasta dentro do destino, então só entra o formato que
 * o release publica: `0.9.1` ou `0.9.1-nightly.20261213.7`. Qualquer outra
 * coisa (`../`, caminho absoluto) é recusada antes de virar caminho.
 */
export function linuxVersionFromAsset(assetName: string): string | null {
  const match = /^TsuruPDF-(.+)-x86_64-unknown-linux-gnu\.tar\.xz$/.exec(assetName);
  const version = match?.[1];
  return version && /^\d+\.\d+\.\d+(?:-[0-9A-Za-z.]+)?$/.test(version) ? version : null;
}

/**
 * `tar -xJf` sem xz-utils sai com "xz: Cannot exec" e o usuário só vê um
 * código de tar; a mensagem nomeia o pacote que falta.
 */
export function tarFailureMessage(code: number, stderr: string): string {
  return /xz/i.test(stderr)
    ? "O tarball é .tar.xz e este sistema não extraiu com xz: instale xz-utils (xz no Arch) e rode de novo."
    : `tar -xJf saiu com ${code}: ${lastLine(stderr)}`;
}

/** Cita um valor de Exec= (Desktop Entry Spec: aspas escapam `"$`¥ e `\`). */
function quoteExecArg(s: string): string {
  return '"' + s.replace(/[\\"$`]/g, "\\$&") + '"';
}

export async function installLinux(tarball: string, assetName: string): Promise<void> {
  const dataDir = linuxDataDir();
  const dest = join(dataDir, LINUX_APP_DEST);
  const version = linuxVersionFromAsset(assetName);
  if (!version) throw new Error(`Nome de asset Linux inesperado: ${assetName}`);
  await mkdir(dest, { recursive: true });
  // Serializa instalações concorrentes: sem o lock, dois installs de
  // versões diferentes se apagam no meio do swap (dest vazio ou .desktop
  // apontando para binário removido). Espera ocupada com backoff curto.
  const lockPath = join(dest, ".install.lock");
  let lockHandle: Awaited<ReturnType<typeof open>> | undefined;
  for (let attempt = 0; attempt < 200 && !lockHandle; attempt++) {
    try {
      lockHandle = await open(lockPath, "wx");
    } catch (err) {
      if ((err as NodeJS.ErrnoException).code !== "EEXIST") throw err;
      await new Promise((r) => setTimeout(r, 25));
    }
  }
  if (!lockHandle) {
    throw new Error(
      `Outra instalação parece estar em andamento (lock preso por 5s). ` +
        `Se não houver instalação rodando, remova o lock órfão: ${lockPath}`,
    );
  }
  try {
    return await installLinuxLocked(tarball, assetName, dataDir, dest, version);
  } finally {
    await rm(lockPath, { force: true }).catch(() => undefined);
    await lockHandle.close().catch(() => undefined);
  }
}

async function installLinuxLocked(
  tarball: string,
  assetName: string,
  dataDir: string,
  dest: string,
  version: string,
): Promise<void> {
  // Extração em temporário dentro do destino, validação e só então o swap:
  // uma extração que falha nunca apaga a instalação que funcionava. A pasta
  // nova é derivada da versão do plano, nunca da ordem de um readdir.
  const stage = await mkdtemp(join(dest, ".install-"));
  try {
    const tar = await runCaptured(["tar", "-xJf", tarball, "-C", stage]);
    if (tar.code !== 0) throw new Error(tarFailureMessage(tar.code, tar.stderr));
    const stagedApp = join(stage, `TsuruPDF-${version}`);
    const bin = join(stagedApp, "TsuruPDF");
    try {
      const st = await lstat(bin);
      if (!st.isFile()) throw new Error("não é um arquivo");
      await access(bin, 1 /* X_OK */);
    } catch {
      throw new Error("O tarball não contém TsuruPDF executável.");
    }
    let desktop = await readFile(join(stagedApp, "tsurupdf.desktop"), "utf8");
    // O .desktop precisa ser ao menos um entry que o launcher aceite: grupo
    // [Desktop Entry] e um Exec= cujo primeiro token é EXATAMENTE o nome
    // binário `TsuruPDF` — sem aspas, sem caminho — seguido de %F ou de
    // nada (args são tokenizados pelo launcher, então só o token 1 tem
    // de ser o nosso). `Exec="TsuruPDF" %F` (aspas literais) e
    // `Exec=/outro/caminho` são rejeitados de cara; `Exec=TsuruPDF` pelado
    // passa nesta checagem, mas a reescrita para o caminho absoluto é
    // OBRIGATÓRIA e verificada abaixo, antes do swap: se o Exec não virar
    // absoluto, a instalação aborta com o antigo intacto — atalho relativo
    // nunca é instalado em silêncio.
    if (
      !/^\[Desktop Entry\]\s*$/m.test(desktop) ||
      !/^Exec=TsuruPDF(?:\s+%F)?\s*$/m.test(desktop)
    ) {
      throw new Error(
        "O tarball não contém um tsurupdf.desktop válido ([Desktop Entry] e Exec=TsuruPDF [%F]).",
      );
    }
    // Uma segunda chave Exec= seria a que o GLib executa (ele usa a
    // última): rejeitar antes de qualquer reescrita.
    if (desktop.split("\n").filter((l) => /^Exec\s*=/.test(l)).length !== 1) {
      throw new Error("O tarball contém um tsurupdf.desktop com Exec= duplicado.");
    }
    const binAbs = join(dest, `TsuruPDF-${version}`, "TsuruPDF");
    desktop = desktop.replace(
      /^Exec=TsuruPDF(?:\s+%F)?\s*$/m,
      () => `Exec=${quoteExecArg(binAbs)} %F`,
    );
    if (!new RegExp(`^Exec=${escapeRegExp(quoteExecArg(binAbs))} %F$`, "m").test(desktop)) {
      throw new Error("A reescrita do Exec= não produziu o caminho absoluto esperado.");
    }
    // O binário é validado executável; a lib que ele carrega ao lado também
    // precisa estar lá, senão o app abre mas o pdfium vira PDFIUM_MISSING.
    try {
      await access(join(stagedApp, "libpdfium.so"));
    } catch {
      throw new Error("O tarball não contém libpdfium.so.");
    }
    // Swap por rename, no espírito do swap() do update.rs: a nova entra no
    // nome final e as antigas saem só depois do sucesso. Uma pasta de
    // versão anterior é removida pelo nome; symlink com esse nome é
    // descartado como link, nunca seguido (rm não segue symlink final).
    // Reinstalar a MESMA versão: o destino já existe e o rename falha com
    // ENOTEMPTY. Nesse caso a pasta atual só sai depois que a staged está
    // validada (ela está, acima) — a nova entra pelo rename e a instalação
    // anterior, idêntica em versão, é descartada em seguida. Se o destino
    // for um symlink, rm o descarta como link, nunca o segue.
    const appDir = join(dest, `TsuruPDF-${version}`);
    try {
      await rename(stagedApp, appDir);
    } catch (err) {
      if ((err as NodeJS.ErrnoException).code !== "ENOTEMPTY") throw err;
      await rm(appDir, { recursive: true, force: true });
      await rename(stagedApp, appDir);
    }
    // O tarball traz o ícone; ele vai para hicolor por usuário e o .desktop
    // aponta para o arquivo instalado (nome temático continua absoluto).
    const iconSrc = join(appDir, "tsurupdf.png");
    try {
      const icon = await readFile(iconSrc);
      const iconsDir = join(dataDir, "icons", "hicolor", "512x512", "apps");
      await mkdir(iconsDir, { recursive: true });
      await writeFile(join(iconsDir, "tsurupdf.png"), icon);
      desktop = desktop.replace(/^Icon=.*$/m, "Icon=tsurupdf");
    } catch {
      // Tarball sem ícone: mantém o Icon temático, sem quebrar a instalação.
    }
    if (!/^X-TsuruPDF-Version=/m.test(desktop)) {
      desktop += `\nX-TsuruPDF-Version=${version}\n`;
    }
    // O .desktop novo entra ANTES de remover as pastas antigas, por rename
    // atômico de um temporário: o entry visível nunca aponta para um binário
    // que já não existe. Na ordem inversa (remover e depois escrever) havia
    // uma janela em que o launcher chamava um caminho removido.
    const appsDir = join(dataDir, "applications");
    await mkdir(appsDir, { recursive: true });
    const desktopPath = join(appsDir, "tsurupdf.desktop");
    const desktopTmp = join(appsDir, `.tsurupdf.desktop.${process.pid}.tmp`);
    await writeFile(desktopTmp, desktop);
    await rename(desktopTmp, desktopPath);
    for (const entry of await readdir(dest)) {
      if (entry.startsWith("TsuruPDF-") && entry !== `TsuruPDF-${version}`) {
        await rm(join(dest, entry), { recursive: true, force: true });
      }
    }
    console.log(`Instalado em ${appDir}`);
  } finally {
    await rm(stage, { recursive: true, force: true }).catch(() => undefined);
  }
}

/**
 * Roda o instalador e devolve o código de saída. `apiBase` existe só para o
 * teste de integração chamar esta mesma função contra um servidor local: o
 * CLI nunca passa esse argumento, então nenhuma variável de ambiente desvia
 * a origem do binário e do digest.
 */
export async function main(
  argv: string[] = process.argv.slice(2),
  options: { apiBase?: string } = {},
): Promise<number> {
  const apiBase = options.apiBase ?? API_BASE;
  const parsed = parseArgs(argv);
  if ("error" in parsed) {
    console.error(parsed.error);
    return parsed.error.startsWith("Uso:") ? 0 : 1;
  }
  const host = hostFrom(process.platform, process.arch);
  // `--check` responde primeiro o que está instalado: uma release sem
  // artefato para este sistema (caso do Linux antes da 1.0) não pode
  // esconder a instalação que existe na máquina.
  let local: Installed | null = null;
  if (parsed.check) {
    if (!host.ok) {
      console.error(hostError(host).message);
      return 1;
    }
    local = await installedVersion(host.os);
    if (local.state === "package" || local.state === "unknown") {
      const report = checkReport(local, null, host.triple);
      for (const line of report.lines) console.log(line);
      return report.exitCode;
    }
  }
  let release: GhRelease | null;
  try {
    if (parsed.nightly) {
      const nightly = pickNightlyRelease(await listReleases(apiBase));
      if (!nightly) {
        console.error(noNightlyError().message);
        return 1;
      }
      console.log(`Canal nightly: ${nightly.tag_name}`);
      release = nightly;
    } else {
      release = await fetchRelease(parsed.version, apiBase);
    }
  } catch (err) {
    console.error(err instanceof Error ? err.message : String(err));
    return 1;
  }
  const planned = planFromRelease(release, host);
  if (parsed.check && local && host.ok) {
    const report = checkReport(local, planned, host.triple);
    for (const line of report.lines) console.log(line);
    return report.exitCode;
  }
  if ("error" in planned) {
    console.error(planned.error.message);
    return 1;
  }
  const { plan } = planned;

  // Artefato sem SHA-256 não instala por padrão: Linux e Windows são o que
  // este instalador baixa da rede, e um arquivo não conferido é o risco que a
  // flag explícita assume. macOS mantém o comportamento do DMG notarizado.
  const unverified = unverifiedAssetError(plan, parsed.allowUnverified);
  if (unverified) {
    console.error(unverified);
    return 1;
  }

  if (plan.os === "linux") {
    if (parsed.install && !parsed.force) {
      const managed = await packageManagedLinux();
      if (managed) {
        console.error(
          `TsuruPDF já está instalado pelo pacote do sistema (${managed}). ` +
            "Atualize pelo gerenciador de pacotes. " +
            "Passe --force para instalar a cópia por usuário, que sombreia o pacote no launcher.",
        );
        return 1;
      }
    }
    if (parsed.install) {
      // O tarball é dinâmico contra glibc; musl e NixOS extraem e não abrem.
      const runtime = linuxRuntimeError(hostGlibcVersion(), existsSync(LINUX_GLIBC_LOADER));
      if (runtime) {
        console.error(`${runtime} Nada foi instalado; use o pacote da distro ou compile localmente.`);
        return 1;
      }
    }
  }

  console.log(`Release ${plan.tag} → ${plan.assetName}`);
  const dir = await mkdtemp(join(tmpdir(), "tsuro-install-"));
  const dest = join(dir, plan.assetName);
  const bytes = await download(plan.url, dest);
  await resolveDigest(plan, bytes);
  if (!parsed.install) {
    console.log(`Baixado em ${dest}`);
    console.log(
      "Dry-run. Passe --install para copiar para /Applications (Mac), correr o NSIS (Windows) ou extrair o tarball (Linux).",
    );
    return 0;
  }
  try {
    if (plan.os === "macos") {
      await installMac(dest);
    } else if (plan.os === "linux") {
      await installLinux(dest, plan.assetName);
    } else {
      await installWindows(dest);
    }
  } finally {
    await rm(dir, { recursive: true, force: true }).catch(() => undefined);
  }
  return 0;
}

// O teste importa installLinux/linuxVersionFromAsset sem rodar o CLI.
const invokedDirectly = import.meta.main;
if (invokedDirectly) {
  await mkdir(tmpdir(), { recursive: true });
  try {
    process.exitCode = await main();
  } catch (err) {
    console.error(err instanceof Error ? err.message : String(err));
    process.exitCode = 1;
  }
}
