//! «Abrir con»: Forja se apunta como programa para sus tipos de archivo, con el exe que está corriendo. En Windows,
//! en `HKCU\Software\Classes\Applications\forja.exe` (sin permisos de administrador) y quita la entrada rota que deja
//! Windows si en «Abrir con» se eligió el acceso directo `Forja.lnk` en vez del exe («No se puede ejecutar esta
//! aplicación en el equipo»). En Linux, un `forja.desktop` en ~/.local/share/applications.

/// Extensiones que se ofrecen (Forja abre cualquier texto; estas son las que tiene sentido proponer).
#[cfg(windows)]
const TYPES: &[&str] = &[
    "txt", "md", "markdown", "log", "csv", "tsv", "json", "toml", "yaml", "yml", "xml", "ini", "cfg", "conf", "http", "rest",
    "rs", "dart", "kt", "kts", "java", "gradle", "py", "js", "ts", "jsx", "tsx", "html", "htm", "css", "c", "h", "cpp", "hpp",
    "cs", "go", "sh", "ps1", "bat", "cmd", "sql", "svg", "png", "jpg", "jpeg", "gif", "bmp", "ico", "webp", "pdf",
];

/// Clave de «Abrir con» de un exe: va por el nombre del archivo (forja.exe).
#[cfg(windows)]
fn app_key(exe: &std::path::Path) -> String {
    format!("Software\\Classes\\Applications\\{}", exe.file_name().unwrap_or_default().to_string_lossy())
}

/// Quita el exe de «Abrir con» (al desinstalar).
#[cfg(windows)]
pub(crate) fn unregister(exe: &std::path::Path) {
    crate::install::system_delete(&app_key(exe));
}

/// Apunta el exe `exe` en «Abrir con». Devuelve qué se hizo, para enseñarlo.
#[cfg(windows)]
pub(crate) fn register(exe: &std::path::Path) -> Result<String, String> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegDeleteTreeW, RegSetKeyValueW};
    use windows_sys::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
    let w = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let base = app_key(exe);
    let set = |key: &str, name: Option<&str>, value: &str| {
        let (k, v) = (w(&format!("{base}{key}")), w(value));
        let n = name.map(w);
        // SAFETY: cadenas terminadas en cero, vivas durante la llamada; el tamaño va en bytes con el cero final.
        let r = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, k.as_ptr(), n.as_ref().map_or(std::ptr::null(), |n| n.as_ptr()), REG_SZ, v.as_ptr().cast(), (v.len() * 2) as u32) };
        if r == 0 { Ok(()) } else { Err(format!("Windows no dejó escribir en el registro (error {r})")) }
    };
    let e = exe.display();
    set("\\shell\\open\\command", None, &format!("\"{e}\" \"%1\""))?;
    let stem = exe.file_stem().unwrap_or_default().to_string_lossy();
    set("", Some("FriendlyAppName"), if stem == "forja" { "Forja" } else { &stem })?;
    set("\\DefaultIcon", None, &format!("\"{e}\",0"))?;
    for t in TYPES {
        set("\\SupportedTypes", Some(&format!(".{t}")), "")?;
    }
    // La entrada rota del acceso directo, si la hay (si no existe, no pasa nada).
    let lnk = w("Software\\Classes\\Applications\\Forja.lnk");
    // SAFETY: cadena terminada en cero; SHChangeNotify sin elementos solo avisa al Explorador.
    let fixed = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, lnk.as_ptr()) } == 0;
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, std::ptr::null(), std::ptr::null()) };
    let extra = if fixed { " Quitada la entrada rota del acceso directo «Forja.lnk»." } else { "" };
    Ok(format!("Forja sale en «Abrir con» para {} tipos de archivo, con {e}.{extra}", TYPES.len()))
}

/// Linux: un .desktop con los tipos de archivo, que los escritorios leen para «Abrir con».
// shortcut: escrito sin probar en Linux; los tipos van como «text/plain» y unos pocos más, no uno por extensión.
#[cfg(not(windows))]
fn desktop_file(exe: &std::path::Path) -> Option<std::path::PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(std::path::Path::new(&home).join(".local/share/applications").join(format!("{}.desktop", exe.file_stem()?.to_string_lossy())))
}

#[cfg(not(windows))]
pub(crate) fn unregister(exe: &std::path::Path) {
    if let Some(f) = desktop_file(exe) {
        let _ = std::fs::remove_file(f);
    }
}

#[cfg(not(windows))]
pub(crate) fn register(exe: &std::path::Path) -> Result<String, String> {
    let file = desktop_file(exe).ok_or("no se sabe cuál es la carpeta personal")?;
    std::fs::create_dir_all(file.parent().unwrap()).map_err(|e| e.to_string())?;
    let mime = "text/plain;text/markdown;text/csv;application/json;application/xml;image/png;image/jpeg;image/gif;image/webp;image/svg+xml;application/pdf;";
    let body = format!("[Desktop Entry]\nType=Application\nName=Forja\nExec=\"{}\" %f\nMimeType={mime}\nTerminal=false\nCategories=Development;TextEditor;\n", exe.display());
    std::fs::write(&file, body).map_err(|e| e.to_string())?;
    Ok(format!("Forja sale en «Abrir con» ({})", file.display()))
}

/// ¿Corre desde la carpeta de compilación? Entonces cada compilación lo reescribe y, mientras, no se puede abrir.
pub(crate) fn from_build_dir() -> bool {
    std::env::current_exe().is_ok_and(|e| e.components().any(|c| c.as_os_str() == "target"))
}
