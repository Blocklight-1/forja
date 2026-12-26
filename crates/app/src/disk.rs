//! Leer y guardar archivos de texto: saltos de línea, BOM y codificación (UTF-8, UTF-16, Windows-1252), y aviso
//! cuando lo que hay no es texto o no se puede guardar sin perder bytes.

use std::{fs, io, path::Path};

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum Enc {
    #[default]
    Utf8,
    Utf16Le,
    Utf16Be,
    /// El «Latin-1» de Windows (ISO-8859-1 más € y comillas tipográficas en 0x80–0x9F).
    Win1252,
}

/// Cómo estaba el archivo en disco, para guardarlo igual.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Disk {
    pub crlf: bool,
    /// Empezaba con la marca de orden de bytes. El editor y el servidor LSP la ven fuera del texto (si no, el
    /// servidor de Dart cuenta las columnas sin ella y las ediciones caen un carácter antes).
    pub bom: bool,
    pub enc: Enc,
}

/// Por qué un archivo se abre en solo lectura.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Warn {
    /// UTF-8 con algunos bytes rotos: se ven como � y al guardar se perderían.
    Broken,
    /// No parece texto (bytes NUL, muchos caracteres de control).
    Binary,
}

/// Bytes 0x80–0x9F de Windows-1252 (los demás coinciden con Unicode). `\0` = sin definir.
const W1252: [char; 32] = [
    '€', '\0', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\0', 'Ž', '\0', '\0', '‘', '’', '“', '”', '•',
    '–', '—', '˜', '™', 'š', '›', 'œ', '\0', 'ž', 'Ÿ',
];

fn from_1252(b: u8) -> char {
    match b {
        0x80..=0x9F => W1252[(b - 0x80) as usize],
        _ => b as char,
    }
}

/// Carácter de control que no se ve en un texto normal (tabulador y saltos sí son normales).
#[cfg(test)]
fn odd(c: char) -> bool {
    (c.is_control() && !matches!(c, '\t' | '\n' | '\r' | '\x0c')) || c == '\0'
}

/// Cuántos caracteres de `t` cumplen `odd`, mirando los bytes (sin decodificar: en un archivo de 20 MB va varias
/// veces más rápido). En UTF-8 los de control son un byte < 0x20 o 0x7F, o 0xC2 seguido de 0x80–0x9F.
fn odd_count(t: &str) -> usize {
    let (mut n, mut prev) = (0, 0u8);
    for &x in t.as_bytes() {
        if (x < 0x20 && !matches!(x, b'\t' | b'\n' | b'\r' | 0x0c)) || x == 0x7f || (prev == 0xc2 && (0x80..=0x9f).contains(&x)) {
            n += 1;
        }
        prev = x;
    }
    n
}

fn utf16(bytes: &[u8], le: bool) -> String {
    let units = bytes.chunks_exact(2).map(|p| if le { u16::from_le_bytes([p[0], p[1]]) } else { u16::from_be_bytes([p[0], p[1]]) });
    char::decode_utf16(units).map(|c| c.unwrap_or('\u{fffd}')).collect()
}

/// Texto de unos bytes, cómo guardarlo y si conviene abrirlo en solo lectura.
/// Se queda con los bytes: lo normal (UTF-8 sin BOM) no se copia.
pub fn decode(bytes: Vec<u8>) -> (String, Disk, Option<Warn>) {
    let (text, bom, enc, mut warn) = if let Some(rest) = bytes.strip_prefix(b"\xEF\xBB\xBF") {
        let t = String::from_utf8_lossy(rest).into_owned();
        let broken = std::str::from_utf8(rest).is_err();
        (t, true, Enc::Utf8, broken.then_some(Warn::Broken))
    } else if let Some(rest) = bytes.strip_prefix(b"\xFF\xFE") {
        (utf16(rest, true), true, Enc::Utf16Le, None)
    } else if let Some(rest) = bytes.strip_prefix(b"\xFE\xFF") {
        (utf16(rest, false), true, Enc::Utf16Be, None)
    } else {
        match String::from_utf8(bytes) {
            Ok(t) => (t, false, Enc::Utf8, None),
            Err(e) => guess(e.as_bytes()),
        }
    };
    // Bytes NUL o muchos caracteres de control: no es texto, aunque se haya podido leer.
    let total = text.len().max(1);
    if warn.is_none() && (text.contains('\0') || odd_count(&text) * 100 > total) {
        warn = Some(Warn::Binary);
    }
    let crlf = text.contains("\r\n");
    let text = if crlf { crlf_to_lf(text) } else { text };
    (text, Disk { crlf, bom, enc }, warn)
}

/// Quita el `\r` de cada `\r\n` en el sitio, sin otra copia del texto.
fn crlf_to_lf(t: String) -> String {
    let mut v = t.into_bytes();
    let mut w = 0;
    for r in 0..v.len() {
        if !(v[r] == b'\r' && v.get(r + 1) == Some(&b'\n')) {
            v[w] = v[r];
            w += 1;
        }
    }
    v.truncate(w);
    String::from_utf8(v).expect("quitar un \\r ASCII deja UTF-8 válido")
}

/// Sin BOM y sin ser UTF-8 válido: UTF-16 si tiene la pinta (un NUL de cada dos bytes), UTF-8 roto si casi todo
/// es UTF-8, Windows-1252 si así sale texto con sentido, y si no, binario.
fn guess(bytes: &[u8]) -> (String, bool, Enc, Option<Warn>) {
    let sample = &bytes[..bytes.len().min(64 * 1024) & !1];
    let zeros = |odd: usize| sample.iter().skip(odd).step_by(2).filter(|&&b| b == 0).count();
    let half = (sample.len() / 2).max(1);
    if zeros(1) * 3 > half && zeros(0) * 20 < half {
        return (utf16(bytes, true), false, Enc::Utf16Le, None);
    }
    if zeros(0) * 3 > half && zeros(1) * 20 < half {
        return (utf16(bytes, false), false, Enc::Utf16Be, None);
    }
    // Cuántos caracteres de más de un byte son UTF-8 válido y cuántos bytes no lo son.
    let (mut good, mut bad, mut rest) = (0usize, 0usize, bytes);
    loop {
        match std::str::from_utf8(rest) {
            Ok(s) => {
                good += s.chars().filter(|c| c.len_utf8() > 1).count();
                break;
            }
            Err(e) => {
                let ok = unsafe { std::str::from_utf8_unchecked(&rest[..e.valid_up_to()]) };
                good += ok.chars().filter(|c| c.len_utf8() > 1).count();
                let skip = e.error_len().unwrap_or(rest.len() - e.valid_up_to());
                bad += skip;
                rest = &rest[e.valid_up_to() + skip..];
            }
        }
    }
    if good > bad {
        return (String::from_utf8_lossy(bytes).into_owned(), false, Enc::Utf8, Some(Warn::Broken));
    }
    // Si al leerlo como Windows-1252 sale texto (casi sin controles), lo es; si no, es binario.
    let text: String = bytes.iter().map(|&b| from_1252(b)).collect();
    let weird = odd_count(&text);
    let warn = (weird * 100 > text.len().max(1)).then_some(Warn::Binary);
    (text, false, Enc::Win1252, warn)
}

/// Bytes para guardar el texto como estaba el archivo. Error si hay caracteres que la codificación no admite.
pub fn encode(text: &str, disk: Disk) -> io::Result<Vec<u8>> {
    let text = if disk.crlf { text.replace('\n', "\r\n") } else { text.to_owned() };
    let mut out = Vec::with_capacity(text.len() + 3);
    match disk.enc {
        Enc::Utf8 => {
            if disk.bom {
                out.extend_from_slice(b"\xEF\xBB\xBF");
            }
            out.extend_from_slice(text.as_bytes());
        }
        Enc::Utf16Le | Enc::Utf16Be => {
            let le = disk.enc == Enc::Utf16Le;
            for u in std::iter::once(0xFEFF).filter(|_| disk.bom).chain(text.encode_utf16()) {
                out.extend_from_slice(&if le { u.to_le_bytes() } else { u.to_be_bytes() });
            }
        }
        Enc::Win1252 => {
            for c in text.chars() {
                let b = match c as u32 {
                    n @ (0..=0x7F | 0xA0..=0xFF) => Some(n as u8),
                    _ => W1252.iter().position(|&w| w == c && w != '\0').map(|i| 0x80 + i as u8),
                };
                let Some(b) = b else {
                    let msg = format!("«{c}» no existe en Windows-1252, la codificación de este archivo; quítalo o guarda el texto en otro archivo");
                    return Err(io::Error::new(io::ErrorKind::InvalidData, msg));
                };
                out.push(b);
            }
        }
    }
    Ok(out)
}

pub fn read(path: &Path) -> io::Result<(String, Disk, Option<Warn>)> {
    let bytes = fs::read(path)?;
    crate::medir::mark("leer del disco");
    Ok(decode(bytes))
}

pub fn write(path: &Path, text: &str, disk: Disk) -> io::Result<()> {
    fs::write(path, encode(text, disk)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn odd_count_matches_chars() {
        for t in ["hola\tmundo\r\n", "a\u{1}b\u{7f}c\u{85}d\u{9f}é\u{a0}\0", "日本\u{c}x"] {
            assert_eq!(odd_count(t), t.chars().filter(|&c| odd(c)).count(), "{t:?}");
        }
    }

    fn roundtrip(bytes: &[u8]) -> (String, Disk, Option<Warn>) {
        let (text, disk, warn) = decode(bytes.to_vec());
        if warn.is_none() {
            assert_eq!(encode(&text, disk).unwrap(), bytes, "se guarda igual que estaba");
        }
        (text, disk, warn)
    }

    #[test]
    fn line_endings_and_bom_roundtrip() {
        for raw in ["a\r\nb\r\n", "a\nb\n", "", "sin salto", "\u{feff}x\r\ny"] {
            let (text, ..) = roundtrip(raw.as_bytes());
            assert!(!text.contains('\r') && !text.starts_with('\u{feff}'));
        }
    }

    #[test]
    fn reads_and_writes_other_encodings() {
        let le: Vec<u8> = [0xFF, 0xFE].into_iter().chain("año €".encode_utf16().flat_map(u16::to_le_bytes)).collect();
        assert_eq!(roundtrip(&le).0, "año €");
        let be: Vec<u8> = "año".encode_utf16().flat_map(u16::to_be_bytes).collect();
        assert_eq!(roundtrip(&be), ("año".into(), Disk { enc: Enc::Utf16Be, ..Disk::default() }, None), "UTF-16 sin BOM");
        let latin = b"Espa\xF1a cuesta 5 \x80, \x93hola\x94\n";
        let (text, disk, warn) = roundtrip(latin);
        assert_eq!((text.as_str(), disk.enc, warn), ("España cuesta 5 €, “hola”\n", Enc::Win1252, None));
        assert!(encode("中", disk).is_err(), "no cabe en Windows-1252: error en vez de perderlo");
    }

    #[test]
    fn warns_on_broken_utf8_and_binary() {
        let mut broken = "ñandú ".repeat(50).into_bytes();
        broken.extend_from_slice(b"\xFF\xFE\xFD roto");
        let (text, _, warn) = decode(broken.clone());
        assert_eq!(warn, Some(Warn::Broken));
        assert!(text.contains('\u{fffd}') && text.starts_with("ñandú"));
        assert_eq!(decode(b"hola\0mundo".to_vec()).2, Some(Warn::Binary), "con NUL");
        let random: Vec<u8> = (0..4096u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect();
        assert_eq!(decode(random.clone()).2, Some(Warn::Binary));
        assert_eq!(decode(vec![]).2, None);
    }
}
