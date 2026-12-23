use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Condvar, LazyLock, Mutex};

use pdfium_render::prelude::*;
use unicode_normalization::UnicodeNormalization;

use crate::labels::PageLabels;
use crate::page::{
    Bitmap, EngineError, Glyph, LinkDest, MediaBox, Outline, OutlineItem, PageData, PageEngine,
    PageLink, PageNo, PageSurface, PixelRect, Quad, Scale, TextLayer, TextRead,
};
use crate::session::{AnnotKind, Annotation};

const PDFIUM_MISSING: &str =
    "Não foi possível carregar a biblioteca Pdfium (.dylib/.dll). Coloque-a na pasta do aplicativo ou instale-a no sistema.";
const WORKER_GONE: &str = "motor PDF encerrado";
const OPEN_PASSWORD: &str = "este PDF está protegido por senha";
const OPEN_FORMAT: &str = "o arquivo não é um PDF válido";
const OPEN_FILE: &str = "não foi possível ler o arquivo PDF";
const OPEN_SECURITY: &str = "as configurações de segurança do PDF impedem a abertura";
const OPEN_FAILED: &str = "não foi possível abrir o PDF";
const DOC_GONE: &str = "documento fechado";
const RENDER_TOO_LARGE: &str = "página grande demais para renderizar nesta escala";
const RENDER_INVALID: &str = "dimensão de render inválida";
const ANNOT_PAGE_OUT_OF_RANGE: &str = "página da marcação fora do intervalo";
const ANNOT_MARK_FAILED: &str = "não foi possível gravar a marcação no PDF";
const ANNOT_SAVE_FAILED: &str = "não foi possível salvar a cópia marcada do PDF";
#[cfg(test)]
const ANNOT_READ_FAILED: &str = "não foi possível ler as anotações do PDF";

/// Lado (pt) do marcador de nota gravado no PDF. Mesma âncora do marcador da
/// UI: canto superior esquerdo do primeiro quad, crescendo para baixo.
const ANNOT_NOTE_SIDE: f32 = 12.0;

/// Lado máximo em px. A4 a 8× (teto de zoom da UI) fica em ~4760×6736.
const MAX_RENDER_SIDE: u32 = 16_384;
/// Teto de pixels RGBA (bytes = este valor × 4). 64M ≈ 256 MiB; A4 a 8× ≈ 32M.
const MAX_RENDER_PIXELS: u32 = 64_000_000;

/// Objetos de texto por página acima dos quais a página fica fora da busca.
/// O `text page` do Pdfium é tudo ou nada e, medido no stream denso do
/// CLA-126, custa ~126 B por caractere. Página legítima, mesmo densa, fica em
/// centenas de objetos; o teto deixa passar ~500 mil caracteres.
const MAX_TEXT_OBJECTS: usize = 10_000;

/// Caracteres de uma página que ficam retidos, entre `plain` e glifos de 20 B:
/// 200 mil ≈ 4 MB, contra os ~200 KB de uma página de texto de verdade.
/// Acima daqui a página continua legível e com o começo pesquisável, mas o
/// texto além do corte **não é pesquisável** — é a "busca parcial" que o
/// contador anuncia.
const MAX_PAGE_TEXT_CHARS: usize = 200_000;

// Todos os documentos abertos vivem numa única worker thread do processo, e
// cada operação é uma ida-e-volta leve pelo canal. Uma thread só (e um
// `Pdfium` só) não é economia de recurso: o `pdfium-render` embrulha a
// biblioteca num mutex global e o segura de `FPDF_InitLibrary` até
// `FPDF_DestroyLibrary`, então um segundo `Pdfium` vivo no mesmo processo
// trava para sempre. Uma aba por documento (issue #40) exige, portanto, um
// motor por processo servindo N documentos.
#[derive(Clone)]
pub struct PdfiumEngine {
    worker: Arc<Shared>,
    /// Documento dentro da worker (o motor serve vários ao mesmo tempo).
    doc_id: u64,
    page_count: u32,
}

// Handles do Pdfium não são Debug; o id do documento e a contagem bastam para
// o `Message` do iced, que carrega um motor preparado (issue #148).
impl std::fmt::Debug for PdfiumEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PdfiumEngine")
            .field("doc_id", &self.doc_id)
            .field("page_count", &self.page_count)
            .finish()
    }
}

#[derive(Default)]
struct Shared {
    queue: Mutex<Queue>,
    ready: Condvar,
}

/// Fila da worker em duas classes. A ordem dentro de cada classe é a de
/// chegada; a classe decide quem sai primeiro, porque a worker é uma só e o
/// que está na tela não pode esperar prévia de miniatura ou de vizinho.
#[derive(Default)]
struct Queue {
    visible: VecDeque<Request>,
    background: VecDeque<Request>,
    /// O dono da fila caiu: a worker termina em vez de esperar para sempre.
    closed: bool,
}

impl Shared {
    /// Enfileira o pedido. Recusa quando a worker já morreu: sem isso o
    /// pedido ficaria na fila e o chamador travaria esperando a resposta.
    fn send(&self, request: Request) -> Result<(), EngineError> {
        let mut queue = self.lock();
        if queue.closed {
            return Err(EngineError(WORKER_GONE.into()));
        }
        if request.is_background() {
            queue.background.push_back(request);
        } else {
            queue.visible.push_back(request);
        }
        drop(queue);
        self.ready.notify_one();
        Ok(())
    }

    /// Próximo pedido da worker: visível primeiro, segundo plano depois.
    /// Bloqueia enquanto não houver nenhum dos dois.
    fn next(&self) -> Option<Request> {
        let mut queue = self.lock();
        loop {
            if let Some(request) = queue
                .visible
                .pop_front()
                .or_else(|| queue.background.pop_front())
            {
                return Some(request);
            }
            if queue.closed {
                return None;
            }
            queue = self.ready.wait(queue).unwrap_or_else(|e| e.into_inner());
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Fecha a fila quando a worker termina — inclusive por pânico, que é o caso
/// em que antes o chamador ficava esperando resposta de uma thread morta. O
/// `Shared` vive num `static`, então não é o `Drop` dele que roda aqui.
struct CloseOnExit<'a>(&'a Shared);

impl Drop for CloseOnExit<'_> {
    fn drop(&mut self) {
        self.0.lock().closed = true;
        self.0.ready.notify_all();
    }
}

enum Request {
    /// Carrega os bytes e devolve o `doc_id` com que a worker vai servir o
    /// documento (ids são da worker: quem abre não escolhe).
    Open {
        bytes: Arc<[u8]>,
        reply: mpsc::Sender<Result<(u64, u32), EngineError>>,
    },
    /// Contagem leve de campos de assinatura pelo Pdfium; indício apenas.
    SignatureCount {
        doc_id: u64,
        reply: mpsc::Sender<Result<usize, EngineError>>,
    },
    /// Esquece o documento (aba fechada). Sem resposta: é limpeza.
    Close { doc_id: u64 },
    PageData {
        doc_id: u64,
        page: PageNo,
        reply: mpsc::Sender<Result<PageData, EngineError>>,
    },
    /// Prévia do topo da 1ª página de um arquivo no disco (cartões do Início).
    /// O Pdfium lê do arquivo só o que precisa e o documento não fica aberto.
    Thumbnail {
        path: PathBuf,
        width: u32,
        /// Altura ÷ largura do recorte (o topo da página).
        aspect: f32,
        reply: mpsc::Sender<Result<Bitmap, EngineError>>,
    },
    /// Caixa de uma página, sem carregar a página nem o texto: o render e a
    /// impressão só precisam do tamanho.
    MediaBox {
        doc_id: u64,
        page: PageNo,
        reply: mpsc::Sender<Result<MediaBox, EngineError>>,
    },
    /// Caixas de todas as páginas, sem camada de texto. O contínuo mede a
    /// coluna com isto; `PageData` continua preguiçoso.
    MediaBoxes {
        doc_id: u64,
        reply: mpsc::Sender<Result<Vec<MediaBox>, EngineError>>,
    },
    Render {
        doc_id: u64,
        page: PageNo,
        scale: Scale,
        /// Quartos de volta horários da vista (0..=3); impressão usa 0.
        rotation: u8,
        /// Prévia de página fora da tela (vizinho, miniatura): sai da fila
        /// depois de tudo o que o usuário está esperando ver.
        background: bool,
        /// Recorte em px na escala do render; `None` é a página inteira.
        region: Option<PixelRect>,
        reply: mpsc::Sender<Result<PageSurface, EngineError>>,
    },
    /// Lê o outline (bookmarks) do documento. Read-only: não altera o
    /// comportamento interno do Pdfium, apenas percorre a árvore existente.
    Outline {
        doc_id: u64,
        reply: mpsc::Sender<Result<Option<Outline>, EngineError>>,
    },
    /// Rótulos de página (`/PageLabels`) por página. Metadado puro: não
    /// carrega texto, não renderiza e nunca altera o documento.
    Labels {
        doc_id: u64,
        reply: mpsc::Sender<Result<PageLabels, EngineError>>,
    },
    /// Grava as marcações numa carga nova dos bytes originais e devolve
    /// essa cópia. O `PdfDocument` aberto da aba não muda.
    SaveCopy {
        doc_id: u64,
        annotations: Vec<Annotation>,
        reply: mpsc::Sender<Result<SavedCopy, EngineError>>,
    },
    #[cfg(test)]
    /// Lê as anotações de uma página do documento vivo, como dados puros
    /// (`StoredAnnotation`). Existe para o teste de `save_copy` ler de volta
    /// pela worker: um segundo `Pdfium` no processo travaria no mutex global.
    Annotations {
        doc_id: u64,
        page: PageNo,
        reply: mpsc::Sender<Result<Vec<StoredAnnotation>, EngineError>>,
    },
}

impl Request {
    /// Segundo plano: prévia de cartão do Início e render de página fora da
    /// tela. Tudo o mais é pedido de quem está esperando ver a página.
    fn is_background(&self) -> bool {
        match self {
            Request::Thumbnail { .. } => true,
            Request::Render { background, .. } => *background,
            // Rótulos são enfeite de navegação: saem depois da página na tela.
            Request::Labels { .. } => true,
            _ => false,
        }
    }
}

/// Dono do único `Pdfium` do processo: num `static`, o empréstimo que os
/// `PdfDocument` fazem dele é `'static` — então os documentos podem morar num
/// mapa em vez de morrer no fim de cada requisição.
struct Library(Pdfium);

// O `LazyLock` exige `Send + Sync` do valor, e o handle do pdfium-render não
// é nenhum dos dois por tipo (guarda um `RefCell` com o token do mutex da
// biblioteca). Aqui há um dono só e uma thread só: quem inicializa o Pdfium
// (`FPDF_InitLibrary`, chamado de dentro de `serve`) e quem faz as chamadas é
// a worker, que nunca entrega o handle a ninguém — os documentos vivem todos
// dentro dela. Não existe acesso concorrente; os markers só registram esse
// contrato, sem estender lifetime nenhum.
unsafe impl Send for Library {}
unsafe impl Sync for Library {}

/// Worker do processo: nasce no primeiro `open` e vive até o processo acabar
/// (uma `Pdfium` por processo — ver o comentário de `PdfiumEngine`).
static WORKER: LazyLock<Arc<Shared>> = LazyLock::new(|| {
    let shared = Arc::new(Shared::default());
    let worker = shared.clone();
    std::thread::Builder::new()
        .name("tsuro-pdfium".into())
        .spawn(move || serve_with_guard(&worker, serve))
        .expect("não foi possível iniciar a thread do motor PDF");
    shared
});

/// A biblioteca do processo. O erro do bind é cacheado junto: sem Pdfium
/// nenhuma aba abre, e é isso que cada `open` responde.
static LIBRARY: LazyLock<Result<Library, String>> = LazyLock::new(|| {
    PdfiumEngine::bind()
        .map(Library)
        .map_err(|err| err.to_string())
});

fn worker() -> Arc<Shared> {
    WORKER.clone()
}

/// Documento aberto mais os bytes com que ele foi carregado. O Pdfium lê
/// direto de `bytes` (sem cópia própria) e `save_copy` os relê num documento
/// temporário para não gravar no vivo.
///
/// A ordem dos campos é contrato: `document` cai antes de `bytes`, que ele
/// empresta (ver `static_bytes`).
struct LiveDoc {
    document: PdfDocument<'static>,
    bytes: Arc<[u8]>,
}

/// Empréstimo `'static` dos bytes de um `LiveDoc` para o Pdfium.
///
/// SAFETY: os bytes vivem no heap do `Arc`, que não se move nem muda, e o
/// `LiveDoc` guarda esse `Arc` junto do documento que empresta deles — com
/// `document` declarado antes, ele cai primeiro. O empréstimo nunca sai da
/// worker.
fn static_bytes(bytes: &Arc<[u8]>) -> &'static [u8] {
    unsafe { &*Arc::as_ptr(bytes) }
}

/// Roda `body` com a fila fechando ao sair, inclusive por pânico: quem chamar
/// depois recebe `WORKER_GONE` em vez de esperar resposta para sempre.
fn serve_with_guard(shared: &Shared, body: impl FnOnce(&Shared)) {
    let _close = CloseOnExit(shared);
    body(shared);
}

/// Corpo da worker: a `Pdfium` do processo (static) e um `PdfDocument` por
/// aba, identificado pelo `doc_id` que a worker mesma distribui.
fn serve(shared: &Shared) {
    let mut documents: HashMap<u64, LiveDoc> = HashMap::new();
    let mut next_id = 1u64;
    while let Some(request) = shared.next() {
        match request {
            Request::Open { bytes, reply } => {
                let pdfium = match LIBRARY.as_ref() {
                    Ok(library) => &library.0,
                    Err(err) => {
                        let _ = reply.send(Err(EngineError(err.clone())));
                        continue;
                    }
                };
                // Sem cópia: um PDF grande ficava duas vezes na memória (três
                // no pico da abertura).
                match pdfium.load_pdf_from_byte_slice(static_bytes(&bytes), None) {
                    Ok(document) => {
                        let doc_id = next_id;
                        next_id += 1;
                        let count = document.pages().len() as u32;
                        documents.insert(doc_id, LiveDoc { document, bytes });
                        let _ = reply.send(Ok((doc_id, count)));
                    }
                    Err(e) => {
                        let _ = reply.send(Err(EngineError(open_pdfium_error(e))));
                    }
                }
            }
            Request::SignatureCount { doc_id, reply } => {
                let _ = reply.send(with_doc(&documents, doc_id, |doc| {
                    Ok(doc.signatures().len() as usize)
                }));
            }
            Request::Close { doc_id } => {
                documents.remove(&doc_id);
            }
            Request::PageData {
                doc_id,
                page,
                reply,
            } => {
                let _ = reply.send(with_doc(&documents, doc_id, |doc| {
                    page_data_from_doc(doc, page)
                }));
            }
            Request::Thumbnail {
                path,
                width,
                aspect,
                reply,
            } => {
                let result = match LIBRARY.as_ref() {
                    Ok(library) => thumbnail_from_file(&library.0, &path, width, aspect),
                    Err(err) => Err(EngineError(err.clone())),
                };
                let _ = reply.send(result);
            }
            Request::MediaBox {
                doc_id,
                page,
                reply,
            } => {
                let _ = reply.send(with_doc(&documents, doc_id, |doc| {
                    media_box_from_doc(doc, page)
                }));
            }
            Request::MediaBoxes { doc_id, reply } => {
                let _ = reply.send(with_doc(&documents, doc_id, media_boxes_from_doc));
            }
            Request::Render {
                doc_id,
                page,
                scale,
                rotation,
                // A classe já foi gasta ao entrar na fila.
                background: _,
                region,
                reply,
            } => {
                let _ = reply.send(with_doc(&documents, doc_id, |doc| {
                    render_from_doc(doc, page, scale, rotation, region)
                }));
            }
            Request::Outline { doc_id, reply } => {
                let _ = reply.send(with_doc(&documents, doc_id, outline_from_doc));
            }
            Request::Labels { doc_id, reply } => {
                let _ = reply.send(with_doc(&documents, doc_id, |doc| Ok(labels_from_doc(doc))));
            }
            Request::SaveCopy {
                doc_id,
                annotations,
                reply,
            } => {
                let Some(bytes) = documents.get(&doc_id).map(|live| live.bytes.clone()) else {
                    let _ = reply.send(Err(EngineError(DOC_GONE.into())));
                    continue;
                };
                let pdfium = match LIBRARY.as_ref() {
                    Ok(library) => &library.0,
                    Err(err) => {
                        let _ = reply.send(Err(EngineError(err.clone())));
                        continue;
                    }
                };
                let result = match pdfium.load_pdf_from_byte_slice(&bytes, None) {
                    Ok(scratch) => save_copy_from_doc(&scratch, &annotations),
                    Err(e) => Err(EngineError(format!("{ANNOT_SAVE_FAILED}: {e}"))),
                };
                let _ = reply.send(result);
            }
            #[cfg(test)]
            Request::Annotations {
                doc_id,
                page,
                reply,
            } => {
                let _ = reply.send(with_doc(&documents, doc_id, |doc| {
                    annotations_from_doc(doc, page)
                }));
            }
        }
    }
}

/// Roda `f` no documento `doc_id`; sem ele (aba fechada no meio do caminho) o
/// pedido falha, nunca entra em pânico.
fn with_doc<T>(
    documents: &HashMap<u64, LiveDoc>,
    doc_id: u64,
    f: impl FnOnce(&PdfDocument<'_>) -> Result<T, EngineError>,
) -> Result<T, EngineError> {
    match documents.get(&doc_id) {
        Some(live) => f(&live.document),
        None => Err(EngineError(DOC_GONE.into())),
    }
}

impl PdfiumEngine {
    fn bind() -> Result<Pdfium, EngineError> {
        // Bundle .app, depois a lib ao lado do binário. Nunca o cwd:
        // um PDF numa pasta com libpdfium plantada não deve ser carregado.
        for path in pdfium_library_candidates() {
            if let Ok(bindings) = Pdfium::bind_to_library(&path) {
                return Ok(Pdfium::new(bindings));
            }
        }
        Pdfium::bind_to_system_library()
            .map(Pdfium::new)
            .map_err(|_| EngineError(PDFIUM_MISSING.into()))
    }

    fn call<T>(
        &self,
        make: impl FnOnce(mpsc::Sender<Result<T, EngineError>>) -> Request,
    ) -> Result<T, EngineError> {
        let (tx, rx) = mpsc::channel();
        self.worker.send(make(tx))?;
        rx.recv().map_err(|_| EngineError(WORKER_GONE.into()))?
    }

    // Media + texto + links numa única ida à worker (antes eram dois reloads).
    /// Media, texto, links e quanto do texto foi lido (página inteira, pulada
    /// pelo teto de objetos ou cortada no teto de caracteres).
    pub fn page_data(&self, page: PageNo) -> Result<PageData, EngineError> {
        self.call(|reply| Request::PageData {
            doc_id: self.doc_id,
            page,
            reply,
        })
    }

    /// Prévia do topo da 1ª página de `path`, com `width` px de largura e
    /// altura `width × aspect` (menos, se a página for mais baixa). Não abre
    /// aba: o arquivo é lido sob demanda e fechado em seguida.
    pub fn thumbnail(path: &Path, width: u32, aspect: f32) -> Result<Bitmap, EngineError> {
        let (reply, answer) = mpsc::channel();
        worker()
            .send(Request::Thumbnail {
                path: path.to_path_buf(),
                width,
                aspect,
                reply,
            })
            .map_err(|_| EngineError(WORKER_GONE.into()))?;
        answer.recv().map_err(|_| EngineError(WORKER_GONE.into()))?
    }

    /// Largura e altura de cada página, sem extrair texto.
    pub fn media_boxes(&self) -> Result<Vec<MediaBox>, EngineError> {
        self.call(|reply| Request::MediaBoxes {
            doc_id: self.doc_id,
            reply,
        })
    }

    /// Quantos campos de assinatura o Pdfium enxerga no documento aberto
    /// (`FPDF_GetSignatureCount`). É só indício: conta campos `/FT /Sig` de
    /// primeiro nível em `/AcroForm /Fields`, inclusive vazios e invisíveis;
    /// não confirma assinatura nem ausência. Read-only sobre `PdfDocument`.
    pub fn signature_count(&self) -> Result<usize, EngineError> {
        self.call(|reply| Request::SignatureCount {
            doc_id: self.doc_id,
            reply,
        })
    }

    /// Lê o outline (bookmarks) do documento. Read-only sobre `PdfDocument`;
    /// não altera o estado interno do Pdfium.
    pub fn outline(&self) -> Result<Option<Outline>, EngineError> {
        self.call(|reply| Request::Outline {
            doc_id: self.doc_id,
            reply,
        })
    }

    /// Lê os rótulos de página (`/PageLabels`). Página sem rótulo fica `None`;
    /// falha de leitura vira um catálogo vazio, nunca erro de abertura.
    pub fn labels(&self) -> Result<PageLabels, EngineError> {
        self.call(|reply| Request::Labels {
            doc_id: self.doc_id,
            reply,
        })
    }

    #[cfg(test)]
    /// Lê as anotações de uma página, como dados puros. Read-only sobre
    /// `PdfDocument`; serve ao teste de `save_copy` (ver `Request::Annotations`).
    pub(crate) fn annotations(&self, page: PageNo) -> Result<Vec<StoredAnnotation>, EngineError> {
        self.call(|reply| Request::Annotations {
            doc_id: self.doc_id,
            page,
            reply,
        })
    }

    /// Grava uma cópia com as marcações da sessão.
    ///
    /// Cada chamada relê os bytes originais da abertura. O documento que a
    /// worker serve para render e texto não recebe essas anotações. A cópia
    /// volta com as páginas que perderam o `/AP` da marcação, se houver.
    pub(crate) fn save_copy(&self, annotations: &[Annotation]) -> Result<SavedCopy, EngineError> {
        self.call(|reply| Request::SaveCopy {
            doc_id: self.doc_id,
            annotations: annotations.to_vec(),
            reply,
        })
    }

    /// Solta o documento na worker (aba fechada, issue #40): o parse sai da
    /// memória. Depois disto qualquer pedido deste motor falha — os clones
    /// (`Ready` é `Clone`) apontam para o mesmo `doc_id`.
    pub fn close(&self) {
        let _ = self.worker.send(Request::Close {
            doc_id: self.doc_id,
        });
    }
}

impl PageEngine for PdfiumEngine {
    /// Carrega o documento na worker do processo e devolve o motor desta aba.
    /// Cada documento tem o seu `doc_id`; várias abas convivem no mesmo
    /// `Pdfium` (um por processo — ver o comentário de `PdfiumEngine`).
    fn open(bytes: Arc<[u8]>) -> Result<Self, EngineError> {
        let worker = worker();
        let (reply, answer) = mpsc::channel();
        worker.send(Request::Open { bytes, reply })?;
        let (doc_id, page_count) = answer
            .recv()
            .map_err(|_| EngineError(WORKER_GONE.into()))??;
        Ok(Self {
            worker,
            doc_id,
            page_count,
        })
    }

    fn page_count(&self) -> u32 {
        self.page_count
    }

    /// Só o tamanho (`FPDF_GetPageSizeByIndexF`): antes passava por
    /// `page_data` e extraía o texto inteiro da página à toa.
    fn media(&self, page: PageNo) -> Result<MediaBox, EngineError> {
        self.call(|reply| Request::MediaBox {
            doc_id: self.doc_id,
            page,
            reply,
        })
    }

    fn render(&self, page: PageNo, scale: Scale, rotation: u8) -> Result<PageSurface, EngineError> {
        self.call(|reply| Request::Render {
            doc_id: self.doc_id,
            page,
            scale,
            rotation,
            background: false,
            region: None,
            reply,
        })
    }

    fn render_background(
        &self,
        page: PageNo,
        scale: Scale,
        rotation: u8,
    ) -> Result<PageSurface, EngineError> {
        self.call(|reply| Request::Render {
            doc_id: self.doc_id,
            page,
            scale,
            rotation,
            background: true,
            region: None,
            reply,
        })
    }

    fn render_region(
        &self,
        page: PageNo,
        scale: Scale,
        rotation: u8,
        region: PixelRect,
    ) -> Result<PageSurface, EngineError> {
        self.call(|reply| Request::Render {
            doc_id: self.doc_id,
            page,
            scale,
            rotation,
            background: false,
            region: Some(region),
            reply,
        })
    }

    fn text_layer(&self, page: PageNo) -> Result<TextLayer, EngineError> {
        self.page_data(page).map(|data| data.text)
    }
}

fn page_data_from_doc(document: &PdfDocument<'_>, page: PageNo) -> Result<PageData, EngineError> {
    let pdf_page = document
        .pages()
        .get(page_index(page)?)
        .map_err(|e| EngineError(e.to_string()))?;
    let media = media_of(&pdf_page);
    let (text, read) = text_layer_from_page(&pdf_page, page)?;
    let links = links_from_page(document, &pdf_page);
    Ok(PageData {
        media,
        text,
        links,
        read,
    })
}

/// Links da página que apontam para dentro do próprio documento, no espaço
/// **da página girada** — o mesmo do texto (`turned_quad`) e do `page_pt` que
/// a vista publica, sem o giro da vista. `URI`, `Launch`, `RemoteGoTo` e
/// JavaScript ficam de fora: nada aqui abre o mundo externo. Destino fora do
/// documento é descartado — o clique num link quebrado não navega, em vez de
/// cair na última página.
fn links_from_page(document: &PdfDocument<'_>, page: &PdfPage<'_>) -> Vec<PageLink> {
    let total = document.pages().len() as u32;
    let (quarters, unrotated) = page_turn(page);
    let annotations = page.annotations();
    let mut out = Vec::new();
    for index in 0..annotations.len() {
        let Ok(annotation) = annotations.get(index) else {
            continue;
        };
        let PdfPageAnnotation::Link(link_annotation) = &annotation else {
            continue;
        };
        let Ok(link) = link_annotation.link() else {
            continue;
        };
        let Ok(rect) = link.rect() else {
            continue;
        };
        // O destino vem na ação `/A` (o caso comum) ou direto no `/Dest` do
        // link, sem ação nenhuma. `Some(None)` = ação que não vai para dentro
        // do documento (URI, Launch, RemoteGoTo, JS) e o `/Dest` não conta.
        let action = link.action();
        let local = action
            .as_ref()
            .and_then(|it| it.as_local_destination_action());
        let resolved = match local {
            // Ação presente: só o destino dela; `/Dest` junto é lixo.
            Some(local) => local.destination().ok().and_then(|dest| dest_target(&dest)),
            None if action.is_some() => None,
            None => link.destination().and_then(|dest| dest_target(&dest)),
        };
        let Some((page, top)) = resolved else {
            continue;
        };
        if page >= total {
            continue;
        }
        out.push(PageLink {
            rect: turned_quad(
                Quad::from_rect(
                    rect.left().value,
                    rect.bottom().value,
                    rect.right().value,
                    rect.top().value,
                ),
                quarters,
                unrotated,
            ),
            dest: LinkDest {
                page: PageNo::from_index(page),
                top: top.and_then(|top| dest_top_in_view(document, page, top)),
            },
        });
    }
    out
}

/// Página (0-based) e coordenada do destino no espaço **sem** giro (Y para
/// cima). `None` quando a página não é resolvível (destino nomeado
/// inexistente, por exemplo).
fn dest_target(dest: &PdfDestination<'_>) -> Option<(u32, Option<(f32, f32)>)> {
    let page = dest.page_index().ok()?;
    Some((page as u32, dest_point(dest)))
}

/// Ponto do destino quando o `/XYZ` (ou o `/FitH`) traz a coordenada; `x`
/// ausente conta como 0, que é como o `/XYZ` do topo esquerdo aparece.
fn dest_point(dest: &PdfDestination<'_>) -> Option<(f32, f32)> {
    match dest.view_settings().ok()? {
        PdfDestinationViewSettings::SpecificCoordinatesAndZoom(x, Some(y), _) => {
            Some((x.map_or(0.0, |x| x.value), y.value))
        }
        PdfDestinationViewSettings::FitPageHorizontallyToWindow(Some(y)) => Some((0.0, y.value)),
        _ => None,
    }
}

/// Topo do destino no espaço da página **como ela aparece**: o `/XYZ` é
/// coordenada do espaço sem giro, então passa pelo giro nativo da página de
/// destino, que pode ser outro que o da origem.
fn dest_top_in_view(document: &PdfDocument<'_>, page: u32, point: (f32, f32)) -> Option<f32> {
    let dest_page = document.pages().get(page as i32).ok()?;
    let [_, top] = turned_point([point.0, point.1], page_quarters(&dest_page), {
        let (_, unrotated) = page_turn(&dest_page);
        unrotated
    });
    Some(top)
}

/// `FPDF_GetPageSizeByIndexF` lê só o dicionário da página: carregar cada
/// página (`pages().get`) custava ~140 ms em 400 páginas com a worker presa.
/// Mesmo tamanho de `media_of` (inclui o `/Rotate` do arquivo).
fn media_boxes_from_doc(document: &PdfDocument<'_>) -> Result<Vec<MediaBox>, EngineError> {
    let total = document.pages().len() as u32;
    (0..total)
        .map(|index| media_box_from_doc(document, PageNo::from_index(index)))
        .collect()
}

fn media_box_from_doc(document: &PdfDocument<'_>, page: PageNo) -> Result<MediaBox, EngineError> {
    let size = document
        .pages()
        .page_size(page_index(page)?)
        .map_err(|e| EngineError(e.to_string()))?;
    Ok(MediaBox {
        width: size.width().value,
        height: size.height().value,
    })
}

fn media_of(page: &PdfPage<'_>) -> MediaBox {
    MediaBox {
        width: page.width().value,
        height: page.height().value,
    }
}

/// Rótulos de página do documento, na ordem física. Página sem `/PageLabels`
/// ou que o Pdfium não conseguiu carregar fica `None`: a leitura e a posição
/// física continuam intactas.
fn labels_from_doc(document: &PdfDocument<'_>) -> PageLabels {
    let total = document.pages().len() as u32;
    PageLabels::from_labels(
        (0..total)
            .map(|index| {
                document
                    .pages()
                    .get(index as i32)
                    .ok()
                    .and_then(|page| page.label().map(str::to_owned))
            })
            .collect(),
    )
}

/// Percorre recursivamente a árvore de bookmarks do Pdfium e produz
/// `Option<Outline>`: `None` quando não há bookmark raiz, `Some` quando há.
/// Read-only sobre o `PdfDocument` — não altera estado interno do Pdfium.
fn outline_from_doc(document: &PdfDocument<'_>) -> Result<Option<Outline>, EngineError> {
    let total = document.pages().len() as u32;
    // `root()` é o primeiro bookmark de topo (não um contêiner): o nível
    // superior é ele mais `iter_siblings()` (que pula o próprio nó).
    let Some(first) = document.bookmarks().root() else {
        return Ok(None);
    };
    Ok(Some(Outline {
        items: std::iter::once(first.clone())
            .chain(first.iter_siblings())
            .map(|child| outline_node(&child, total))
            .collect(),
    }))
}

fn outline_node(bookmark: &PdfBookmark<'_>, total: u32) -> OutlineItem {
    let page = bookmark
        .destination()
        .and_then(|dest| dest.page_index().ok())
        .filter(|&idx| (idx as u32) < total)
        .map(|idx| PageNo::from_index(idx as u32))
        .unwrap_or_else(PageNo::first);
    let title = bookmark
        .title()
        .filter(|t| !t.is_empty())
        .unwrap_or_default();
    let children = bookmark
        .iter_direct_children()
        .map(|child| outline_node(&child, total))
        .collect();
    OutlineItem {
        title,
        page,
        children,
    }
}

#[derive(Debug, Clone, Copy)]
struct RenderTarget {
    width: i32,
    height: i32,
}

fn finite_positive(value: f32) -> Result<f32, EngineError> {
    if value.is_finite() && value > 0.0 {
        Ok(value)
    } else {
        Err(EngineError(RENDER_INVALID.into()))
    }
}

fn px_from_f32(value: f32) -> Result<u32, EngineError> {
    if !value.is_finite() {
        return Err(EngineError(RENDER_INVALID.into()));
    }
    let rounded = value.round();
    if !rounded.is_finite() {
        return Err(EngineError(RENDER_INVALID.into()));
    }
    if rounded < 0.0 {
        return Err(EngineError(RENDER_INVALID.into()));
    }
    if rounded < 1.0 {
        return Ok(1);
    }
    if rounded > MAX_RENDER_SIDE as f32 {
        return Err(EngineError(RENDER_TOO_LARGE.into()));
    }
    // Já limitado a [1, 16384]; f32 representa estes inteiros com exatidão.
    #[allow(clippy::cast_possible_truncation)]
    let px = rounded as u16;
    Ok(u32::from(px))
}

fn effective_scale(target_px: u32, page_pt: f32) -> Result<f32, EngineError> {
    let scale = target_px as f32 / page_pt;
    if scale.is_finite() && scale > 0.0 {
        Ok(scale)
    } else {
        Err(EngineError(RENDER_INVALID.into()))
    }
}

/// Largura e altura em px para o render, *antes* de chamar o Pdfium.
/// Recusa NaN/inf/≤0, lado acima do teto, bitmap RGBA que não cabe, ou
/// escala efetiva `px / pts` não-finita (página subnormal: 1×1 passaria no
/// teto, mas o pdfium-render faz `target / source` em f32 → inf).
fn render_target_px(page_w: f32, page_h: f32, factor: f32) -> Result<RenderTarget, EngineError> {
    let page_w = finite_positive(page_w)?;
    let page_h = finite_positive(page_h)?;
    let factor = finite_positive(factor)?;

    let width_f = page_w * factor;
    let height_f = page_h * factor;
    if !width_f.is_finite() || !height_f.is_finite() {
        return Err(EngineError(RENDER_INVALID.into()));
    }

    let width = px_from_f32(width_f)?;
    let height = px_from_f32(height_f)?;
    if width > MAX_RENDER_SIDE || height > MAX_RENDER_SIDE {
        return Err(EngineError(RENDER_TOO_LARGE.into()));
    }

    let pixels = width
        .checked_mul(height)
        .ok_or_else(|| EngineError(RENDER_TOO_LARGE.into()))?;
    if pixels > MAX_RENDER_PIXELS {
        return Err(EngineError(RENDER_TOO_LARGE.into()));
    }

    let bytes = u64::from(pixels)
        .checked_mul(4)
        .ok_or_else(|| EngineError(RENDER_TOO_LARGE.into()))?;
    let _: usize = usize::try_from(bytes).map_err(|_| EngineError(RENDER_TOO_LARGE.into()))?;

    // pdfium-render `apply_to_page` faz `(target as f32) / source` e, se inf,
    // aloca i32::MAX². Recusar *antes* de pedir o bitmap.
    let _ = effective_scale(width, page_w)?;
    let _ = effective_scale(height, page_h)?;

    Ok(RenderTarget {
        width: i32::try_from(width).map_err(|_| EngineError(RENDER_TOO_LARGE.into()))?,
        height: i32::try_from(height).map_err(|_| EngineError(RENDER_TOO_LARGE.into()))?,
    })
}

/// Alvo do recorte. O bitmap é só o tile, então o teto de bitmap vale para o
/// tile; da página virtual (o tamanho que o Pdfium desenha dentro dele) só se
/// exige lado dentro do teto. A 8× CSS com DPR 2 a página virtual passa de
/// 64 MP sem que nada disso seja alocado — barrá-la aqui daria página em branco
/// no Retina.
fn region_target_px(
    page_w: f32,
    page_h: f32,
    factor: f32,
    region: PixelRect,
) -> Result<RenderTarget, EngineError> {
    let page_w = finite_positive(page_w)?;
    let page_h = finite_positive(page_h)?;
    let factor = finite_positive(factor)?;

    let full_w = page_w * factor;
    let full_h = page_h * factor;
    if !full_w.is_finite() || !full_h.is_finite() {
        return Err(EngineError(RENDER_INVALID.into()));
    }
    if full_w.round() < 1.0 || full_h.round() < 1.0 {
        return Err(EngineError(RENDER_INVALID.into()));
    }
    if full_w > MAX_RENDER_SIDE as f32 || full_h > MAX_RENDER_SIDE as f32 {
        return Err(EngineError(RENDER_TOO_LARGE.into()));
    }
    // O que é alocado é o tile: aqui valem lado e total de pixels.
    if region.width == 0 || region.height == 0 {
        return Err(EngineError(RENDER_INVALID.into()));
    }
    let width = px_from_f32(region.width as f32)?;
    let height = px_from_f32(region.height as f32)?;
    let pixels = width
        .checked_mul(height)
        .ok_or_else(|| EngineError(RENDER_TOO_LARGE.into()))?;
    if pixels > MAX_RENDER_PIXELS {
        return Err(EngineError(RENDER_TOO_LARGE.into()));
    }
    // pdfium-render divide o alvo pela página em f32: recusa antes o inf.
    let _ = effective_scale(full_w.round() as u32, page_w)?;
    let _ = effective_scale(full_h.round() as u32, page_h)?;

    Ok(RenderTarget {
        width: i32::try_from(full_w.round() as u32)
            .map_err(|_| EngineError(RENDER_TOO_LARGE.into()))?,
        height: i32::try_from(full_h.round() as u32)
            .map_err(|_| EngineError(RENDER_TOO_LARGE.into()))?,
    })
}

/// Renderiza a 1ª página na largura pedida e corta o topo: o cartão mostra o
/// cabeçalho do documento, e guardar só o recorte economiza memória.
fn thumbnail_from_file(
    pdfium: &Pdfium,
    path: &Path,
    width: u32,
    aspect: f32,
) -> Result<Bitmap, EngineError> {
    let document = pdfium
        .load_pdf_from_file(path, None)
        .map_err(|e| EngineError(open_pdfium_error(e)))?;
    let page = document
        .pages()
        .get(0)
        .map_err(|e| EngineError(e.to_string()))?;
    let (page_w, page_h) = (page.width().value, page.height().value);
    let target = render_target_px(page_w, page_h, width as f32 / page_w.max(1.0))?;
    let config = PdfRenderConfig::new().set_fixed_size(target.width, target.height);
    let bitmap = page
        .render_with_config(&config)
        .map_err(|e| EngineError(e.to_string()))?;
    let width = bitmap.width() as u32;
    let height = bitmap.height() as u32;
    let mut rgba = bitmap.as_rgba_bytes();
    // Linhas de cima para baixo: truncar mantém o topo.
    let crop = ((width as f32 * aspect).round() as u32).clamp(1, height);
    rgba.truncate((width * crop * 4) as usize);
    Ok(Bitmap {
        width,
        height: crop,
        rgba,
    })
}

fn render_from_doc(
    document: &PdfDocument<'_>,
    page: PageNo,
    scale: Scale,
    rotation: u8,
    region: Option<PixelRect>,
) -> Result<PageSurface, EngineError> {
    let pdf_page = document
        .pages()
        .get(page_index(page)?)
        .map_err(|e| EngineError(e.to_string()))?;
    // Vista girada 90°/270° troca largura ↔ altura antes do alvo em px.
    let swap = rotation & 1 == 1;
    let (page_w, page_h) = if swap {
        (pdf_page.height().value, pdf_page.width().value)
    } else {
        (pdf_page.width().value, pdf_page.height().value)
    };
    if let Some(region) = region {
        let target = region_target_px(page_w, page_h, scale.factor(), region)?;
        return render_region_from_page(&pdf_page, scale, rotation, &target, region);
    }
    let target = render_target_px(page_w, page_h, scale.factor())?;
    // Tamanho fixo: o pdfium-render não divide por MediaBox (evita inf em
    // página subnormal mesmo se o helper falhar em silêncio).
    let config = PdfRenderConfig::new()
        .set_fixed_size(target.width, target.height)
        .rotate(rotation_for(rotation), false);
    let bitmap = pdf_page
        .render_with_config(&config)
        .map_err(|e| EngineError(e.to_string()))?;
    let width = bitmap.width() as u32;
    let height = bitmap.height() as u32;
    let rgba = bitmap.as_rgba_bytes();
    Ok(PageSurface {
        bitmap: Bitmap {
            width,
            height,
            rgba,
        },
        scale,
        region: None,
    })
}

/// Recorte: o bitmap é só a região pedida; a página continua sendo desenhada
/// no tamanho cheio, e o Pdfium corta o que cai fora do bitmap
/// (`set_origin` negativo empurra a página para fora do canto).
fn render_region_from_page(
    pdf_page: &PdfPage<'_>,
    scale: Scale,
    rotation: u8,
    target: &RenderTarget,
    region: PixelRect,
) -> Result<PageSurface, EngineError> {
    if region.width == 0 || region.height == 0 {
        return Err(EngineError(RENDER_INVALID.into()));
    }
    let config = PdfRenderConfig::new()
        .set_fixed_size(target.width, target.height)
        .set_origin(-region.left, -region.top)
        .rotate(rotation_for(rotation), false);
    let mut bitmap = PdfBitmap::empty(
        region.width as i32,
        region.height as i32,
        PdfBitmapFormat::BGRA,
    )
    .map_err(|e| EngineError(e.to_string()))?;
    pdf_page
        .render_into_bitmap_with_config(&mut bitmap, &config)
        .map_err(|e| EngineError(e.to_string()))?;
    let width = bitmap.width() as u32;
    let height = bitmap.height() as u32;
    let rgba = bitmap.as_rgba_bytes();
    Ok(PageSurface {
        bitmap: Bitmap {
            width,
            height,
            rgba,
        },
        scale,
        region: Some(region),
    })
}

/// Índice de página no tipo que o Pdfium espera (`i32` desde a 0.9).
fn page_index(page: PageNo) -> Result<i32, EngineError> {
    i32::try_from(page.index()).map_err(|_| EngineError("página fora do intervalo".into()))
}

/// Aplica as marcações a `document` e devolve a cópia em bytes.
///
/// `document` é uma carga nova dos bytes da abertura, não o documento da
/// aba. Cada `Annotation` vira uma anotação do Pdfium (`/Highlight`,
/// `/Underline`, `/Strikeout` ou `/Text`), no mesmo user space do texto.
/// Os `Quad` da sessão vêm dos `tight_bounds()` dos chars lidos do Pdfium,
/// então entram como estão, sem flip de Y. Página fora do intervalo aborta
/// antes de qualquer alteração (falha total, nunca cópia parcial).
fn save_copy_from_doc(
    document: &PdfDocument<'_>,
    annotations: &[Annotation],
) -> Result<SavedCopy, EngineError> {
    let page_count = document.pages().len();
    if annotations
        .iter()
        .any(|a| a.page.index() >= page_count as u32)
    {
        return Err(EngineError(ANNOT_PAGE_OUT_OF_RANGE.into()));
    }
    let mut ap_failed_pages = Vec::new();

    for index in 0..page_count {
        let mut note_rects = Vec::new();
        let page_no = PageNo::from_index(index as u32);
        let marks: Vec<&Annotation> = annotations.iter().filter(|a| a.page == page_no).collect();
        if marks.is_empty() {
            continue;
        }
        let mut pdf_page = document
            .pages()
            .get(index)
            .map_err(|e| EngineError(format!("{ANNOT_MARK_FAILED}: {e}")))?;
        // O `/QuadPoints` do arquivo vive no espaço sem `/Rotate`; a sessão
        // trabalha no espaço em que a página aparece (`page_turn`).
        let (quarters, unrotated) = page_turn(&pdf_page);
        {
            let target = pdf_page.annotations_mut();
            for mark in marks.iter().filter(|m| m.kind != AnnotKind::Note) {
                let quads: Vec<Quad> = mark
                    .quads
                    .iter()
                    .map(|q| unturned_quad(*q, quarters, unrotated))
                    .collect();
                match mark.kind {
                    AnnotKind::Highlight => {
                        let Some(bounds) = quads_bounds(&quads) else {
                            continue;
                        };
                        let mut annotation =
                            target.create_highlight_annotation().map_err(mark_error)?;
                        annotation
                            .set_bounds(pdf_rect(bounds.0, bounds.1, bounds.2, bounds.3))
                            .map_err(mark_error)?;
                        // A cor nomeada da marcação vai para o arquivo (#132):
                        // sem isto a cópia sai com o amarelo default do Pdfium.
                        // `/IC` e `/C` iguais: leitores divergem sobre qual dos
                        // dois pintam a faixa do highlight.
                        let color = pdf_annot_color(crate::kiri::annot_pdf_fill(mark.color));
                        annotation.set_fill_color(color).map_err(mark_error)?;
                        annotation.set_stroke_color(color).map_err(mark_error)?;
                        append_attachment_points(annotation.attachment_points_mut(), &quads)?;
                    }
                    AnnotKind::Underline => {
                        let Some(bounds) = quads_bounds(&quads) else {
                            continue;
                        };
                        let mut annotation =
                            target.create_underline_annotation().map_err(mark_error)?;
                        annotation
                            .set_bounds(pdf_rect(bounds.0, bounds.1, bounds.2, bounds.3))
                            .map_err(mark_error)?;
                        annotation
                            .set_stroke_color(pdf_annot_color(crate::kiri::annot_pdf_stroke(
                                mark.color,
                            )))
                            .map_err(mark_error)?;
                        append_attachment_points(annotation.attachment_points_mut(), &quads)?;
                    }
                    AnnotKind::Strikeout => {
                        let Some(bounds) = quads_bounds(&quads) else {
                            continue;
                        };
                        let mut annotation =
                            target.create_strikeout_annotation().map_err(mark_error)?;
                        annotation
                            .set_bounds(pdf_rect(bounds.0, bounds.1, bounds.2, bounds.3))
                            .map_err(mark_error)?;
                        annotation
                            .set_stroke_color(pdf_annot_color(crate::kiri::annot_pdf_stroke(
                                mark.color,
                            )))
                            .map_err(mark_error)?;
                        append_attachment_points(annotation.attachment_points_mut(), &quads)?;
                    }
                    AnnotKind::Note => {}
                }
            }
            // A nota precisa existir antes da renderização que gera o `/AP`;
            // é ela que dá ao leitor o ícone do marcador. O Pdfium reescreve o
            // `/Rect` para 20 pt nessa hora, então o rect compacto é guardado
            // para ser reposto logo depois do render.
            for mark in marks.iter().filter(|m| m.kind == AnnotKind::Note) {
                if mark.text.trim().is_empty() {
                    continue;
                }
                // O `/Text` acompanha a tela: se o marcador foi arrastado, ele
                // manda; senão, a origem do 1º quad. Sem marcador e sem trecho
                // não há onde ancorar.
                if mark.marker.is_none() && mark.quads.is_empty() {
                    continue;
                }
                let [left, top] = unturned_point(mark.marker_pt(), quarters, unrotated);
                let rect = pdf_rect(left, top - ANNOT_NOTE_SIDE, left + ANNOT_NOTE_SIDE, top);
                let note_index = target.len();
                let mut annotation = target
                    .create_text_annotation(&mark.text)
                    .map_err(mark_error)?;
                annotation.set_bounds(rect).map_err(mark_error)?;
                // Ícone do `/Text` na cor nomeada da nota (#132). O ISO 32000
                // define `/C` como a cor do ícone e não define `/IC` para este
                // subtipo; os dois vão iguais porque leitores divergem sobre
                // qual pintam.
                let color = pdf_annot_color(crate::kiri::annot_pdf_fill(mark.color));
                annotation.set_stroke_color(color).map_err(mark_error)?;
                annotation.set_fill_color(color).map_err(mark_error)?;
                note_rects.push((note_index, rect));
            }
        }
        // A regeneração commita o conteúdo da página com as marcações já
        // posicionadas.
        pdf_page.regenerate_content().map_err(mark_error)?;
        // O Pdfium só monta o `/AP` de uma anotação de marcação quando constrói
        // a lista de anotações da página, e isso acontece ao renderizar. Sem
        // esta passagem o arquivo salvo sai sem `/ExtGState` e o leitor pinta o
        // fill do destaque em `Normal` (CLA-71). Se a renderização falhar, a
        // página perde só o `/AP` — logo, o `/BM` — e continua com o `/C` de
        // cada marcação: derrubar a cópia inteira por causa do blend mode de
        // uma marcação custaria ao usuário o salvamento todo. A perda é
        // contada e devolvida ao chamador, nunca engolida.
        let rendered = !appearance_render_fails(page_no)
            && pdf_page
                .render_with_config(&PdfRenderConfig::new().set_fixed_size(8, 8))
                .is_ok();
        if !rendered {
            ap_failed_pages.push(page_no);
        }
        // O Pdfium reescreveu o `/Rect` da nota para 20 pt ao montar o
        // `/AP`. Repor o quadrado compacto faz o leitor reduzir o ícone ao
        // mesmo marcador de `ANNOT_NOTE_SIDE` da sessão.
        for (note_index, rect) in note_rects {
            let mut annotation = pdf_page.annotations().get(note_index).map_err(mark_error)?;
            annotation.set_bounds(rect).map_err(mark_error)?;
        }
    }

    Ok(SavedCopy {
        bytes: document
            .save_to_bytes()
            .map_err(|e| EngineError(format!("{ANNOT_SAVE_FAILED}: {e}")))?,
        ap_failed_pages,
    })
}

/// Cópia marcada pronta para gravar.
#[derive(Debug)]
pub(crate) struct SavedCopy {
    pub bytes: Vec<u8>,
    /// Páginas em que o Pdfium não conseguiu montar o `/AP` da marcação: elas
    /// saem com o `/C` da cor e sem o `/BM` do blend. Vazio no caminho normal.
    pub ap_failed_pages: Vec<PageNo>,
}

/// `true` quando a renderização que gera o `/AP` deve falhar nesta página. Em
/// produção quem decide é o Pdfium; o teste troca o resultado para provar que
/// a página sem `/AP` não derruba a cópia inteira.
fn appearance_render_fails(page: PageNo) -> bool {
    #[cfg(test)]
    {
        APPEARANCE_FAILS_ON.load(std::sync::atomic::Ordering::Relaxed) == page.index()
    }
    #[cfg(not(test))]
    {
        let _ = page;
        false
    }
}

/// Página em que o teste manda a renderização de aparência falhar. `u32::MAX`
/// é nenhuma.
#[cfg(test)]
static APPEARANCE_FAILS_ON: std::sync::atomic::AtomicU32 =
    std::sync::atomic::AtomicU32::new(u32::MAX);

#[cfg(test)]
/// Anotação lida de volta do documento: dados puros, sem handles do Pdfium —
/// atravessa o canal da worker para o teste de `save_copy`.
#[derive(Debug, Clone)]
pub(crate) struct StoredAnnotation {
    kind: AnnotKind,
    /// Um quad por ponto de anexo, na ordem (nota não tem: vetor vazio).
    quads: Vec<Quad>,
    text: String,
    /// `(left, bottom, right, top)` do `/Rect`, em espaço PDF.
    bounds: (f32, f32, f32, f32),
}

#[cfg(test)]
/// Lê as anotações de uma página do documento vivo, em ordem de criação, no
/// espaço **do arquivo** (sem `/Rotate`): é o que prova onde o `/QuadPoints`
/// caiu, independente da conta que a sessão faz para desenhar.
/// Tipos que o `save_copy_from_doc` nunca grava são ignorados.
fn annotations_from_doc(
    document: &PdfDocument<'_>,
    page: PageNo,
) -> Result<Vec<StoredAnnotation>, EngineError> {
    let read_error = |e: PdfiumError| EngineError(format!("{ANNOT_READ_FAILED}: {e}"));
    let pdf_page = document
        .pages()
        .get(page_index(page)?)
        .map_err(read_error)?;
    let annotations = pdf_page.annotations();
    let mut out = Vec::with_capacity(annotations.len());
    for index in 0..annotations.len() {
        let annotation = annotations.get(index).map_err(read_error)?;
        let kind = match annotation.annotation_type() {
            PdfPageAnnotationType::Highlight => AnnotKind::Highlight,
            PdfPageAnnotationType::Underline => AnnotKind::Underline,
            PdfPageAnnotationType::Strikeout => AnnotKind::Strikeout,
            PdfPageAnnotationType::Text => AnnotKind::Note,
            _ => continue,
        };
        let points = annotation.attachment_points();
        let mut quads = Vec::with_capacity(points.len());
        for point in 0..points.len() {
            let quad = points.get(point).map_err(read_error)?;
            quads.push(Quad::from_rect(
                quad.left().value,
                quad.bottom().value,
                quad.right().value,
                quad.top().value,
            ));
        }
        let rect = annotation.bounds().map_err(read_error)?;
        out.push(StoredAnnotation {
            kind,
            quads,
            text: annotation.contents().unwrap_or_default(),
            bounds: (
                rect.left().value,
                rect.bottom().value,
                rect.right().value,
                rect.top().value,
            ),
        });
    }
    Ok(out)
}

fn mark_error(e: PdfiumError) -> EngineError {
    EngineError(format!("{ANNOT_MARK_FAILED}: {e}"))
}

/// `(r, g, b)` da paleta de `kiri.rs` → `PdfColor` opaco. A cópia salva não
/// guarda o alpha da tela: a transparência é do leitor.
fn pdf_annot_color((r, g, b): (u8, u8, u8)) -> PdfColor {
    PdfColor::new(r, g, b, 255)
}

/// Um ponto de anexo por `Quad` da sessão, na ordem — um retângulo por linha
/// marcada, como na tela.
///
/// O `Quad` é anti-horário a partir do canto inferior esquerdo, mas Pdfium e
/// Acrobat leem `/QuadPoints` em "Z" (sup-esq, sup-dir, inf-esq, inf-dir);
/// gravado na ordem do `Quad`, o destaque colapsa numa lasca sem área.
fn append_attachment_points(
    points: &mut PdfPageAnnotationAttachmentPoints<'_>,
    quads: &[Quad],
) -> Result<(), EngineError> {
    for quad in quads {
        points
            .create_attachment_point_at_end(PdfQuadPoints::new_from_values(
                quad.x3, quad.y3, quad.x2, quad.y2, quad.x0, quad.y0, quad.x1, quad.y1,
            ))
            .map_err(mark_error)?;
    }
    Ok(())
}

/// `(left, bottom, right, top)` de um quad da sessão.
fn quad_bounds(quad: &Quad) -> (f32, f32, f32, f32) {
    let xs = [quad.x0, quad.x1, quad.x2, quad.x3];
    let ys = [quad.y0, quad.y1, quad.y2, quad.y3];
    (
        xs.iter().fold(f32::INFINITY, |a, &b| a.min(b)),
        ys.iter().fold(f32::INFINITY, |a, &b| a.min(b)),
        xs.iter().fold(f32::NEG_INFINITY, |a, &b| a.max(b)),
        ys.iter().fold(f32::NEG_INFINITY, |a, &b| a.max(b)),
    )
}

/// `/Rect` do Pdfium a partir de `(left, bottom, right, top)` em espaço PDF.
/// A lib inverte a ordem na assinatura (`bottom, left, top, right`).
fn pdf_rect(left: f32, bottom: f32, right: f32, top: f32) -> PdfRect {
    PdfRect::new_from_values(bottom, left, top, right)
}

/// União dos quads da marcação (`/Rect` da anotação); `None` sem quads.
fn quads_bounds(quads: &[Quad]) -> Option<(f32, f32, f32, f32)> {
    quads.iter().map(quad_bounds).reduce(|acc, rect| {
        (
            acc.0.min(rect.0),
            acc.1.min(rect.1),
            acc.2.max(rect.2),
            acc.3.max(rect.3),
        )
    })
}

/// Quartos de volta horários da vista → rotação do Pdfium (também horária).
fn rotation_for(quarter_turns: u8) -> PdfPageRenderRotation {
    match quarter_turns & 3 {
        0 => PdfPageRenderRotation::None,
        1 => PdfPageRenderRotation::Degrees90,
        2 => PdfPageRenderRotation::Degrees180,
        _ => PdfPageRenderRotation::Degrees270,
    }
}

/// `/Rotate` do arquivo em quartos horários: o mesmo giro que o Pdfium aplica
/// ao tamanho e ao render da página.
fn page_quarters(page: &PdfPage<'_>) -> u8 {
    match page.rotation() {
        Ok(PdfPageRenderRotation::Degrees90) => 1,
        Ok(PdfPageRenderRotation::Degrees180) => 2,
        Ok(PdfPageRenderRotation::Degrees270) => 3,
        _ => 0,
    }
}

/// O `/Rotate` da página e o tamanho dela **sem** esse giro. `media_of` já vem
/// girado (`FPDF_GetPageWidthF` aplica o `/Rotate`), mas o texto
/// (`FPDFText_GetCharBox`) e as anotações ficam no espaço sem giro: sem
/// normalizar, o overlay de uma página com `/Rotate` cai fora da folha e a
/// seleção não acha o glifo clicado (CLA-138).
fn page_turn(page: &PdfPage<'_>) -> (u8, MediaBox) {
    let quarters = page_quarters(page);
    let media = media_of(page);
    let unrotated = if quarters & 1 == 1 {
        MediaBox {
            width: media.height,
            height: media.width,
        }
    } else {
        media
    };
    (quarters, unrotated)
}

/// Ponto do espaço sem giro → espaço da página como ela aparece (Y para
/// cima nos dois).
fn turned_point([x, y]: [f32; 2], quarters: u8, unrotated: MediaBox) -> [f32; 2] {
    let (w, h) = (unrotated.width, unrotated.height);
    match quarters & 3 {
        1 => [y, w - x],
        2 => [w - x, h - y],
        3 => [h - y, x],
        _ => [x, y],
    }
}

/// Inverso de `turned_point`: o espaço em que um `/QuadPoints` é gravado.
fn unturned_point([x, y]: [f32; 2], quarters: u8, unrotated: MediaBox) -> [f32; 2] {
    let (w, h) = (unrotated.width, unrotated.height);
    match quarters & 3 {
        1 => [w - y, x],
        2 => [w - x, h - y],
        3 => [y, h - x],
        _ => [x, y],
    }
}

fn turned_quad(quad: Quad, quarters: u8, unrotated: MediaBox) -> Quad {
    let map = |p: [f32; 2]| turned_point(p, quarters, unrotated);
    quad_from_points([
        map([quad.x0, quad.y0]),
        map([quad.x1, quad.y1]),
        map([quad.x2, quad.y2]),
        map([quad.x3, quad.y3]),
    ])
}

fn unturned_quad(quad: Quad, quarters: u8, unrotated: MediaBox) -> Quad {
    let map = |p: [f32; 2]| unturned_point(p, quarters, unrotated);
    quad_from_points([
        map([quad.x0, quad.y0]),
        map([quad.x1, quad.y1]),
        map([quad.x2, quad.y2]),
        map([quad.x3, quad.y3]),
    ])
}

/// Retângulo que envolve quatro pontos já mapeados.
fn quad_from_points(points: [[f32; 2]; 4]) -> Quad {
    let xs = points.map(|p| p[0]);
    let ys = points.map(|p| p[1]);
    Quad::from_rect(
        xs.iter().copied().fold(f32::INFINITY, f32::min),
        ys.iter().copied().fold(f32::INFINITY, f32::min),
        xs.iter().copied().fold(f32::NEG_INFINITY, f32::max),
        ys.iter().copied().fold(f32::NEG_INFINITY, f32::max),
    )
}

fn pdfium_library_candidates() -> Vec<PathBuf> {
    std::env::current_exe()
        .ok()
        .map(|exe| pdfium_candidates_for(&exe))
        .unwrap_or_default()
}

fn pdfium_candidates_for(exe: &Path) -> Vec<PathBuf> {
    let mut out = vec![frameworks_lib_path(exe)];
    if let Some(dir) = exe.parent() {
        out.push(dir.join(Pdfium::pdfium_platform_library_name()));
    }
    out
}

fn frameworks_lib_path(exe: &Path) -> PathBuf {
    let dir = exe.parent().unwrap_or_else(|| Path::new(""));
    dir.join("../Frameworks")
        .join(Pdfium::pdfium_platform_library_name())
}

fn text_layer_from_page(
    page: &PdfPage<'_>,
    page_no: PageNo,
) -> Result<(TextLayer, TextRead), EngineError> {
    // Antes de pedir o texto: o `text page` do Pdfium é tudo ou nada e custa
    // ~126 B por caractere. Numa página gerada por máquina (stream denso, ~480
    // mil objetos de texto) montá-lo mede 2,9 GB de pico (CLA-126), e o
    // trabalho todo cai na worker, que segura os renders. Acima do teto a
    // página lê e pagina normalmente, mas **não é pesquisável**: a busca não
    // tem texto dela, então um termo que só existe ali não aparece. O
    // `TextRead::Skipped` é o que faz o contador da busca anunciar o buraco.
    if text_objects(page) > MAX_TEXT_OBJECTS {
        return Ok((empty_layer(page_no), TextRead::Skipped));
    }
    let (quarters, unrotated) = page_turn(page);
    Ok(text_layer_from_text(
        page_no,
        page.text().ok(),
        quarters,
        unrotated,
    ))
}

/// A camada de texto a partir do que o Pdfium entregou. `None` é falha de
/// extração: a página não entra na busca, então a cobertura é **parcial** —
/// dizer `Whole` ali esconderia um termo que só existe nela, o mesmo silêncio
/// que o teto fecha com `Skipped`.
fn text_layer_from_text(
    page_no: PageNo,
    text: Option<PdfPageText<'_>>,
    quarters: u8,
    unrotated: MediaBox,
) -> (TextLayer, TextRead) {
    let Some(text) = text else {
        return (empty_layer(page_no), TextRead::Skipped);
    };
    let chars = text.chars();
    // `count` é a contagem do Pdfium (barata); o teto corta a página que passa
    // dele sem ler nem reter o resto. A página entre os dois tetos continua
    // pesquisável só até o corte: `TextRead::Capped` diz isso na tela.
    let found = chars.len();
    let count = found.min(MAX_PAGE_TEXT_CHARS);
    // Capacidade pela contagem de caracteres: subdimensiona em página com
    // acento, mas a realocação que sobra custa 0,11 µs por página, contra
    // 8 µs de uma passada que meça os bytes antes.
    let mut plain = String::with_capacity(count);
    let mut glyphs = Vec::with_capacity(count);
    let mut buf = [0u8; 4];
    for ch in chars.iter().take(count) {
        // ASCII não tem o que normalizar; o não-ASCII mantém o NFC do
        // comportamento antigo, mas sem alocar `String` por glifo.
        let len = match ch.unicode_char() {
            Some(c) => push_normalized(&mut plain, c, &mut buf),
            None => 0,
        };
        if len == 0 {
            continue;
        }
        glyphs.push(Glyph::with_len(
            len,
            turned_quad(quad_from_char(&ch), quarters, unrotated),
        ));
    }
    // Páginas ficam em memória (a busca lê o documento todo): sem folga.
    plain.shrink_to_fit();
    glyphs.shrink_to_fit();
    // Sem segunda NFC no `plain` (#79): compor aqui encolheria os bytes
    // contra os clusters e o quad do hit cairia no glifo errado em NFD.
    (
        TextLayer::new(page_no, plain, glyphs),
        if found > MAX_PAGE_TEXT_CHARS {
            TextRead::Capped
        } else {
            TextRead::Whole
        },
    )
}

///
/// shortcut: conta objetos, não caracteres; um objeto com milhões de
/// caracteres ainda chega no `text page`. Suba para medir bytes quando
/// aparecer PDF com poucos objetos e muito texto.
fn text_objects(page: &PdfPage<'_>) -> usize {
    page.objects()
        .iter()
        .filter(|object| object.object_type() == PdfPageObjectType::Text)
        .count()
}

/// Falha de extração não é leitura completa: a página que o Pdfium não
/// entregou não entra na busca, então a cobertura é parcial — `Whole` ali
/// faria o contador dizer "documento inteiro" com um buraco dentro.
#[test]
fn a_page_whose_text_extraction_failed_is_partial_coverage() {
    let (layer, read) = text_layer_from_text(
        PageNo::first(),
        None,
        0,
        MediaBox {
            width: 200.0,
            height: 200.0,
        },
    );
    assert!(layer.plain.is_empty());
    assert_eq!(read, TextRead::Skipped);
}

fn empty_layer(page_no: PageNo) -> TextLayer {
    TextLayer::new(page_no, String::new(), Vec::new())
}

/// Escreve `c` em `plain` em UTF-8, com NFC no não-ASCII como o
/// `unicode_string().nfc()` antigo; devolve quantos bytes entraram.
fn push_normalized(plain: &mut String, c: char, buf: &mut [u8; 4]) -> usize {
    let start = plain.len();
    let piece = c.encode_utf8(buf);
    if c.is_ascii() {
        plain.push_str(piece);
    } else {
        plain.extend(piece.chars().nfc());
    }
    plain.len() - start
}

fn quad_from_char(ch: &PdfPageTextChar<'_>) -> Quad {
    match ch.tight_bounds() {
        Ok(rect) => Quad::from_rect(
            rect.left().value,
            rect.bottom().value,
            rect.right().value,
            rect.top().value,
        ),
        Err(_) => Quad::from_rect(0.0, 0.0, 0.0, 0.0),
    }
}

/// Domain message for a Pdfium open failure — no Debug dump, no outer UI prefix.
fn open_pdfium_error(err: PdfiumError) -> String {
    match err {
        PdfiumError::PdfiumLibraryInternalError(inner) => match inner {
            PdfiumInternalError::PasswordError => OPEN_PASSWORD.to_string(),
            PdfiumInternalError::FormatError => OPEN_FORMAT.to_string(),
            PdfiumInternalError::FileError => OPEN_FILE.to_string(),
            PdfiumInternalError::SecurityError => OPEN_SECURITY.to_string(),
            _ => OPEN_FAILED.to_string(),
        },
        _ => OPEN_FAILED.to_string(),
    }
}

/// Linhas do PDF sintético de `synthetic_rotated_text_pdf`: o texto vive
/// no espaço sem `/Rotate` (canto superior esquerdo de uma folha retrato).
#[cfg(test)]
const ROTATED_TEXT_LINES: [&str; 3] = [
    "Rotated page block, first line",
    "Rotated page block, second line",
    "Rotated page block, third line",
];

/// PDF gerado no teste: uma página 595×842 com três linhas de texto em
/// posições conhecidas e o `/Rotate` pedido (`public/samples/` é read-only).
#[cfg(test)]
pub(crate) fn synthetic_rotated_text_pdf(rotate: i32) -> Arc<[u8]> {
    use pdf_writer::{Content, Finish, Name, Pdf, Rect, Ref, Str};
    let mut pdf = Pdf::new();
    let catalog = Ref::new(1);
    let tree = Ref::new(2);
    let page_id = Ref::new(3);
    let content_id = Ref::new(4);
    let font_id = Ref::new(5);
    pdf.catalog(catalog).pages(tree);
    pdf.pages(tree).kids([page_id]).count(1);
    {
        let mut page = pdf.page(page_id);
        page.media_box(Rect::new(0.0, 0.0, 595.0, 842.0))
            .parent(tree)
            .contents(content_id)
            .rotate(rotate);
        let mut resources = page.resources();
        resources.fonts().pair(Name(b"F1"), font_id);
        resources.finish();
        page.finish();
    }
    {
        let mut font = pdf.type1_font(font_id);
        font.base_font(Name(b"Helvetica"));
        font.encoding_predefined(Name(b"WinAnsiEncoding"));
        font.finish();
    }
    let mut content = Content::new();
    for (line, text) in ROTATED_TEXT_LINES.iter().enumerate() {
        content.begin_text();
        content.set_font(Name(b"F1"), 12.0);
        content.set_text_matrix([1.0, 0.0, 0.0, 1.0, 80.0, 760.0 - 18.0 * line as f32]);
        content.show(Str(text.as_bytes()));
        content.end_text();
    }
    pdf.stream(content_id, &content.finish());
    Arc::from(pdf.finish())
}

/// Caixa da tinta (pixels escuros) de um bitmap renderizado, em px. Só para
/// os testes: é a única fonte de verdade que não vem do próprio overlay.
#[cfg(test)]
pub(crate) fn ink_bounds(bitmap: &crate::page::Bitmap) -> Option<(f32, f32, f32, f32)> {
    let mut bounds: Option<(f32, f32, f32, f32)> = None;
    for row in 0..bitmap.height {
        for col in 0..bitmap.width {
            let i = (row as usize * bitmap.width as usize + col as usize) * 4;
            let [r, g, b, a] = [
                bitmap.rgba[i],
                bitmap.rgba[i + 1],
                bitmap.rgba[i + 2],
                bitmap.rgba[i + 3],
            ];
            let luma = (u32::from(r) + u32::from(g) + u32::from(b)) / 3;
            if a > 0 && luma < 128 {
                let (x, y) = (col as f32, row as f32);
                bounds = Some(match bounds {
                    None => (x, y, x, y),
                    Some((l, t, r_, b_)) => (l.min(x), t.min(y), r_.max(x), b_.max(y)),
                });
            }
        }
    }
    bounds
}

/// PDF de teste com link interno de verdade: página 1 mostra
/// `SALTE AQUI` com um `/Link` sobre o texto (destino nos dois `/XYZ` de
/// `dests`) e página 2 é o destino. `rotations` escreve o `/Rotate` de
/// origem e de destino: o giro de uma não pode contaminar o outro.
#[cfg(test)]
pub(crate) fn link_fixture(rotations: [i32; 2], dests: [(f32, f32); 2]) -> Arc<[u8]> {
    use pdf_writer::types::{ActionType, AnnotationType};
    use pdf_writer::writers::Type1Font;
    use pdf_writer::{Content, Finish, Name, Pdf, Rect, Ref, Str};
    let mut pdf = Pdf::new();
    let (catalog, tree) = (Ref::new(1), Ref::new(2));
    let (page1, content1) = (Ref::new(3), Ref::new(4));
    let (page2, content2) = (Ref::new(5), Ref::new(6));
    let (over_text, below) = (Ref::new(7), Ref::new(8));
    let font = Ref::new(9);
    // Terceira página só para o destino poder centralizar: com duas, a
    // rolagem do meio da última página encosta no fim do documento.
    let (page3, content3) = (Ref::new(10), Ref::new(11));
    pdf.catalog(catalog).pages(tree);
    pdf.pages(tree).kids([page1, page2, page3]).count(3);
    {
        let mut page = pdf.page(page1);
        page.media_box(Rect::new(0.0, 0.0, 612.0, 792.0))
            .parent(tree)
            .contents(content1)
            .rotate(rotations[0])
            .annotations([over_text, below]);
        page.resources().fonts().pair(Name(b"F1"), font);
        page.finish();
    }
    {
        let mut page = pdf.page(page2);
        page.media_box(Rect::new(0.0, 0.0, 612.0, 792.0))
            .parent(tree)
            .contents(content2)
            .rotate(rotations[1]);
        page.finish();
    }
    {
        let mut page = pdf.page(page3);
        page.media_box(Rect::new(0.0, 0.0, 612.0, 792.0))
            .parent(tree)
            .contents(content3);
        page.finish();
    }
    pdf.indirect(font)
        .start::<Type1Font>()
        .base_font(Name(b"Helvetica"))
        .encoding_predefined(Name(b"WinAnsiEncoding"));
    let mut first = Content::new();
    first.set_fill_rgb(1.0, 1.0, 1.0);
    first.rect(0.0, 0.0, 612.0, 792.0);
    first.fill_nonzero();
    first.set_fill_rgb(0.0, 0.0, 0.0);
    first.begin_text();
    first.set_font(Name(b"F1"), 24.0);
    first.next_line(60.0, 700.0);
    first.show(Str(b"SALTE AQUI"));
    first.end_text();
    pdf.stream(content1, &first.finish());
    let mut second = Content::new();
    second.set_fill_rgb(1.0, 1.0, 1.0);
    second.rect(0.0, 0.0, 612.0, 792.0);
    second.fill_nonzero();
    second.set_fill_rgb(0.1, 0.1, 0.1);
    second.rect(0.0, 740.0, 612.0, 792.0);
    second.fill_nonzero();
    pdf.stream(content2, &second.finish());
    let mut third = Content::new();
    third.set_fill_rgb(1.0, 1.0, 1.0);
    third.rect(0.0, 0.0, 612.0, 792.0);
    third.fill_nonzero();
    pdf.stream(content3, &third.finish());
    // Os `/Link` e o texto moram no espaço sem giro: é o `/Rotate` que os
    // leva à mesma posição na tela, e é isso que o teste confere.
    for (id, rect, (x, y)) in [
        (over_text, Rect::new(50.0, 688.0, 300.0, 732.0), dests[0]),
        (below, Rect::new(50.0, 600.0, 300.0, 640.0), dests[1]),
    ] {
        let mut link = pdf.annotation(id);
        link.subtype(AnnotationType::Link).rect(rect);
        link.action()
            .action_type(ActionType::GoTo)
            .destination()
            .page(page2)
            .xyz(x, y, None);
        link.finish();
    }
    Arc::from(pdf.finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::TextRange;

    fn assert_send_sync<T: Send + Sync>() {}

    #[test]
    fn rotation_for_maps_quarter_turns_clockwise() {
        assert_eq!(rotation_for(0), PdfPageRenderRotation::None);
        assert_eq!(rotation_for(1), PdfPageRenderRotation::Degrees90);
        assert_eq!(rotation_for(2), PdfPageRenderRotation::Degrees180);
        assert_eq!(rotation_for(3), PdfPageRenderRotation::Degrees270);
        assert_eq!(rotation_for(5), PdfPageRenderRotation::Degrees90);
    }

    #[test]
    fn open_pdfium_error_maps_password_without_debug() {
        let msg = open_pdfium_error(PdfiumError::PdfiumLibraryInternalError(
            PdfiumInternalError::PasswordError,
        ));
        assert_eq!(msg, OPEN_PASSWORD);
        assert!(!msg.contains("Pdfium"));
        assert!(!msg.contains("PasswordError"));
    }

    #[test]
    fn engine_handle_is_send_sync_for_tasks() {
        // A sessão move clones do engine para `Task::perform` + `spawn_blocking`.
        assert_send_sync::<PdfiumEngine>();
    }

    #[test]
    fn queue_serves_visible_before_queued_background() {
        let shared = Shared::default();
        let (reply, _answers) = mpsc::channel();
        let render = |background: bool| Request::Render {
            doc_id: 1,
            page: PageNo::first(),
            scale: Scale::from_factor(1.0),
            rotation: 0,
            background,
            region: None,
            reply: reply.clone(),
        };
        for _ in 0..3 {
            shared.send(render(true)).expect("fila aberta");
        }
        shared.send(render(false)).expect("fila aberta");
        let first = shared.next().expect("primeiro da fila");
        assert!(!first.is_background(), "o visível furou a fila");
        // Dentro da classe a ordem é a de chegada.
        for _ in 0..3 {
            let next = shared.next().expect("segundo plano");
            assert!(next.is_background());
        }
    }

    /// Worker que morre por pânico fecha a fila: o pedido seguinte é recusado
    /// em vez de ficar na fila esperando uma resposta que nunca vem.
    #[test]
    fn send_refuses_after_the_worker_died() {
        let shared = Arc::new(Shared::default());
        let worker = shared.clone();
        let handle = std::thread::spawn(move || {
            // O mesmo invólucro que a thread do motor usa: se o guard sair de
            // lá, este teste falha.
            serve_with_guard(&worker, |_| panic!("worker morre"));
        });
        assert!(handle.join().is_err());
        let err = shared
            .send(Request::Close { doc_id: 1 })
            .expect_err("fila fechada devia recusar");
        assert_eq!(err.to_string(), WORKER_GONE);
    }

    /// Fixture de `scripts/generate_samples.py` (`public/samples/` é read-only:
    /// o PDF nunca é editado à mão).
    fn sample_engine(name: &str) -> Option<PdfiumEngine> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../public/samples")
            .join(name);
        let bytes = std::fs::read(path).ok()?;
        PdfiumEngine::open(Arc::from(bytes.as_slice())).ok()
    }

    #[test]
    fn media_boxes_match_each_page_without_text() {
        let Some(engine) = sample_engine("sumario-folio.pdf") else {
            return;
        };
        let boxes = engine.media_boxes().expect("caixas");
        assert!(engine.page_count() > 1);
        assert_eq!(boxes.len() as u32, engine.page_count());
        for (index, box_) in boxes.iter().enumerate() {
            let media = engine
                .page_data(PageNo::from_index(index as u32))
                .expect("page data")
                .media;
            assert!((box_.width - media.width).abs() < 0.01);
            assert!((box_.height - media.height).abs() < 0.01);
            assert!(box_.width > 1.0 && box_.height > 1.0);
        }
    }

    /// PDF gerado no teste (`public/samples/` é read-only): uma página por
    /// `(largura, altura, /Rotate)`, cada uma pintada de vermelho puro.
    fn synthetic_pdf(pages: &[(f32, f32, i32)]) -> Arc<[u8]> {
        use pdf_writer::{Content, Finish, Pdf, Rect, Ref};
        let mut pdf = Pdf::new();
        let catalog = Ref::new(1);
        let tree = Ref::new(2);
        let ids: Vec<(Ref, Ref)> = (0..pages.len() as i32)
            .map(|i| (Ref::new(3 + 2 * i), Ref::new(4 + 2 * i)))
            .collect();
        pdf.catalog(catalog).pages(tree);
        pdf.pages(tree)
            .kids(ids.iter().map(|(page, _)| *page))
            .count(pages.len() as i32);
        for (&(width, height, rotate), &(page_id, content_id)) in pages.iter().zip(&ids) {
            let mut page = pdf.page(page_id);
            page.media_box(Rect::new(0.0, 0.0, width, height))
                .parent(tree)
                .contents(content_id)
                .rotate(rotate);
            page.finish();
            let mut content = Content::new();
            content.set_fill_rgb(1.0, 0.0, 0.0);
            content.rect(0.0, 0.0, width, height);
            content.fill_nonzero();
            pdf.stream(content_id, &content.finish());
        }
        Arc::from(pdf.finish())
    }

    /// PDF gerado no teste com quatro links na página 1: salto interno pela
    /// ação `/A` (página 2, `/XYZ` com topo), salto interno declarado direto
    /// no `/Dest` (sem `/A`), `/URI` e destino nomeado inexistente. Os dois
    /// últimos não podem chegar à sessão.
    fn synthetic_link_pdf() -> Arc<[u8]> {
        use pdf_writer::types::{ActionType, AnnotationType};
        use pdf_writer::{Content, Finish, Name, Pdf, Rect, Ref, Str};
        let mut pdf = Pdf::new();
        let catalog = Ref::new(1);
        let tree = Ref::new(2);
        let (page1, content1) = (Ref::new(3), Ref::new(4));
        let (page2, content2) = (Ref::new(5), Ref::new(6));
        let (inner, web, broken, direct) = (Ref::new(7), Ref::new(8), Ref::new(9), Ref::new(10));
        pdf.catalog(catalog).pages(tree);
        pdf.pages(tree).kids([page1, page2]).count(2);
        let mut page = pdf.page(page1);
        page.media_box(Rect::new(0.0, 0.0, 612.0, 792.0))
            .parent(tree)
            .contents(content1)
            .annotations([inner, web, broken, direct]);
        page.finish();
        let mut second = pdf.page(page2);
        second
            .media_box(Rect::new(0.0, 0.0, 612.0, 792.0))
            .parent(tree)
            .contents(content2);
        second.finish();
        for content_id in [content1, content2] {
            let mut content = Content::new();
            content.set_fill_rgb(1.0, 1.0, 1.0);
            content.rect(0.0, 0.0, 612.0, 792.0);
            content.fill_nonzero();
            pdf.stream(content_id, &content.finish());
        }
        let mut link = pdf.annotation(inner);
        link.subtype(AnnotationType::Link)
            .rect(Rect::new(72.0, 750.0, 260.0, 772.0));
        link.action()
            .action_type(ActionType::GoTo)
            .destination()
            .page(page2)
            .xyz(0.0, 700.0, None);
        link.finish();
        let mut link = pdf.annotation(web);
        link.subtype(AnnotationType::Link)
            .rect(Rect::new(72.0, 700.0, 260.0, 722.0));
        link.action()
            .action_type(ActionType::Uri)
            .uri(Str(b"https://example.com"));
        link.finish();
        let mut link = pdf.annotation(broken);
        link.subtype(AnnotationType::Link)
            .rect(Rect::new(72.0, 650.0, 260.0, 672.0));
        link.action()
            .action_type(ActionType::GoTo)
            .destination_named(Name(b"nope"));
        link.finish();
        // Sem `/A`: o salto mora no `/Dest` do próprio link, como escrevem
        // geradores mais antigos.
        let mut link = pdf.annotation(direct);
        link.subtype(AnnotationType::Link)
            .rect(Rect::new(72.0, 600.0, 260.0, 622.0));
        link.insert(Name(b"Dest"))
            .array()
            .item(page2)
            .item(Name(b"XYZ"))
            .items([0.0, 400.0, 0.0]);
        link.finish();
        Arc::from(pdf.finish())
    }

    #[test]
    fn internal_links_come_with_target_page_and_top() {
        let Ok(engine) = PdfiumEngine::open(synthetic_link_pdf()) else {
            return; // sem Pdfium ao lado do binário de teste
        };
        let links = engine.page_data(PageNo::first()).expect("page data").links;
        assert_eq!(
            links.len(),
            2,
            "só os dois saltos internos viram link: {links:?}"
        );
        // Ordem de criação: `/A /GoTo` primeiro, `/Dest` direto depois.
        let action = links[0];
        assert_eq!(action.dest.page, PageNo::from_index(1));
        assert_eq!(action.dest.top, Some(700.0));
        assert!((action.rect.x0 - 72.0).abs() < 0.01, "{action:?}");
        assert!((action.rect.y2 - 772.0).abs() < 0.01, "{action:?}");
        let direct = links[1];
        assert_eq!(direct.dest.page, PageNo::from_index(1), "/Dest sem /A");
        assert_eq!(direct.dest.top, Some(400.0), "/XYZ do /Dest");
        assert!((direct.rect.y0 - 600.0).abs() < 0.01, "{direct:?}");
        let second = engine
            .page_data(PageNo::from_index(1))
            .expect("página 2")
            .links;
        assert!(second.is_empty(), "página sem link: {second:?}");
        // Nenhuma fixture do repo tem link: o caminho novo não muda nada nelas.
        for name in [
            "guia-folio.pdf",
            "sumario-folio.pdf",
            "contrato-assinado.pdf",
        ] {
            let Some(sample) = sample_engine(name) else {
                continue;
            };
            let links = sample.page_data(PageNo::first()).expect("page data").links;
            assert!(links.is_empty(), "{name} ganhou link: {links:?}");
        }
    }

    /// O retângulo do `/Link` e o texto moram no espaço sem giro da página; a
    /// vista desenha os dois depois do `/Rotate`. Clicar na palavra visível
    /// tem de achar o link em qualquer giro de origem.
    #[test]
    fn rotated_page_keeps_text_and_link_rect_in_the_same_space() {
        use crate::page::link_at;
        for origin in [0, 90, 180, 270] {
            let fixture = link_fixture([origin, 0], [(100.0, 700.0), (0.0, 400.0)]);
            let Ok(engine) = PdfiumEngine::open(fixture) else {
                return; // sem Pdfium ao lado do binário de teste
            };
            let data = engine.page_data(PageNo::first()).expect("page data");
            assert!(
                data.text.plain.contains("SALTE"),
                "/Rotate {origin}: texto não extraído ({:?})",
                data.text.plain
            );
            assert_eq!(data.links.len(), 2, "/Rotate {origin}");
            let glyphs = &data.text.glyphs;
            let middle = &glyphs[glyphs.len() / 2];
            let quad = middle.quad();
            let center = [
                (quad.x0 + quad.x1 + quad.x2 + quad.x3) / 4.0,
                (quad.y0 + quad.y1 + quad.y2 + quad.y3) / 4.0,
            ];
            let hit = link_at(&data.links, center).unwrap_or_else(|| {
                panic!("/Rotate {origin}: clique no texto em {center:?} não achou link")
            });
            assert_eq!(hit.dest.page, PageNo::from_index(1), "/Rotate {origin}");
            assert_eq!(hit.dest.top, Some(700.0), "/Rotate {origin}");
        }
    }

    /// O `/XYZ` do destino está no espaço sem giro da página de **destino**,
    /// que pode girar diferente da origem. Conta à mão para uma página
    /// carta (612×792): 90° horário leva `(x, y)` a `(y, 612 − x)`, 180° a
    /// `(612 − x, 792 − y)` e 270° a `(792 − y, x)`.
    #[test]
    fn dest_top_follows_the_rotation_of_the_destination_page() {
        for (rotation, expected) in [(0, 700.0), (90, 512.0), (180, 92.0), (270, 100.0)] {
            let fixture = link_fixture([0, rotation], [(100.0, 700.0), (0.0, 400.0)]);
            let Ok(engine) = PdfiumEngine::open(fixture) else {
                return; // sem Pdfium ao lado do binário de teste
            };
            let links = engine.page_data(PageNo::first()).expect("page data").links;
            assert_eq!(
                links[0].dest.top,
                Some(expected),
                "destino com /Rotate {rotation}"
            );
            // Sem `x` no `/XYZ` o ponto conta como `x = 0`, e o topo gira
            // igual: 400 → 612 (90°), 392 (180°) e 0 (270°).
            assert_eq!(
                links[1].dest.top,
                Some(match rotation {
                    0 => 400.0,
                    90 => 612.0,
                    180 => 392.0,
                    _ => 0.0,
                }),
                "destino em x=0 com /Rotate {rotation}"
            );
        }
    }

    /// PDF gerado no teste com `/PageLabels`: cada seção é
    /// `(primeira página, prefixo, estilo)` — estilo `None` escreve só o
    /// prefixo literal, o que produz rótulos repetidos.
    fn synthetic_labeled_pdf(pages: usize, sections: &[(i32, &str, Option<&str>)]) -> Arc<[u8]> {
        use pdf_writer::writers::PageLabel;
        use pdf_writer::{Content, Finish, Name, Pdf, Rect, Ref, TextStr};
        let mut pdf = Pdf::new();
        let catalog = Ref::new(1);
        let tree = Ref::new(2);
        let ids: Vec<(Ref, Ref)> = (0..pages as i32)
            .map(|i| (Ref::new(3 + 2 * i), Ref::new(4 + 2 * i)))
            .collect();
        {
            let mut catalog = pdf.catalog(catalog);
            catalog.pages(tree);
            if !sections.is_empty() {
                let base = 3 + 2 * pages as i32;
                let mut labels = catalog.page_labels();
                let mut nums = labels.nums();
                for (section, (start, _, _)) in sections.iter().enumerate() {
                    nums.insert(*start, Ref::new(base + section as i32));
                }
            }
        }
        pdf.pages(tree)
            .kids(ids.iter().map(|(page, _)| *page))
            .count(pages as i32);
        for &(page_id, content_id) in &ids {
            let mut page = pdf.page(page_id);
            page.media_box(Rect::new(0.0, 0.0, 200.0, 200.0))
                .parent(tree)
                .contents(content_id);
            page.finish();
            let mut content = Content::new();
            content.set_fill_rgb(1.0, 1.0, 1.0);
            content.rect(0.0, 0.0, 200.0, 200.0);
            content.fill_nonzero();
            pdf.stream(content_id, &content.finish());
        }
        for (section, (_, prefix, style)) in sections.iter().enumerate() {
            let base = 3 + 2 * pages as i32;
            let mut label = pdf
                .indirect(Ref::new(base + section as i32))
                .start::<PageLabel>();
            label.prefix(TextStr(prefix));
            if let Some(style) = style {
                label.pair(Name(b"S"), Name(style.as_bytes()));
            }
        }
        Arc::from(pdf.finish())
    }

    #[test]
    fn page_labels_come_from_the_document_number_tree() {
        let labeled = synthetic_labeled_pdf(4, &[(0, "", Some("r")), (2, "capa ", None)]);
        let Ok(engine) = PdfiumEngine::open(labeled) else {
            return; // sem Pdfium ao lado do binário de teste
        };
        let labels = engine.labels().expect("rótulos");
        assert_eq!(labels.label(PageNo::first()), Some("i"));
        assert_eq!(labels.label(PageNo::from_index(1)), Some("ii"));
        // Seção só de prefixo: o texto vem literal (espaço das pontas fora).
        assert_eq!(labels.label(PageNo::from_index(2)), Some("capa"));
        assert_eq!(labels.titled(PageNo::from_index(1)), "ii · 2");
    }

    #[test]
    fn repeated_labels_and_absent_labels_both_read_cleanly() {
        let repeated = synthetic_labeled_pdf(4, &[(0, "", Some("r")), (2, "", Some("r"))]);
        let Ok(engine) = PdfiumEngine::open(repeated) else {
            return;
        };
        let labels = engine.labels().expect("rótulos");
        assert_eq!(
            labels.find("i", 4),
            crate::labels::PageQuery::Ambiguous {
                physical: None,
                labels: vec![PageNo::first(), PageNo::from_index(2)],
            }
        );

        // Sem `/PageLabels` a extração é vazia e nada muda na leitura.
        let Ok(plain) = PdfiumEngine::open(synthetic_pdf(&[(200.0, 200.0, 0)])) else {
            return;
        };
        let labels = plain.labels().expect("rótulos");
        assert!(!labels.has_any());
        assert_eq!(labels.display(PageNo::first()), "1");
    }

    #[test]
    fn control_character_label_is_ignored_not_shown() {
        let bytes = synthetic_labeled_pdf(2, &[(0, "\u{1}", None)]);
        let Ok(engine) = PdfiumEngine::open(bytes) else {
            return;
        };
        let labels = engine.labels().expect("rótulos");
        assert_eq!(labels.label(PageNo::first()), None);
        assert_eq!(labels.display(PageNo::first()), "1");
        assert!(!labels.has_any());
    }

    #[test]
    fn media_boxes_by_index_match_loaded_pages_with_rotate() {
        let pages = [(612.0, 792.0, 0), (612.0, 792.0, 90), (300.0, 200.0, 270)];
        let Ok(engine) = PdfiumEngine::open(synthetic_pdf(&pages)) else {
            return; // sem Pdfium ao lado do binário de teste
        };
        let boxes = engine.media_boxes().expect("caixas");
        assert_eq!(boxes.len(), pages.len());
        for (index, box_) in boxes.iter().enumerate() {
            let media = engine
                .page_data(PageNo::from_index(index as u32))
                .expect("page data")
                .media;
            assert!((box_.width - media.width).abs() < 0.01, "página {index}");
            assert!((box_.height - media.height).abs() < 0.01, "página {index}");
        }
        // `/Rotate 90` troca os lados, como `media_of` (página carregada).
        assert!((boxes[1].width - 792.0).abs() < 0.01);
        assert!((boxes[1].height - 612.0).abs() < 0.01);
    }

    fn rect_area(r: (f32, f32, f32, f32)) -> f32 {
        ((r.2 - r.0).max(0.0)) * ((r.3 - r.1).max(0.0))
    }

    fn rect_intersection(a: (f32, f32, f32, f32), b: (f32, f32, f32, f32)) -> f32 {
        let w = (a.2.min(b.2) - a.0.max(b.0)).max(0.0);
        let h = (a.3.min(b.3) - a.1.max(b.1)).max(0.0);
        w * h
    }

    /// CLA-138: numa página com `/Rotate` o Pdfium entrega a mídia girada e o
    /// texto sem giro; sem normalizar, o retângulo do texto cai fora da folha
    /// e a seleção não acha o glifo clicado. Aqui o quad exibido tem de cobrir
    /// a tinta que o render mostra, nas quatro voltas da vista.
    #[test]
    fn native_rotate_puts_text_where_the_render_shows_it() {
        for rotate in [0, 90, 180, 270] {
            let Ok(engine) = PdfiumEngine::open(synthetic_rotated_text_pdf(rotate)) else {
                return; // sem Pdfium ao lado do binário de teste
            };
            let page = PageNo::first();
            let data = engine.page_data(page).expect("page data");
            let (media, layer) = (data.media, data.text);
            assert!(!layer.glyphs.is_empty(), "/Rotate {rotate}: sem texto");
            for step in 0..4u8 {
                let surface = engine
                    .render(page, Scale::from_factor(1.0), step)
                    .expect("render");
                let (bw, bh) = (surface.bitmap.width as f32, surface.bitmap.height as f32);
                let ink = ink_bounds(&surface.bitmap)
                    .unwrap_or_else(|| panic!("/Rotate {rotate} vista {step}: bitmap sem tinta"));
                let mut covered: Option<(f32, f32, f32, f32)> = None;
                for glyph in &layer.glyphs {
                    let [x, y, w, h] =
                        crate::session::display_rect(glyph.quad(), media, step, bw, bh);
                    let rect = (x, y, x + w, y + h);
                    assert!(
                        x >= -1.0 && y >= -1.0 && x + w <= bw + 1.0 && y + h <= bh + 1.0,
                        "/Rotate {rotate} vista {step}: quad fora da folha {rect:?} em {bw}×{bh}"
                    );
                    covered = Some(match covered {
                        None => rect,
                        Some((l, t, r, b)) => (l.min(x), t.min(y), r.max(x + w), b.max(y + h)),
                    });
                }
                let covered = covered.expect("há glifos");
                let overlap = rect_intersection(covered, ink);
                let union = rect_area(covered) + rect_area(ink) - overlap;
                let iou = overlap / union.max(1.0);
                assert!(
                    iou > 0.5,
                    "/Rotate {rotate} vista {step}: texto {covered:?} não cobre a tinta {ink:?} (IoU {iou:.3})"
                );
            }
        }
    }

    /// CLA-138, caminho de volta: o `/QuadPoints` salvo tem de continuar no
    /// espaço do arquivo (sem `/Rotate`), em qualquer dos quatro giros — e a
    /// janela esperada vem do PDF gerado, não de uma conta com a mesma
    /// transformação que a produção usa.
    #[test]
    fn save_copy_keeps_marks_on_every_native_rotation() {
        use crate::session::{AnnotColor, TextRange};
        let page = PageNo::first();
        // Texto do `synthetic_rotated_text_pdf`: x = 80, 12 pt, baselines
        // 760/742/724 — a mesma caixa em espaço de página nas quatro fixtures.
        let window = (55.0f32, 690.0f32, 285.0f32, 800.0f32);
        let unrotated = MediaBox {
            width: 595.0,
            height: 842.0,
        };
        let inside = |quad: &Quad| {
            let (x0, y0, x1, y1) = quad_bounds(quad);
            (window.0..=window.2).contains(&x0)
                && (window.0..=window.2).contains(&x1)
                && (window.1..=window.3).contains(&y0)
                && (window.1..=window.3).contains(&y1)
        };
        for rotate in [0, 90, 180, 270] {
            let quarters = (rotate / 90) as u8;
            let Ok(engine) = PdfiumEngine::open(synthetic_rotated_text_pdf(rotate)) else {
                return; // sem Pdfium ao lado do binário de teste
            };
            let text = engine.page_data(page).expect("page data").text;
            // O Pdfium não lista as linhas na mesma ordem em toda rotação: no
            // 0 e no 180 os três primeiros glifos vêm da linha de y ≈ 760, no
            // 90 da de y ≈ 724, no 270 voltam à de 760. Não importa qual linha
            // entra, porque a janela cobre o bloco de texto inteiro e as duas
            // respostas erradas caem fora dela para qualquer das linhas — o
            // assert dos mutantes abaixo confere exatamente isso, no quad que
            // o arquivo devolveu. A marca é um retângulo só, a união deles.
            let Some(marked) = text
                .glyphs
                .iter()
                .take(3)
                .map(|g| g.quad())
                .reduce(|a, b| a.union(b))
            else {
                return;
            };
            let annotations = vec![
                Annotation {
                    id: 1,
                    page,
                    range: TextRange { start: 0, end: 3 },
                    quads: vec![marked],
                    kind: AnnotKind::Highlight,
                    color: AnnotColor::Green,
                    text: String::new(),
                    marker: None,
                },
                Annotation {
                    id: 2,
                    page,
                    range: TextRange { start: 0, end: 1 },
                    quads: vec![marked],
                    kind: AnnotKind::Note,
                    color: AnnotColor::Orange,
                    text: "nota".into(),
                    marker: None,
                },
            ];
            let saved = engine.save_copy(&annotations).expect("cópia marcada").bytes;
            let reread = PdfiumEngine::open(Arc::from(saved.as_slice())).expect("reabrir cópia");
            let stored = reread.annotations(page).expect("anotações salvas");
            let highlight = stored
                .iter()
                .find(|a| a.kind == AnnotKind::Highlight)
                .unwrap_or_else(|| panic!("/Rotate {rotate}: destaque não voltou do arquivo"));
            let file_quad = highlight.quads[0];
            assert!(
                inside(&file_quad),
                "/Rotate {rotate}: destaque gravado fora do texto, em {:?}",
                quad_bounds(&file_quad)
            );
            let note = stored
                .iter()
                .find(|a| a.kind == AnnotKind::Note)
                .unwrap_or_else(|| panic!("/Rotate {rotate}: nota não voltou do arquivo"));
            let (nx0, ny0, nx1, ny1) = note.bounds;
            // O quadrado de 20 pt da nota pode passar da borda da caixa.
            let note_window = (
                window.0 - 25.0,
                window.1 - 25.0,
                window.2 + 25.0,
                window.3 + 25.0,
            );
            assert!(
                (note_window.0..=note_window.2).contains(&nx0)
                    && (note_window.0..=note_window.2).contains(&nx1)
                    && (note_window.1..=note_window.3).contains(&ny0)
                    && (note_window.1..=note_window.3).contains(&ny1),
                "/Rotate {rotate}: nota gravada fora do texto, em {nx0},{ny0}..{nx1},{ny1}"
            );
            // O teste só morde se cada giro errado cair fora da janela: sem o
            // desfazer (valor de tela indo para o arquivo) e com o desfazer
            // aplicado duas vezes. Nos dois sentidos, nas quatro rotações.
            if rotate != 0 {
                for (name, mutant) in [
                    ("sem desfazer", turned_quad(file_quad, quarters, unrotated)),
                    (
                        "desfez duas vezes",
                        unturned_quad(file_quad, quarters, unrotated),
                    ),
                ] {
                    assert!(
                        !inside(&mutant),
                        "/Rotate {rotate}: {name} cairia na janela do texto — o teste não morde"
                    );
                }
            }
        }
    }

    #[test]
    fn thumbnail_crops_the_top_of_the_first_page() {
        let path = std::env::temp_dir().join(format!("tsuro-thumb-{}.pdf", std::process::id()));
        std::fs::write(&path, synthetic_pdf(&[(100.0, 200.0, 0)])).expect("pdf temporário");
        let thumb = PdfiumEngine::thumbnail(&path, 80, 0.75);
        let _ = std::fs::remove_file(&path);
        let Ok(thumb) = thumb else {
            return; // sem Pdfium ao lado do binário de teste
        };
        // 100×200 pt a 80 px de largura = 80×160; o recorte fica com o topo.
        assert_eq!((thumb.width, thumb.height), (80, 60));
        assert_eq!(thumb.rgba.len(), 80 * 60 * 4);
        assert_eq!(&thumb.rgba[..4], &[255, 0, 0, 255], "RGBA, como o render");
    }

    #[test]
    fn thumbnail_of_a_missing_file_is_an_error() {
        let path = std::env::temp_dir().join("tsuro-thumb-nao-existe.pdf");
        assert!(PdfiumEngine::thumbnail(&path, 80, 0.75).is_err());
    }

    /// O Pdfium empresta os bytes do `LiveDoc` (sem cópia): a worker tem de
    /// segurá-los enquanto o documento vive e soltá-los ao fechar.
    #[test]
    fn worker_keeps_bytes_while_open_and_drops_them_on_close() {
        let bytes = synthetic_pdf(&[(100.0, 100.0, 0)]);
        let weak = Arc::downgrade(&bytes);
        let Ok(engine) = PdfiumEngine::open(bytes) else {
            return;
        };
        assert!(weak.upgrade().is_some(), "a worker guarda os bytes");
        engine
            .render(PageNo::first(), Scale::from_factor(1.0), 0)
            .expect("render com os bytes só na worker");
        engine.close();
        // Canal em ordem: este pedido só volta depois do Close.
        assert!(engine.media(PageNo::first()).is_err(), "documento fechado");
        assert!(weak.upgrade().is_none(), "fechar solta os bytes");
    }

    /// Uma página com `lines` blocos de texto de `chars` caracteres, cada um
    /// numa linha própria: cada `BT`/`ET` vira um objeto de texto do Pdfium.
    fn dense_text_pdf(lines: usize, chars: usize) -> Arc<[u8]> {
        use pdf_writer::{Content, Name, Pdf, Rect, Ref, Str};
        let mut pdf = Pdf::new();
        let (catalog, tree, page, content_id, font) = (
            Ref::new(1),
            Ref::new(2),
            Ref::new(3),
            Ref::new(4),
            Ref::new(5),
        );
        pdf.catalog(catalog).pages(tree);
        pdf.pages(tree).kids([page]).count(1);
        pdf.page(page)
            .media_box(Rect::new(0.0, 0.0, 612.0, 792.0))
            .parent(tree)
            .contents(content_id);
        pdf.type1_font(font).base_font(Name(b"F1"));
        let text = "a".repeat(chars);
        let step = 780.0 / lines.max(1) as f32;
        let mut content = Content::new();
        for line in 0..lines {
            // Linha própria por bloco: sobrepostos, o Pdfium junta os
            // caracteres e a página vira uma linha só.
            content.begin_text();
            content.set_font(Name(b"F1"), 6.0);
            content.set_text_matrix([0.2, 0.0, 0.0, 0.2 * step, 5.0, 780.0 - line as f32 * step]);
            content.show(Str(text.as_bytes()));
            content.end_text();
        }
        pdf.stream(content_id, &content.finish());
        Arc::from(pdf.finish())
    }

    /// Página de texto além do teto corta em `MAX_PAGE_TEXT_CHARS` em vez de
    /// reter um glifo por caractere de tudo (CLA-126).
    #[test]
    fn dense_page_text_stops_at_the_char_cap() {
        let chars = 240_000;
        let Ok(engine) = PdfiumEngine::open(dense_text_pdf(400, chars / 400)) else {
            return;
        };
        let data = engine.page_data(PageNo::first()).expect("texto");
        let (layer, read) = (data.text, data.read);
        assert_eq!(read, TextRead::Capped, "página cortada no teto é parcial");
        let kept = layer.plain.chars().count();
        assert_eq!(kept, MAX_PAGE_TEXT_CHARS);
        assert!(
            kept < chars,
            "a página tinha {chars} caracteres e algo sobrou"
        );
        assert_eq!(layer.glyphs.len(), kept);
        let total: usize = layer.glyphs.iter().map(Glyph::byte_len).sum();
        assert_eq!(total, layer.plain.len(), "os glifos cobrem o plain cortado");
    }

    /// O guarda de objetos vale para os dois lados: abaixo dele a página
    /// mantém o texto, acima fica sem texto nenhum — o `text page` do Pdfium
    /// custaria gigabytes (CLA-126).
    #[test]
    fn dense_page_text_follows_the_object_cap() {
        // Literais, não o teto ± folga: mexer na constante não pode mover os
        // dois lados junto e deixar a suíte verde.
        let under = 9_000;
        let Ok(engine) = PdfiumEngine::open(dense_text_pdf(under, 1)) else {
            return;
        };
        let data = engine.page_data(PageNo::first()).expect("page data");
        let (layer, read) = (data.text, data.read);
        assert!(
            !layer.plain.is_empty(),
            "abaixo do teto o texto vem inteiro"
        );
        assert!(!layer.glyphs.is_empty());
        assert_eq!(
            read,
            TextRead::Whole,
            "abaixo dos dois tetos nada é parcial"
        );

        let over = 11_000;
        let Ok(engine) = PdfiumEngine::open(dense_text_pdf(over, 1)) else {
            return;
        };
        let data = engine.page_data(PageNo::first()).expect("page data");
        let (media, layer, read) = (data.media, data.text, data.read);
        assert_eq!(media.width, 612.0, "a página abre e sabe o tamanho");
        assert!(layer.plain.is_empty());
        assert!(layer.glyphs.is_empty());
        assert_eq!(
            read,
            TextRead::Skipped,
            "página pulada pelo guarda é parcial"
        );
    }

    /// Com a busca lendo o documento todo, cada byte por glifo conta: uma
    /// `String` + `Quad` por glifo davam ~117 B; o `Glyph` compacto, 20.
    #[test]
    fn glyph_stays_compact() {
        assert!(std::mem::size_of::<Glyph>() <= 20);
    }

    #[test]
    fn glyph_lengths_add_up_to_the_plain_text() {
        let Some(engine) = sample_engine("guia-folio.pdf") else {
            return;
        };
        let layer = engine.page_data(PageNo::first()).expect("texto").text;
        assert!(!layer.glyphs.is_empty());
        let total: usize = layer.glyphs.iter().map(Glyph::byte_len).sum();
        assert_eq!(total, layer.plain.len(), "cada byte do plain é de um glifo");
        let mut cursor = 0;
        for glyph in &layer.glyphs {
            cursor += glyph.byte_len();
            assert!(
                layer.plain.is_char_boundary(cursor),
                "glifo corta um caractere"
            );
        }
    }

    #[test]
    fn non_ascii_text_is_nfc_normalized() {
        let mut plain = String::new();
        let mut buf = [0u8; 4];
        // U+212B (ÅNGSTRÖM SIGN) descompõe para U+00C5 e recompõe em NFC;
        // sem o nfc() ficariam os 3 bytes do sinal original.
        assert_eq!(push_normalized(&mut plain, '\u{212B}', &mut buf), 2);
        assert_eq!(plain, "\u{00C5}");
    }

    #[test]
    fn media_reads_the_size_alone() {
        let pages = [(612.0, 792.0, 0), (300.0, 200.0, 90)];
        let Ok(engine) = PdfiumEngine::open(synthetic_pdf(&pages)) else {
            return;
        };
        for index in 0..pages.len() as u32 {
            let page = PageNo::from_index(index);
            let media = engine.media(page).expect("tamanho");
            let loaded = engine.page_data(page).expect("page data").media;
            assert!((media.width - loaded.width).abs() < 0.01);
            assert!((media.height - loaded.height).abs() < 0.01);
        }
        assert!(
            engine.media(PageNo::from_index(9)).is_err(),
            "fora do intervalo"
        );
    }

    #[test]
    fn render_writes_rgba_channel_order() {
        let Ok(engine) = PdfiumEngine::open(synthetic_pdf(&[(100.0, 100.0, 0)])) else {
            return;
        };
        let surface = engine
            .render(PageNo::first(), Scale::from_factor(1.0), 0)
            .expect("render");
        let bitmap = &surface.bitmap;
        assert_eq!(
            bitmap.rgba.len(),
            (bitmap.width * bitmap.height * 4) as usize
        );
        let center = ((bitmap.height / 2 * bitmap.width + bitmap.width / 2) * 4) as usize;
        // Vermelho puro em RGBA: o `image::Handle::from_rgba` da sessão conta
        // com o byte order invertido que o pdfium-render liga por padrão.
        assert_eq!(&bitmap.rgba[center..center + 4], &[255, 0, 0, 255]);
    }

    #[test]
    fn outline_reads_nested_bookmarks_with_pages() {
        let Some(engine) = sample_engine("sumario-folio.pdf") else {
            return; // sem Pdfium ao lado do binário de teste
        };
        let outline = engine
            .outline()
            .expect("leitura do outline")
            .expect("o fixture declara bookmarks");
        assert_eq!(outline.items.len(), 16);
        assert_eq!(outline.items[0].title, "1. Identificação das partes");
        assert_eq!(outline.items[0].page, PageNo::first());
        assert!(outline.items[0].children.is_empty());
        // Nó com filhos: título, página (0-based) e ordem dos filhos.
        let precos = &outline.items[3];
        assert_eq!(precos.title, "4. Preços e reajuste");
        assert_eq!(precos.page, PageNo::from_index(3));
        assert_eq!(precos.children.len(), 2);
        assert_eq!(precos.children[0].title, "4.1 Reajuste anual");
        assert_eq!(precos.children[1].title, "4.2 Revisão extraordinária");
        assert_eq!(precos.children[1].page, PageNo::from_index(3));
    }

    #[test]
    fn outline_is_none_for_pdf_without_bookmarks() {
        let Some(engine) = sample_engine("guia-folio.pdf") else {
            return;
        };
        // `None`, não árvore vazia: a aba Sumário só existe quando há outline.
        assert!(engine.outline().expect("leitura do outline").is_none());
    }

    #[test]
    fn frameworks_path_points_at_bundle_lib() {
        let exe = Path::new("/Applications/TsuruPDF.app/Contents/MacOS/TsuruPDF");
        let got = frameworks_lib_path(exe);
        assert_eq!(
            got.parent().and_then(|p| p.file_name()),
            Some(std::ffi::OsStr::new("Frameworks"))
        );
        assert_eq!(
            got.file_name(),
            Some(Pdfium::pdfium_platform_library_name().as_os_str())
        );
    }

    #[test]
    fn pdfium_candidates_stay_next_to_the_binary() {
        // Binário real do teste: absoluto em qualquer plataforma (um caminho
        // estilo macOS não é absoluto no Windows e quebrava este teste lá).
        let exe = std::env::current_exe().expect("test binary path");
        let dir = exe.parent().expect("test binary dir");
        let got = pdfium_candidates_for(&exe);
        assert!(got.iter().all(|p| p != Path::new(".") && p.is_absolute()));
        assert!(got.iter().any(|p| p
            .parent()
            .and_then(|d| d.file_name())
            .is_some_and(|n| n == "Frameworks")));
        assert!(got.iter().any(|p| p.parent() == Some(dir)));
    }

    #[test]
    fn open_propagates_worker_errors_without_hanging() {
        // Bytes vazios nunca abrem: sem Pdfium, falha no bind; com Pdfium,
        // falha no parse. Em ambos os casos o handshake da worker responde.
        let bytes: Arc<[u8]> = Arc::from(Vec::new());
        let result = PdfiumEngine::open(bytes);
        assert!(result.is_err(), "bytes vazios devem falhar");
    }

    #[test]
    fn pdfium_binds_when_ci_requires_it() {
        // Pela worker estática: um segundo `Pdfium::new` no processo travaria
        // no mutex global do pdfium-render (`InitLibrary` retém o lock) — o
        // gate abre um documento em vez de dar bind de novo.
        let Some(bytes) = sample_pdf_bytes() else {
            return;
        };
        match PdfiumEngine::open(bytes) {
            Ok(_) => {}
            Err(e) if std::env::var("CI").is_ok() => panic!("{e}"),
            Err(_) => {}
        }
    }

    fn sample_pdf_bytes() -> Option<Arc<[u8]>> {
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../public/samples/guia-folio.pdf");
        std::fs::read(path).ok().map(Arc::from)
    }

    /// Salva uma cópia com um highlight e uma nota reais (quads do text layer)
    /// e confere o read-back: mesmas coordenadas do texto, sem flip de Y, e a
    /// cor nomeada de cada marcação dentro do arquivo (#132).
    #[test]
    fn save_copy_writes_markup_and_note_in_session_coordinates() {
        use crate::session::AnnotColor;
        let Some(bytes) = sample_pdf_bytes() else {
            return;
        };
        let Ok(engine) = PdfiumEngine::open(bytes) else {
            return;
        };
        let page = PageNo::first();
        let data = engine.page_data(page).expect("page data");
        let (media, text) = (data.media, data.text);
        let quads: Vec<Quad> = text.glyphs.iter().take(3).map(|g| g.quad()).collect();
        let Some(first) = quads.first().copied() else {
            return;
        };
        let annotations = vec![
            Annotation {
                id: 1,
                page,
                range: TextRange {
                    start: 0,
                    end: quads.len(),
                },
                quads: quads.clone(),
                kind: AnnotKind::Highlight,
                color: crate::session::AnnotColor::Green,
                text: String::new(),
                marker: None,
            },
            Annotation {
                id: 2,
                page,
                range: TextRange { start: 0, end: 1 },
                quads: vec![first],
                kind: AnnotKind::Note,
                color: crate::session::AnnotColor::Orange,
                text: "nota do teste".into(),
                marker: None,
            },
            Annotation {
                id: 3,
                page,
                range: TextRange { start: 0, end: 1 },
                quads: vec![first],
                kind: AnnotKind::Underline,
                color: crate::session::AnnotColor::Blue,
                text: String::new(),
                marker: None,
            },
            Annotation {
                id: 4,
                page,
                range: TextRange { start: 0, end: 1 },
                quads: vec![first],
                kind: AnnotKind::Strikeout,
                color: crate::session::AnnotColor::Red,
                text: String::new(),
                marker: None,
            },
        ];

        let saved = engine.save_copy(&annotations).expect("cópia marcada");
        let saved = saved.bytes;
        assert!(!saved.is_empty(), "cópia marcada não pode ser vazia");
        // A cor nomeada precisa estar no arquivo: é o critério do F-MARC-05 que
        // só o PDF salvo prova (a tela pode pintar de um lado e o `save_copy`
        // gravar outro). Lida do dicionário da cópia, e não pelo Pdfium:
        // `FPDFAnnot_GetColor` recusa anotação com `/AP`, que o destaque agora
        // tem (CLA-71).
        let colors = annot_colors(&saved);
        let color_of = |kind: AnnotKind| {
            colors
                .iter()
                .find(|(got, _, _)| *got == kind)
                .map(|(_, color, _)| *color)
        };
        let icon_of = |kind: AnnotKind| {
            colors
                .iter()
                .find(|(got, _, _)| *got == kind)
                .and_then(|(_, _, icon)| *icon)
        };
        assert_eq!(
            color_of(AnnotKind::Highlight),
            Some(crate::kiri::annot_pdf_fill(AnnotColor::Green)),
            "highlight grava a cor escolhida em /C"
        );
        assert_eq!(
            icon_of(AnnotKind::Highlight),
            Some(crate::kiri::annot_pdf_fill(AnnotColor::Green)),
            "highlight grava a cor escolhida em /IC"
        );
        assert_eq!(
            color_of(AnnotKind::Underline),
            Some(crate::kiri::annot_pdf_stroke(AnnotColor::Blue)),
            "sublinhado grava a cor escolhida em /C"
        );
        assert_eq!(
            color_of(AnnotKind::Strikeout),
            Some(crate::kiri::annot_pdf_stroke(AnnotColor::Red)),
            "riscado grava a cor escolhida em /C"
        );
        assert_eq!(
            color_of(AnnotKind::Note),
            Some(crate::kiri::annot_pdf_fill(AnnotColor::Orange)),
            "nota grava a cor escolhida em /C, a que o ISO define para o ícone"
        );
        assert_eq!(
            icon_of(AnnotKind::Note),
            Some(crate::kiri::annot_pdf_fill(AnnotColor::Orange)),
            "nota grava a cor escolhida no ícone em /IC"
        );
        let pages = engine.page_count();
        engine.close();
        drop(engine);

        // Read-back pela worker: a cópia é reaberta como um novo documento
        // servido pelo mesmo `Pdfium` — um segundo `bind()` no processo
        // travaria para sempre no mutex global da biblioteca.
        let reopened =
            PdfiumEngine::open(Arc::from(saved)).expect("o motor precisa reabrir a cópia salva");
        assert_eq!(reopened.page_count(), pages);
        let re_media = reopened.page_data(page).expect("media da cópia").media;
        assert!((re_media.width - media.width).abs() < 0.5);
        assert!((re_media.height - media.height).abs() < 0.5);

        let stored = reopened.annotations(page).expect("anotações da cópia");
        assert_eq!(stored.len(), 4);
        let highlight = &stored[0];
        assert!(matches!(highlight.kind, AnnotKind::Highlight));
        assert_eq!(highlight.quads.len(), quads.len(), "um ponto por quad");
        for (index, (got, want)) in highlight.quads.iter().zip(quads.iter()).enumerate() {
            let (left, bottom, right, top) = quad_bounds(want);
            let (got_left, got_bottom, got_right, got_top) = quad_bounds(got);
            assert!(
                (got_left - left).abs() < 0.05 && (got_right - right).abs() < 0.05,
                "quad {index} horizontal: {got:?} vs {want:?}"
            );
            assert!(
                (got_bottom - bottom).abs() < 0.05 && (got_top - top).abs() < 0.05,
                "quad {index} vertical: {got:?} vs {want:?}"
            );
        }

        // Ordem de criação: marcações antes da renderização que gera o `/AP`,
        // nota depois dela. O índice da nota é o último.
        let note = &stored[3];
        assert!(matches!(note.kind, AnnotKind::Note));
        assert_eq!(note.text, "nota do teste");
        let (left, _, _, top) = quad_bounds(&first);
        assert!((note.bounds.0 - left).abs() < 0.05);
        assert!((note.bounds.3 - top).abs() < 0.05);
    }

    /// O ícone da nota no arquivo salvo tem de caber no marcador de
    /// `ANNOT_NOTE_SIDE`: sem `/AP`, o Pdfium reabre e desenha o ícone padrão
    /// (~20 pt) por cima do texto; com `/AP` e `/Rect` de 12 pt, o leitor
    /// reduz o desenho ao mesmo quadrado da sessão.
    #[test]
    fn save_copy_keeps_note_marker_compact_when_reopened() {
        let Some(bytes) = sample_pdf_bytes() else {
            return;
        };
        let Ok(engine) = PdfiumEngine::open(bytes) else {
            return;
        };
        let page = PageNo::first();
        let text = engine.page_data(page).expect("page data").text;
        let Some(first) = text.glyphs.first().map(|g| g.quad()) else {
            return;
        };
        let factor = 1.0;
        let scale = Scale::from_factor(factor);
        let before = engine.render(page, scale, 0).expect("render original");
        let annotations = vec![Annotation {
            id: 1,
            page,
            range: TextRange { start: 0, end: 1 },
            quads: vec![first],
            kind: AnnotKind::Note,
            color: crate::session::AnnotColor::Orange,
            text: "nota compacta".into(),
            marker: None,
        }];
        let saved = engine.save_copy(&annotations).expect("cópia marcada");
        let saved_bytes = saved.bytes;
        let raw = String::from_utf8_lossy(&saved_bytes);
        assert!(
            raw.contains("/AP<</N"),
            "a nota salva precisa do /AP para o leitor desenhar o ícone compacto"
        );
        engine.close();
        drop(engine);

        let reopened = PdfiumEngine::open(Arc::from(saved_bytes)).expect("reabrir a cópia");
        let stored = reopened.annotations(page).expect("anotações da cópia");
        assert_eq!(stored.len(), 1);
        let (left, _, right, top) = stored[0].bounds;
        assert!(
            (right - left - ANNOT_NOTE_SIDE).abs() < 0.05,
            "largura do /Rect da nota: {}",
            right - left
        );
        assert!(
            (top - stored[0].bounds.1 - ANNOT_NOTE_SIDE).abs() < 0.05,
            "altura do /Rect da nota: {}",
            top - stored[0].bounds.1
        );
        let after = reopened.render(page, scale, 0).expect("render da cópia");
        let (width, height) = (before.bitmap.width, before.bitmap.height);
        assert_eq!((after.bitmap.width, after.bitmap.height), (width, height));
        let page_h = height as f32 / factor;
        let window = (
            ((left - 20.0) * factor).floor().max(0.0) as u32,
            ((page_h - top - 20.0) * factor).floor().max(0.0) as u32,
            ((left + 48.0) * factor).ceil().min(width as f32) as u32,
            ((page_h - top + 48.0) * factor).ceil().min(height as f32) as u32,
        );
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (u32::MAX, u32::MAX, 0u32, 0u32);
        let mut changed = 0u32;
        for y in window.1..window.3 {
            for x in window.0..window.2 {
                let i = ((y * width + x) * 4) as usize;
                let diff = (0..3)
                    .map(|c| {
                        (before.bitmap.rgba[i + c] as i16 - after.bitmap.rgba[i + c] as i16).abs()
                    })
                    .max()
                    .unwrap_or(0);
                if diff > 16 {
                    changed += 1;
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                }
            }
        }
        assert!(changed > 0, "o marcador precisa aparecer na cópia reaberta");
        let (w, h) = (max_x - min_x + 1, max_y - min_y + 1);
        assert!(
            w <= 15 && h <= 15,
            "ícone reaberto grande demais: {w}x{h} (esperado até 15 px para {ANNOT_NOTE_SIDE} pt)"
        );
    }

    /// Nota longa com URL não pode ser truncada ao salvar/reabrir: o texto
    /// inteiro precisa voltar do /Contents do PDF.
    #[test]
    fn save_copy_keeps_long_note_text_with_url() {
        let Some(bytes) = sample_pdf_bytes() else {
            return;
        };
        let Ok(engine) = PdfiumEngine::open(bytes) else {
            return;
        };
        let page = PageNo::first();
        let text = engine.page_data(page).expect("page data").text;
        let Some(first) = text.glyphs.first().map(|g| g.quad()) else {
            return;
        };
        let note_text = format!(
            "Nota longa: {}\nSegunda linha com https://intranet.example.com/secure/records/2026/12/very-long-document-identifier-{}?{}",
            "palavra ".repeat(38),
            "a".repeat(120),
            "b".repeat(60)
        );
        assert!(note_text.chars().count() > 430);
        let annotations = vec![Annotation {
            id: 1,
            page,
            range: TextRange { start: 0, end: 1 },
            quads: vec![first],
            kind: AnnotKind::Note,
            color: crate::session::AnnotColor::Yellow,
            text: note_text.clone(),
            marker: None,
        }];
        let saved = engine.save_copy(&annotations).expect("cópia marcada");
        engine.close();
        drop(engine);
        let reopened = PdfiumEngine::open(Arc::from(saved.bytes)).expect("reabrir a cópia");
        let stored = reopened.annotations(page).expect("anotações da cópia");
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].text, note_text);
    }

    type MarkColor = (AnnotKind, (u8, u8, u8), Option<(u8, u8, u8)>);

    /// Cor de cada anotação no arquivo salvo: `(tipo, /C, /IC)` na ordem em que
    /// os dicionários aparecem. As cores se leem do byte do PDF porque o Pdfium
    /// devolve `false` em `FPDFAnnot_GetColor` para anotação com `/AP`, e o
    /// caminho de fallback do `pdfium-render` passa o handle de anotação como
    /// objeto de página e derruba o processo.
    fn annot_colors(bytes: &[u8]) -> Vec<MarkColor> {
        let mut out = Vec::new();
        for (marker, kind) in [
            (b"/Subtype/Highlight".as_slice(), AnnotKind::Highlight),
            (b"/Subtype/Underline".as_slice(), AnnotKind::Underline),
            // O Pdfium grava o subtipo do riscado como `/StrikeOut`, com O
            // maiúsculo — `/Strikeout` não aparece no arquivo.
            (b"/Subtype/StrikeOut".as_slice(), AnnotKind::Strikeout),
            (b"/Subtype/Text".as_slice(), AnnotKind::Note),
        ] {
            let Some(at) = bytes.windows(marker.len()).position(|w| w == marker) else {
                continue;
            };
            // O dicionário da anotação fica logo antes do `/Subtype`, e a ordem
            // das chaves do Pdfium é alfabética: `/C` e `/IC` precedem.
            let dict = &bytes[at.saturating_sub(900)..at];
            let Some(color) = dict_triple_before_end(dict, b"/C[") else {
                continue;
            };
            out.push((kind, color, dict_triple_before_end(dict, b"/IC[")));
        }
        out
    }

    /// Terno `(r, g, b)` do último array que a chave abre em `bytes`.
    fn dict_triple_before_end(bytes: &[u8], key: &[u8]) -> Option<(u8, u8, u8)> {
        let at = bytes.windows(key.len()).rposition(|w| w == key)?;
        let body = &bytes[at + key.len()..];
        let close = body.iter().position(|b| *b == b']')?;
        let numbers: Vec<f32> = std::str::from_utf8(&body[..close])
            .ok()?
            .split_whitespace()
            .filter_map(|n| n.parse().ok())
            .collect();
        let [r, g, b, ..] = numbers[..] else {
            return None;
        };
        Some((
            (r * 255.0).round() as u8,
            (g * 255.0).round() as u8,
            (b * 255.0).round() as u8,
        ))
    }

    /// Blend modes dos `ExtGState` que a cópia salva carrega, na ordem em que
    /// aparecem. O dicionário é texto no arquivo: ler o byte da cópia é a única
    /// prova de que o `/BM` entrou no PDF, porque o Pdfium regenera o `/AP` em
    /// memória ao reler e passaria no teste mesmo sem ele.
    fn extgstate_blend_modes(bytes: &[u8]) -> Vec<String> {
        const GSDICT: &[u8] = b"/ExtGState";
        let mut modes = Vec::new();
        let mut rest = bytes;
        while let Some(at) = rest.windows(GSDICT.len()).position(|w| w == GSDICT) {
            rest = &rest[at + GSDICT.len()..];
            let window = &rest[..rest.len().min(200)];
            let Some(bm) = window.windows(3).position(|w| w == b"/BM") else {
                continue;
            };
            let value = window[bm + 3..].iter().copied();
            let name: Vec<u8> = value
                .skip_while(u8::is_ascii_whitespace)
                .skip_while(|b| *b == b'/')
                .take_while(u8::is_ascii_alphanumeric)
                .collect();
            modes.push(String::from_utf8_lossy(&name).into_owned());
        }
        modes
    }

    /// O destaque salvo leva `/BM /Multiply` no `ExtGState` do `/AP`. Sem isso
    /// o leitor pinta o fill em `Normal` e a marcação quase some no arquivo que
    /// o usuário envia por e-mail (CLA-71).
    #[test]
    fn save_copy_writes_multiply_blend_for_highlight() {
        let Some(bytes) = sample_pdf_bytes() else {
            return;
        };
        let Ok(engine) = PdfiumEngine::open(bytes) else {
            return;
        };
        let page = PageNo::first();
        let text = engine.page_data(page).expect("page data").text;
        let quads: Vec<Quad> = text.glyphs.iter().take(3).map(|g| g.quad()).collect();
        let annotations = vec![Annotation {
            id: 1,
            page,
            range: TextRange {
                start: 0,
                end: quads.len(),
            },
            quads,
            kind: AnnotKind::Highlight,
            color: crate::session::AnnotColor::Yellow,
            text: String::new(),
            marker: None,
        }];

        let saved = engine.save_copy(&annotations).expect("cópia marcada");
        let saved = saved.bytes;
        let raw = String::from_utf8_lossy(&saved);
        assert!(
            raw.contains("/AP<</N"),
            "o destaque salvo precisa de /AP: é nele que vive o /ExtGState"
        );
        assert_eq!(
            extgstate_blend_modes(&saved),
            vec!["Multiply".to_string()],
            "o /ExtGState do destaque grava /BM /Multiply"
        );
    }

    /// O `/AP` gerado pela renderização é de cada marcação, não do caminho do
    /// destaque: as três saem com o próprio `ExtGState` no arquivo salvo. O
    /// blend é o que o Pdfium define por subtipo — `Multiply` no destaque,
    /// `Normal` no sublinhado e no riscado, que são traço opaco e não precisam
    /// multiplicar. A ordem é a de `/Annots`, que é a de criação (CLA-71).
    #[test]
    fn save_copy_writes_one_extgstate_per_markup_kind() {
        let Some(bytes) = sample_pdf_bytes() else {
            return;
        };
        let Ok(engine) = PdfiumEngine::open(bytes) else {
            return;
        };
        let page = PageNo::first();
        let text = engine.page_data(page).expect("page data").text;
        let quads: Vec<Quad> = text.glyphs.iter().take(3).map(|g| g.quad()).collect();
        let annotations: Vec<Annotation> = [
            AnnotKind::Highlight,
            AnnotKind::Underline,
            AnnotKind::Strikeout,
        ]
        .into_iter()
        .map(|kind| Annotation {
            id: 1,
            page,
            range: TextRange {
                start: 0,
                end: quads.len(),
            },
            quads: quads.clone(),
            kind,
            color: crate::session::AnnotColor::Blue,
            text: String::new(),
            marker: None,
        })
        .collect();

        let saved = engine.save_copy(&annotations).expect("cópia marcada");
        let saved = saved.bytes;
        let raw = String::from_utf8_lossy(&saved);
        assert_eq!(
            raw.matches("/AP<</N").count(),
            3,
            "cada marcação precisa do próprio /AP"
        );
        assert_eq!(
            extgstate_blend_modes(&saved),
            vec![
                "Multiply".to_string(),
                "Normal".to_string(),
                "Normal".to_string()
            ],
            "o /ExtGState de cada marcação grava o /BM do seu subtipo"
        );
    }

    /// O `/Highlight` salvo pinta a linha marcada como um marcador: faixa
    /// contínua, espaços entre as palavras inclusive, que para na última letra
    /// (não no espaço selecionado depois dela), com a tinta escura por baixo.
    #[test]
    fn save_copy_highlight_paints_line_band_under_ink() {
        let Some(bytes) = sample_pdf_bytes() else {
            return;
        };
        let Ok(engine) = PdfiumEngine::open(bytes) else {
            return;
        };
        let page = PageNo::first();
        let text = engine.page_data(page).expect("page data").text;
        let phrase = "leitor de PDF ";
        let Some(start) = text.plain.find(phrase) else {
            return;
        };
        let range = TextRange {
            start,
            end: start + phrase.len(),
        };
        let quads = crate::session::quads_for_range_by_line(&text, range);
        assert_eq!(quads.len(), 1, "uma faixa por linha: {quads:?}");
        let quad = quads[0];
        let last_letter_end = start + phrase.trim_end().len();
        let mut cursor = 0;
        let last_letter = text
            .glyphs
            .iter()
            .find(|g| {
                cursor += g.byte_len();
                cursor == last_letter_end
            })
            .expect("glifo da última letra");
        assert!(
            (quad_bounds(&quad).2 - quad_bounds(&last_letter.quad()).2).abs() < 0.01,
            "faixa passa da última letra: {quad:?}"
        );
        let annotations = vec![Annotation {
            id: 1,
            page,
            range,
            quads,
            kind: AnnotKind::Highlight,
            color: crate::session::AnnotColor::Yellow,
            text: String::new(),
            marker: None,
        }];
        let factor = 3.0;
        let scale = Scale::from_factor(factor);
        let before = engine.render(page, scale, 0).expect("render original");
        let saved = engine.save_copy(&annotations).expect("cópia marcada");
        let saved = saved.bytes;
        engine.close();
        drop(engine);
        let reopened = PdfiumEngine::open(Arc::from(saved)).expect("reabrir a cópia");
        let after = reopened.render(page, scale, 0).expect("render da cópia");

        let (left, bottom, right, top) = quad_bounds(&quad);
        let page_h = before.bitmap.height as f32 / factor;
        let xs = (left * factor).ceil() as u32 + 1..(right * factor).floor() as u32 - 1;
        let ys = ((page_h - top) * factor).ceil() as u32 + 1
            ..((page_h - bottom) * factor).floor() as u32 - 1;
        let width = before.bitmap.width;
        let at = |rgba: &[u8], x: u32, y: u32| {
            let i = ((y * width + x) * 4) as usize;
            [rgba[i], rgba[i + 1], rgba[i + 2]]
        };
        let (mut total, mut painted, mut drop_sum) = (0u32, 0u32, 0u32);
        let (mut ink_before, mut ink_after) = (u8::MAX, u8::MAX);
        for y in ys {
            for x in xs.clone() {
                let b = at(&before.bitmap.rgba, x, y);
                let a = at(&after.bitmap.rgba, x, y);
                // A cobertura conta só o papel: sobre a glifa o azul já está
                // baixo e não tem de onde cair. Com a tinta pastel (CLA-64)
                // são as bordas antialiasadas do texto que ficam de fora, não
                // a faixa marcada.
                if b[2] > 200 {
                    total += 1;
                    drop_sum += u32::from(b[2].saturating_sub(a[2]));
                    if (a[2] as i16) < b[2] as i16 - 40 {
                        painted += 1;
                    }
                }
                ink_before = ink_before.min(b[0]);
                ink_after = ink_after.min(a[0]);
            }
        }
        assert!(total > 0, "faixa marcada sem papel");
        assert!(
            painted * 10 >= total * 9,
            "amarelo cobre só {painted}/{total} px de papel da faixa marcada"
        );
        let drop = drop_sum / total;
        assert!(drop >= 60, "faixa clareia só {drop} no azul");
        assert!(
            ink_after <= ink_before.saturating_add(30),
            "tinta coberta: vermelho mínimo {ink_before} → {ink_after}"
        );
    }

    #[test]
    fn save_copy_anchors_moved_note_at_its_marker() {
        let Some(bytes) = sample_pdf_bytes() else {
            return;
        };
        let Ok(engine) = PdfiumEngine::open(bytes) else {
            return;
        };
        let page = PageNo::first();
        let text = engine.page_data(page).expect("page data").text;
        let quads: Vec<Quad> = text.glyphs.iter().take(2).map(|g| g.quad()).collect();
        let Some(first) = quads.first().copied() else {
            return;
        };
        // Marcador arrastado para longe do trecho: o `/Text` da cópia nasce
        // onde o ícone está na tela, não no primeiro quad.
        let marker = [
            first.x0.min(first.x1) + 120.0,
            first.y0.max(first.y1) - 200.0,
        ];
        let annotations = vec![Annotation {
            id: 1,
            page,
            range: TextRange {
                start: 0,
                end: quads.len(),
            },
            quads,
            kind: AnnotKind::Note,
            color: crate::session::AnnotColor::Yellow,
            text: "nota movida".into(),
            marker: Some(marker),
        }];

        let saved = engine.save_copy(&annotations).expect("cópia marcada");
        let saved = saved.bytes;
        engine.close();
        drop(engine);

        let reopened = PdfiumEngine::open(Arc::from(saved)).expect("reabrir a cópia");
        let stored = reopened.annotations(page).expect("anotações da cópia");
        assert_eq!(stored.len(), 1);
        let note = &stored[0];
        assert!(matches!(note.kind, AnnotKind::Note));
        assert_eq!(note.text, "nota movida");
        assert!(
            (note.bounds.0 - marker[0]).abs() < 0.05,
            "{:?}",
            note.bounds
        );
        assert!(
            (note.bounds.3 - marker[1]).abs() < 0.05,
            "{:?}",
            note.bounds
        );
    }

    /// Quando a renderização que gera o `/AP` falha numa página, a cópia sai
    /// assim mesmo — com o `/C` de cada marcação e sem o `/ExtGState` daquela
    /// página — e a página aparece na lista que o chamador recebe. Perder o
    /// salvamento inteiro por causa do blend mode de uma marcação seria pior
    /// que a perda silenciosa (CLA-71).
    #[test]
    fn save_copy_survives_a_page_without_generated_appearance() {
        let Some(bytes) = sample_pdf_bytes() else {
            return;
        };
        let Ok(engine) = PdfiumEngine::open(bytes) else {
            return;
        };
        let page = PageNo::first();
        let text = engine.page_data(page).expect("page data").text;
        let quads: Vec<Quad> = text.glyphs.iter().take(3).map(|g| g.quad()).collect();
        let annotations = vec![Annotation {
            id: 1,
            page,
            range: TextRange {
                start: 0,
                end: quads.len(),
            },
            quads,
            kind: AnnotKind::Highlight,
            color: crate::session::AnnotColor::Yellow,
            text: String::new(),
            marker: None,
        }];

        APPEARANCE_FAILS_ON.store(page.index(), std::sync::atomic::Ordering::Relaxed);
        let saved = engine
            .save_copy(&annotations)
            .expect("a cópia sai mesmo sem /AP");
        APPEARANCE_FAILS_ON.store(u32::MAX, std::sync::atomic::Ordering::Relaxed);

        assert_eq!(
            saved.ap_failed_pages,
            vec![page],
            "a página sem /AP precisa chegar ao chamador"
        );
        let raw = String::from_utf8_lossy(&saved.bytes);
        assert!(
            !raw.contains("/ExtGState"),
            "sem renderização não há /ExtGState no arquivo"
        );
        assert!(
            raw.contains("/C["),
            "a cor da marcação continua no arquivo mesmo sem /AP"
        );
        drop(engine);
        let reopened =
            PdfiumEngine::open(Arc::from(saved.bytes)).expect("a cópia sem /AP precisa reabrir");
        assert_eq!(reopened.annotations(page).expect("anotações").len(), 1);
    }

    /// Erro que não é de renderização continua derrubando a cópia inteira:
    /// documento já fechado na worker não pode virar "salvo pela metade".
    #[test]
    fn save_copy_after_close_is_still_an_error() {
        let Some(bytes) = sample_pdf_bytes() else {
            return;
        };
        let Ok(engine) = PdfiumEngine::open(bytes) else {
            return;
        };
        engine.close();
        let err = engine.save_copy(&[]).unwrap_err();
        assert_eq!(err.0, DOC_GONE);
    }

    #[test]
    fn save_copy_without_annotations_keeps_the_document() {
        let Some(bytes) = sample_pdf_bytes() else {
            return;
        };
        let Ok(engine) = PdfiumEngine::open(bytes) else {
            return;
        };
        let pages = engine.page_count();
        let saved = engine.save_copy(&[]).expect("cópia limpa");
        let saved = saved.bytes;
        drop(engine);
        let Ok(reopened) = PdfiumEngine::open(Arc::from(saved)) else {
            panic!("cópia limpa precisa reabrir");
        };
        assert_eq!(reopened.page_count(), pages);
    }

    #[test]
    fn save_copy_rejects_page_outside_the_document() {
        let Some(bytes) = sample_pdf_bytes() else {
            return;
        };
        let Ok(engine) = PdfiumEngine::open(bytes) else {
            return;
        };
        let err = engine
            .save_copy(&[Annotation {
                id: 1,
                page: PageNo::from_index(engine.page_count()),
                range: TextRange { start: 0, end: 1 },
                quads: Vec::new(),
                kind: AnnotKind::Highlight,
                color: crate::session::AnnotColor::Yellow,
                text: String::new(),
                marker: None,
            }])
            .unwrap_err();
        assert_eq!(err.0, ANNOT_PAGE_OUT_OF_RANGE);
    }

    #[test]
    fn save_copy_twice_keeps_one_mark_and_leaves_the_open_document() {
        let Some(bytes) = sample_pdf_bytes() else {
            return;
        };
        let Ok(engine) = PdfiumEngine::open(bytes) else {
            return;
        };
        let page = PageNo::first();
        let text = engine.page_data(page).expect("page data").text;
        let quads: Vec<Quad> = text.glyphs.iter().take(3).map(|g| g.quad()).collect();
        if quads.is_empty() {
            return;
        }
        let annotations = vec![Annotation {
            id: 1,
            page,
            range: TextRange {
                start: 0,
                end: quads.len(),
            },
            quads,
            kind: AnnotKind::Highlight,
            color: crate::session::AnnotColor::Yellow,
            text: String::new(),
            marker: None,
        }];
        let live_before = engine.annotations(page).expect("anotações iniciais").len();

        let first = engine
            .save_copy(&annotations)
            .expect("primeira cópia")
            .bytes;
        assert_eq!(
            engine
                .annotations(page)
                .expect("vivo após a primeira")
                .len(),
            live_before,
            "a primeira cópia não pode gravar no documento aberto"
        );
        let second = engine.save_copy(&annotations).expect("segunda cópia").bytes;
        assert_eq!(
            engine.annotations(page).expect("vivo após a segunda").len(),
            live_before,
            "a segunda cópia não pode gravar no documento aberto"
        );
        engine.close();

        let count = |bytes: Vec<u8>| {
            PdfiumEngine::open(Arc::from(bytes))
                .expect("reabrir a cópia")
                .annotations(page)
                .expect("anotações da cópia")
                .len()
        };
        let first_count = count(first);
        let second_count = count(second);
        assert_eq!(first_count, live_before + 1);
        assert_eq!(second_count, first_count);
    }

    fn assert_too_large(page_w: f32, page_h: f32, factor: f32) {
        let err = render_target_px(page_w, page_h, factor).unwrap_err();
        assert_eq!(err.0, RENDER_TOO_LARGE);
    }

    fn assert_invalid(page_w: f32, page_h: f32, factor: f32) {
        let err = render_target_px(page_w, page_h, factor).unwrap_err();
        assert_eq!(err.0, RENDER_INVALID);
    }

    #[test]
    fn render_target_rejects_narrow_tall_page() {
        // Largura abaixo do teto; altura estoura o lado.
        assert_too_large(10.0, 100_000.0, 1.0);
    }

    #[test]
    fn render_target_rejects_wide_short_page() {
        assert_too_large(100_000.0, 10.0, 1.0);
    }

    #[test]
    fn render_target_rejects_pixel_cap_even_when_sides_fit() {
        // 8001×8000 = 64_008_000 > 64M, ambos os lados < 16384.
        assert_too_large(8_001.0, 8_000.0, 1.0);
    }

    #[test]
    fn render_target_accepts_limits() {
        let side = render_target_px(MAX_RENDER_SIDE as f32, 1.0, 1.0).unwrap();
        assert_eq!(side.width, MAX_RENDER_SIDE as i32);
        assert_eq!(side.height, 1);

        let pixels = render_target_px(8_000.0, 8_000.0, 1.0).unwrap();
        assert_eq!(pixels.width, 8_000);
        assert_eq!(pixels.height, 8_000);

        // A4 a 8×, zoom máximo da UI, tem de caber.
        let a4 = render_target_px(595.0, 842.0, 8.0).unwrap();
        assert_eq!(a4.width, 4_760);
        assert_eq!(a4.height, 6_736);
    }

    /// 8× CSS com DPR 2 = escala 16: a página virtual passa de 64 MP e não cabe
    /// em `render_target_px`, mas o bitmap alocado é o tile — o recorte não pode
    /// herdar o teto da página virtual, senão a página fica em branco no Retina.
    #[test]
    fn region_target_caps_the_tile_not_the_virtual_page() {
        let tile = PixelRect {
            left: 0,
            top: 0,
            width: 1_600,
            height: 1_000,
        };
        let target = region_target_px(595.0, 842.0, 16.0, tile).expect("página virtual grande");
        assert_eq!(target.width, 9_520);
        assert_eq!(target.height, 13_472);
        // Sem recorte a mesma escala continua recusada: 128 MP de bitmap.
        assert!(render_target_px(595.0, 842.0, 16.0).is_err());
        // O tile, esse sim, respeita lado e total de pixels.
        assert!(region_target_px(
            595.0,
            842.0,
            16.0,
            PixelRect {
                left: 0,
                top: 0,
                width: 4_000,
                height: 20_000,
            }
        )
        .is_err());
        assert!(region_target_px(
            595.0,
            842.0,
            16.0,
            PixelRect {
                left: 0,
                top: 0,
                width: 9_000,
                height: 9_000,
            }
        )
        .is_err());
        // Zero pixel de tile não é pedido válido.
        assert!(region_target_px(
            595.0,
            842.0,
            1.0,
            PixelRect {
                left: 0,
                top: 0,
                width: 0,
                height: 10,
            }
        )
        .is_err());
    }

    #[test]
    fn region_render_at_retina_scale_draws_ink() {
        let Some(engine) = sample_engine("guia-folio.pdf") else {
            return;
        };
        let scale = Scale::from_factor(16.0);
        let region = PixelRect {
            left: 100,
            top: 100,
            width: 1_600,
            height: 1_000,
        };
        let surface = engine
            .render_region(PageNo::first(), scale, 0, region)
            .expect("recorte a 16×");
        assert_eq!(surface.bitmap.width, 1_600);
        assert_eq!(surface.bitmap.height, 1_000);
        assert_eq!(surface.region, Some(region));
        assert!(
            surface
                .bitmap
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .any(|px| px[0] < 250),
            "tile veio em branco: o teto da página virtual barraria o recorte"
        );
    }

    #[test]
    fn render_target_rejects_non_finite_and_non_positive() {
        assert_invalid(f32::NAN, 100.0, 1.0);
        assert_invalid(100.0, f32::NAN, 1.0);
        assert_invalid(100.0, 100.0, f32::NAN);
        assert_invalid(f32::INFINITY, 100.0, 1.0);
        assert_invalid(100.0, f32::NEG_INFINITY, 1.0);
        assert_invalid(100.0, 100.0, 0.0);
        assert_invalid(0.0, 100.0, 1.0);
        assert_invalid(100.0, 0.0, 1.0);
        assert_invalid(-10.0, 100.0, 1.0);
        assert_invalid(100.0, -10.0, 1.0);
        assert_invalid(100.0, 100.0, -1.0);
        // Produto explode para inf sem que cada argumento seja inf.
        assert_invalid(1e30, 1.0, 1e10);
    }

    #[test]
    fn render_target_rejects_subnormal_page_that_overflows_scale() {
        // 1×1 passaria no teto de px, mas target/page_w em f32 é inf.
        assert_invalid(1e-40, 1e-40, 1.0);
        assert_invalid(1e-40, 100.0, 1.0);
        assert_invalid(100.0, 1e-40, 1.0);
    }
}
