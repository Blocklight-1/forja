//! Git con el `git` instalado en el equipo: no añade ninguna librería y hace exactamente lo mismo que en
//! la consola. Push y pull van al panel de terminal para ver la salida y que git pueda pedir credenciales.

use std::{path::Path, process::Command};

pub fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let mut c = Command::new("git");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // sin ventana de consola
    }
    let out = c.arg("-C").arg(root).args(args).output().map_err(|e| format!("No se pudo ejecutar git: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    if out.status.success() {
        Ok(text)
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        Err(if err.trim().is_empty() { text } else { err.trim().to_owned() })
    }
}

#[derive(Default, Debug, PartialEq)]
pub struct Status {
    /// Rama y, si lo hay, lo que va por delante o por detrás del remoto: "main [ahead 1]".
    pub branch: String,
    /// (código XY de git, ruta relativa)
    pub files: Vec<(String, String)>,
}

/// Lee `git status --porcelain=v1 -b -z`: entradas separadas por NUL; un renombrado trae además la ruta vieja.
pub fn parse_status(out: &str) -> Status {
    let mut s = Status::default();
    let mut parts = out.split('\0').filter(|p| !p.is_empty());
    while let Some(p) = parts.next() {
        if let Some(b) = p.strip_prefix("## ") {
            s.branch = b.split("...").next().unwrap_or(b).to_owned();
            if let Some(extra) = b.find(" [").map(|i| &b[i..]) {
                s.branch.push_str(extra);
            }
        } else if p.len() > 3 {
            let (xy, path) = p.split_at(2);
            if xy.starts_with('R') || xy.starts_with('C') {
                parts.next();
            }
            s.files.push((xy.to_owned(), path[1..].to_owned()));
        }
    }
    s
}

pub fn status(root: &Path) -> Result<Status, String> {
    git(root, &["status", "--porcelain=v1", "-b", "-z", "-uall"]).map(|o| parse_status(&o))
}

pub fn branches(root: &Path) -> Vec<String> {
    git(root, &["branch", "--format=%(refname:short)"]).map(|o| o.lines().map(String::from).collect()).unwrap_or_default()
}

/// Cambios de un archivo respecto al último commit; los nuevos se muestran enteros.
pub fn diff(root: &Path, xy: &str, path: &str) -> String {
    if xy == "??" {
        return std::fs::read_to_string(root.join(path))
            .map(|t| t.lines().map(|l| format!("+{l}\n")).collect())
            .unwrap_or_else(|e| e.to_string());
    }
    git(root, &["diff", "HEAD", "--", path])
        .or_else(|_| git(root, &["diff", "--cached", "--", path])) // repositorio sin ningún commit
        .unwrap_or_else(|e| e)
}

/// Añade estos archivos (también si se han borrado) y hace commit con todo lo preparado.
pub fn commit(root: &Path, files: &[String], msg: &str) -> Result<String, String> {
    // Sin rutas, `git add -A --` añadiría todo el repositorio.
    if files.is_empty() {
        return Err("No hay archivos marcados".into());
    }
    let mut add = vec!["add", "-A", "--"];
    add.extend(files.iter().map(String::as_str));
    git(root, &add)?;
    git(root, &["commit", "-m", msg])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_porcelain_status() {
        let out = "## main...origin/main [ahead 1]\0 M lib/main.dart\0R  nuevo.dart\0viejo.dart\0?? con espacio.txt\0";
        let s = parse_status(out);
        assert_eq!(s.branch, "main [ahead 1]");
        assert_eq!(s.files, [(" M".into(), "lib/main.dart".into()), ("R ".into(), "nuevo.dart".into()), ("??".into(), "con espacio.txt".into())]);
        assert_eq!(parse_status("## No commits yet on master\0").branch, "No commits yet on master");
    }

    #[test]
    fn commits_in_a_real_repo() {
        let tmp = std::env::temp_dir().join("forja_test_git");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        git(&tmp, &["init", "-q", "-b", "main"]).unwrap();
        git(&tmp, &["config", "user.email", "forja@example.com"]).unwrap();
        git(&tmp, &["config", "user.name", "Forja"]).unwrap();
        std::fs::write(tmp.join("a.txt"), "hola\n").unwrap();
        let s = status(&tmp).unwrap();
        assert_eq!(s.files, [("??".into(), "a.txt".into())]);
        assert_eq!(diff(&tmp, "??", "a.txt"), "+hola\n");
        commit(&tmp, &["a.txt".into()], "primero").unwrap();
        std::fs::write(tmp.join("a.txt"), "adiós\n").unwrap();
        assert!(diff(&tmp, " M", "a.txt").contains("+adiós"));
        assert_eq!(branches(&tmp), ["main"]);
        assert!(commit(&tmp, &[], "nada").is_err());
        std::fs::remove_dir_all(&tmp).unwrap();
    }
}
