# Frente 5 — custo e risco de reescrever o TsuruPDF em Tauri 2 + React

Origem: CLA-106 (swarm "migrar para Tauri 2 + React?"). Medido no checkout `main` `f928220`, 17/12/2026.
Esta frente não muda código de produto. Toda linha de código abaixo foi contada em `crates/tsuro/src` e `crates/tsuro/src/ui` neste checkout; nenhuma foi estimada "de cabeça".

## 0. O que já existe de fato (não é opinião)

| Fato | Medida | Como |
|---|---|---|
| Tamanho do crate `tsuro` | **50.201 linhas** em 29 arquivos `.rs` + 7 arquivos em `src/ui/` | `wc -l` |
| Linhas de código (sem `mod tests`) | **28.516** | corte em `^mod tests` por arquivo |
| Linhas de teste | **23.159** | idem |
| Funções `#[test]` | **761** | `#[test]` por arquivo (session 403, view 56, engine 42, ui 41 …) |
| Mensagens do enum `Message` | **149 variantes** | `pub enum Message` em `session.rs` |
| Corpo de `Session::route` | **2.132 linhas**, 175 ocorrências de `Message::` | maior função do crate |
| Referências a `iced::` no código de produção | **167** | contagem por arquivo |
| Strings de interface | **324 chamadas `lang.pick(pt, en)`** | `rg -c 'lang.pick\('` |
| Ícones Ori | **127 SVGs** em `crates/tsuro/assets/icons/ori/` | `ls | wc -l` |

Contexto histórico que pesa na conta: a árvore Tauri/React/PDF.js **já existiu** neste repositório e foi removida em `5aa8f3c` — `chore(repo)!: remove a árvore legada Tauri/React e rascunhos mortos (CLA-35) (#276)`, 09/12/2026. O commit diz que ela "nunca foi o que se empacotava como TsuruPDF". Ou seja: a pergunta da frente 5 não é "escrever Tauri do zero", é **re-escritar por cima de uma tentativa que foi abandonada, agora com 28 mil linhas de produto que não existiam naquela árvore**.

Ritmo atual do produto, para dimensionar qualquer estimativa: **23 PRs mergeadas em 6,2 dias** (09/12 01:54 → 15/12 10:06), **+8.734 / −799 linhas** só em `crates/tsuro/src`, com `session.rs` recebendo 4.212 linhas e `view.rs` 2.144 nesse intervalo.

---

## 1. Mapa módulo a módulo

Legenda da coluna "destino":
- **Rust fica** — vira comando Tauri (`#[tauri::command]`) ou plugin, sem reescrita de lógica.
- **Reescreve** — a lógica sobrevive, o código não; o esforço é portar comportamento com equivalentes JS.
- **Nasce novo** — não existe equivalente no iced hoje; é escopo novo, não tradução.

Esforço em **pessoa-dia (pd) de um dev sênior**, sem contar QA manual nem revisão. **Tudo nesta coluna é estimativa**, com o raciocínio na seção 1.1.

| Módulo | linhas (src/teste) | iced refs | Testes | Destino | Estimativa |
|---|---:|---:|---:|---|---:|
| `session.rs` (estado + `route`) | 11.044 / 13.781 | 22 | 403 | **Reescreve** | 45–70 |
| `view.rs` (chrome inteiro) | 7.178 / 2.025 | 38 | 56 | **Reescreve** | 50–75 |
| `kiri.rs` (tokens + estilos) | 1.634 / 970 | 53 | 35 | **Reescreve** (tokens migram) | 10–16 |
| `ui/` (button, field, menu, segmented, tooltip) | 1.401 / 792 | 32 | 41 | **Reescreve** | 8–12 |
| `engine.rs` (worker Pdfium) | 1.405 / 1.280 | 0 | 42 | **Rust fica** | 2–3 |
| `recovery.rs` (diário + lock) | 712 / 570 | 0 | 25 | **Rust fica** | 2–3 |
| `update.rs` (updater/DMG/NSIS) | 724 / 484 | 0 | 18 | **Rust fica** *ou* vira plugin | 3–6 |
| `copy.rs` (texto de seleção) | 583 / 361 | 0 | 17 | **Rust fica** (JS só pinta) | 4–8 (JS da seleção) |
| `print.rs` (monta PDF de impressão) | 492 / 331 | 0 | 13 | **Rust fica** | 3–4 |
| `positions.rs` (retomada por conteúdo) | 360 / 452 | 0 | 14 | **Rust fica** | 0,5 |
| `browse.rs` (Início, recentes, fs) | 333 / 213 | 1 | 13 | **Reescreve** | 4–6 |
| `search.rs` (busca + highlights) | 325 / 461 | 0 | 23 | **Rust fica** | 3–4 (JS de highlight) |
| `page.rs` (tipos públicos) | 325 / 35 | 0 | 1 | **Rust fica** | 1–2 (bridge de tipos) |
| `bookmarks.rs` | 257 / 459 | 0 | 13 | **Rust fica** | 0,5 |
| `prefs.rs` | 248 / 190 | 0 | 8 | **Rust fica** | 0,5 |
| `native_open.rs` (Apple Events) | 238 / 176 | 3 | 6 | **Reescreve em Rust** (obrigatório no Tauri) | 1–2 |
| `labels.rs` (`/PageLabels`) | 163 / 125 | 0 | 10 | **Rust fica** | 0,5 |
| `macos_menu.rs` | 423 / 0 | 2 | 0 | **Nasce novo** (re-fazer em Tauri) | 2–4 |
| `macos_window.rs` | 136 / 0 | 0 | 0 | **Nasce novo / revisão total** | 1–3 |
| `io_atomic.rs` | 77 / 83 | 0 | 3 | **Rust fica** | 0,5 |
| `spool.rs` (fronteira `printers`) | 76 / 15 | 0 | 1 | **Rust fica** | 0,5 |
| `fit.rs` (medição de texto) | 99 / 101 | 0 | 9 | **Reescreve** (vira medição de DOM) | 2–4 |
| `font.rs` | 55 / 204 | 3 | 6 | **Reescreve** (CSS `@font-face`) | 0,5 |
| `main.rs` | 67 / 0 | 12 | 0 | **Nasce novo** (bootstrap Tauri) | 1–2 |
| `content.rs`, `i18n.rs`, `legacy.rs`, `lib.rs` | 161 / 51 | 1 | 4 | **Rust fica** | 0,5 |

**Total das estimativas: 148–246 pd.** Média ≈ 197 pd. Premissas explícitas na seção 1.1.

Fora do crate e frequentemente esquecido na conta:

| Peça | linhas | Situação |
|---|---:|---|
| `scripts/verify-toolbar.ts` + `docs/design/04-bancada-visual.md` | ~900 + doc | bancada de prova visual por pixel (Windows: `user32`/GDI via `bun:ffi`). Re-basear para webview é trabalho novo |
| `.github/workflows/*` (pr, review, nightly, release) | 4 workflows | cada um referencia `cargo test -p tsuro`, DMG, NSIS, `SHA256SUMS`. Reescrever o pipeline |
| `scripts/bundle-macos.sh`, `bundle-windows.ps1`, `install-tsuro.ts`, `nightly-release.ts`, `publish-nightly.sh` | — | trocam de assinatura em Tauri (bundle `identifier`, `.app`, NSIS do Tauri) |

### 1.1 De onde vem cada estimativa (raciocínio, não chute)

A base é uma razão de **port de UI medida neste próprio repositório**, não uma média de mercado:

- 23 PRs em 6,2 dias moveram **9.533 linhas** em `crates/tsuro/src` (soma add+del), das quais 4.212 em `session.rs` e 2.144 em `view.rs`. São feature/fix incrementais com testes, dentro de uma arquitetura que já existe e que o dev conhece: **~1.540 linhas alteradas/dia**, misturando adição e refatoração.
- Reescrever é mais caro por linha que incrementar: o comportamento tem de ser redescoberto (2.132 linhas de `route` concentram regras de foco, história, abas, recuperação, impressão e atualização), e os **23.159 linhas de teste** não são portáveis — seriam re-escritas em JS (Playwright/Vitest) ou descartadas.
- Adotei para o port **30–45 linhas de UI convertidas por pd** de um dev sênior (Rust/iced → TS/React com revisão e teste), e **60–90 linhas por pd** para o port de estado (lógica pura, mais mecânica).
- `session.rs`/`view.rs`/`kiri.rs`/`ui/` = **21.257 linhas de origem** portadas a 30–70 linhas/pd → 40–75 pd por bloco grande, respeitando que `view.rs` é o mais caro (170 funções, layout medido por número) e `session.rs` o mais arriscado (estado).
- Módulos "Rust fica" ficam com 0,5–3 pd cada: é só embrulhar em `#[tauri::command]` e serializar. A exceção é `update.rs` (ver risco 3).
- Não incluí: empacotamento/assinatura notarizada do zero (3–8 pd), tradução da bancada visual (2–4 pd), review externo, nem o custo de manter duas árvores durante a migração.

Se o time for outro (não o autor do código atual), as estimativas sobem: o conhecimento de "por que a pílula do pager cai no eixo com folga de fração de pixel" não está escrito em lugar nenhum além do código e dos testes.

---

## 2. O que realmente não existe no iced hoje (nasce novo, não é tradução)

1. **Árvore de acessibilidade.** `docs/design/01-fundacao-visual.md:156` registra: "VoiceOver | iced não expõe árvore de acessibilidade | pendência separada; não prometer". O `Cargo.lock` **não contém nenhum crate `accesskit`** — leitores de tela não veem nada do app hoje. Com webview, a árvore de a11y existe por padrão, mas só se o markup for semântico: cada um dos **11 overlays** (`print_layer`, `note_layer`, `selection_bar_layer`, `recovery_layer`, `position_layer`, `save_warning_layer`, `about_layer`, `settings_layer`, `close_prompt_layer`, `palette_layer`, `overflow_layer`) precisa de foco preso, `Esc`, `aria-modal` e ordem de tab. Isso é escopo novo, e é a maior **vitória potencial** da migração.
2. **Diálogo/superfície de impressão nativa.** Hoje o caminho é: `print.rs` monta o PDF com `pdf-writer`, `spool.rs::spool_pdf` empurra para o crate `printers`, e há um fallback `write_and_open_print_pdf` que abre o visualizador do sistema (`print.rs:366`). Não há `NSPrintOperation` nem `window.print()`. No Tauri, `window.print()` na webview dá o diálogo do sistema com prévia — mas **só do conteúdo DOM**, não do PDF rasterizado com as mesmas opções (intervalo, cópias, orientação, `PrintMarks`) que a prévia do `print_layer` desenha. Qualquer um dos dois caminhos exige reconciliar duas verdades de impressão.
3. **Atalhos com a barra de menu do macOS.** `macos_menu.rs` tem **24 linhas de item** com `label: (&'static str, &'static str)` → `Message`. No Tauri isso vira `Menu` do crate `tauri` (`PredefinedMenuItem` + `accelerator`), o que é melhor — mas a tabela, os aceleradores e a ligação com `Session::update` são refeitos. `keyboard_message` (`session.rs:7724–7883`, ~160 linhas, 55 braços `Named::`) precisa ser reconciliado com os `accelerator` do menu, senão tecla e menu disparam duas vezes (ver risco 2).
4. **Arrasto da janela com barra unificada.** `macos_window.rs` desliga `mouseDownCanMoveWindow` no AppKit porque a view do winit cobre a janela inteira e não é opaca. No Tauri quem manda é o WRY: existe `data-tauri-drag-region`, e a interação com `fullsize_content_view` + semáforos precisará ser re-medida (1–3 pd, mas é risco de "cara de app errado", não de bug).

---

## 3. Os três maiores riscos de regressão

### Risco 1 — a nitidez da folha (o conserto do #303) some e ninguém percebe até o Claudio abrir o PDF

Estado atual medido: o bitmap da página é rasterizado a `zoom × DPR` e desenhado com amostragem **nearest** exatamente quando `surface scale == device scale` (`view.rs:6344–6358`, `page_filter`/`page_filter_for`), com teste que falha se o DPR sair da conta (`page_filter_snaps_at_the_scale_the_sheet_is_rendered`). O commit `f928220` (`#303`) existe porque a versão bilinear mostrava "glyph edges doubled" e texto borrado a 100% e abaixo — o app FICOU borrado por tempo suficiente para virar issue.

Por que isso é mais caro em webview, não menos: `<canvas>` escala o bitmap com `imageSmoothingEnabled` (o default é `true`, ou seja, bilinear) e ainda aplica `devicePixelRatio` por cima. Reproduzir o `#303` exige `width/height` do canvas em px físicos, `style.width/height` em px CSS e `imageSmoothingEnabled = false` **condicionado** à escala bater — a mesma bifurcação de duas linhas no Rust vira três propriedades de canvas que interagem com zoom, `transform: scale` e o compositor. E a **prova** disso é hoje a bancada `scripts/verify-toolbar.ts` (recorte de área cliente + `--diff` byte a byte + `--probe` de cor, Windows-only via `bun:ffi`). Para webview a prova tem de virar capture de DevTools ou Playwright — trabalho novo, e enquanto não existir, a nitidez vira "olha o print", o que a crew não faz.

### Risco 2 — dobra de foco/tecla: 149 mensagens, 4 superfícies de texto e duas fontes de atalho

O `route` de 2.132 linhas tem guardas explícitas de `event::Status` (`keyboard_message` só age em `Status::Ignored` **exceto** ⌘/Ctrl+Enter e F3, que valem antes da guarda de foco — `session.rs:7731–7740`). Em webview passam a existir três mundos de teclado: o do Rust (menu nativo do Tauri), o do DOM (inputs de página, busca, paleta, editor de post-it — `text_input` aparece 6 vezes em `view.rs`, e há `text_editor`) e os `accelerator` do menu. As regras do tipo "⌘P com campo focado ainda imprime" (`0072f4f`, `#288`) e "⌘/Ctrl+Enter salva o post-it antes da guarda de foco" são exatamente as que quebram quando duas camadas disputam a tecla. Cada uma das 149 variantes virando chamada IPC também muda a granularidade: hoje o `route` é síncrono e local; em IPC vira assíncrono, e mensagens que dependem de ordem (arrasto de post-it, `ModifiersChanged`, `HudWake` em até 1/s) podem chegar fora de ordem.

### Risco 3 — atualização, redistribuição e o "não parece app nativo"

`update.rs` (724 linhas, **47 `cfg(target_os)`**) é um updater caseiro completo: DMG montado com `hdiutil`, `.app` trocado por `rename` no mesmo volume, NSIS em `%LOCALAPPDATA%\TsuruPDF\update\` com helper PowerShell na saída, `SHA256SUMS`, canais estável/nightly, detecção de App Translocation. O plugin oficial do Tauri substitui parte disso, **mas não é drop-in**: a doc do plugin (`https://v2.tauri.app/plugin/updater/`) exige um artefato assinado (`createUpdaterArtifacts`) e um `latest.json` servido de algum lugar, e o build passa a ter de produzir e publicar esses artefatos. Isso toca `release.yml`, `nightly.yml`, `publish-nightly.sh` e `nightly-release.ts` — e o nightly é o canal que o Claudio usa. Junto disso, o peso visual: o chrome inteiro é medido por número (`fit::width_px`, `kiri::Metrics`, testes que exigem que a pílula caia no eixo da janela com folga de fração de pixel). Em webview, medição vem do layout do navegador; as garantias de "o desenho cai em X" deixam de ter teste, a não ser que se portem os 56 testes de `view.rs` para asserções de `getBoundingClientRect`. Some a isso a familiaridade: a janela deixa de ser desenhada pelo iced e passa a ser um WebView — o que o próprio pedido do Claudio chama de "melhorar o visual" é justamente onde o app pode deixar de parecer nativo.

---

## 4. O que já se sabe que é caro (e por que a conta não fecha fácil)

| Item | O que custa | Evidência |
|---|---|---|
| Testes | **23.159 linhas / 761 testes**; 42 testes abrem uma fixture PDF de verdade; `session::bench::layout_ready` monta um `Ready` real a partir de `guia-folio.pdf`. Nenhum é portado de graça | contagem por arquivo |
| Estado | `Ready` tem **33 campos públicos**, `session.rs` tem **41 blocos `impl`** e 368 funções; nada é `serde` (só 2 menções a serde, para prefs). Serializar esse estado para o front é desenho de bridge novo | `awk` na struct, `impl` |
| Cache e orçamento de memória | `NEIGHBOR_CACHE_BUDGET` 64 MiB, `VISIBLE_SURFACE_BUDGET` 32 MiB, `TABS_SURFACE_BUDGET` 192 MiB, `enforce_budget` com 415 linhas. Em webview as superfícies passam a viver **duas vezes** (byte RGBA no Rust + textura no compositor) até o GC | `session.rs:74–90`, `enforce_budget` |
| Superfície de tradução | **324** strings `lang.pick` — cada uma vira par de chaves i18n em JS, ou o Rust passa a devolver a string pronta (mais IPC por frame) | `rg -c 'lang.pick\('` |
| Ícones | 127 SVGs Ori, alguns com cor fixa (o `kiri.rs` avisa: "nunca aplique `svg::Style { color }`") — a regra de cor tem de ser re-expressa em CSS | `kiri.rs` |
| Geometria medida | `view.rs` tem 170 funções de nível superior e os 56 testes são majoritariamente asserções de layout numérico. As funções de layout são longas: `doc_cell` 295 linhas, `settings_groups` 310, `topbar` 217, `status_bar` 131 — cada uma com números de padding/largura amarrados aos tokens do `kiri`, não a CSS. É a parte que mais se perde numa migração | `view.rs`, testes |
| Impressão | Duas rotas (`spool_pdf` e `write_and_open_print_pdf`) + prévia desenhada no app com as mesmas opções de `PrintMarks`. Unificar com `window.print()` é reconciliação de comportamento, não tradução | `print.rs`, `session.rs:5656,5741` |
| Updater | 47 gates de SO + 4 workflows + 3 scripts de release para trocar | seção 3, risco 3 |
| Bancada visual | 900 linhas de `bun:ffi`/GDI para provar UI por número; webview pede instrumento novo | `scripts/verify-toolbar.ts` |

Contrapeso honesto, para o veredito não ser só assustador: **~9.000 linhas (engine, pdfium worker, pré-processamento de JPEG em tiles, recuperação, posições por conteúdo, busca, montagem de PDF de impressão, updater de arquivos) sobrevivem intactas** — o Tauri só precisa chamá-las. O custo não está no motor de PDF; está no chrome e no estado de interação, que são 21 mil linhas.

---

## 5. A pergunta que o veredito precisa responder, por caminho

**Caminho A — migrar para Tauri 2 + React**
> Se o objetivo declarado é "melhorar o visual": qual é a mudança visual **concreta e nomeável** que o React entrega e o iced não entrega hoje — e ela vale ~150–250 pd mais a reescrita do pipeline de release e da bancada, com risco alto nos itens 1–3 da seção 3?

**Caminho B — ficar no iced e investir o mesmo orçamento no visual**
> Se o problema é aparência/polimento, o mesmo orçamento aplicado a `kiri.rs`/`view.rs`/`ui/` (21 mil linhas já testadas por número) entrega mais tela polida que a migração, **sem** perder nitidez, teclado e updater? O que o iced comprovadamente não faz (a a11y é o único item forte) e quanto tempo de React realmente resolve isso?

**Caminho C — híbrido (só superfícies onde React ganha)**
> Existe um subconjunto — por exemplo, a tela de configurações (`settings_layer` 30 + `settings_groups` 310 + `settings_column` 43 + `settings_row` 52 linhas, cobertas por testes de layout numérico) ou o diálogo de impressão (`print_layer` 16 + `print_controls` 268 linhas) — que justifique embutir uma webview ao lado do iced, e o custo de manter **duas** pilhas de UI é menor que o de manter uma só em cada caminho acima?

**Caminho D — adiar com gatilho**
> Qual evento torna a migração obrigatória (por exemplo: a11y entrar no mission gate, ou o iced travar alguma mudança visual pedida), e quanto custa esperar — em dívida de arquitetura — versus reescrever agora com o produto em movimento de 23 PRs/6 dias?

---

## 6. Estimativa final, marcada como estimativa

**148–246 pd** (≈ 7–12 meses de um dev sênior a 20 pd/mês) para paridade funcional, **sem** o pipeline de release nem a bancada visual, e **sem** a a11y de verdade nos 11 overlays. O intervalo é largo de propósito: a ponta baixa assume que o estado migra quase mecânico (não migra — 149 mensagens com ordem e foco); a ponta alta assume que os testes de layout de `view.rs` são re-feitos em vez de descartados.

A pergunta que fecha a frente: **se o custo é da ordem de 200 pd e o ganho declarado é "visual", o veredito precisa nomear a tela específica que fica melhor em React — e, se ela não existir, o orçamento equivalente gasto dentro do iced já testado resolve o mesmo pedido com risco de regressão muito menor.**
