//! Motor de PDF: PDFium en un proceso aparte (`forja --motor-pdf <pdfium> <archivo>`). Así, al cerrar el PDF se
//! devuelve toda su memoria y un PDF que hace fallar a PDFium (es C++ y lee archivos ajenos) no tumba Forja.
//!
//! Protocolo: Forja escribe órdenes de una línea en su entrada (`pagina <n> <ancho>`, `texto <n>`) y el motor
//! contesta con tramas `letra + largo (u32) + datos`: `A` abierto (JSON), `P` página dibujada, `T` texto y enlaces
//! de una página (JSON), `E` error. Al cerrarse su entrada, el motor acaba.

use std::{
    fs,
    io::{self, BufRead, Read, Write},
    path::{Path, PathBuf},
};

/// PDFium de bblanchon/pdfium-binaries, comprimido con zlib dentro del exe.
#[cfg(windows)]
const PDFIUM: (&[u8], &str, &str) = (
    include_bytes!("../assets/pdfium/pdfium-win-x64.dll.z"),
    "pdfium-162.0.8230.dll",
    "1e87882fd4e480fc1ced12d6fb5c1b39f0d920f00a228832422cc8bbc128cb8f",
);

fn sha256(data: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

/// Ruta de PDFium listo para cargar: lo saca del exe la primera vez y comprueba siempre que es el esperado.
pub fn library() -> Result<PathBuf, String> {
    #[cfg(windows)]
    {
        let (packed, name, hash) = PDFIUM;
        let dir = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("forja");
        let path = dir.join(name);
        if fs::read(&path).is_ok_and(|d| sha256(&d) == hash) {
            return Ok(path);
        }
        let data = miniz_oxide::inflate::decompress_to_vec_zlib(packed).map_err(|e| format!("PDFium dentro de Forja está dañado: {e:?}"))?;
        if sha256(&data) != hash {
            return Err("PDFium dentro de Forja no es el esperado".into());
        }
        // A un temporal y luego se renombra: dos Forja a la vez no ven nunca uno a medias.
        let tmp = dir.join(format!("{name}.{}", std::process::id()));
        fs::create_dir_all(&dir).and_then(|()| fs::write(&tmp, &data)).and_then(|()| fs::rename(&tmp, &path)).map_err(|e| format!("No se pudo preparar PDFium en {}: {e}", dir.display()))?;
        Ok(path)
    }
    // shortcut: solo va dentro la versión de Windows; para Linux, meter libpdfium.so de la misma página igual que la .dll.
    #[cfg(not(windows))]
    Err("Los PDF aún no se pueden abrir en este sistema".into())
}

pub fn frame(out: &mut (impl Write + ?Sized), tag: u8, data: &[u8]) -> io::Result<()> {
    out.write_all(&[tag])?;
    out.write_all(&(data.len() as u32).to_le_bytes())?;
    out.write_all(data)?;
    out.flush()
}

pub fn read_frame(inp: &mut impl Read) -> io::Result<(u8, Vec<u8>)> {
    let mut head = [0u8; 5];
    inp.read_exact(&mut head)?;
    let mut data = vec![0; u32::from_le_bytes(head[1..].try_into().unwrap()) as usize];
    inp.read_exact(&mut data)?;
    Ok((head[0], data))
}

/// Lo que se sabe del documento al abrirlo: tamaño de cada página en puntos e índice (nivel, título, página).
#[derive(serde::Serialize, serde::Deserialize, Default, Debug, PartialEq)]
pub struct Opened {
    pub pages: Vec<[f32; 2]>,
    pub outline: Vec<(usize, String, Option<usize>)>,
}

/// Texto de una página: cada carácter con su caja `[izquierda, arriba, derecha, abajo]` en puntos desde arriba a la
/// izquierda, y los enlaces: caja, página de destino o dirección.
#[derive(serde::Serialize, serde::Deserialize, Default, Debug)]
pub struct Text {
    pub page: usize,
    pub chars: Vec<(char, [f32; 4])>,
    pub links: Vec<([f32; 4], Option<usize>, Option<String>)>,
}

/// El proceso del motor. Devuelve el código de salida.
pub fn worker(dll: &Path, file: &Path) -> i32 {
    serve(dll, file, io::stdin().lock(), io::stdout().lock())
}

/// Atiende las órdenes de `inp` hasta que se acaba, contestando en `out`.
fn serve(dll: &Path, file: &Path, inp: impl BufRead, mut out: impl Write) -> i32 {
    use pdfium_render::prelude::*;
    let fail = |out: &mut dyn Write, e: String| {
        let _ = frame(out, b'E', e.as_bytes());
        1
    };
    let pdfium = match Pdfium::bind_to_library(dll) {
        Ok(b) => Pdfium::new(b),
        Err(e) => return fail(&mut out, format!("No se pudo cargar PDFium: {e:?}")),
    };
    let doc = match pdfium.load_pdf_from_file(file, None) {
        Ok(d) => d,
        Err(PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError)) => return fail(&mut out, "El PDF tiene contraseña; Forja aún no los abre".into()),
        Err(e) => return fail(&mut out, format!("No se pudo abrir el PDF: {e:?}")),
    };
    let page_of = |d: Option<PdfDestination>| d.and_then(|d| d.page_index().ok()).map(|p| p as usize);
    let mut opened = Opened { pages: doc.pages().iter().map(|p| [p.width().value, p.height().value]).collect(), outline: vec![] };
    // Índice: se recorre en profundidad, con un tope por si un PDF tiene un ciclo en sus marcadores.
    let mut stack: Vec<(usize, PdfBookmark)> = doc.bookmarks().root().map(|b| vec![(0, b)]).unwrap_or_default();
    while let Some((depth, b)) = stack.pop().filter(|_| opened.outline.len() < 5000) {
        if let Some(next) = b.next_sibling() {
            stack.push((depth, next));
        }
        if let Some(child) = b.first_child() {
            stack.push((depth + 1, child));
        }
        opened.outline.push((depth, b.title().unwrap_or_default(), page_of(b.destination())));
    }
    if frame(&mut out, b'A', &serde_json::to_vec(&opened).unwrap()).is_err() {
        return 0;
    }
    for line in inp.lines() {
        let Ok(line) = line else { break };
        let mut w = line.split_whitespace();
        let (cmd, n, width) = (w.next(), w.next().and_then(|n| n.parse::<i32>().ok()), w.next().and_then(|n| n.parse::<i32>().ok()));
        let Some(page) = n.and_then(|n| doc.pages().get(n).ok()) else { continue };
        let h = page.height().value;
        let sent = match (cmd, width) {
            (Some("pagina"), Some(width)) => {
                let cfg = PdfRenderConfig::new().set_target_width(width.clamp(16, 8192));
                match page.render_with_config(&cfg) {
                    Ok(bmp) => {
                        let mut data = Vec::with_capacity(12 + (bmp.width() * bmp.height() * 4) as usize);
                        for v in [n.unwrap() as u32, bmp.width() as u32, bmp.height() as u32] {
                            data.extend(v.to_le_bytes());
                        }
                        data.extend(bmp.as_rgba_bytes());
                        frame(&mut out, b'P', &data)
                    }
                    Err(e) => frame(&mut out, b'E', format!("No se pudo dibujar la página {}: {e:?}", n.unwrap() + 1).as_bytes()),
                }
            }
            (Some("texto"), _) => {
                let rect = |r: PdfRect| [r.left().value, h - r.top().value, r.right().value, h - r.bottom().value];
                let mut t = Text { page: n.unwrap() as usize, ..Default::default() };
                if let Ok(text) = page.text() {
                    t.chars = text.chars().iter().filter_map(|c| Some((c.unicode_char()?, rect(c.loose_bounds().ok()?)))).collect();
                }
                for l in page.links().iter() {
                    let Ok(r) = l.rect() else { continue };
                    let uri = l.action().and_then(|a| a.as_uri_action().and_then(|u| u.uri().ok()));
                    let to = page_of(l.destination()).or_else(|| l.action().and_then(|a| page_of(a.as_local_destination_action()?.destination().ok())));
                    t.links.push((rect(r), to, uri));
                }
                frame(&mut out, b'T', &serde_json::to_vec(&t).unwrap())
            }
            _ => Ok(()),
        };
        if sent.is_err() {
            break; // Forja se ha ido
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip() {
        let mut buf = Vec::new();
        frame(&mut buf, b'A', b"hola").unwrap();
        frame(&mut buf, b'P', &[]).unwrap();
        let mut r = &buf[..];
        assert_eq!(read_frame(&mut r).unwrap(), (b'A', b"hola".to_vec()));
        assert_eq!(read_frame(&mut r).unwrap(), (b'P', vec![]));
        assert!(read_frame(&mut r).is_err());
    }

    /// PDFium sale del exe, se comprueba y el motor abre un PDF de verdad, lo dibuja y saca su texto.
    #[cfg(windows)]
    #[test]
    fn library_and_worker() {
        let dll = library().unwrap();
        assert_eq!(library().unwrap(), dll, "la segunda vez reutiliza el que ya está");
        // Un PDF mínimo de una página A4 con «Hola» escrito.
        let pdf = std::env::temp_dir().join("forja-prueba.pdf");
        fs::write(&pdf, MINI_PDF).unwrap();
        let mut buf = Vec::new();
        assert_eq!(serve(&dll, &pdf, &b"pagina 0 100\ntexto 0\n"[..], &mut buf), 0);
        let mut out = &buf[..];
        let (tag, data) = read_frame(&mut out).unwrap();
        assert_eq!(tag, b'A', "{}", String::from_utf8_lossy(&data));
        let opened: Opened = serde_json::from_slice(&data).unwrap();
        assert_eq!(opened.pages, [[595.0, 842.0]]);
        let (tag, data) = read_frame(&mut out).unwrap();
        let (w, h) = (u32::from_le_bytes(data[4..8].try_into().unwrap()), u32::from_le_bytes(data[8..12].try_into().unwrap()));
        assert_eq!((tag, w, h, data.len()), (b'P', 100, 142, 12 + 100 * 142 * 4));
        let (tag, data) = read_frame(&mut out).unwrap();
        let t: Text = serde_json::from_slice(&data).unwrap();
        assert_eq!((tag, t.chars.iter().map(|c| c.0).collect::<String>()), (b'T', "Hola".to_owned()));
    }

    #[cfg(windows)]
    const MINI_PDF: &str = "%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 595 842]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>endobj\n4 0 obj<</Length 36>>stream\nBT /F1 24 Tf 72 700 Td (Hola) Tj ET\nendstream endobj\n5 0 obj<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>endobj\ntrailer<</Root 1 0 R>>\n%%EOF\n";
}
