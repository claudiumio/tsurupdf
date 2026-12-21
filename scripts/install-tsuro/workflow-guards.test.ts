// Guardas de ref dos workflows: o token de assinatura da SignPath e a criação
// de release não podem ser alcançados por `workflow_dispatch` de uma branch
// arbitrária, porque os jobs fazem checkout do ref disparado e rodam o script
// dele com os segredos do repositório. Teste de texto porque `actionlint`
// valida sintaxe, não a condição.
import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const repo = join(dirname(fileURLToPath(import.meta.url)), "../..");
// CRLF no Windows: o checkout do runner converte e os cortes por linha abaixo
// têm de achar `\n  publish:\n` também lá.
const read = (name: string) =>
  readFileSync(join(repo, ".github/workflows", name), "utf8").replace(/\r\n/g, "\n");

type Expr = { op: "and" | "or"; left: Expr; right: Expr } | { op: "atom"; text: string };

/** Expressão do Actions: `&&` liga mais forte que `||`, e parênteses mandam. */
function parseExpr(text: string): Expr {
  const list = (text.match(/\(|\)|&&|\|\||[^()&|]+/g) ?? [])
    .map((token) => token.trim())
    .filter(Boolean);
  let at = 0;
  const peek = () => list[at];
  const parseOr = (): Expr => {
    let node = parseAnd();
    while (peek() === "||") {
      at += 1;
      node = { op: "or", left: node, right: parseAnd() };
    }
    return node;
  };
  const parseAnd = (): Expr => {
    let node = parsePrimary();
    while (peek() === "&&") {
      at += 1;
      node = { op: "and", left: node, right: parsePrimary() };
    }
    return node;
  };
  const parsePrimary = (): Expr => {
    if (peek() === "(") {
      at += 1;
      const node = parseOr();
      if (peek() === ")") at += 1;
      return node;
    }
    return { op: "atom", text: list[at++] ?? "" };
  };
  return parseOr();
}

function collectAtoms(expr: Expr, out: Set<string>): void {
  if (expr.op === "atom") out.add(expr.text);
  else {
    collectAtoms(expr.left, out);
    collectAtoms(expr.right, out);
  }
}

/** Avalia o ramo; átomo sem valor (cláusula de ref) vale `false`. */
function evaluate(expr: Expr, values: Map<string, boolean>): boolean {
  if (expr.op === "atom") return values.get(expr.text) ?? false;
  return expr.op === "and"
    ? evaluate(expr.left, values) && evaluate(expr.right, values)
    : evaluate(expr.left, values) || evaluate(expr.right, values);
}

const REF_CLAUSE = /^github\.(ref|ref_type) == '[^']+'$/;

/**
 * A expressão **implica** ref confiável? Com todos os átomos de ref em `false`
 * (ref não autorizado) ela tem de dar `false` para toda combinação dos demais.
 * Reprova `A || ref` (A sozinho abre o job), `(ref || true)`, `A || B && ref` e
 * a cláusula trocada por `true` — formas que mantêm o texto da guarda e abrem
 * a publicação.
 */
function impliesTrustedRef(expr: string): boolean {
  const body = expr.slice(expr.indexOf("${{") + 3, expr.lastIndexOf("}}")).trim();
  const ast = parseExpr(body);
  const atoms = new Set<string>();
  collectAtoms(ast, atoms);
  const others = [...atoms].filter((atom) => !REF_CLAUSE.test(atom));
  if (others.length > 10) return false;
  for (let mask = 0; mask < 1 << others.length; mask += 1) {
    const values = new Map<string, boolean>();
    others.forEach((atom, index) => values.set(atom, (mask & (1 << index)) !== 0));
    if (evaluate(ast, values)) return false;
  }
  return true;
}

const asExpression = (condition: string) =>
  condition.startsWith("${{") ? condition : `\${{ ${condition} }}`;

/** A condição `if:` do job nomeado, pronta para `impliesTrustedRef`. */
function jobCondition(workflow: string, name: string): string {
  const line = job(workflow, name)
    .split("\n")
    .find((l) => l.trim().startsWith("if:"));
  expect(line).toBeDefined();
  return asExpression(line!.trim().slice("if:".length).trim());
}

/** A expressão do `env.SIGNPATH` que decide se o passo de assinatura roda. */
function signPathExpr(workflow: string): string {
  const line = workflow
    .split("\n")
    .find((l) => l.trim().startsWith("SIGNPATH:"));
  expect(line).toBeDefined();
  return line!;
}

/** O bloco do job nomeado, até o próximo job de mesmo nível. */
function job(workflow: string, name: string): string {
  const start = workflow.indexOf(`\n  ${name}:\n`);
  expect(start).toBeGreaterThan(-1);
  const rest = workflow.slice(start + 1);
  const next = rest.slice(1).search(/\n {2}[a-z][a-z0-9-]*:\n/);
  return next === -1 ? rest : rest.slice(0, next + 1);
}

describe("guardas de ref do nightly", () => {
  const nightly = read("nightly.yml");

  test("a assinatura só rode em ref confiável, nunca em PR nem em dispatch de branch", () => {
    const expr = signPathExpr(nightly);
    expect(expr).toContain("github.event_name != 'pull_request'");
    expect(impliesTrustedRef(expr)).toBe(true);
    // O caso que o teste tem de morder: trocar a conjunção por disjunção (a
    // guarda deixa de barrar ref arbitrário) e tornar a guarda sempre
    // verdadeira. Nenhum dos dois pode passar por engano.
    expect(impliesTrustedRef(expr.replace("&& github.ref", "|| github.ref"))).toBe(false);
    expect(impliesTrustedRef(expr.replace("github.ref == 'refs/heads/main'", "true"))).toBe(false);
  });

  test("o publish, que escreve tag e release, só roda na main", () => {
    const cond = jobCondition(nightly, "publish");
    expect(cond).toContain("needs.plan.outputs.run == 'true'");
    expect(impliesTrustedRef(cond)).toBe(true);
    // `run == 'true' || dry_run == 'false' && ref == main`: a disjunção repõe
    // a abertura do job de escrita — qualquer ref publica com `run == 'true'`.
    expect(impliesTrustedRef(cond.replace("&& needs.plan", "|| needs.plan"))).toBe(false);
    // Guarda sempre verdadeira no lugar da cláusula de ref.
    expect(impliesTrustedRef(cond.replace("github.ref == 'refs/heads/main'", "true"))).toBe(false);
    expect(
      impliesTrustedRef(cond.replace("github.ref == 'refs/heads/main'", "(github.ref == 'refs/heads/main' || true)")),
    ).toBe(false);
  });
});

describe("guardas de ref da release", () => {
  const release = read("release.yml");

  test("a assinatura só rode em main ou tag", () => {
    const expr = signPathExpr(release);
    expect(impliesTrustedRef(expr)).toBe(true);
    // Conjunção trocada por disjunção e guarda sempre verdadeira: as duas
    // mutações têm de reprovar.
    expect(impliesTrustedRef(expr.replace("&& secrets", "|| secrets"))).toBe(false);
    expect(
      impliesTrustedRef(
        expr.replace("(github.ref == 'refs/heads/main' || github.ref_type == 'tag')", "true"),
      ),
    ).toBe(false);
  });

  test("o publish, que escreve tag e release, só roda na main ou em tag", () => {
    const cond = jobCondition(release, "publish");
    expect(impliesTrustedRef(cond)).toBe(true);
    expect(impliesTrustedRef(cond.replace("&& (github.ref", "|| (github.ref"))).toBe(false);
    expect(
      impliesTrustedRef(
        cond.replace(
          "(github.ref == 'refs/heads/main' || github.ref_type == 'tag')",
          "(github.ref == 'refs/heads/main' || github.ref_type == 'tag' || true)",
        ),
      ),
    ).toBe(false);
    expect(
      impliesTrustedRef(
        cond.replace("(github.ref == 'refs/heads/main' || github.ref_type == 'tag')", "true"),
      ),
    ).toBe(false);
  });
});
