//! Instalarse en una carpeta fija, sin administrador. En Windows: `%LOCALAPPDATA%\Programs\Forja\forja.exe`, acceso en
//! el menú Inicio (y en el escritorio, si se pide), «Abrir con» y una entrada en Configuración › Aplicaciones que
//! llama a `forja --desinstalar`. En Linux: `~/.local/bin/forja` y su `.desktop`.
//! `FORJA_NOMBRE` cambia el nombre (carpeta, exe, accesos y claves del registro) para probarlo sin tocar la
//! instalación de verdad.

use std::path::{Path, PathBuf};

/// Nombre de la aplicación: «Forja», o el de `FORJA_NOMBRE` para probar.
fn name() -> String {
    std::env::var("FORJA_NOMBRE").ok().filter(|n| !n.is_empty()).unwrap_or_else(|| "Forja".into())
}

/// Dónde va el exe instalado.
pub(crate) fn target() -> Option<PathBuf> {
    let exe = format!("{}{}", name().to_lowercase(), std::env::consts::EXE_SUFFIX);
    #[cfg(windows)]
    return Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Programs").join(name()).join(exe));
    #[cfg(not(windows))]
    return Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/bin").join(exe));
}

/// ¿Es este el exe instalado? (sin distinguir mayúsculas, como Windows)
pub(crate) fn installed() -> bool {
    let low = |p: &Path| p.to_string_lossy().to_lowercase();
    std::env::current_exe().ok().zip(target()).is_some_and(|(a, b)| low(&a) == low(&b))
}

/// ¿Tiene sentido ofrecer instalarse? No si ya lo está, si es portátil o si corre desde la carpeta de compilación.
pub(crate) fn offer() -> bool {
    !installed() && forja_config::portable(std::env::current_exe().ok().as_deref()).is_none() && !crate::open_with::from_build_dir()
}

/// Copia el exe a su sitio, crea los accesos y lo apunta en el sistema. Devuelve el exe instalado.
pub(crate) fn install(desktop: bool) -> Result<PathBuf, String> {
    let exe = target().ok_or("no se sabe cuál es la carpeta de programas del usuario")?;
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(exe.parent().unwrap()).map_err(|e| format!("no se pudo crear {}: {e}", exe.parent().unwrap().display()))?;
    std::fs::copy(&me, &exe).map_err(|e| format!("no se pudo copiar a {}: {e}", exe.display()))?;
    crate::open_with::register(&exe)?;
    system::add(&name(), &exe, desktop)?;
    Ok(exe)
}

/// `forja --desinstalar`: pregunta, lo quita todo y, si se quiere, también los ajustes. Devuelve el código de salida.
pub(crate) fn uninstall() -> i32 {
    use rfd::{MessageButtons, MessageDialog, MessageDialogResult};
    let Ok(exe) = std::env::current_exe() else { return 1 };
    // El nombre es el de la carpeta: Windows llama al desinstalador sin la variable de las pruebas.
    let name = exe.parent().and_then(|d| d.file_name()).map_or("Forja".into(), |n| n.to_string_lossy().into_owned());
    let ask = |text: String| MessageDialog::new().set_title(&name).set_description(text).set_buttons(MessageButtons::YesNo).show() == MessageDialogResult::Yes;
    if !ask(format!("¿Desinstalar {name}? Se borran el programa, sus accesos y «Abrir con».")) {
        return 0;
    }
    let data = [forja_config::dir(), forja_config::cache_dir()];
    let wipe = ask(format!("¿Borrar también tus ajustes, conversaciones y extensiones?\n\n{}\n\nSi no, se quedan por si vuelves a instalarlo.", data[0].display()));
    if wipe {
        for d in &data {
            let _ = std::fs::remove_dir_all(d);
        }
    }
    system::remove(&name, &exe);
    0
}

/// Borra una clave de HKCU con todo lo que tiene dentro.
#[cfg(windows)]
pub(crate) fn system_delete(key: &str) {
    system::delete(key);
}

#[cfg(windows)]
mod system {
    use std::os::windows::process::CommandExt;
    use std::path::Path;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_DWORD, REG_SZ, RegDeleteTreeW, RegSetKeyValueW};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\";

    fn w(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    fn set(key: &str, name: &str, kind: u32, data: &[u8]) -> Result<(), String> {
        let (k, n) = (w(key), w(name));
        // SAFETY: cadenas terminadas en cero y datos vivos durante la llamada; el tamaño va en bytes.
        let r = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, k.as_ptr(), n.as_ptr(), kind, data.as_ptr().cast(), data.len() as u32) };
        if r == 0 { Ok(()) } else { Err(format!("Windows no dejó escribir en el registro (error {r})")) }
    }

    fn text(key: &str, name: &str, value: &str) -> Result<(), String> {
        let v = w(value);
        // SAFETY: un u16 son dos bytes; el slice vive lo que dura la llamada.
        set(key, name, REG_SZ, unsafe { std::slice::from_raw_parts(v.as_ptr().cast(), v.len() * 2) })
    }

    pub(super) fn delete(key: &str) {
        let k = w(key);
        // SAFETY: cadena terminada en cero.
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, k.as_ptr()) };
    }

    fn links(name: &str) -> [std::path::PathBuf; 2] {
        let env = |v: &str| std::path::PathBuf::from(std::env::var_os(v).unwrap_or_default());
        [env("APPDATA").join(r"Microsoft\Windows\Start Menu\Programs").join(format!("{name}.lnk")), env("USERPROFILE").join("Desktop").join(format!("{name}.lnk"))]
    }

    /// Accesos directos (con el COM de WScript.Shell desde PowerShell, sin más dependencias) y la entrada para
    /// desinstalar en Configuración › Aplicaciones.
    pub(super) fn add(name: &str, exe: &Path, desktop: bool) -> Result<(), String> {
        let q = |p: &Path| format!("'{}'", p.display().to_string().replace('\'', "''"));
        let [start, desk] = links(name);
        let mut script = String::new();
        for l in std::iter::once(&start).chain(desktop.then_some(&desk)) {
            // La carpeta del menú Inicio puede no existir aún (WScript.Shell no la crea).
            let _ = std::fs::create_dir_all(l.parent().unwrap());
            script += &format!("$s=(New-Object -ComObject WScript.Shell).CreateShortcut({});$s.TargetPath={};$s.Save();", q(l), q(exe));
        }
        let out = std::process::Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", &script]).creation_flags(CREATE_NO_WINDOW).output();
        if !out.as_ref().is_ok_and(|o| o.status.success()) {
            return Err(format!("no se pudieron crear los accesos directos ({})", out.map_or_else(|e| e.to_string(), |o| String::from_utf8_lossy(&o.stderr).trim().to_owned())));
        }
        let key = format!("{UNINSTALL}{name}");
        let e = exe.display();
        text(&key, "DisplayName", name)?;
        text(&key, "DisplayVersion", env!("CARGO_PKG_VERSION"))?;
        text(&key, "Publisher", "Blocklight")?;
        text(&key, "DisplayIcon", &format!("\"{e}\",0"))?;
        text(&key, "InstallLocation", &exe.parent().unwrap().display().to_string())?;
        text(&key, "UninstallString", &format!("\"{e}\" --desinstalar"))?;
        for v in ["NoModify", "NoRepair"] {
            set(&key, v, REG_DWORD, &1u32.to_le_bytes())?;
        }
        let kb = std::fs::metadata(exe).map_or(0, |m| m.len() / 1024) as u32;
        set(&key, "EstimatedSize", REG_DWORD, &kb.to_le_bytes())
    }

    /// Quita accesos, claves y, cuando este proceso ya ha salido, la carpeta con el exe.
    pub(super) fn remove(name: &str, exe: &Path) {
        for l in links(name) {
            let _ = std::fs::remove_file(l);
        }
        delete(&format!("{UNINSTALL}{name}"));
        crate::open_with::unregister(exe);
        // El exe en marcha no se puede borrar: lo borra cmd en cuanto este proceso termina.
        let dir = exe.parent().unwrap().display().to_string();
        let _ = std::process::Command::new("cmd").raw_arg(format!("/c ping 127.0.0.1 -n 3 > nul & rmdir /s /q \"{dir}\"")).creation_flags(CREATE_NO_WINDOW).spawn();
    }
}

// shortcut: escrito sin probar en Linux (solo se compila allí); sin acceso en el escritorio.
#[cfg(not(windows))]
mod system {
    use std::path::Path;

    pub(super) fn add(_name: &str, _exe: &Path, _desktop: bool) -> Result<(), String> {
        Ok(())
    }

    pub(super) fn remove(_name: &str, exe: &Path) {
        crate::open_with::unregister(exe);
        let _ = std::fs::remove_file(exe);
    }
}
