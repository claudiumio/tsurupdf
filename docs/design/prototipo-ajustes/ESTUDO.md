# Ajustes do TsuruPDF — estudo

Data: 2026-12-22. Referência: *Appearance settings — Untitled UI* (Dribbble, Jordan Hughes). Protótipo em `docs/design/prototipo-ajustes/index.html`.

**Implementação:** a variante Foco está em produção em `crates/tsuro/src/view.rs`, `session.rs`, `kiri.rs`, `i18n.rs` e `prefs.rs`. Ver "O que foi para produção" no fim.

## Objetivo

Redesenhar o menu de Ajustes para acomodar mais opções de customização sem alongar a página, aproximando a hierarquia da referência: seção com título e descrição, cartão plano com divisores de largura total, tema em cartões de preview e aplicação imediata (sem rodapé "Concluído").

## O que veio da referência

| Referência | Decisão no protótipo |
|---|---|
| Cabeçalho de seção com título e descrição | Título 15/20 semibold (19/26 no Foco) + descrição 12/15 muted, no lugar do rótulo uppercase 11 px |
| Lista plana | Cartão `window-bg` com fio hairline e divisores de largura total; linhas de 32/44/56 como hoje |
| Tema em preview | Cartões Claro / Escuro / Sistema com selo de check no selecionado, no lugar do segmentado |
| Rodapé "Concluído" | Removido: tema, idioma, canal e switches aplicam na hora; fecha por X ou Esc |
| Busca no cabeçalho | Pílula 208×28 com ícone, limpar e estado vazio |

Idioma e Canal continuam como controles próprios; Idioma virou dropdown (abaixo).

## As quatro variantes

| # | Variante | Eixo | Quando faz sentido | Custo |
|---|---|---|---|---|
| 1 | Folio | Refino da espinha atual: rail 220 px + coluna única de 660 | Menor diff sobre `view.rs`; mantém âncoras de scroll e busca | Rail pesado para 6 seções curtas |
| 2 | Abas | Abas horizontais Geral / Sistema / Atualizações, sem rail | Mais fiel à referência; 3 páginas com conteúdo | Perde o rail; busca vira visão global; estado `tab` novo |
| 3 | Mosaico | Grade de cartões em 2 colunas, tudo visível | Tudo cabe numa tela; zero navegação | Pior quando crescer; menos parecido com a referência |
| 4 | **Foco** | **Master-detail: sidebar 244 px + uma seção por vez (máx. 620 px)** | **Escolhida para crescer: cada seção ganha espaço próprio para novas opções** | Estado `section` vira controle de render; busca global com salto |

### Foco (master-detail)

- Sidebar 244 px em `window-bg` com divisor hairline: título "Ajustes" 15 px, busca 100% e lista de seções com ícone; item ativo em `fill-3` + hairline interna.
- Conteúdo sobre `under-page`, X de fechar no topo direito, coluna de 620 px. Uma seção por vez, com título 19/26 e descrição 13/18.
- Trocar de seção não rola nem ancora: renderiza só a seção ativa. Somem `settings_anchor`, `settings_group_height` e as alturas fixas de grupo; o estado de seção passa a ser estado de render.
- Em janela estreita (< 760 px) a sidebar cai para 184 px.

### Busca global estilo Configurações do macOS

- Digitar lista resultados de todas as seções, agrupados por seção (ícone + nome + linhas com rótulo, dica e chevron); a sidebar fica sem item ativo.
- Clicar num resultado limpa a busca, abre a seção, foca o item correspondente na sidebar, rola a linha até o centro e acende o fundo em `accent-bg` por 900 ms.
- Sem resultados: estado vazio com "Limpar busca". Clicar numa seção na sidebar também limpa a busca.

## Movimento

Segue as regras de `emil-design-eng`:

- Abertura (e reabertura pela toolbar): título, busca e itens da sidebar entram com `rise` 230 ms em `cubic-bezier(0.23, 1, 0.32, 1)` e stagger de 36 ms.
- Troca de seção: só o conteúdo entra (230 ms, mesmo easing). Resultados de busca não animam por tecla.
- Menu do idioma: `translateY(-4px) scale(0.96)` → 1 em 160 ms, origem no canto superior direito; abre para cima se faltar espaço.
- `prefers-reduced-motion`: vira fade de 160 ms sem deslocamento; stagger zerado.
- Pressionáveis com `:active scale(0.97)` (0.98 no item de menu); hover só em `(hover: hover) and (pointer: fine)`; sem `transition: all`.

## Idioma: dropdown pronto para novas línguas

- `LANGS` (código, nome nativo, `htmlLang`) + dicionários `STR` com fallback por chave para inglês: uma língua nova são duas entradas; tradução parcial não quebra a tela.
- Trigger mostra o nome nativo e chevron que gira 180° ao abrir; menu ancorado à direita com check no selecionado.
- Teclado: setas, Home/End, letra inicial, Enter seleciona, Esc fecha só o menu e devolve o foco ao trigger, Tab fecha; clique fora fecha. As teclas 1–4 do seletor de variantes não disparam com o foco no dropdown.
- `document.documentElement.lang` vem do registro; palavras-chave de busca vivem em `kw` por idioma.
- `pt`, `en` e `es` estão completos no protótipo (o espanhol é tradução de exemplo, para provar o dropdown e o fallback).
- **Em produção:** `i18n::Lang::ALL` + `label()/code()/from_code()` tornaram o idioma data-driven; o seletor é um `pick_list` com os dois idiomas atuais. O espanhol do protótipo não entrou.

## Tokens

Mapeados de `Roles::for_theme`:

| Papel | Escuro | Claro |
|---|---|---|
| `window_bg` | #1E1E1E | #FFFFFF |
| `under_page` | #181818 | #EFEFED |
| `label` | #FFFFFF | #262626 |
| `label_2` | #9D9D9D | #666666 |
| `accent` | #4DB8B0 | #1F7D76 |
| `accent_bg` | #1E3331 | #DFF1EF |
| `fill_1` | #353535 | #E6E6E6 |
| `fill_3` | #292929 | #F2F2F2 |
| `hover` | #2A2A2A | #EEEEEE |
| `elevated` | #303030 | #FFFFFF |
| `green` | #3BDB63 | #34C759 |
| `red` / `red_ink` | #FF4747 / #FF8F8F | #FF383C / #C81E1E |

## Verificação

- Playwright (Chromium headless), console limpo: 61 checagens nas variantes Folio/Abas/Mosaico; 39 na Foco (busca global, salto com flash, animações, foco); 26 no dropdown de idioma (teclado, seleção, fallback, busca em espanhol).
- Prints nesta pasta: `shot-{folio,abas,mosaico}-{dark,light}.png` e `shot-foco-*.png` (escuro, claro, Leitura, busca, resultado com flash, dropdown em pt/en e espanhol).
- `demo-foco.mp4` (25 s): navegação gravada no protótipo.

## O que falta para promover

- **Foco + dropdown:** ~300–450 linhas em `view.rs`, `kiri.rs`, `session.rs` e `i18n`, mais testes e docs de design; cerca de um dia. Os cartões de preview do Tema, o selo de check, o limpar busca e as animações somam ~150–250 linhas se forem juntos.
- As descrições de seção são texto novo (não existem no app): 12 strings PT/EN no mínimo, 18 com o espanhol.
- A busca global exige um identificador estável por linha para rolar e destacar; hoje as linhas são posicionais.
- Não verificado: viewport real abaixo de 760 px nem o app compilado.

## Como abrir

`index.html` é autocontido (sem rede, sem servidor). Abra direto no navegador; `1`–`4` troca a variante, `←`/`→` percorre, `R` repete a entrada, e `?v=4` fixa a Foco na URL.

## O que foi para produção

- Layout Foco: sidebar 244 px com título, busca, seções com ícone e divisor; coluna ativa de até 620 px; X no topo direito; rodapé "Concluído" removido.
- Busca global agrupada por seção; clique limpa a query, abre a seção, rola até a linha e destaca em `accent_bg` por 25 ticks de 16 ms.
- Entrada animada por ticks de 16 ms (15 frames, ease-out cúbico, piso 0.15); sem ticks quando o painel está fechado.
- Idioma como dropdown `pick_list` (`pt`, `en`); canal de atualização como segmentado.
- Não portado: cartões de preview de Tema (segue segmentado Claro/Escuro/Sistema), espanhol, reduced-motion por SO.
