//! Actualizarse desde Forja: al abrir mira la última versión publicada en GitHub (se quita en Ajustes › General);
//! «Actualizar» baja el exe en otro hilo, comprueba su huella SHA-256 (la que da GitHub) y lo cambia por el que está
//! en marcha (donde esté: instalado, suelto o portátil). El que corre se renombra a `.viejo` (Windows deja renombrar
//! un exe abierto, no borrarlo) y se borra al abrir la próxima vez. Los ajustes no se tocan: viven fuera del exe.

use crate::settings::{UPDATES_REPO, newer};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// Una versión publicada más nueva que esta.
#[derive(Clone)]
pub(crate) struct Release {
    pub version: String,
    /// El exe de este sistema y su huella (sin ellos, solo se avisa).
    pub asset: Option<(String, String)>,
}

/// Nombre del exe en las versiones publicadas.
const ASSET: &str = if cfg!(windows) { "forja.exe" } else { "forja" };

fn client(secs: u64) -> Option<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder().timeout(std::time::Duration::from_secs(secs)).user_agent("forja").build().ok()
}

/// `forja --mirar-version`: escribe la versión nueva, si la hay («versión», y si trae exe, su URL y su huella).
pub(crate) fn print_check() {
    if let Some(r) = check() {
        let (url, sha) = r.asset.unwrap_or_default();
        println!("{}\t{url}\t{sha}", r.version);
    }
}

/// Mira la versión en un proceso aparte (`--mirar-version`): lo que carga HTTPS (TLS y sus librerías, ~1 MB) se va
/// con él y no se queda en Forja. Bloquea: en otro hilo.
pub(crate) fn check_apart() -> Option<Release> {
    let exe = std::env::current_exe().ok()?;
    let mut c = std::process::Command::new(exe);
    c.arg("--mirar-version");
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000); // CREATE_NO_WINDOW
    let out = c.output().ok()?;
    let line = String::from_utf8(out.stdout).ok()?;
    let mut f = line.trim().split('\t');
    let version = f.next().filter(|v| !v.is_empty())?.to_owned();
    let asset = f.next().zip(f.next()).filter(|(u, s)| !u.is_empty() && !s.is_empty()).map(|(u, s)| (u.to_owned(), s.to_owned()));
    Some(Release { version, asset })
}

/// La última versión publicada, si es más nueva que esta. Bloquea.
fn check() -> Option<Release> {
    let url = format!("https://api.github.com/repos/{UPDATES_REPO}/releases/latest");
    let body = client(15)?.get(url).send().ok()?.error_for_status().ok()?.text().ok()?;
    parse(&body, env!("CARGO_PKG_VERSION"))
}

fn parse(body: &str, current: &str) -> Option<Release> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    let version = v["tag_name"].as_str()?.to_owned();
    if !newer(&version, current) {
        return None;
    }
    let asset = v["assets"].as_array()?.iter().find(|a| a["name"] == ASSET).and_then(|a| {
        let sha = a["digest"].as_str()?.strip_prefix("sha256:")?.to_owned();
        Some((a["browser_download_url"].as_str()?.to_owned(), sha))
    });
    Some(Release { version, asset })
}

fn old(exe: &Path) -> PathBuf {
    let mut s = exe.as_os_str().to_owned();
    s.push(".viejo");
    s.into()
}

/// Al arrancar: borra el exe de antes de la última actualización, si quedó.
pub(crate) fn cleanup() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(old(&exe));
    }
}

/// Baja la versión, comprueba la huella y cambia el exe. Bloquea: en un trabajo aparte.
pub(crate) fn download(url: &str, sha: &str) -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let bytes = client(300).ok_or("no se pudo preparar la descarga")?.get(url).send().and_then(|r| r.error_for_status()).and_then(|r| r.bytes()).map_err(|e| format!("no se pudo bajar: {e}"))?;
    let got: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    if !got.eq_ignore_ascii_case(sha) {
        return Err("lo bajado no coincide con la huella que da GitHub; no se ha cambiado nada".into());
    }
    replace(&exe, &bytes)?;
    Ok(exe)
}

/// Pone `bytes` en lugar de `exe`: primero junto a él, y luego renombrando (el viejo, a `.viejo`).
fn replace(exe: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut new = exe.as_os_str().to_owned();
    new.push(".nuevo");
    let new = PathBuf::from(new);
    let readonly = |e: std::io::Error| format!("la carpeta de Forja ({}) no deja escribir: {e}. Instálala en el equipo (Ajustes › General) y actualiza desde ahí", exe.parent().map_or(String::new(), |p| p.display().to_string()));
    std::fs::write(&new, bytes).map_err(readonly)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755));
    }
    let _ = std::fs::remove_file(old(exe));
    std::fs::rename(exe, old(exe)).map_err(readonly)?;
    if let Err(e) = std::fs::rename(&new, exe) {
        let _ = std::fs::rename(old(exe), exe); // se deja como estaba
        return Err(readonly(e));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_release_and_swaps_the_exe() {
        let body = format!(r#"{{"tag_name":"v9.0.0","assets":[{{"name":"otro.zip"}},{{"name":"{ASSET}","browser_download_url":"https://x/f","digest":"sha256:ab12"}}]}}"#);
        let r = parse(&body, "0.15.0").unwrap();
        assert_eq!((r.version.as_str(), r.asset), ("v9.0.0", Some(("https://x/f".into(), "ab12".into()))));
        assert!(parse(&body, "9.0.0").is_none(), "no es más nueva");

        let dir = std::env::temp_dir().join(format!("forja-actualizar-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("forja.exe");
        std::fs::write(&exe, "viejo").unwrap();
        replace(&exe, b"nuevo").unwrap();
        assert_eq!((std::fs::read_to_string(&exe).unwrap(), std::fs::read_to_string(old(&exe)).unwrap()), ("nuevo".into(), "viejo".into()));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
