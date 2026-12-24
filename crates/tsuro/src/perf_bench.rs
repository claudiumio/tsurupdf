//! Bancada de desempenho do motor PDF (não roda no `cargo test` normal).
//!
//! Uso:
//! `cargo test -p tsuro --release perf_bench -- --ignored --nocapture --test-threads=1`
//!
//! Mede o caminho que o app percorre hoje: abrir (Pdfium), caixas de todas as
//! páginas, texto por página (o passo caro), render em escalas de leitura,
//! sequência de render como o contínuo pede, miniatura do Início, análise de
//! assinaturas (lopdf + CMS) e hash de conteúdo. Cada linha é um CSV leve,
//! fácil de colar no relatório.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::engine::PdfiumEngine;
use crate::page::{Bitmap, EngineError, PageEngine, PageNo, PageSurface, PixelRect, Scale};

fn fixtures() -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../public/samples");
    let mut out: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map(|entries| {
            entries
                .filter_map(|entry| {
                    let path = entry.ok()?.path();
                    (path.extension()? == "pdf").then_some(path)
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    // PDFs grandes de fora do repo (ex.: a spec do PDF) entram por env var,
    // separados por `;`, para não virar fixture nem pesar no CI.
    if let Some(extra) = std::env::var_os("TSURO_BENCH_EXTRA") {
        out.extend(
            std::env::split_paths(&extra)
                .filter(|path| path.extension().is_some_and(|ext| ext == "pdf")),
        );
    }
    out
}

#[derive(Clone, Copy)]
struct Stats {
    n: usize,
    mean: f64,
    p50: f64,
    p95: f64,
    max: f64,
}

fn stats(samples: &[Duration]) -> Stats {
    let mut ms: Vec<f64> = samples.iter().map(|d| d.as_secs_f64() * 1e3).collect();
    ms.sort_by(f64::total_cmp);
    let n = ms.len();
    let at = |q: f64| -> f64 {
        if n == 0 {
            return 0.0;
        }
        let idx = ((n as f64 - 1.0) * q).round() as usize;
        ms[idx.min(n - 1)]
    };
    Stats {
        n,
        mean: ms.iter().sum::<f64>() / n.max(1) as f64,
        p50: at(0.50),
        p95: at(0.95),
        max: at(1.0),
    }
}

fn line(fixture: &str, op: &str, s: Stats) {
    println!(
        "bench,{fixture},{op},n={},mean_ms={:.3},p50_ms={:.3},p95_ms={:.3},max_ms={:.3}",
        s.n, s.mean, s.p50, s.p95, s.max
    );
}

fn line_extra(fixture: &str, op: &str, s: Stats, extra: &str) {
    println!(
        "bench,{fixture},{op},n={},mean_ms={:.3},p50_ms={:.3},p95_ms={:.3},max_ms={:.3},{extra}",
        s.n, s.mean, s.p50, s.p95, s.max
    );
}

fn open_engine(bytes: &[u8]) -> Option<PdfiumEngine> {
    PdfiumEngine::open(Arc::from(bytes)).ok()
}

fn bench_open(name: &str, bytes: &[u8]) {
    let mut samples = Vec::new();
    for _ in 0..7 {
        let start = Instant::now();
        let engine = open_engine(bytes);
        samples.push(start.elapsed());
        if let Some(engine) = engine {
            engine.close();
        }
    }
    line(name, "open_bytes", stats(&samples));
}

fn bench_media_boxes(name: &str, engine: &PdfiumEngine) {
    let mut samples = Vec::new();
    for _ in 0..7 {
        let start = Instant::now();
        let _ = engine.media_boxes().expect("caixas");
        samples.push(start.elapsed());
    }
    line(name, "media_boxes_all", stats(&samples));
}

/// Amostra até `cap` páginas, igualmente espaçadas, para o custo por página
/// não explodir em documentos de mil páginas.
fn sampled_pages(total: u32, cap: u32) -> Vec<PageNo> {
    if total == 0 {
        return Vec::new();
    }
    let n = total.min(cap);
    (0..n)
        .map(|i| {
            let idx = (u64::from(i) * u64::from(total - 1) / u64::from(n.max(1) - 1).max(1)) as u32;
            PageNo::from_index(idx.min(total - 1))
        })
        .collect()
}

fn bench_text(name: &str, engine: &PdfiumEngine) -> Vec<crate::page::TextLayer> {
    let pages = sampled_pages(engine.page_count(), 40);
    let mut samples = Vec::new();
    let mut layers = Vec::new();
    let mut glyphs = 0usize;
    let mut bytes = 0usize;
    for page in pages {
        let start = Instant::now();
        let result = engine.page_data(page);
        samples.push(start.elapsed());
        if let Ok(data) = result {
            let layer = data.text;
            glyphs += layer.glyphs.len();
            bytes += layer.plain.len();
            layers.push(layer);
        }
    }
    line_extra(
        name,
        "page_data_text",
        stats(&samples),
        &format!("pages={} glyphs={glyphs} text_bytes={bytes}", samples.len()),
    );
    layers
}

fn bench_search(name: &str, layers: &[crate::page::TextLayer]) {
    let pages: Vec<Option<crate::page::TextLayer>> = layers.iter().cloned().map(Some).collect();
    let start = Instant::now();
    let search = crate::search::Search::derive("the", &pages);
    let elapsed = start.elapsed();
    println!(
        "bench,{name},search_all_pages,n=1,mean_ms={:.3},p50_ms={:.3},p95_ms={:.3},max_ms={:.3},hits={}",
        elapsed.as_secs_f64() * 1e3,
        elapsed.as_secs_f64() * 1e3,
        elapsed.as_secs_f64() * 1e3,
        elapsed.as_secs_f64() * 1e3,
        search.hits().len()
    );
    // A memória que a dobra acrescenta à camada de texto: `plain` é o que já
    // existia, `folded` é o que a busca passou a reter para não refazer NFC +
    // minúsculo por tecla.
    let plain: usize = layers.iter().map(|layer| layer.plain.len()).sum();
    let folded: usize = layers.iter().map(|layer| layer.fold_bytes()).sum();
    println!(
        "bench,{name},search_fold_memory,pages={},plain_bytes={plain},fold_bytes={folded}",
        layers.len()
    );
    // Uma tecla por vez, como o `update` pede: o documento já chega dobrado.
    for query in ["a", "ac", "ação", "ação d"] {
        let start = Instant::now();
        let search = crate::search::Search::derive(query, &pages);
        let ms = start.elapsed().as_secs_f64() * 1e3;
        println!(
            "bench,{name},search_keystroke,query={query},mean_ms={ms:.3},hits={}",
            search.hits().len()
        );
    }
}

/// O que uma escala de render produziu. É a única dona do contador de
/// falhas: a linha do CSV sai do próprio acumulador, então não existe
/// argumento solto para passar errado no futuro.
#[derive(Default)]
struct RenderTally {
    samples: Vec<Duration>,
    failed: usize,
    last_bytes: usize,
    dims: String,
}

impl RenderTally {
    fn record(&mut self, result: Result<PageSurface, EngineError>, elapsed: Duration) {
        match result {
            // Falha não entra na estatística: somá-la como sucesso
            // esconderia que a escala não renderizou.
            Ok(surface) => {
                self.samples.push(elapsed);
                self.last_bytes = surface.bitmap.rgba.len();
                self.dims = format!("{}x{}", surface.bitmap.width, surface.bitmap.height);
            }
            Err(_) => self.failed += 1,
        }
    }

    fn stats(&self) -> Stats {
        stats(&self.samples)
    }

    /// Cauda do CSV com o que foi medido e quantas tentativas falharam.
    fn tail(&self) -> String {
        let s = self.stats();
        let mbps = if s.mean > 0.0 {
            (self.last_bytes as f64 / 1_048_576.0) / (s.mean / 1e3)
        } else {
            0.0
        };
        format!(
            "pixels={} rgba_mib={:.1} mib_per_s={mbps:.1} failures={}",
            self.dims,
            self.last_bytes as f64 / 1_048_576.0,
            self.failed
        )
    }
}

fn bench_render(name: &str, engine: &PdfiumEngine) {
    let total = engine.page_count();
    let picks = [0, total / 2, total.saturating_sub(1)];
    for scale_factor in [1.0f32, 2.0, 3.0] {
        let scale = Scale::from_factor(scale_factor);
        let mut tally = RenderTally::default();
        for &index in &picks {
            for _ in 0..3 {
                let start = Instant::now();
                let result = engine.render(PageNo::from_index(index), scale, 0);
                tally.record(result, start.elapsed());
            }
        }
        line_extra(
            name,
            &format!("render_{scale_factor}x"),
            tally.stats(),
            &tally.tail(),
        );
    }
}

fn bench_render_sequence(name: &str, engine: &PdfiumEngine) {
    let total = engine.page_count();
    let pages = (0..total.min(8))
        .map(PageNo::from_index)
        .collect::<Vec<_>>();
    let scale = Scale::from_factor(1.5);
    let start = Instant::now();
    for page in &pages {
        let _ = engine.render(*page, scale, 0);
    }
    let elapsed = start.elapsed();
    println!(
        "bench,{name},render_sequence_1_5x,n={},mean_ms={:.3},p50_ms={:.3},p95_ms={:.3},max_ms={:.3}",
        pages.len(),
        elapsed.as_secs_f64() * 1e3,
        elapsed.as_secs_f64() * 1e3,
        elapsed.as_secs_f64() * 1e3,
        elapsed.as_secs_f64() * 1e3
    );
}

fn bench_thumbnail(name: &str, path: &Path) {
    let mut samples = Vec::new();
    for _ in 0..5 {
        let start = Instant::now();
        let _ = PdfiumEngine::thumbnail(path, 120, 0.75);
        samples.push(start.elapsed());
    }
    line(name, "thumbnail_file", stats(&samples));
}

fn bench_open_side_costs(name: &str, bytes: &[u8]) {
    let mut analysis = Vec::new();
    let mut hash = Vec::new();
    for _ in 0..7 {
        let start = Instant::now();
        let _ = std::hint::black_box(tsuro_sign::analyze_pdf(std::hint::black_box(bytes)));
        analysis.push(start.elapsed());

        let start = Instant::now();
        let _ = std::hint::black_box(crate::content::content_hash(std::hint::black_box(bytes)));
        hash.push(start.elapsed());
    }
    line(name, "signature_analysis", stats(&analysis));
    line(name, "content_hash", stats(&hash));
}

fn bench_multiply_highlights(name: &str, engine: &PdfiumEngine) {
    let scale = Scale::from_factor(2.0);
    let Ok(surface) = engine.render(PageNo::first(), scale, 0) else {
        return;
    };
    let media = engine.media(PageNo::first()).expect("mídia");
    let quad = crate::page::Quad::from_rect(
        media.width * 0.1,
        media.height * 0.1,
        media.width * 0.9,
        media.height * 0.4,
    );
    let inks = [(255u8, 214u8, 10u8, quad)];
    let mut samples = Vec::new();
    for _ in 0..3 {
        let mut bitmap = surface.bitmap.clone();
        let start = Instant::now();
        let page_px = (bitmap.width, bitmap.height);
        crate::session::multiply_highlights(&mut bitmap, media, 0, &inks, page_px, (0, 0));
        samples.push(start.elapsed());
    }
    line(name, "multiply_highlights_2x", stats(&samples));
}

fn bench_handle_conversion(name: &str, engine: &PdfiumEngine) {
    let scale = Scale::from_factor(2.0);
    let Ok(surface) = engine.render(PageNo::first(), scale, 0) else {
        return;
    };
    let (width, height) = (surface.bitmap.width, surface.bitmap.height);
    let bytes = surface.bitmap.rgba;
    let mut samples = Vec::new();
    for _ in 0..5 {
        let copy = bytes.clone();
        let start = Instant::now();
        let handle = iced::widget::image::Handle::from_rgba(width, height, copy);
        let _ = handle.clone();
        samples.push(start.elapsed());
    }
    line(name, "image_handle_from_rgba_2x", stats(&samples));
}

/// RSS do processo em MiB, com o pico (`VmHWM`). Só o Linux expõe isso sem
/// dependência; nas outras plataformas a medida sai como `n/a`.
fn rss_mib() -> String {
    #[cfg(target_os = "linux")]
    {
        let Ok(status) = std::fs::read_to_string("/proc/self/status") else {
            return "n/a".into();
        };
        let field = |name: &str| -> Option<f64> {
            let line = status.lines().find(|line| line.starts_with(name))?;
            let kb: f64 = line.split_whitespace().nth(1)?.parse().ok()?;
            Some(kb / 1024.0)
        };
        match (field("VmRSS:"), field("VmHWM:")) {
            (Some(rss), Some(peak)) => format!("{rss:.1}/{peak:.1}"),
            _ => "n/a".into(),
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        "n/a".into()
    }
}

/// Latência do render que o usuário espera com a worker já ocupada.
///
/// O lote aqui é sintético: hoje a sessão pede um render por vez
/// (`render_inflight`) e uma miniatura por vez, então a fila real tem
/// profundidade ~1. O que a medida isola é a fila em si — o render visível
/// atrás de trabalho de segundo plano —, e é por isso que a carga entra por
/// `render_background`: é a classe que a prévia e a miniatura usam.
fn bench_priority_latency(name: &str, engine: &PdfiumEngine) {
    let visible = Scale::from_factor(2.0);
    let page = PageNo::first();
    let mut solo = Vec::new();
    for _ in 0..3 {
        let start = Instant::now();
        let _ = engine.render(page, visible, 0);
        solo.push(start.elapsed());
    }
    line(name, "render_visible_solo_2x", stats(&solo));

    // Um trabalho grande de segundo plano (prévia a 8×) já na worker quando o
    // usuário troca de página: o visível paga o trabalho inteiro.
    let mut behind = Vec::new();
    for _ in 0..3 {
        let heavy = engine.clone();
        let handle = std::thread::spawn(move || {
            let _ = heavy.render_background(page, Scale::from_factor(8.0), 0);
        });
        std::thread::sleep(Duration::from_millis(2));
        let start = Instant::now();
        let _ = engine.render(page, visible, 0);
        behind.push(start.elapsed());
        let _ = handle.join();
    }
    line(name, "render_visible_behind_8x", stats(&behind));

    // Profundidade de fila: um lote de leituras de 1× (o que o contínuo pede ao
    // abrir uma aba) enfileirado antes do render visível.
    for depth in [16usize, 64] {
        let mut behind = Vec::new();
        for _ in 0..3 {
            let mut backlog = Vec::new();
            for _ in 0..depth {
                let queued = engine.clone();
                backlog.push(std::thread::spawn(move || {
                    let _ = queued.render_background(page, Scale::from_factor(1.0), 0);
                }));
            }
            std::thread::sleep(Duration::from_millis(2));
            let start = Instant::now();
            let _ = engine.render(page, visible, 0);
            behind.push(start.elapsed());
            for handle in backlog {
                let _ = handle.join();
            }
        }
        line(
            name,
            &format!("render_visible_behind_{depth}_queued"),
            stats(&behind),
        );
    }
}

/// Zoom alto: a página inteira contra um recorte do tamanho de uma tela
/// (1600×1000) no meio da página. É o que o recorte por tile compra — o resto
/// da página deixa de ser rasterizado e de ocupar memória.
fn bench_high_zoom(name: &str, engine: &PdfiumEngine) {
    let page = PageNo::first();
    let region = PixelRect {
        left: 400,
        top: 900,
        width: 1600,
        height: 1000,
    };
    for factor in [4.0f32, 6.0, 8.0] {
        let scale = Scale::from_factor(factor);
        let mut full = Vec::new();
        let mut full_mib = 0.0;
        for _ in 0..2 {
            let start = Instant::now();
            if let Ok(surface) = engine.render(page, scale, 0) {
                full.push(start.elapsed());
                full_mib = surface.bitmap.rgba.len() as f64 / 1_048_576.0;
            }
        }
        let mut tile = Vec::new();
        let mut tile_mib = 0.0;
        for _ in 0..3 {
            let start = Instant::now();
            if let Ok(surface) = engine.render_region(page, scale, 0, region) {
                tile.push(start.elapsed());
                tile_mib = surface.bitmap.rgba.len() as f64 / 1_048_576.0;
            }
        }
        println!(
            "bench,{name},high_zoom_{factor}x,full_ms={:.1},full_mib={full_mib:.1},tile_ms={:.1},tile_mib={tile_mib:.1}",
            stats(&full).mean,
            stats(&tile).mean
        );
    }
}

/// O quadro que a sessão pede de verdade com zoom alto: a região calculada por
/// `visible_region` (não um recorte sintético) contra a página inteira na mesma
/// escala, e o visível esperando atrás de um 8× de segundo plano na worker.
fn bench_session_frame(name: &str, path: &Path, engine: &PdfiumEngine) {
    let (w, h) = (1600.0f32, 1000.0f32);
    // DPR 1 e DPR 2: no Retina a 8× CSS já é escala 16, e a página virtual passa
    // do teto de 64 MP — o caso que o recorte passou a atender.
    for (factor, dpr) in [
        (4.0f32, 1.0f32),
        (6.0, 1.0),
        (8.0, 1.0),
        (4.0, 2.0),
        (8.0, 2.0),
    ] {
        let frame = |tile: bool, scroll_y: f32, reps: usize| {
            crate::session::bench::visible_frame(crate::session::bench::FrameSpec {
                path,
                width: w,
                height: h,
                factor,
                dpr,
                scroll_y,
                tile,
                reps,
            })
        };
        // No Retina a 8× CSS a página inteira estoura o teto de bitmap e não
        // existe caminho "antes": a linha sai UNAVAILABLE, que é o ponto.
        let full = frame(false, 0.0, 2);
        let Some(tile) = frame(true, 0.0, 3) else {
            continue;
        };
        let (rw, rh) = tile.region.map(|r| (r.width, r.height)).unwrap_or((0, 0));
        let (full_ms, full_mib) = full.map_or_else(
            || ("UNAVAILABLE".to_string(), "UNAVAILABLE".to_string()),
            |full| {
                (
                    format!("{:.1}", full.mean_ms),
                    format!("{:.1}", full.bytes as f64 / 1_048_576.0),
                )
            },
        );
        println!(
            "bench,{name},session_frame_{factor}x_dpr{dpr},full_ms={full_ms},full_mib={full_mib},tile_ms={:.1},tile_mib={:.1},region={rw}x{rh}",
            tile.mean_ms,
            tile.bytes as f64 / 1_048_576.0
        );
    }
    // A troca que o usuário sente: o render visível atrás de um trabalho de
    // segundo plano pesado (prévia a 8×) já na worker.
    let scale = Scale::from_factor(8.0);
    let page = PageNo::first();
    // Meio da página: o recorte do topo é o menor possível (as margens ficam
    // presas na borda); no meio ele tem a moldura inteira mais as duas folgas.
    if let Some(mid) = crate::session::bench::visible_frame(crate::session::bench::FrameSpec {
        path,
        width: w,
        height: h,
        factor: 8.0,
        dpr: 2.0,
        scroll_y: 4_000.0,
        tile: true,
        reps: 3,
    }) {
        let (rw, rh) = mid.region.map(|r| (r.width, r.height)).unwrap_or((0, 0));
        println!(
            "bench,{name},session_frame_8x_dpr2_mid,tile_ms={:.1},tile_mib={:.1},region={rw}x{rh}",
            mid.mean_ms,
            mid.bytes as f64 / 1_048_576.0
        );
    }
    let Some(region) = crate::session::bench::visible_frame(crate::session::bench::FrameSpec {
        path,
        width: w,
        height: h,
        factor: 8.0,
        dpr: 1.0,
        scroll_y: 0.0,
        tile: true,
        reps: 1,
    })
    .and_then(|frame| frame.region) else {
        return;
    };
    let mut behind = Vec::new();
    for _ in 0..3 {
        let heavy = engine.clone();
        let handle = std::thread::spawn(move || {
            let _ = heavy.render_background(page, scale, 0);
        });
        std::thread::sleep(Duration::from_millis(2));
        let start = Instant::now();
        let _ = engine.render_region(page, scale, 0, region);
        behind.push(start.elapsed());
        let _ = handle.join();
    }
    line_extra(
        name,
        "session_visible_behind_8x_tile",
        stats(&behind),
        &format!("region={}x{}", region.width, region.height),
    );
    let mut behind = Vec::new();
    for _ in 0..3 {
        let heavy = engine.clone();
        let handle = std::thread::spawn(move || {
            let _ = heavy.render_background(page, scale, 0);
        });
        std::thread::sleep(Duration::from_millis(2));
        let start = Instant::now();
        let _ = engine.render(page, scale, 0);
        behind.push(start.elapsed());
        let _ = handle.join();
    }
    line(name, "session_visible_behind_8x_full", stats(&behind));
}

/// Modo foco (issue #153): o custo que ele mexe é o da *montagem da vista* — o
/// chrome sai e volta numa camada sobre a página —, não o do render do Pdfium:
/// no ajuste à largura a escala da folha não depende da altura útil, então o
/// bimtap de cada página continua valendo. Mede a montagem normal contra a do
/// modo foco no mesmo documento e a área útil que a página ganha.
fn bench_focus_mode(name: &str, path: &Path) {
    let (width, height) = (1024.0f32, 768.0f32);
    let Some(mut session) = crate::session::bench::window_session(path, width, height) else {
        println!("bench,{name},focus_view,UNAVAILABLE_PDFIUM");
        return;
    };
    let normal_chrome = crate::view::chrome_height(&session);
    let build = |session: &crate::session::Session| -> Stats {
        let mut samples = Vec::new();
        for _ in 0..9 {
            let start = Instant::now();
            let view = session.view();
            std::hint::black_box(&view);
            samples.push(start.elapsed());
        }
        stats(&samples)
    };
    let normal = build(&session);
    let _ = session.update(crate::session::Message::ToggleFocusMode);
    let focus = build(&session);
    let focus_chrome = crate::view::chrome_height(&session);
    let gain = normal_chrome - focus_chrome;
    println!(
        "bench,{name},focus_view,window={width:.0}x{height:.0},normal_us={:.1},focus_us={:.1},chrome_px={normal_chrome:.0},focus_chrome_px={focus_chrome:.0},pane_gain_px={gain:.0},pane_gain_pct={:.1}",
        normal.mean * 1e3,
        focus.mean * 1e3,
        100.0 * gain / height,
    );
}

/// RSS com N abas abertas, cada uma segurando 3 páginas na escala de leitura —
/// o estado que o app mantém para abas em segundo plano. `accounted` é o que os
/// dois caches de superfície somam; o resto do RSS é parse do Pdfium e bytes
/// dos documentos.
fn bench_many_docs_rss(name: &str, path: &Path, docs: usize) {
    std::thread::sleep(Duration::from_millis(200));
    let baseline = rss_mib();
    let Some(mut tabs) = crate::session::bench::tabs_with_pages(path, docs, 3, 1.5) else {
        println!("bench,{name},many_docs_rss,UNAVAILABLE");
        return;
    };
    let accounted = crate::session::bench::cache_bytes(&tabs);
    println!(
        "bench,{name},many_docs_rss,documents={docs},accounted_mib={:.1},baseline_mib={baseline},now_mib={}",
        accounted as f64 / 1_048_576.0,
        rss_mib()
    );
    let capped = crate::session::bench::enforce_surface_budget(&mut tabs);
    println!(
        "bench,{name},many_docs_rss_capped,documents={docs},accounted_mib={:.1},now_mib={}",
        capped as f64 / 1_048_576.0,
        rss_mib()
    );
}

/// Documento sintético para a busca: 2.000 páginas A4 de texto, 3.150
/// caracteres por página, sem PDF no meio (o mesmo número em qualquer máquina).
fn search_bench_text(accented: bool) -> String {
    const CHARS: usize = 3_150;
    let base = if accented {
        "A ação do coração não é só ilusão, é razão; a ação do coração não é ilusão. "
    } else {
        "A acao do coracao nao e so ilusao, e razao; a acao do coracao nao e ilusao. "
    };
    let mut text = String::with_capacity(CHARS + base.len());
    while text.len() < CHARS {
        text.push_str(base);
    }
    let mut cut = CHARS.min(text.len());
    while cut > 0 && !text.is_char_boundary(cut) {
        cut -= 1;
    }
    text.truncate(cut);
    text
}

fn search_bench_layer(index: u32, plain: String) -> crate::page::TextLayer {
    let mut glyphs = Vec::with_capacity(plain.chars().count());
    let mut x = 0.0f32;
    let mut buf = [0u8; 4];
    for ch in plain.chars() {
        let piece = ch.encode_utf8(&mut buf);
        glyphs.push(crate::page::Glyph::with_len(
            piece.len(),
            crate::page::Quad::from_rect(x, 0.0, x + 5.0, 10.0),
        ));
        x += 5.0;
    }
    crate::page::TextLayer::new(PageNo::from_index(index), plain, glyphs)
}

/// Uma tecla por linha: o giro que o `update` faz a cada `SearchChanged`,
/// sobre páginas que já chegaram dobradas. `mean_ms` é o melhor de três.
///
/// `cargo test -p tsuro --release search_bench -- --ignored --nocapture`
#[test]
#[ignore = "bancada de desempenho; roda só com --ignored --nocapture"]
fn search_bench() {
    const PAGES: u32 = 2_000;
    for accented in [true, false] {
        let text = search_bench_text(accented);
        let start = Instant::now();
        let pages: Vec<Option<crate::page::TextLayer>> = (0..PAGES)
            .map(|index| Some(search_bench_layer(index, text.clone())))
            .collect();
        let build_ms = start.elapsed().as_secs_f64() * 1e3;
        let plain_bytes: usize = pages.iter().flatten().map(|page| page.plain.len()).sum();
        let fold_bytes: usize = pages.iter().flatten().map(|page| page.fold_bytes()).sum();
        let kind = if accented { "accented" } else { "ascii" };
        println!(
            "bench,synthetic-{kind},build,pages={PAGES},build_ms={build_ms:.1},\
             plain_bytes={plain_bytes},fold_bytes={fold_bytes}"
        );
        let mut total = 0.0;
        for query in ["a", "ac", "aç", "ação", "ação d", "ação do"] {
            let (mut best, mut hits) = (f64::MAX, 0usize);
            for _ in 0..3 {
                let start = Instant::now();
                let search = crate::search::Search::derive(query, &pages);
                best = best.min(start.elapsed().as_secs_f64() * 1e3);
                hits = search.hits().len();
            }
            total += best;
            println!("bench,synthetic-{kind},key,query={query},mean_ms={best:.3},hits={hits}");
        }
        println!("bench,synthetic-{kind},typing,keys=6,total_ms={total:.1}");
    }
}

/// O custo que a dobra paga na extração, **sem busca**: uma passada por
/// página, dentro da worker do Pdfium, então o pior caso bloqueia render.
/// `cluster` é a página adversarial: um cluster só, base + k marcas que a
/// ordem canônica reordena — NFC precisa ler a run inteira antes do primeiro
/// char, e a dobra antiga testava cada largura candidata (O(k²)).
///
/// `cargo test -p tsuro --release fold_bench -- --ignored --nocapture`
#[test]
#[ignore = "bancada de desempenho; roda só com --ignored --nocapture"]
fn fold_bench() {
    let mut cases: Vec<(String, String)> = vec![
        ("page".to_string(), search_bench_text(true)),
        ("large".to_string(), search_bench_text(true).repeat(64)),
        ("jamo".to_string(), "\u{1100}\u{1161}".repeat(5_000)),
    ];
    for k in [1_000usize, 5_000, 20_000, 50_000] {
        let mut text = String::from("Ação ");
        for _ in 0..k {
            text.push('\u{301}');
        }
        for _ in 0..k {
            text.push('\u{323}');
        }
        text.push('b');
        cases.push((format!("cluster-k{k}"), text));
    }
    // As formas exatas que o review de `a03e3e6` mediu.
    let mut dot = String::from("a");
    for _ in 0..10_000 {
        dot.push('\u{301}');
    }
    dot.push('\u{323}');
    cases.push(("marks-10k-dot".to_string(), dot));
    let mut alt = String::from("a");
    for i in 0..50_000u32 {
        alt.push(if i % 2 == 0 { '\u{323}' } else { '\u{301}' });
    }
    cases.push(("alt-50k".to_string(), alt));
    for (kind, plain) in cases {
        let mut best = f64::MAX;
        let mut fold_bytes = 0usize;
        let rounds = if kind.starts_with("cluster-k50000") {
            1
        } else {
            3
        };
        for _ in 0..rounds {
            let start = Instant::now();
            let layer = search_bench_layer(0, plain.clone());
            best = best.min(start.elapsed().as_secs_f64() * 1e3);
            fold_bytes = layer.fold_bytes();
        }
        println!(
            "bench,fold,kind={kind},chars={},plain_bytes={},fold_bytes={fold_bytes},fold_ms={best:.3}",
            plain.chars().count(),
            plain.len()
        );
    }
}

#[test]
#[ignore = "bancada de desempenho; roda só com --ignored --nocapture"]
fn perf_bench() {
    println!("# tsuro perf bench — release, worker único, pdfium 8179");
    println!("# fixture,op,n,mean_ms,p50_ms,p95_ms,max_ms,...");
    for path in fixtures() {
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let Some(engine) = open_engine(&bytes) else {
            println!("bench,{name},UNAVAILABLE_PDFIUM");
            continue;
        };
        println!(
            "bench,{name},meta,pages={} file_bytes={}",
            engine.page_count(),
            bytes.len()
        );
        bench_open(&name, &bytes);
        bench_media_boxes(&name, &engine);
        let layers = bench_text(&name, &engine);
        bench_search(&name, &layers);
        bench_render(&name, &engine);
        bench_render_sequence(&name, &engine);
        bench_multiply_highlights(&name, &engine);
        bench_handle_conversion(&name, &engine);
        bench_priority_latency(&name, &engine);
        bench_open_side_costs(&name, &bytes);
        if name == "guia-folio.pdf" {
            bench_high_zoom(&name, &engine);
            bench_session_frame(&name, &path, &engine);
        }
        bench_focus_mode(&name, &path);
        drop(engine);
        bench_thumbnail(&name, &path);
        if name == "guia-folio.pdf" {
            bench_many_docs_rss(&name, &path, 8);
            bench_many_docs_rss(&name, &path, 64);
        }
    }
}

#[test]
fn stats_of_empty_sample_reports_zero() {
    let s = stats(&[]);
    assert_eq!(s.n, 0);
    assert_eq!(s.max, 0.0);
}

fn surface(width: u32, height: u32) -> PageSurface {
    PageSurface {
        bitmap: Bitmap {
            width,
            height,
            rgba: vec![0; (width * height * 4) as usize],
        },
        scale: Scale::from_factor(1.0),
        region: None,
    }
}

#[test]
fn render_tally_counts_only_what_rendered() {
    let mut tally = RenderTally::default();
    let ms = Duration::from_millis(1);
    tally.record(Ok(surface(1280, 720)), ms);
    tally.record(Err(EngineError("sem pdfium".into())), ms);
    tally.record(Err(EngineError("sem pdfium".into())), ms);
    assert_eq!(tally.samples.len(), 1, "falha não entra na estatística");
    assert_eq!(tally.stats().n, 1);
    assert_eq!(
        tally.tail(),
        "pixels=1280x720 rgba_mib=3.5 mib_per_s=3515.6 failures=2"
    );
}

#[test]
fn render_tally_without_a_success_names_the_failures() {
    // Nenhuma escala rendeu: a linha não mente com média zero, ela diz
    // quantas tentativas falharam.
    let mut tally = RenderTally::default();
    for _ in 0..3 {
        tally.record(Err(EngineError("sem pdfium".into())), Duration::ZERO);
    }
    assert_eq!(
        tally.tail(),
        "pixels= rgba_mib=0.0 mib_per_s=0.0 failures=3"
    );
}

/// Soak de ciclo completo do motor: alterna os PDFs de amostra abrindo, lendo
/// (texto de todas as páginas e render em escala de leitura), marcando
/// (destaque e nota), salvando a cópia, relendo a cópia do disco e fechando,
/// em ciclo sem pausa. A cada 10 ciclos e no último mede RSS, fds e threads
/// para pegar vazamento de motor, arquivo ou thread; no fim exige que os três
/// fiquem estáveis (fora do Linux, onde não há `/proc`, as assertivas de
/// recurso são puladas).
///
/// `TSURO_SOAK_CYCLES=240 cargo test -p tsuro --release perf_bench -- --ignored --nocapture --test-threads=1`
#[test]
#[ignore]
fn soak_engine_cycle() {
    use crate::engine::PdfiumEngine;
    use crate::page::PageNo;
    use crate::session::{AnnotColor, AnnotKind, Annotation, TextRange};

    let cycles: usize = std::env::var("TSURO_SOAK_CYCLES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(120);
    let fixtures = fixtures();
    assert!(!fixtures.is_empty(), "sem PDF de amostra");
    let work = std::env::temp_dir().join(format!("tsuro-soak-{}", std::process::id()));
    std::fs::create_dir_all(&work).unwrap();

    let baseline = proc_stats();
    let measured = baseline.is_some();
    if cfg!(target_os = "linux") {
        assert!(
            measured,
            "sem /proc/self/status para medir RSS, fds e threads"
        );
    }
    let (mut rss, mut fds, mut threads) = baseline.unwrap_or_default();
    let (rss0, fds0, threads0) = (rss, fds, threads);
    let mut rss_after_warmup = rss;
    let mut ap_failed = 0usize;
    let mut saved_bytes = 0usize;
    let started = Instant::now();

    for i in 0..cycles {
        let path = &fixtures[i % fixtures.len()];
        let src = std::fs::read(path).expect("ler fixture");

        // abrir
        let engine = PdfiumEngine::open(Arc::from(src)).expect("abrir com Pdfium");
        let pages = engine.page_count();
        assert!(pages > 0, "ciclo {i}: PDF sem páginas");

        // ler: texto de toda página e render da primeira em escala de leitura
        let mut first_quads = Vec::new();
        for p in 0..pages {
            let page = PageNo::from_index(p);
            let data = engine.page_data(page).expect("texto da página");
            if p == 0 {
                first_quads = data.text.glyphs.iter().map(|g| g.quad()).collect();
            }
        }
        let bitmap = engine
            .render(PageNo::first(), Scale::from_factor(1.5), 0)
            .expect("render");
        assert!(
            bitmap.bitmap.width > 0 && bitmap.bitmap.height > 0,
            "render vazio"
        );

        // marcar: destaque + nota no primeiro trecho com glifo
        let mut annotations = Vec::new();
        if let Some(q) = first_quads.first().copied() {
            annotations.push(Annotation {
                id: 1,
                page: PageNo::first(),
                range: TextRange { start: 0, end: 1 },
                quads: vec![q],
                kind: AnnotKind::Highlight,
                color: AnnotColor::Yellow,
                text: String::new(),
                marker: None,
            });
            annotations.push(Annotation {
                id: 2,
                page: PageNo::first(),
                range: TextRange { start: 1, end: 2 },
                quads: vec![q],
                kind: AnnotKind::Note,
                color: AnnotColor::Yellow,
                text: format!("nota do ciclo {i}"),
                marker: None,
            });
        }

        // salvar a cópia
        let saved = engine.save_copy(&annotations).expect("salvar cópia");
        ap_failed += saved.ap_failed_pages.len();
        engine.close();
        saved_bytes += saved.bytes.len();

        // reler a cópia do disco, como o usuário reabrindo o arquivo salvo
        let out = work.join(format!("copia-{i}.pdf"));
        std::fs::write(&out, &saved.bytes).expect("gravar cópia");
        let from_disk = std::fs::read(&out).expect("reler cópia do disco");
        assert_eq!(
            from_disk.len(),
            saved.bytes.len(),
            "ciclo {i}: cópia gravada com tamanho diferente"
        );
        let reopened = PdfiumEngine::open(Arc::from(from_disk)).expect("reabrir cópia");
        let stored = reopened
            .annotations(PageNo::first())
            .expect("anotações da cópia");
        assert_eq!(
            stored.len(),
            annotations.len(),
            "ciclo {i}: anotações perdidas"
        );
        let dumped = format!("{stored:?}");
        if !annotations.is_empty() {
            assert!(
                dumped.contains(&format!("nota do ciclo {i}")),
                "ciclo {i}: nota não voltou da cópia"
            );
        }
        reopened.close();
        std::fs::remove_file(&out).expect("limpar cópia");

        if i % 10 == 9 || i + 1 == cycles {
            let Some((r, f, t)) = proc_stats() else {
                assert!(
                    !measured,
                    "ciclo {}: /proc/self/status sumiu no meio do soak",
                    i + 1
                );
                continue;
            };
            println!(
                "ciclo {:>3} {:<20} pages={} rss={:>6} MiB fds={} threads={} t={:.1}s",
                i + 1,
                path.file_name().unwrap().to_string_lossy(),
                pages,
                r / 1024,
                f,
                t,
                started.elapsed().as_secs_f64()
            );
            if i == 9 {
                rss_after_warmup = r;
            }
            rss = r;
            fds = f;
            threads = t;
        }
    }

    let _ = std::fs::remove_dir_all(&work);
    println!(
        "soak: {} ciclos em {:.1}s | RSS {} -> {} MiB (pós-aquecimento {} MiB) | fds {} -> {} | threads {} -> {} | cópias {} MiB | páginas sem /AP {}",
        cycles,
        started.elapsed().as_secs_f64(),
        rss0 / 1024,
        rss / 1024,
        rss_after_warmup / 1024,
        fds0,
        fds,
        threads0,
        threads,
        saved_bytes / (1024 * 1024),
        ap_failed
    );
    if !measured {
        println!("soak: /proc indisponível; assertivas de RSS, fds e threads puladas");
        return;
    }
    assert!(
        fds <= fds0 + 2,
        "vazou descritor de arquivo: {} -> {}",
        fds0,
        fds
    );
    assert!(
        threads <= threads0 + 1,
        "vazou thread de motor: {} -> {}",
        threads0,
        threads
    );
    assert!(
        rss <= rss_after_warmup + 150 * 1024,
        "RSS cresceu {} MiB depois do aquecimento ({} -> {} MiB)",
        (rss - rss_after_warmup) / 1024,
        rss_after_warmup / 1024,
        rss / 1024
    );
}

/// `(RSS em KiB, fds abertos, threads)` do processo de teste, lido de
/// `/proc/self`. `None` fora do Linux, onde `/proc` não existe.
fn proc_stats() -> Option<(usize, usize, usize)> {
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
    #[cfg(target_os = "linux")]
    {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        let field = |name: &str| -> Option<usize> {
            status
                .lines()
                .find(|l| l.starts_with(name))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|v| v.parse().ok())
        };
        let fds = std::fs::read_dir("/proc/self/fd").ok()?.count();
        Some((field("VmRSS:")?, fds, field("Threads:")?))
    }
}
