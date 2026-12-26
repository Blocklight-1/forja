//! Almacén de copias en `%APPDATA%\forja\copias`: lo no guardado (para cerrar sin preguntar y recuperarlo tras
//! un cierre de golpe) y el historial local (una versión en cada guardado).
//!
//! - `sin-guardar\<clave>.txt`: la ruta en la primera línea y el texto después.
//! - `historial\<clave>\ruta.txt` y una `<milisegundos>.txt` por versión.

use std::{
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Lo que se queda fuera del historial (decidido en entrevista: más de 10 MB).
pub const VERSION_MAX: usize = 10 * 1024 * 1024;
pub const KEEP_DAYS: u64 = 30;
pub const KEEP_BYTES: u64 = 200 * 1024 * 1024;

pub fn root() -> PathBuf {
    forja_config::dir().join("copias")
}

/// Nombre estable para una ruta (FNV-1a de la ruta en minúsculas: en Windows da igual la caja).
fn key(path: &Path) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in path.to_string_lossy().to_lowercase().bytes() {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

pub fn save_unsaved(root: &Path, path: &Path, text: &str) -> io::Result<()> {
    let dir = root.join("sin-guardar");
    fs::create_dir_all(&dir)?;
    // Primero a un temporal y luego se renombra: si Forja muere a medias, queda la copia anterior entera.
    let tmp = dir.join(format!("{}.tmp", key(path)));
    fs::write(&tmp, format!("{}\n{text}", path.display()))?;
    fs::rename(tmp, dir.join(format!("{}.txt", key(path))))
}

pub fn drop_unsaved(root: &Path, path: &Path) {
    let _ = fs::remove_file(root.join("sin-guardar").join(format!("{}.txt", key(path))));
}

/// Todo lo no guardado que hay en el almacén: (ruta, texto).
pub fn unsaved(root: &Path) -> Vec<(PathBuf, String)> {
    let Ok(rd) = fs::read_dir(root.join("sin-guardar")) else { return vec![] };
    let mut v: Vec<_> = rd
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "txt"))
        .filter_map(|e| fs::read_to_string(e.path()).ok())
        .filter_map(|s| s.split_once('\n').map(|(p, t)| (PathBuf::from(p), t.to_owned())))
        .collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

/// Guarda una versión del archivo, salvo que sea grande o igual que la última.
pub fn add_version(root: &Path, path: &Path, text: &str) -> io::Result<()> {
    if text.len() > VERSION_MAX || versions(root, path).first().and_then(|v| fs::read_to_string(&v.1).ok()).as_deref() == Some(text) {
        return Ok(());
    }
    let dir = root.join("historial").join(key(path));
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("ruta.txt"), path.to_string_lossy().as_bytes())?;
    fs::write(dir.join(format!("{}.txt", now_ms())), text)
}

/// Versiones guardadas de un archivo, de la más nueva a la más vieja: (milisegundos desde 1970, archivo).
pub fn versions(root: &Path, path: &Path) -> Vec<(u64, PathBuf)> {
    let Ok(rd) = fs::read_dir(root.join("historial").join(key(path))) else { return vec![] };
    let mut v: Vec<(u64, PathBuf)> = rd.flatten().filter_map(|e| Some((e.path().file_stem()?.to_str()?.parse().ok()?, e.path()))).collect();
    v.sort_by(|a, b| b.0.cmp(&a.0));
    v
}

/// Borra las versiones de más de `days` días y, si aun así pasan de `bytes`, las más viejas.
pub fn prune(root: &Path, days: u64, bytes: u64) {
    let limit = now_ms().saturating_sub(Duration::from_secs(days * 86_400).as_millis() as u64);
    let mut all: Vec<(u64, u64, PathBuf)> = vec![];
    for dir in fs::read_dir(root.join("historial")).into_iter().flatten().flatten() {
        for e in fs::read_dir(dir.path()).into_iter().flatten().flatten() {
            let Some(ms) = e.path().file_stem().and_then(|s| s.to_str()?.parse::<u64>().ok()) else { continue };
            all.push((ms, e.metadata().map_or(0, |m| m.len()), e.path()));
        }
    }
    all.sort_by(|a, b| b.0.cmp(&a.0));
    let mut total = 0;
    for (ms, len, p) in all {
        total += len;
        if ms < limit || total > bytes {
            let _ = fs::remove_file(&p);
            // La carpeta del archivo se borra si solo le queda ruta.txt.
            if let Some(dir) = p.parent().filter(|d| fs::read_dir(d).map_or(0, |r| r.count()) <= 1) {
                let _ = fs::remove_dir_all(dir);
            }
        }
    }
}

/// Fecha legible de una versión, «21-12-2026 14:05:09»: la hora local en Windows; en el resto, en UTC.
pub fn when(ms: u64) -> String {
    #[cfg(windows)]
    let t = UNIX_EPOCH + Duration::from_millis(ms);
    #[cfg(windows)]
    {
        use windows_sys::Win32::{Foundation::{FILETIME, SYSTEMTIME}, System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime}};
        let ft = t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() / 100) as u64 + 116_444_736_000_000_000;
        let ft = FILETIME { dwLowDateTime: ft as u32, dwHighDateTime: (ft >> 32) as u32 };
        let (mut utc, mut local) = unsafe { (std::mem::zeroed::<SYSTEMTIME>(), std::mem::zeroed::<SYSTEMTIME>()) };
        if unsafe { FileTimeToSystemTime(&ft, &mut utc) != 0 && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) != 0 } {
            return format!("{:02}-{:02}-{} {:02}:{:02}:{:02}", local.wDay, local.wMonth, local.wYear, local.wHour, local.wMinute, local.wSecond);
        }
    }
    // shortcut: fuera de Windows va en UTC; para la hora local, leer la zona del sistema (p. ej. con el crate chrono).
    let (days, secs) = ((ms / 1000) / 86_400, (ms / 1000) % 86_400);
    let (y, m, d) = civil(days as i64);
    format!("{d:02}-{m:02}-{y} {:02}:{:02}:{:02} UTC", secs / 3600, secs / 60 % 60, secs % 60)
}

/// Día, mes y año de un número de días desde 1970 (calendario gregoriano; algoritmo de H. Hinnant).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn dates() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(20_445), (2025, 12, 23));
        assert_eq!(civil(11_016), (2000, 2, 29));
    }

    #[test]
    fn unsaved_round_trip() {
        let root = tmp("forja-copias-1");
        let f = Path::new(r"C:\x\a.rs");
        save_unsaved(&root, f, "uno\ndos").unwrap();
        save_unsaved(&root, f, "tres\n").unwrap();
        assert_eq!(unsaved(&root), [(f.to_path_buf(), "tres\n".to_owned())]);
        drop_unsaved(&root, Path::new(r"c:\X\A.rs"));
        assert!(unsaved(&root).is_empty());
    }

    #[test]
    fn versions_and_prune() {
        let root = tmp("forja-copias-2");
        let f = Path::new(r"C:\x\b.rs");
        add_version(&root, f, "v1").unwrap();
        add_version(&root, f, "v1").unwrap(); // igual que la última: no cuenta
        std::thread::sleep(Duration::from_millis(5));
        add_version(&root, f, "v2").unwrap();
        add_version(&root, f, &"x".repeat(VERSION_MAX + 1)).unwrap(); // grande: fuera
        let v = versions(&root, f);
        assert_eq!(v.iter().map(|v| fs::read_to_string(&v.1).unwrap()).collect::<Vec<_>>(), ["v2", "v1"]);
        prune(&root, 30, 2); // solo cabe la más nueva
        assert_eq!(versions(&root, f).len(), 1);
        prune(&root, 0, u64::MAX); // de más de 0 días: todas
        assert!(versions(&root, f).is_empty() && !root.join("historial").join(key(f)).exists());
    }
}
