//! Modelo puro das abas da janela: documentos e Ajustes. A lista sai do
//! estado, sem widget nem efeito; a borda (`view`) constrói a pílula e a
//! mensagem de cada `TabKey`, e a sessão usa a mesma lista para rolar a faixa.
//!
//! Com Ajustes fechado a lista é a de sempre (os documentos). Aberto, a aba
//! Ajustes entra à direita, ativa, como uma aba de documento; o Início mora no
//! ícone da barra, não na faixa.

use std::path::Path;

use crate::i18n::Lang;
use crate::session::{Session, Tabs};

/// Identidade lógica da aba. O comportamento (clique, fechar) vive na borda,
/// não aqui: o modelo só diz qual aba é, não o que o clique faz.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TabKey {
    Document(usize),
    Settings,
}

/// Aba pronta para desenhar e medir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TabEntry {
    pub key: TabKey,
    pub label: String,
    pub tip: String,
    pub active: bool,
    pub closable: bool,
}

/// Lista da janela atual. Carregando/erro e o Início sem Ajustes não têm
/// faixa; o Início com Ajustes aberto tem a aba da vista.
pub(crate) fn entries(session: &Session) -> Vec<TabEntry> {
    match session {
        Session::Ready(tabs) => ready_entries(tabs),
        Session::Empty(empty) if empty.settings.open => vec![settings_entry(empty.lang, true)],
        _ => Vec::new(),
    }
}

/// Lista de uma janela com abas. Os documentos aparecem sempre (mesmo um só,
/// para a rolagem medir como antes); com Ajustes aberto, Ajustes entra à
/// direita e é a ativa.
pub(crate) fn ready_entries(tabs: &Tabs) -> Vec<TabEntry> {
    let mut entries = Vec::new();
    if tabs.settings.open {
        entries.extend(doc_entries(tabs, false));
        entries.push(settings_entry(tabs.lang, true));
    } else {
        let active = tabs.home().is_none();
        entries.extend(doc_entries(tabs, active));
    }
    entries
}

/// A faixa aparece? Documentos além de um, o Início por cima deles, ou a
/// vista de Ajustes aberta (que ganha faixa própria mesmo sem documento).
pub(crate) fn strip_visible(session: &Session) -> bool {
    match session {
        Session::Ready(tabs) => tabs.strip_visible(),
        Session::Empty(empty) => empty.settings.open,
        _ => false,
    }
}

/// Posição da aba ativa na lista; `None` quando nenhuma leva superfície ativa
/// (o Início por cima dos documentos, sem Ajustes).
pub(crate) fn active_index(entries: &[TabEntry]) -> Option<usize> {
    entries.iter().position(|entry| entry.active)
}

fn doc_entries(tabs: &Tabs, active_allowed: bool) -> Vec<TabEntry> {
    tabs.docs()
        .iter()
        .enumerate()
        .map(|(index, doc)| {
            let path = doc.source.path();
            let name = doc_name(path);
            TabEntry {
                key: TabKey::Document(index),
                label: name.clone(),
                tip: format!("{name}\n{}", path.display()),
                active: active_allowed && index == tabs.active_index(),
                closable: true,
            }
        })
        .collect()
}

fn settings_entry(lang: Lang, active: bool) -> TabEntry {
    TabEntry {
        key: TabKey::Settings,
        label: lang.pick("Ajustes", "Settings").into(),
        tip: lang.pick("Configurações", "Settings").into(),
        active,
        closable: true,
    }
}

pub(crate) fn doc_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_settings_have_no_entries_on_a_bare_home() {
        let session = Session::empty();
        assert!(entries(&session).is_empty());
        assert!(!strip_visible(&session));
    }

    #[test]
    fn open_settings_on_an_empty_window_add_an_active_settings_tab() {
        let mut session = Session::empty();
        if let Session::Empty(empty) = &mut session {
            empty.settings.open = true;
        }
        let entries = entries(&session);
        assert_eq!(
            entries.iter().map(|entry| entry.key).collect::<Vec<_>>(),
            vec![TabKey::Settings]
        );
        assert!(entries[0].active && entries[0].closable);
        assert_eq!(active_index(&entries), Some(0));
        assert!(strip_visible(&session));
    }
}
