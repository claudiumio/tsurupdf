//! Gera a tabela de bytes dos ícones Ori a partir de `assets/icons/ori/*.svg`
//! e o RGBA do ícone da janela a partir do PNG do app.
//!
//! O crate embute os SVGs com `include_bytes!`, e uma tabela escrita à mão
//! divergia do diretório a cada ícone novo. Aqui o diretório é a única fonte:
//! todo `.svg` vira uma linha da tabela, sem lista paralela para manter.
//!
//! `window_icon.rgba` é o mesmo desenho do `tsuru-app-icon-1024.png` (a arte
//! que o bundle empacota), reduzido a 256×256: o `_NET_WM_ICON` quer pixels,
//! não PNG, e 256 cobre os 32–128 em que o WM desenha a janela.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn main() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icons/ori");
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("ler {}: {e}", dir.display()))
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            if path.extension()? != "svg" {
                return None;
            }
            Some(path.file_stem()?.to_string_lossy().into_owned())
        })
        .collect();
    names.sort();

    let mut arms = String::new();
    for name in &names {
        let path = dir.join(format!("{name}.svg"));
        let path = path.to_string_lossy().replace('\\', "/");
        writeln!(arms, "        {name:?} => Some(include_bytes!({path:?})),").expect("tabela");
    }

    let code = format!(
        "/// Bytes do SVG de `name`, embutidos na compilação.\n\
         pub fn ori_bytes(name: &str) -> Option<&'static [u8]> {{\n\
         \x20   match name {{\n\
         {arms}\
         \x20       _ => None,\n\
         \x20   }}\n\
         }}\n"
    );
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR")).join("ori_icons.rs");
    std::fs::write(&out, code).unwrap_or_else(|e| panic!("escrever {}: {e}", out.display()));

    window_icon();

    println!("cargo:rerun-if-changed=assets/icons/ori");
    println!("cargo:rerun-if-changed=../../public/tsuru-app-icon-1024.png");
    println!("cargo:rerun-if-changed=build.rs");
}

/// Lado do ícone embutido; o iced recebe o mesmo número em `Icon::from_rgba`.
const ICON_SIDE: usize = 256;

/// Decodifica o PNG do app e o reduz a `ICON_SIDE`² em RGBA reto (média de
/// caixa: 1024/256 = 4×4 exato; a arte tem bordas macias e só perde ruído).
fn window_icon() {
    let png = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../public/tsuru-app-icon-1024.png");
    let file = std::fs::File::open(&png).unwrap_or_else(|e| panic!("abrir {}: {e}", png.display()));
    let decoder = png::Decoder::new(std::io::BufReader::new(file));
    let mut reader = decoder
        .read_info()
        .unwrap_or_else(|e| panic!("ler {}: {e}", png.display()));
    let mut buffer = vec![0; reader.output_buffer_size().unwrap_or(0)];
    let info = reader
        .next_frame(&mut buffer)
        .unwrap_or_else(|e| panic!("decodificar {}: {e}", png.display()));
    let (width, height) = (info.width as usize, info.height as usize);
    assert_eq!(
        (width, height),
        (1024, 1024),
        "{} precisa ser 1024×1024",
        png.display()
    );
    let channels = match info.color_type {
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        other => panic!("{}: {:?} não suportado", png.display(), other),
    };
    let step = width / ICON_SIDE;
    let mut rgba = Vec::with_capacity(ICON_SIDE * ICON_SIDE * 4);
    for y in 0..ICON_SIDE {
        for x in 0..ICON_SIDE {
            let mut sum = [0u32; 4];
            for sy in 0..step {
                for sx in 0..step {
                    let i = ((y * step + sy) * width + (x * step + sx)) * channels;
                    for (c, total) in sum.iter_mut().enumerate().take(channels) {
                        *total += u32::from(buffer[i + c]);
                    }
                }
            }
            let count = (step * step) as u32;
            for total in sum.iter_mut() {
                *total = (*total + count / 2) / count;
            }
            let alpha = if channels == 4 { sum[3] } else { 255 };
            rgba.extend_from_slice(&[sum[0] as u8, sum[1] as u8, sum[2] as u8, alpha as u8]);
        }
    }
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR")).join("window_icon.rgba");
    std::fs::write(&out, &rgba).unwrap_or_else(|e| panic!("escrever {}: {e}", out.display()));
}
