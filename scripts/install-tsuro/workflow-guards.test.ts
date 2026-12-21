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
    expect(expr).toContain("github.ref == 'refs/heads/main'");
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
    expect(expr).toContain("github.ref == 'refs/heads/main'");
    expect(expr).toContain("github.ref_type == 'tag'");
  });

  test("o publish só escreve a partir da main ou de um tag", () => {
    expect(job(release, "publish")).toContain("github.ref_type == 'tag'");
  });
});
