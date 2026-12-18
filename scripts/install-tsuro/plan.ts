import { createHash } from "node:crypto";

export const REPO = "claudiumio/tsuro-pdf";
export const CLONE_URL = "https://github.com/claudiumio/tsuro-pdf.git";
export const TRACKING_ISSUE = "https://github.com/claudiumio/tsuro-pdf/issues/5";
/**
 * Base da API do GitHub. Constante de propósito: quem baixa o binário também
 * entrega o digest, então apontar isso para outro host por variável de
 * ambiente transformaria o SHA-256 em teatro. Os testes injetam a base pelo
 * parâmetro de `main`, que não existe no caminho do CLI.
 */
export const API_BASE = `https://api.github.com/repos/${REPO}`;
export const MAC_APP_DEST = "/Applications/TsuruPDF.app";
/** Instalação por usuário no Linux (XDG_DATA_HOME ou ~/.local/share). */
export const LINUX_APP_DEST = "tsurupdf";

/** Chave do NSIS CurrentUser: `scripts/windows/tsuro.nsi` grava `DisplayVersion` aqui. */
export const WIN_UNINSTALL_ROOT = String.raw`HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Uninstall`;
export const WIN_UNINSTALL_KEY = `${WIN_UNINSTALL_ROOT}\\TsuruPDF`;

/** Nomes: `TsuruPDF-{versão}-aarch64-apple-darwin.dmg` / `TsuruPDF-{versão}-x86_64-pc-windows-msvc-setup.exe` / `TsuruPDF-{versão}-x86_64-unknown-linux-gnu.tar.xz`. */
export const TRIPLE_MAC = "aarch64-apple-darwin";
export const TRIPLE_WIN = "x86_64-pc-windows-msvc";
export const TRIPLE_LINUX = "x86_64-unknown-linux-gnu";

export type Triple = typeof TRIPLE_MAC | typeof TRIPLE_WIN | typeof TRIPLE_LINUX;

export type GhAsset = {
  name: string;
  browser_download_url: string;
  digest?: string | null;
};

export type GhRelease = {
  tag_name: string;
  assets: GhAsset[];
  /** Só vem preenchido na lista (`/releases`); `/releases/latest` já é estável. */
  prerelease?: boolean;
  draft?: boolean;
  published_at?: string;
};

/** Tag do canal instável: `v0.9.1-nightly.20261212.42`. */
export const NIGHTLY_TAG = /^v?(\d+)\.(\d+)\.(\d+)-nightly\.(\d{8})\.(\d+)$/;

export type Host =
  | { ok: true; triple: Triple; os: "macos" | "windows" | "linux" }
  | { ok: false; reason: "intel-mac" | "linux-arm" | "unknown"; platform: string; arch: string };

export type Installed =
  | { state: "installed"; version: string }
  | { state: "package"; path: string }
  | { state: "absent" }
  | { state: "unknown"; reason: string };

/** Piso de glibc do binário Linux: o CI compila em Ubuntu 24.04, mas o 1.0 sai em 2.35. */
export const LINUX_GLIBC_FLOOR = "2.35";

/** Loader dinâmico que todo binário glibc x86_64 usa; ausente em musl e em NixOS. */
export const LINUX_GLIBC_LOADER = "/lib64/ld-linux-x86-64.so.2";

export type InstallPlan = {
  tag: string;
  triple: Triple;
  os: "macos" | "windows" | "linux";
  assetName: string;
  url: string;
  digest?: string;
  checksumUrl?: string;
  steps: string[];
};

export type PlanError = {
  code:
    | "no-release"
    | "no-nightly"
    | "missing-asset"
    | "unsupported-host"
    | "windows-unpublished"
    | "translocated";
  message: string;
};

export function hostFrom(platform: string, arch: string): Host {
  if (platform === "darwin") {
    if (arch === "arm64") {
      return { ok: true, triple: TRIPLE_MAC, os: "macos" };
    }
    return { ok: false, reason: "intel-mac", platform, arch };
  }
  if (platform === "win32") {
    if (arch === "x64") {
      return { ok: true, triple: TRIPLE_WIN, os: "windows" };
    }
    return { ok: false, reason: "unknown", platform, arch };
  }
  if (platform === "linux") {
    if (arch === "x64") {
      return { ok: true, triple: TRIPLE_LINUX, os: "linux" };
    }
    return { ok: false, reason: "linux-arm", platform, arch };
  }
  return { ok: false, reason: "unknown", platform, arch };
}

export function hostError(host: Extract<Host, { ok: false }>): PlanError {
  if (host.reason === "intel-mac") {
    return {
      code: "unsupported-host",
      message:
        "Não há build para Mac Intel (x86_64). Use o clone e o bundle local, ou um Mac arm64.",
    };
  }
  if (host.reason === "linux-arm") {
    return {
      code: "unsupported-host",
      message:
        "Não há build aarch64 Linux publicado, em nenhum canal: o artefato sai só para x86_64. " +
        "Compilar do código também não resolve por este caminho — o bundle local é x86_64. " +
        `Acompanhe: ${TRACKING_ISSUE}`,
    };
  }
  return {
    code: "unsupported-host",
    message: `Sistema não suportado (${host.platform}/${host.arch}).`,
  };
}

/** `2.39` >= `2.35`; compara parte a parte, sem float (`2.4` > `2.39` seria mentira). */
export function glibcAtLeast(found: string, floor: string): boolean {
  const a = found.split(".").map((n) => Number.parseInt(n, 10));
  const b = floor.split(".").map((n) => Number.parseInt(n, 10));
  if (a.some((n) => !Number.isFinite(n)) || b.some((n) => !Number.isFinite(n))) return false;
  for (let i = 0; i < Math.max(a.length, b.length); i++) {
    const x = a[i] ?? 0;
    const y = b[i] ?? 0;
    if (x !== y) return x > y;
  }
  return true;
}

/**
 * Motivo para recusar a instalação neste host, ou null se dá para instalar.
 * Só o binário glibc x86_64 é publicado: musl (Alpine) e NixOS instalam o
 * arquivo e depois não abrem nada, então a recusa acontece antes do swap.
 */
export function linuxRuntimeError(glibc: string | null, loaderPresent: boolean): string | null {
  if (!glibc) {
    return (
      "Este sistema não usa glibc (musl/Alpine ou sem getconf GNU_LIBC_VERSION). " +
      "O tarball Linux é dinâmico contra glibc e não abre aqui."
    );
  }
  if (!glibcAtLeast(glibc, LINUX_GLIBC_FLOOR)) {
    return `glibc ${glibc} neste sistema, e o binário exige ${LINUX_GLIBC_FLOOR} ou mais novo.`;
  }
  if (!loaderPresent) {
    return (
      `Falta ${LINUX_GLIBC_LOADER} (caso de NixOS, que guarda o loader no store). ` +
      "O tarball não abre aqui."
    );
  }
  return null;
}

/** `true` quando o plano não tem digest nem sidecar e a plataforma exige conferência. */
export function unverifiedAssetError(plan: InstallPlan, allowUnverified: boolean): string | null {
  if (allowUnverified || plan.os === "macos") return null;
  if (plan.digest || plan.checksumUrl) return null;
  return (
    `O artefato ${plan.assetName} veio sem SHA-256 (nem digest nem .sha256 na release). ` +
    "Sem conferência o instalador não instala; passe --allow-unverified se aceitar o risco."
  );
}

export type CheckReport = { lines: string[]; exitCode: number };

export type CheckResolution = { plan: InstallPlan } | { error: PlanError };

/**
 * Saída do `--check`: a instalação local vem primeiro e decide o código de
 * saída. Uma release sem artefato para este sistema é aviso, não erro, quando
 * já existe instalação — antes ela escondia a versão instalada e saía 1.
 */
export function checkReport(
  local: Installed,
  resolution: CheckResolution | null,
  triple: Triple,
): CheckReport {
  if (local.state === "unknown") {
    return {
      lines: [`Não foi possível ler a versão instalada: ${local.reason}`],
      exitCode: 1,
    };
  }
  if (local.state === "package") {
    return {
      lines: [
        `Instalado pelo pacote do sistema: ${local.path}`,
        "Atualize pelo gerenciador de pacotes (apt/dnf/pacman), não por este instalador.",
      ],
      exitCode: 0,
    };
  }
  const installed = local.state === "installed" ? local.version : null;
  const lines = [`Instalado: ${installed ?? "nenhum"}`];
  if (!resolution || "error" in resolution) {
    const error = resolution?.error;
    lines.push(
      error && (error.code === "no-release" || error.code === "missing-asset")
        ? `Aviso: nenhuma release publica artefato para ${triple}; a checagem de versão nova não se aplica.`
        : `Aviso: ${error?.message.split("\n")[0] ?? "release indisponível"} A checagem de versão nova não se aplica.`,
    );
    return { lines, exitCode: installed === null ? 1 : 0 };
  }
  lines.push(`Release: ${resolution.plan.tag}`);
  lines.push(`Há versão nova: ${isNewer(resolution.plan.tag, installed) ? "sim" : "não"}`);
  return { lines, exitCode: 0 };
}

export function normalizeTag(tag: string): string {
  return tag.trim().replace(/^v/i, "");
}

export type Semver = { core: [number, number, number]; pre: string[] };

/** `v1.2.3` e `1.2.3-nightly.20261212.42`: números e prerelease, sem build metadata. */
export function parseSemver(raw: string): Semver | null {
  const match =
    /^(\d+)(?:\.(\d+))?(?:\.(\d+))?(?:-([0-9A-Za-z.-]+))?(?:\+[0-9A-Za-z.-]+)?$/.exec(
      normalizeTag(raw),
    );
  if (!match) return null;
  return {
    core: [Number(match[1]), Number(match[2] ?? 0), Number(match[3] ?? 0)],
    pre: match[4] ? match[4].split(".") : [],
  };
}

function comparePrerelease(left: string[], right: string[]): number {
  // Sem prerelease vem depois: 1.0.0 > 1.0.0-nightly.1.
  if (left.length === 0 || right.length === 0) {
    return left.length === right.length ? 0 : left.length === 0 ? 1 : -1;
  }
  for (let i = 0; i < Math.max(left.length, right.length); i++) {
    const a = left[i];
    const b = right[i];
    if (a === undefined) return -1;
    if (b === undefined) return 1;
    const numeric = /^\d+$/;
    if (numeric.test(a) && numeric.test(b)) {
      const difference = Number(a) - Number(b);
      if (difference !== 0) return difference > 0 ? 1 : -1;
    } else if (numeric.test(a) || numeric.test(b)) {
      // Numérico vem antes do alfanumérico (regra do SemVer).
      return numeric.test(a) ? -1 : 1;
    } else if (a !== b) {
      return a > b ? 1 : -1;
    }
  }
  return 0;
}

export function compareSemver(a: string, b: string): number {
  const pa = parseSemver(a);
  const pb = parseSemver(b);
  if (!pa || !pb) return 0;
  for (let i = 0; i < 3; i++) {
    const difference = pa.core[i]! - pb.core[i]!;
    if (difference !== 0) return difference > 0 ? 1 : -1;
  }
  return comparePrerelease(pa.pre, pb.pre);
}

export function isNewer(remoteTag: string, installed: string | null): boolean {
  if (!installed) return true;
  return compareSemver(remoteTag, installed) > 0;
}

/** `v0.9.1-nightly.20261212.42` → `[0, 9, 1, 20261212, 42]`; `null` fora do formato. */
export function nightlyVersion(tag: string): number[] | null {
  const match = NIGHTLY_TAG.exec(tag.trim());
  return match ? match.slice(1).map(Number) : null;
}

/**
 * O nightly do canal é a maior versão `-nightly.` publicada, não a mais recente
 * por data: um rerun publica atrasado, e a comparação por versão é a única que
 * não entrega um build velho. Prerelease sem o sufixo (preview) fica de fora.
 */
export function pickNightlyRelease(releases: GhRelease[]): GhRelease | null {
  let best: GhRelease | null = null;
  for (const release of releases) {
    if (release.draft || !release.prerelease) continue;
    if (!nightlyVersion(release.tag_name)) continue;
    if (!best || compareSemver(release.tag_name, best.tag_name) > 0) best = release;
  }
  return best;
}

export function parseDigest(raw: string | null | undefined): string | undefined {
  if (!raw) return undefined;
  const trimmed = raw.trim();
  const prefixed = trimmed.match(/^sha-?256:([0-9a-f]{64})$/i);
  if (prefixed) return prefixed[1].toLowerCase();
  if (/^[0-9a-f]{64}$/i.test(trimmed)) return trimmed.toLowerCase();
  return undefined;
}

export function parseSha256File(body: string, assetName: string): string | undefined {
  for (const rawLine of body.split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line || line.startsWith("#")) continue;
    const direct = parseDigest(line);
    if (direct) return direct;
    const gnu = line.match(/^([0-9a-f]{64})\s+\*?(\S+)$/i);
    if (gnu && gnu[2].endsWith(assetName)) return gnu[1].toLowerCase();
    const bsd = line.match(/^SHA256\s+\((.+)\)\s+=\s+([0-9a-f]{64})$/i);
    if (bsd && bsd[1].endsWith(assetName)) return bsd[2].toLowerCase();
  }
  return undefined;
}

export function sha256Hex(data: Uint8Array): string {
  return createHash("sha256").update(data).digest("hex");
}

export function checksumMatches(data: Uint8Array, expectedHex: string): boolean {
  return sha256Hex(data) === expectedHex.toLowerCase();
}

export function isTranslocated(path: string): boolean {
  return path.includes("/AppTranslocation/");
}

export function selectAsset(release: GhRelease, triple: Triple): GhAsset | undefined {
  const ext = triple === TRIPLE_MAC ? ".dmg" : triple === TRIPLE_LINUX ? ".tar.xz" : ".exe";
  const matches = release.assets.filter(
    (asset) => asset.name.includes(triple) && asset.name.toLowerCase().endsWith(ext),
  );
  // A ponte do rename publica o nome antigo (`TsuroPDF-…`) ao lado do novo, e o
  // upload segue a ordem do glob: o antigo vem primeiro. Este instalador é a
  // versão nova, então prefere o nome novo; só cai no antigo se não houver.
  return matches.find((asset) => asset.name.startsWith("TsuruPDF-")) ?? matches[0];
}

export function checksumSidecar(release: GhRelease, assetName: string): GhAsset | undefined {
  const exact = `${assetName}.sha256`;
  return release.assets.find(
    (asset) =>
      asset.name === exact ||
      /^sha256sums(\.txt)?$/i.test(asset.name) ||
      asset.name === "SHA256SUMS",
  );
}

export function noReleaseError(os: "macos" | "windows" | "linux" = "macos"): PlanError {
  const build =
    os === "linux"
      ? "No Linux, depois do clone: cargo build --release -p tsuro && ./scripts/bundle-linux.sh (precisa de xz-utils e python3-pil)"
      : os === "windows"
        ? "No Windows, depois do clone: cargo build --release -p tsuro && powershell -File scripts/bundle-windows.ps1"
        : "No Mac, depois do clone: cargo build --release -p tsuro && ./scripts/bundle-macos.sh";
  return {
    code: "no-release",
    message: [
      "Ainda não há GitHub Release para este sistema.",
      `git clone ${CLONE_URL}`,
      build,
      `Acompanhe: ${TRACKING_ISSUE}`,
    ].join("\n"),
  };
}

export function noNightlyError(): PlanError {
  return {
    code: "no-nightly",
    message: [
      "O canal nightly ainda não publicou um build.",
      "Ele sai a cada ~6 h quando há commit novo na main: https://github.com/claudiumio/tsuro-pdf/releases",
      "Para a versão estável: bun run install:tsuro -- --install",
    ].join("\n"),
  };
}

export function planFromRelease(
  release: GhRelease | null,
  host: Host,
): { plan: InstallPlan } | { error: PlanError } {
  if (!host.ok) {
    return { error: hostError(host) };
  }
  if (!release || !release.tag_name) {
    return { error: noReleaseError(host.os) };
  }
  const asset = selectAsset(release, host.triple);
  if (!asset) {
    if (host.os === "windows") {
      return {
        error: {
          code: "windows-unpublished",
          message: `Ainda não há instalador Windows nesta release (${release.tag_name}). O NSIS ainda não foi publicado.`,
        },
      };
    }
    return {
      error: {
        code: "missing-asset",
        message: `A release ${release.tag_name} não tem artefato para ${host.triple}.\n${noReleaseError(host.os).message}`,
      },
    };
  }
  const sidecar = checksumSidecar(release, asset.name);
  const digest = parseDigest(asset.digest);
  const steps =
    host.os === "macos"
      ? [
          "hdiutil attach -nobrowse -readonly <dmg>",
          `ditto <TsuruPDF.app> ${MAC_APP_DEST}`,
          "hdiutil detach <mount>",
        ]
      : host.os === "linux"
        ? [
            `tar -xJf <tarball> -C <data-dir>/${LINUX_APP_DEST}`,
            `<data-dir>/${LINUX_APP_DEST}/TsuruPDF-<versão>/TsuruPDF`,
          ]
        : [
            // NSIS CurrentUser: /S silencioso. /D= só quando o template fixar a pasta.
            "<setup.exe> /S",
          ];
  return {
    plan: {
      tag: release.tag_name,
      triple: host.triple,
      os: host.os,
      assetName: asset.name,
      url: asset.browser_download_url,
      digest,
      checksumUrl: digest ? undefined : sidecar?.browser_download_url,
      steps,
    },
  };
}

export function versionFromInfoPlist(xml: string): string | null {
  const match = xml.match(
    /<key>CFBundleShortVersionString<\/key>\s*<string>([^<]+)<\/string>/,
  );
  return match?.[1]?.trim() ?? null;
}

/** Lê `DisplayVersion` da saída de `reg query <WIN_UNINSTALL_KEY>`. */
export function versionFromRegQuery(stdout: string): string | null {
  for (const line of stdout.split(/\r?\n/)) {
    const match = line.match(/^\s*DisplayVersion\s+REG_(?:EXPAND_)?SZ\s+(\S+)\s*$/i);
    if (match?.[1]) return match[1].trim();
  }
  return null;
}

/** Versão do `tsurupdf.desktop` instalado (a linha `X-TsuruPDF-Version`, se houver). */
export function versionFromDesktopEntry(body: string): string | null {
  const match = body.match(/^X-TsuruPDF-Version\s*=\s*(\S+)\s*$/m);
  return match?.[1]?.trim() ?? null;
}

/**
 * `reg query` sai 1 tanto para chave inexistente quanto para falha de leitura, com mensagem
 * localizada. A listagem do pai resolve a dúvida pelo nome da subchave, que não é traduzido.
 */
export function listsSubkey(stdout: string, key: string): boolean {
  const wanted = key.trim().toLowerCase();
  return stdout.split(/\r?\n/).some((line) => line.trim().toLowerCase() === wanted);
}
