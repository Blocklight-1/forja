//! Informe al cerrarse de golpe y arranque seguro.
//! - Si Forja falla (un panic de Rust en el hilo de la ventana), se guarda qué falló, dónde en el código, la versión y
//!   el sistema; nunca el contenido de archivos ni claves, y la carpeta personal se cambia por «~». Al volver a abrir,
//!   se enseña y se elige si mandarlo. Los cierres nativos (controlador gráfico, visor web) no dejan informe.
//! - Cada arranque se apunta y se borra al enseñar la ventana: si los dos anteriores no llegaron, este es seguro (sin
//!   extensiones ni las pestañas de la sesión).

use std::path::PathBuf;

const MAIL: &str = "pepelacor847@gmail.com";

fn report_file() -> PathBuf {
    forja_config::dir().join("informe-cierre.txt")
}

fn starts_file() -> PathBuf {
    forja_config::dir().join("arranques-sin-acabar")
}

/// Al empezar `main`: guarda el informe si el hilo de la ventana falla (y deja el aviso de siempre en la consola).
pub(crate) fn install_hook() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if std::thread::current().name() == Some("main") {
            let msg = info.payload_as_str().unwrap_or("(sin mensaje)");
            let at = info.location().map_or(String::new(), |l| format!("{}:{}", l.file(), l.line()));
            let _ = std::fs::create_dir_all(forja_config::dir());
            let _ = std::fs::write(report_file(), report(msg, &at, &home()));
        }
        prev(info);
    }));
}

fn home() -> String {
    std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")).unwrap_or_default()
}

/// El texto del informe. Lo que va entre comillas invertidas con espacios o largo (p. ej. un trozo de texto en
/// «byte index 3 is not a char boundary … of `…`») se quita; los nombres de código cortos se quedan.
// shortcut: un texto corto y sin espacios entre comillas invertidas se quedaría; los mensajes de Rust no lo traen así.
fn report(msg: &str, at: &str, home: &str) -> String {
    let mut clean = String::new();
    let mut parts = msg.split('`');
    clean += parts.next().unwrap_or_default();
    for (i, p) in parts.enumerate() {
        let quoted = i % 2 == 0;
        clean.push('`');
        clean += if quoted && (p.contains(char::is_whitespace) || p.chars().count() > 40) { "…" } else { p };
    }
    let mut text = format!("Forja {}\nSistema: {}\nFallo: {clean}\nDónde: {at}\n", env!("CARGO_PKG_VERSION"), system());
    if !home.is_empty() {
        text = text.replace(home, "~");
    }
    text
}

/// El sistema, para el informe: en Windows, con su versión (del registro).
#[cfg(windows)]
fn system() -> String {
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    let w = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let read = |name: &str| {
        let (mut buf, mut len) = ([0u16; 128], 256u32);
        let key = w(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
        let ok = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, key.as_ptr(), w(name).as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), buf.as_mut_ptr().cast(), &mut len) } == 0;
        ok.then(|| String::from_utf16_lossy(&buf[..(len as usize / 2).saturating_sub(1)]))
    };
    format!("{} (compilación {}), {}", read("ProductName").unwrap_or("Windows".into()), read("CurrentBuild").unwrap_or_default(), std::env::consts::ARCH)
}

#[cfg(not(windows))]
fn system() -> String {
    format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)
}

/// El informe del último cierre de golpe, si lo hay.
pub(crate) fn pending() -> Option<String> {
    std::fs::read_to_string(report_file()).ok()
}

/// Ya se ha elegido qué hacer con el informe.
pub(crate) fn forget() {
    let _ = std::fs::remove_file(report_file());
}

/// Al arrancar: apunta un arranque más. `true` si los dos anteriores no llegaron a enseñar la ventana.
pub(crate) fn begin() -> bool {
    let n: u32 = std::fs::read_to_string(starts_file()).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0);
    let _ = std::fs::create_dir_all(forja_config::dir());
    let _ = std::fs::write(starts_file(), (n + 1).to_string());
    n >= 2
}

/// La ventana ya se ve: el arranque ha terminado.
pub(crate) fn started() {
    let _ = std::fs::remove_file(starts_file());
}

/// Enlaces para mandar el informe: (correo, aviso en GitHub).
pub(crate) fn links(text: &str, repo: &str) -> (String, String) {
    let title = "Forja se cerró de golpe";
    let mail = format!("mailto:{MAIL}?subject={}&body={}", encode(title), encode(text));
    let issue = format!("https://github.com/{repo}/issues/new?title={}&body={}", encode(title), encode(&format!("```\n{text}```\n\nQué estaba haciendo: ")));
    (mail, issue)
}

/// Codifica para una URL todo lo que no sea letra, cifra o `-_.~`.
fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_hides_text_and_home() {
        let r = report("byte index 3 is not a char boundary; it is inside 'é' of `hola é mundo` en `Result::unwrap()`", r"C:\Users\ana\x.rs:3", r"C:\Users\ana");
        assert!(r.contains("of `…` en `Result::unwrap()`"), "{r}");
        assert!(r.contains(r"Dónde: ~\x.rs:3"), "{r}");
        assert_eq!(encode("a b/ñ"), "a%20b%2F%C3%B1");
    }
}
