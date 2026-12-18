// Worker de teste: roda um installLinux num processo próprio para o teste
// de concorrência exercitar processos reais (o lock é entre processos).
import { installLinux } from "../install-tsuro.ts";

const [tarball, assetName] = process.argv.slice(2);
if (!tarball || !assetName) {
  console.error("uso: install-worker.ts <tarball> <assetName>");
  process.exit(2);
}
try {
  await installLinux(tarball, assetName);
} catch (err) {
  console.error(err instanceof Error ? err.message : String(err));
  process.exit(1);
}
