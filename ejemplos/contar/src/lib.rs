//! Extensión de ejemplo: cuenta las líneas, palabras y caracteres del archivo abierto y lo dice en un aviso.

// Las funciones que Forja da a las extensiones (módulo «forja»). Ver la guía (F1 › Crear extensiones).
#[link(wasm_import_module = "forja")]
unsafe extern "C" {
    fn text(ptr: *mut u8, cap: i32) -> i32;
    fn notify(ptr: *const u8, len: i32);
}

/// El texto del archivo abierto. Si no cabe en el búfer, Forja dice cuánto ocupa y se pide otra vez.
fn open_text() -> String {
    let mut buf = vec![0u8; 64 * 1024];
    let mut n = unsafe { text(buf.as_mut_ptr(), buf.len() as i32) }.max(0) as usize;
    if n > buf.len() {
        buf.resize(n, 0);
        n = unsafe { text(buf.as_mut_ptr(), buf.len() as i32) }.max(0) as usize;
    }
    String::from_utf8_lossy(&buf[..n.min(buf.len())]).into_owned()
}

fn say(s: &str) {
    unsafe { notify(s.as_ptr(), s.len() as i32) }
}

/// Forja llama a `run` con cada orden de la extensión (aquí solo hay una).
#[unsafe(no_mangle)]
pub extern "C" fn run() {
    let t = open_text();
    say(&format!("{} líneas, {} palabras, {} caracteres", t.lines().count(), t.split_whitespace().count(), t.chars().count()));
}
