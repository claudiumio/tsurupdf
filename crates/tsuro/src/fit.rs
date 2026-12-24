//! Orçamento de texto por largura medida: a Inter entra como tabela de avanços,
//! então o corte cabe no px, não na contagem de caracteres. Um nome de glifas
//! largas não comprime mais o campo de busca, e a barra reserva a largura exata
//! de um rótulo em qualquer peso do chrome (Regular 400, Medium 500, SemiBold
//! 600). As tabelas saem de `scripts/fit-advances.py`.

use unicode_normalization::UnicodeNormalization;

/// Avanços da Inter Regular em unidades de fonte, ASCII imprimível 32..=126.
const ADV: [u16; 95] = [
    576, 589, 954, 1297, 1314, 2011, 1319, 614, 747, 747, 1026, 1355, 590, 942, 590, 738, 1292,
    833, 1249, 1265, 1323, 1215, 1270, 1159, 1267, 1270, 590, 618, 1355, 1355, 1355, 1047, 1978,
    1413, 1340, 1496, 1478, 1231, 1209, 1528, 1522, 550, 1169, 1376, 1158, 1850, 1543, 1566, 1308,
    1566, 1318, 1314, 1322, 1524, 1413, 2018, 1397, 1390, 1288, 747, 738, 747, 965, 934, 661, 1150,
    1254, 1170, 1254, 1194, 758, 1256, 1211, 496, 496, 1124, 496, 1794, 1210, 1228, 1254, 1254,
    771, 1081, 670, 1211, 1151, 1676, 1118, 1151, 1131, 873, 681, 873, 1355,
];

/// Latin-1 Supplement, U+00A0..=U+00FF, medido no mesmo TTF: cobre os acentos
/// do português (ç, ã, õ, á, é, í, ó, ú e as maiúsculas) e o resto do bloco.
/// Só U+00AD (soft hyphen) não tem glifa e fica em zero: invisível numa linha.
const ADV_LATIN1: [u16; 96] = [
    576, 589, 1170, 1251, 1484, 1126, 553, 1164, 1210, 1872, 929, 1193, 1355, 0, 1364, 978, 933,
    1355, 905, 913, 661, 1200, 1234, 590, 549, 623, 988, 1193, 1643, 1735, 1806, 1047, 1413, 1413,
    1413, 1413, 1413, 1413, 2035, 1496, 1231, 1231, 1231, 1231, 550, 550, 550, 550, 1505, 1543,
    1566, 1566, 1566, 1566, 1566, 1355, 1566, 1524, 1524, 1524, 1524, 1390, 1302, 1262, 1150, 1150,
    1150, 1150, 1150, 1150, 1879, 1170, 1194, 1194, 1194, 1194, 496, 496, 496, 496, 1193, 1210,
    1228, 1228, 1228, 1228, 1228, 1355, 1228, 1211, 1211, 1211, 1211, 1151, 1254, 1151,
];

/// Pontuação tipográfica de nome de arquivo, fora dos dois blocos acima.
const ADV_TYPO: [(u32, u16); 3] = [(0x2013, 1024), (0x2014, 2048), (0x2026, 1770)];

/// Os mesmos blocos para a Inter Medium (peso 500) e SemiBold (600), medidos
/// nos TTFs de `assets/fonts`. A pílula de update usa 600 no prefixo e 500 na
/// tag, e a largura reservada na barra tem de bater com o que o iced desenha.
const ADV_MEDIUM: [u16; 95] = [
    546, 623, 1013, 1308, 1323, 2034, 1338, 641, 755, 755, 1066, 1367, 621, 947, 621, 757, 1322,
    850, 1262, 1284, 1344, 1235, 1290, 1170, 1289, 1290, 621, 646, 1367, 1367, 1367, 1080, 2012,
    1452, 1345, 1502, 1478, 1235, 1207, 1531, 1525, 558, 1178, 1408, 1158, 1869, 1549, 1570, 1314,
    1574, 1327, 1323, 1337, 1516, 1452, 2054, 1435, 1426, 1312, 755, 757, 755, 976, 948, 690, 1163,
    1266, 1182, 1266, 1203, 777, 1269, 1232, 516, 516, 1145, 516, 1819, 1232, 1237, 1266, 1266,
    792, 1103, 697, 1232, 1177, 1698, 1141, 1178, 1145, 902, 708, 902, 1367,
];
const ADV_MEDIUM_LATIN1: [u16; 96] = [
    546, 623, 1182, 1270, 1509, 1140, 600, 1164, 1232, 1872, 936, 1246, 1367, 0, 1361, 952, 936,
    1367, 917, 931, 690, 1229, 1231, 621, 615, 643, 993, 1246, 1673, 1758, 1832, 1080, 1452, 1452,
    1452, 1452, 1452, 1452, 2055, 1502, 1235, 1235, 1235, 1235, 558, 558, 558, 558, 1522, 1549,
    1570, 1570, 1570, 1570, 1570, 1367, 1570, 1516, 1516, 1516, 1516, 1426, 1325, 1290, 1163, 1163,
    1163, 1163, 1163, 1163, 1874, 1182, 1203, 1203, 1203, 1203, 516, 516, 516, 516, 1204, 1232,
    1237, 1237, 1237, 1237, 1237, 1367, 1237, 1232, 1232, 1232, 1232, 1178, 1266, 1178,
];
const ADV_MEDIUM_TYPO: [(u32, u16); 3] = [(0x2013, 1024), (0x2014, 2048), (0x2026, 1864)];

const ADV_SEMIBOLD: [u16; 95] = [
    516, 658, 1071, 1318, 1332, 2057, 1357, 667, 764, 764, 1105, 1378, 653, 953, 653, 776, 1351,
    866, 1276, 1303, 1364, 1254, 1310, 1180, 1311, 1310, 653, 674, 1378, 1378, 1378, 1113, 2046,
    1490, 1350, 1509, 1479, 1240, 1204, 1534, 1527, 567, 1187, 1440, 1158, 1889, 1555, 1574, 1321,
    1583, 1336, 1332, 1352, 1507, 1490, 2089, 1474, 1461, 1336, 764, 776, 764, 986, 961, 719, 1176,
    1278, 1193, 1278, 1211, 796, 1281, 1254, 536, 536, 1166, 536, 1844, 1253, 1247, 1278, 1278,
    813, 1125, 723, 1254, 1202, 1719, 1165, 1205, 1159, 931, 735, 931, 1378,
];
const ADV_SEMIBOLD_LATIN1: [u16; 96] = [
    516, 658, 1193, 1289, 1534, 1154, 647, 1164, 1253, 1872, 943, 1299, 1378, 0, 1359, 925, 938,
    1378, 929, 949, 719, 1258, 1229, 653, 680, 663, 998, 1299, 1702, 1781, 1858, 1113, 1490, 1490,
    1490, 1490, 1490, 1490, 2075, 1509, 1240, 1240, 1240, 1240, 567, 567, 567, 567, 1539, 1555,
    1574, 1574, 1574, 1574, 1574, 1378, 1574, 1507, 1507, 1507, 1507, 1461, 1347, 1318, 1176, 1176,
    1176, 1176, 1176, 1176, 1869, 1193, 1211, 1211, 1211, 1211, 536, 536, 536, 536, 1216, 1253,
    1247, 1247, 1247, 1247, 1247, 1378, 1247, 1254, 1254, 1254, 1254, 1205, 1278, 1205,
];
const ADV_SEMIBOLD_TYPO: [(u32, u16); 3] = [(0x2013, 1024), (0x2014, 2048), (0x2026, 1958)];

/// unitsPerEm da Inter Regular.
const UPEM: f32 = 2048.0;

/// Fora das tabelas: 1 em, o teto de uma glifa full-width (CJK, emoji). A
/// estimativa nunca subestima — o orçamento é um limite, não um alvo.
const FALLBACK: u16 = 2048;

/// A elipse do corte.
const ELLIPSIS: char = '…';

/// Peso da Inter que a tabela mede. Só os pesos do chrome: o corpo do
/// documento usa glifos do PDF, não da interfase.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Weight {
    Regular,
    Medium,
    SemiBold,
}

impl Weight {
    fn tables(
        self,
    ) -> (
        &'static [u16; 95],
        &'static [u16; 96],
        &'static [(u32, u16); 3],
    ) {
        match self {
            Weight::Regular => (&ADV, &ADV_LATIN1, &ADV_TYPO),
            Weight::Medium => (&ADV_MEDIUM, &ADV_MEDIUM_LATIN1, &ADV_MEDIUM_TYPO),
            Weight::SemiBold => (&ADV_SEMIBOLD, &ADV_SEMIBOLD_LATIN1, &ADV_SEMIBOLD_TYPO),
        }
    }
}

/// Avanço de `c` em unidades de fonte, no peso dado.
fn advance_at(c: char, weight: Weight) -> f32 {
    let (ascii, latin1, typo) = weight.tables();
    let cp = c as u32;
    let units = if (32..=126).contains(&cp) {
        ascii[(cp - 32) as usize]
    } else if (0xA0..=0xFF).contains(&cp) {
        latin1[(cp - 0xA0) as usize]
    } else {
        typo.iter()
            .find(|(code, _)| *code == cp)
            .map_or(FALLBACK, |(_, units)| *units)
    };
    units as f32
}

/// Avanço de `c` em unidades de fonte, na Regular.
#[cfg(test)]
fn advance(c: char) -> f32 {
    advance_at(c, Weight::Regular)
}

/// Largura de `text` em px no tamanho `size`, já composto em NFC.
pub(crate) fn width_px_at(text: &str, size: f32, weight: Weight) -> f32 {
    text.chars()
        .nfc()
        .map(|c| advance_at(c, weight))
        .sum::<f32>()
        / UPEM
        * size
}

/// Largura em px na Regular — o peso do nome de arquivo na pílula da aba.
pub(crate) fn width_px(text: &str, size: f32) -> f32 {
    width_px_at(text, size, Weight::Regular)
}

/// Nome inteiro se couber em `budget` px; senão elipse no meio, metade cabeça
/// e metade cauda, encolhendo até o resultado medido caber. Sem espaço nem
/// para a elipse, devolve `"…"`. O peso é argumento porque o nome da aba ativa
/// é 600: medir o corte na Regular deixa a elipse curta e o texto desenhado
/// passa do orçamento.
pub(crate) fn fit_at(name: &str, budget: f32, size: f32, weight: Weight) -> String {
    let name: String = name.nfc().collect();
    if width_px_at(&name, size, weight) <= budget {
        return name;
    }
    let chars: Vec<char> = name.chars().collect();
    let n = chars.len();
    let mut head = n / 2;
    let mut tail = n - head;
    let mut drop_tail = true;
    loop {
        let out: String = chars[..head]
            .iter()
            .copied()
            .chain(std::iter::once(ELLIPSIS))
            .chain(chars[n - tail..].iter().copied())
            .collect();
        if width_px_at(&out, size, weight) <= budget {
            return out;
        }
        // Encolhe a cauda e a cabeça em revezamento, para o corte ficar no
        // meio; quando não sobra nada, o pior caso é a própria elipse.
        if drop_tail && tail > 0 {
            tail -= 1;
        } else if head > 0 {
            head -= 1;
        } else if tail > 0 {
            tail -= 1;
        } else {
            return ELLIPSIS.to_string();
        }
        drop_tail = !drop_tail;
    }
}

/// Nome inteiro se couber em `budget` px; senão corta pelo fim e fecha com
/// reticências + extensão original (e.g. `Relatorio….pdf`), preservando a extensão
/// no fim do rótulo. Nome sem extensão termina em reticências. A extensão só
/// fica quando cabe com a elipse e ao menos um caractere do tronco; senão o
/// nome inteiro é medido, para uma pasta pontuada não perder o começo.
pub(crate) fn fit_name_at(name: &str, budget: f32, size: f32, weight: Weight) -> String {
    let name: String = name.nfc().collect();
    if width_px_at(&name, size, weight) <= budget {
        return name;
    }
    let (stem, ext) = split_extension(&name);
    let preserve_ext = !ext.is_empty()
        && stem.chars().next().is_some_and(|first| {
            width_px_at(&format!("{first}{ELLIPSIS}{ext}"), size, weight) <= budget
        });
    let (stem, ext) = if preserve_ext {
        (stem, ext)
    } else {
        (&name[..], "")
    };
    let mut stem: Vec<char> = stem.chars().collect();
    loop {
        let mut out: String = stem.iter().copied().collect();
        out.push(ELLIPSIS);
        out.push_str(ext);
        if width_px_at(&out, size, weight) <= budget {
            return out;
        }
        if stem.pop().is_none() {
            break;
        }
    }
    let minimal = format!("{ELLIPSIS}{ext}");
    if width_px_at(&minimal, size, weight) <= budget {
        minimal
    } else {
        ELLIPSIS.to_string()
    }
}

/// `nome.pdf` → (`nome`, `.pdf`); sem ponto interior, tudo é tronco.
fn split_extension(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(dot) if dot > 0 && dot + 1 < name.len() => (&name[..dot], &name[dot..]),
        _ => (name, ""),
    }
}

#[cfg(test)]
mod tests {
    use unicode_normalization::UnicodeNormalization;

    use crate::fit::{advance, advance_at, fit_at, fit_name_at, width_px, width_px_at, Weight};
    use crate::kiri::TAB_NAME_MAX;

    /// Nomes reais e os piores casos: acento longo, CJK e emoji.
    const NAMES: [&str; 6] = [
        "guia-folio.pdf",
        "Relatorio_de_Atividades_2024_final_v3.pdf",
        "RELAÇÃO_DE_ÇÕES_ÓRGÃOS.pdf",
        "Relatório_Sumário_Ação.pdf",
        "東京の文書_2024.pdf",
        "Relatório_😀_2024.pdf",
    ];

    #[test]
    fn width_matches_the_measured_font() {
        let short = width_px("guia-folio.pdf", 13.0);
        assert!((short - 83.3).abs() <= 0.5, "{short}");
        let long = width_px("Relatorio_de_Atividades_2024_final_v3.pdf", 13.0);
        assert!((long - 262.3).abs() <= 0.5, "{long}");
    }

    /// Nenhum glifo da tabela pode devolver zero fora o hífen invisível: um
    /// avanço faltando encolhe a largura reservada sem erro nenhum. Roda nos
    /// três pesos, porque o chrome já mede em 600 e 500.
    #[test]
    fn every_glyph_of_every_weight_has_an_advance() {
        for weight in [Weight::Regular, Weight::Medium, Weight::SemiBold] {
            for cp in (32..=126u32).chain(0xA0..=0xFF) {
                let c = char::from_u32(cp).unwrap();
                if cp == 0xAD {
                    continue; // soft hyphen: sem glifa, invisível numa linha
                }
                assert!(
                    advance_at(c, weight) > 0.0,
                    "U+{cp:04X} ({c:?}) sem avanço em {weight:?}"
                );
            }
            for c in ['–', '—', '…'] {
                assert!(
                    advance_at(c, weight) > 0.0,
                    "{c:?} sem avanço em {weight:?}"
                );
            }
        }
    }

    /// Os pesos do chrome são mais largos que a Regular: a reserva da barra não
    /// pode usar a tabela de 400 e sair curta.
    #[test]
    fn heavier_weights_are_wider_than_the_regular() {
        let regular = advance_at('N', Weight::Regular);
        let medium = advance_at('N', Weight::Medium);
        let semibold = advance_at('N', Weight::SemiBold);
        assert!(
            regular < medium && medium < semibold,
            "{regular} {medium} {semibold}"
        );
        let label = "Nova versão";
        assert!(
            width_px_at(label, 12.0, Weight::SemiBold) > width_px_at(label, 12.0, Weight::Regular),
            "o prefixo em 600 mede mais que em 400"
        );
    }

    #[test]
    fn table_anchors_are_the_font_advances() {
        assert_eq!(advance('W'), 2018.0);
        assert_eq!(advance('M'), 1850.0);
        assert_eq!(advance('i'), 496.0);
        assert_eq!(advance('…'), 1770.0);
        assert_eq!(advance('ç'), 1170.0);
        assert_eq!(advance('ã'), 1150.0);
        assert_eq!(advance('É'), 1231.0);
    }

    #[test]
    fn long_name_gets_a_middle_ellipsis_within_budget() {
        let name = "Relatorio_de_Atividades_2024_final_v3.pdf";
        let out = fit_at(name, 200.0, 13.0, Weight::Regular);
        assert!(out.contains('…'));
        assert!(!out.starts_with('…') && !out.ends_with('…'));
        assert!(
            width_px(&out, 13.0) <= 200.0,
            "{out} {}",
            width_px(&out, 13.0)
        );
    }

    #[test]
    fn short_name_is_untouched() {
        assert_eq!(
            fit_at("guia-folio.pdf", 200.0, 13.0, Weight::Regular),
            "guia-folio.pdf"
        );
    }

    #[test]
    fn accented_long_name_respects_the_budget() {
        let out = fit_at("RELAÇÃO_DE_ÇÕES_ÓRGÃOS.pdf", 200.0, 13.0, Weight::Regular);
        assert!(
            width_px(&out, 13.0) <= 200.0,
            "{out} {}",
            width_px(&out, 13.0)
        );
    }

    #[test]
    fn nfd_name_is_composed_before_measuring() {
        let composed = "Locação_e_Ação_2024.pdf";
        let decomposed: String = composed.nfd().collect();
        assert_ne!(composed, decomposed);
        let out = fit_at(&decomposed, 400.0, 13.0, Weight::Regular);
        assert_eq!(out, composed);
        assert_eq!(width_px(&decomposed, 13.0), width_px(composed, 13.0));
    }

    #[test]
    fn every_budget_holds_the_measured_invariant() {
        for budget in [60.0, 120.0, 200.0, 400.0] {
            for name in NAMES {
                let out = fit_at(name, budget, 13.0, Weight::Regular);
                assert!(
                    width_px(&out, 13.0) <= budget,
                    "{name} budget {budget} out {out} {}",
                    width_px(&out, 13.0)
                );
            }
        }
    }

    #[test]
    fn budget_below_the_ellipsis_gives_the_ellipsis() {
        for name in NAMES {
            assert_eq!(fit_at(name, 5.0, 13.0, Weight::Regular), "…");
        }
    }

    #[test]
    fn card_name_keeps_extension_and_ellipsis_within_budget() {
        let budget = 138.0;
        for name in [
            "GABARITO Q... ESTUDO.pdf",
            "RELAÇÃO_DE_ÇÕES_ÓRGÃOS.pdf",
            "Relatorio_de_Atividades_2024_final_v3.pdf",
            "\u{6771}\u{4eac}\u{306e}\u{6587}\u{66f8}\u{306e}\u{66f8}\u{304d}\u{65b9}_2024.pdf",
            "Relatório_\u{1f600}_2024_versao_final.pdf",
        ] {
            let out = fit_name_at(name, budget, 13.0, Weight::Regular);
            assert!(
                width_px_at(&out, 13.0, Weight::Regular) <= budget,
                "{out} passa de {budget}"
            );
            assert!(out.contains('…'), "{out} devia ter reticências");
            assert!(out.ends_with(".pdf"), "extensão no fim: {out}");
            assert!(out.ends_with("….pdf"), "fim reticências + extensão: {out}");
        }
    }

    #[test]
    fn card_name_without_extension_ends_in_ellipsis() {
        let name = "Relatorio_sem_extensao_bem_longo_para_nao_caber";
        let out = fit_name_at(name, 138.0, 13.0, Weight::Regular);
        assert!(width_px(&out, 13.0) <= 138.0, "{out}");
        assert!(out.ends_with('…') && !out.contains(".pdf"), "{out}");
        assert_eq!(fit_name_at("curto", 138.0, 13.0, Weight::Regular), "curto");
    }

    #[test]
    fn card_short_names_pass_intact() {
        for name in ["guia-folio.pdf", "contrato.pdf", "nota"] {
            assert_eq!(fit_name_at(name, 138.0, 13.0, Weight::Regular), name);
        }
        let composed = "Locação_e_Ação_2024.pdf";
        let decomposed: String = composed.nfd().collect();
        assert_eq!(
            fit_name_at(&decomposed, 400.0, 13.0, Weight::Regular),
            composed
        );
    }

    /// Pasta com ponto e sufixo largo não vira `…`: se a extensão não cabe
    /// com a elipse e um caractere do tronco, o nome inteiro é medido e o
    /// começo continua legível.
    #[test]
    fn dotted_folder_with_long_suffix_keeps_its_prefix() {
        let name = "Projects.WWWWWWWWWWWWWWWWWWWW";
        let out = fit_name_at(name, 138.0, 13.0, Weight::Regular);
        assert!(
            width_px(&out, 13.0) <= 138.0,
            "mede {} px: {out}",
            width_px(&out, 13.0)
        );
        assert!(out.starts_with("Projects"), "{out}");
        assert!(out.ends_with('…'), "{out}");
        assert_ne!(out, "…");
    }

    /// Caso do TSUR-3: `v2.1` cabe? Não com a extensão inteira, então o
    /// nome inteiro é cortado e o prefixo `v2.1` não some em `….relatorio…`.
    #[test]
    fn dotted_versioned_name_keeps_its_prefix_before_ellipsis() {
        let name = "v2.1.relatorio_final_2024";
        let out = fit_name_at(name, 138.0, 13.0, Weight::Regular);
        assert!(
            width_px(&out, 13.0) <= 138.0,
            "mede {} px: {out}",
            width_px(&out, 13.0)
        );
        assert!(out.starts_with("v2.1"), "{out}");
        assert!(out.ends_with('…'), "{out}");
        assert!(!out.starts_with('…'), "elipse não abre o rótulo: {out}");
    }

    #[test]
    fn card_extreme_budget_falls_back_to_ellipsis() {
        assert_eq!(fit_name_at("contrato.pdf", 5.0, 13.0, Weight::Regular), "…");
    }

    #[test]
    fn tab_name_max_is_in_the_useful_band() {
        assert!((80.0..=320.0).contains(&TAB_NAME_MAX), "{TAB_NAME_MAX}");
    }
}
