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

/** Divide `text` por `op`, ignorando o que está dentro de parênteses. */
function splitTopLevel(text: string, op: "&&" | "||"): string[] {
  const parts: string[] = [];
  let depth = 0;
  let start = 0;
  for (let i = 0; i < text.length; i += 1) {
    const ch = text[i];
    if (ch === "(") depth += 1;
    else if (ch === ")") depth -= 1;
    else if (depth === 0 && text.startsWith(op, i)) {
      parts.push(text.slice(start, i));
      i += op.length - 1;
      start = i + 1;
    }
  }
  parts.push(text.slice(start));
  return parts.map((part) => part.trim()).filter(Boolean);
}

/** Tira só os parênteses que envolvem a expressão inteira. */
function stripParens(text: string): string {
  let inner = text.trim();
  while (inner.startsWith("(") && inner.endsWith(")")) {
    let depth = 0;
    let closesBeforeTheEnd = false;
    for (let i = 0; i < inner.length - 1; i += 1) {
      if (inner[i] === "(") depth += 1;
      else if (inner[i] === ")") {
        depth -= 1;
        if (depth === 0) {
          closesBeforeTheEnd = true;
          break;
        }
      }
    }
    if (closesBeforeTheEnd) break;
    inner = inner.slice(1, -1).trim();
  }
  return inner;
}

const REF_CLAUSE = /^github\.(ref|ref_type) == '[^']+'$/;

/**
 * A expressão **exige** ref confiável? Não basta conter a cláusula: ela tem de
 * ser uma conjunção inteira — `A && ref == main` — e não `A || ref == main`
 * (que aceita qualquer ref quando A falha) nem `true` no lugar dela.
 */
function requiresTrustedRef(expr: string): boolean {
  const body = expr.slice(expr.indexOf("${{") + 3, expr.lastIndexOf("}}")).trim();
  return splitTopLevel(body, "&&").some((conjunct) => {
    const pieces = splitTopLevel(stripParens(conjunct), "||");
    return pieces.length > 0 && pieces.every((piece) => REF_CLAUSE.test(piece));
  });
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
    expect(requiresTrustedRef(expr)).toBe(true);
    // O caso que o teste tem de morder: trocar a conjunção por disjunção (a
    // guarda deixa de barrar ref arbitrário) e tornar a guarda sempre
    // verdadeira. Nenhum dos dois pode passar por engano.
    expect(requiresTrustedRef(expr.replace("&& github.ref", "|| github.ref"))).toBe(false);
    expect(requiresTrustedRef(expr.replace("github.ref == 'refs/heads/main'", "true"))).toBe(false);
  });

  test("o publish só escreve release a partir da main", () => {
    const publish = job(nightly, "publish");
    const condition = publish.split("\n").find((l) => l.trim().startsWith("if:"))!;
    expect(condition).toContain("github.ref == 'refs/heads/main'");
    expect(condition).toContain("needs.plan.outputs.run == 'true'");
  });
});

describe("guardas de ref da release", () => {
  const release = read("release.yml");

  test("a assinatura só rode em main ou tag", () => {
    const expr = signPathExpr(release);
    expect(requiresTrustedRef(expr)).toBe(true);
    // Conjunção trocada por disjunção e guarda sempre verdadeira: as duas
    // mutações têm de reprovar.
    expect(requiresTrustedRef(expr.replace("&& secrets", "|| secrets"))).toBe(false);
    expect(
      requiresTrustedRef(
        expr.replace("(github.ref == 'refs/heads/main' || github.ref_type == 'tag')", "true"),
      ),
    ).toBe(false);
  });

  test("o publish só escreve a partir da main ou de um tag", () => {
    expect(job(release, "publish")).toContain("github.ref_type == 'tag'");
  });
});
