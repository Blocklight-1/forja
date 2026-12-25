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

/// Un commit del historial de un archivo.
#[derive(Debug, PartialEq)]
pub struct Commit {
    pub hash: String,
    pub date: String,
    pub author: String,
    pub subject: String,
}

/// Lee `git log --format=%h%x1f%ad%x1f%an%x1f%s`.
pub fn parse_log(out: &str) -> Vec<Commit> {
    out.lines()
        .filter_map(|l| {
            let mut f = l.split('\x1f');
            let (hash, date, author, subject) = (f.next()?, f.next()?, f.next()?, f.next()?);
            Some(Commit { hash: hash.into(), date: date.into(), author: author.into(), subject: subject.into() })
        })
        .collect()
}

/// Commits que tocaron el archivo (siguiendo los renombrados), del más nuevo al más viejo.
pub fn log(root: &Path, file: &Path) -> Result<Vec<Commit>, String> {
    let f = file.to_string_lossy();
    git(root, &["log", "--follow", "-n", "300", "--date=short", "--format=%h%x1f%ad%x1f%an%x1f%s", "--", &f]).map(|o| parse_log(&o))
}

/// Lo que cambió en ese archivo en ese commit.
// shortcut: si el archivo se llamaba de otra forma en ese commit, sale vacío; si molesta, pedir el nombre con --name-only.
pub fn show(root: &Path, hash: &str, file: &Path) -> String {
    let f = file.to_string_lossy();
    git(root, &["show", "--format=%H%n%an, %ad%n%n%s%n%n%b", "--date=format:%d-%m-%Y %H:%M", hash, "--", &f]).unwrap_or_else(|e| e)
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

/// Texto del archivo en el último commit, o `None` si no está en git (nuevo, o la carpeta no es un repositorio).
pub fn head_text(root: &Path, file: &Path) -> Option<String> {
    let rel = file.strip_prefix(root).ok()?.to_string_lossy().replace('\\', "/");
    git(root, &["show", &format!("HEAD:./{rel}")]).ok()
}

/// Marca del margen: líneas añadidas, cambiadas o borradas (estas, entre la línea anterior y esta).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    Added,
    Changed,
    Deleted,
}

/// Marcas del margen de `new` frente a `old`: (primera línea, cuántas, tipo), en orden.
pub fn line_marks(old: &str, new: &str) -> Vec<(usize, usize, Mark)> {
    use similar::DiffOp::*;
    let diff = similar::TextDiff::from_lines(old, new);
    let mut out = vec![];
    for op in diff.ops() {
        match *op {
            Insert { new_index, new_len, .. } => out.push((new_index, new_len, Mark::Added)),
            // Lo que sobra de un cambio (más líneas nuevas que viejas) es añadido.
            Replace { old_len, new_index, new_len, .. } => {
                out.push((new_index, new_len.min(old_len), Mark::Changed));
                if new_len > old_len {
                    out.push((new_index + old_len, new_len - old_len, Mark::Added));
                }
            }
            Delete { new_index, .. } => out.push((new_index, 0, Mark::Deleted)),
            Equal { .. } => {}
        }
    }
    out
}

/// Quién cambió por última vez cada línea: (autor, segundos desde 1970, resumen del commit); `None` si aún no
/// está en ningún commit.
pub type Blame = Vec<Option<(String, i64, String)>>;

pub fn blame(root: &Path, file: &Path) -> Result<Blame, String> {
    let f = file.to_string_lossy();
    git(root, &["blame", "--porcelain", "--", &f]).map(|out| parse_blame(&out))
}

/// `git blame --porcelain`: una cabecera «hash línea-original línea-final [n]» por línea; los datos del commit
/// (author, author-time, summary) solo la primera vez que sale cada hash.
pub fn parse_blame(out: &str) -> Blame {
    let mut info: std::collections::HashMap<&str, (String, i64, String)> = Default::default();
    let mut lines: Blame = Vec::new();
    let mut cur: Option<(&str, usize)> = None;
    for l in out.lines() {
        if let Some(text) = l.strip_prefix('\t') {
            let _ = text;
            if let Some((hash, line)) = cur.take() {
                if lines.len() < line {
                    lines.resize(line, None);
                }
                // El hash de ceros es lo que aún no tiene commit.
                lines[line - 1] = info.get(hash).filter(|_| hash.bytes().any(|b| b != b'0')).cloned();
            }
            continue;
        }
        let mut w = l.splitn(2, ' ');
        let (k, v) = (w.next().unwrap_or(""), w.next().unwrap_or(""));
        if k.len() == 40 && k.bytes().all(|b| b.is_ascii_hexdigit()) {
            let line = v.split(' ').nth(1).and_then(|n| n.parse().ok()).unwrap_or(0);
            cur = Some((k, line));
            info.entry(k).or_default();
        } else if let Some((hash, _)) = cur {
            let e = info.get_mut(hash).unwrap();
            match k {
                "author" => e.0 = v.to_owned(),
                "author-time" => e.1 = v.parse().unwrap_or(0),
                "summary" => e.2 = v.to_owned(),
                _ => {}
            }
        }
    }
    lines
}

/// Una fila de las diferencias en dos columnas: número y texto de la línea a cada lado (vacío donde no hay).
#[derive(Debug, PartialEq)]
pub struct Row {
    pub left: Option<(usize, String)>,
    pub right: Option<(usize, String)>,
}

/// Pasa unas diferencias en formato unificado a dos columnas, emparejando lo borrado con lo añadido. Lo que va
/// antes del primer `@@` (cabeceras, el mensaje de un commit) sale aparte.
pub fn side_by_side(unified: &str) -> (Vec<String>, Vec<Row>) {
    let (mut head, mut rows) = (vec![], vec![]);
    let (mut ol, mut nl, mut in_hunk) = (0, 0, false);
    let (mut del, mut add): (Vec<(usize, String)>, Vec<(usize, String)>) = (vec![], vec![]);
    let flush = |del: &mut Vec<(usize, String)>, add: &mut Vec<(usize, String)>, rows: &mut Vec<Row>| {
        let n = del.len().max(add.len());
        let (mut d, mut a) = (del.drain(..), add.drain(..));
        for _ in 0..n {
            rows.push(Row { left: d.next(), right: a.next() });
        }
    };
    for l in unified.lines() {
        if let Some(h) = l.strip_prefix("@@ ") {
            flush(&mut del, &mut add, &mut rows);
            // «-12,3 +14,5 @@ …»: la primera línea de cada lado.
            let num = |sign: char| h.split(' ').find_map(|p| p.strip_prefix(sign)).and_then(|p| p.split(',').next()?.parse::<usize>().ok()).unwrap_or(1);
            (ol, nl, in_hunk) = (num('-'), num('+'), true);
            if !rows.is_empty() {
                rows.push(Row { left: None, right: None }); // hueco entre tramos
            }
            continue;
        }
        if !in_hunk {
            head.push(l.to_owned());
            continue;
        }
        match l.as_bytes().first() {
            Some(b'-') => {
                del.push((ol, l[1..].to_owned()));
                ol += 1;
            }
            Some(b'+') => {
                add.push((nl, l[1..].to_owned()));
                nl += 1;
            }
            Some(b'\\') => {}
            _ => {
                flush(&mut del, &mut add, &mut rows);
                let t = l.get(1..).unwrap_or("").to_owned();
                rows.push(Row { left: Some((ol, t.clone())), right: Some((nl, t)) });
                (ol, nl) = (ol + 1, nl + 1);
            }
        }
    }
    flush(&mut del, &mut add, &mut rows);
    (head, rows)
}

/// Conflictos de un merge en un texto: líneas de `<<<<<<<`, `=======` y `>>>>>>>` (desde 0).
pub fn conflicts(text: &str) -> Vec<(usize, usize, usize)> {
    let (mut out, mut open, mut mid) = (vec![], None, None);
    for (n, l) in text.lines().enumerate() {
        if l.starts_with("<<<<<<<") {
            (open, mid) = (Some(n), None);
        } else if l.starts_with("=======") && open.is_some() {
            mid = Some(n);
        } else if l.starts_with(">>>>>>>") {
            if let (Some(a), Some(m)) = (open.take(), mid.take()) {
                out.push((a, m, n));
            }
        }
    }
    out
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

    #[test]
    fn reads_the_log() {
        let out = "abc1234\x1f2026-12-20\x1fAna\x1fArregla: el\x1fcampo\nroto\n";
        let c = parse_log(out);
        assert_eq!(c.len(), 1, "una línea sin todos los campos se salta");
        assert_eq!((c[0].hash.as_str(), c[0].author.as_str(), c[0].subject.as_str()), ("abc1234", "Ana", "Arregla: el"));
    }

    #[test]
    fn marks_of_a_change() {
        let old = "a\nb\nc\nd\n";
        let new = "a\nB\nc\nnueva\n";
        // b cambia, d se cambia por «nueva»
        assert_eq!(line_marks(old, new), vec![(1, 1, Mark::Changed), (3, 1, Mark::Changed)]);
        assert_eq!(line_marks("a\nb\n", "a\nx\nb\n"), vec![(1, 1, Mark::Added)]);
        assert_eq!(line_marks("a\nb\nc\n", "a\nc\n"), vec![(1, 0, Mark::Deleted)]);
        assert_eq!(line_marks("a\nb\n", "a\nB\nnueva\n"), vec![(1, 1, Mark::Changed), (2, 1, Mark::Added)]);
    }

    #[test]
    fn parses_blame() {
        let h = "1111111111111111111111111111111111111111";
        let z = "0000000000000000000000000000000000000000";
        let out = format!("{h} 1 1 2\nauthor Ana\nauthor-time 1700000000\nsummary Primero\nfilename a.rs\n\tuno\n{h} 2 2\n\tdos\n{z} 3 3 1\nauthor Not Committed Yet\nsummary Version of a.rs from a.rs\nfilename a.rs\n\ttres\n");
        let b = parse_blame(&out);
        assert_eq!(b.len(), 3);
        assert_eq!(b[1], Some(("Ana".into(), 1_700_000_000, "Primero".into())));
        assert_eq!(b[2], None);
    }

    #[test]
    fn two_columns() {
        let u = "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1,4 +1,4 @@\n uno\n-dos\n-tres\n+DOS\n cuatro\n+cinco\n\\ No newline at end of file\n";
        let (head, rows) = side_by_side(u);
        assert_eq!(head.len(), 3);
        let r = |l: Option<(usize, &str)>, d: Option<(usize, &str)>| Row { left: l.map(|(n, t)| (n, t.to_owned())), right: d.map(|(n, t)| (n, t.to_owned())) };
        assert_eq!(rows, vec![r(Some((1, "uno")), Some((1, "uno"))), r(Some((2, "dos")), Some((2, "DOS"))), r(Some((3, "tres")), None), r(Some((4, "cuatro")), Some((3, "cuatro"))), r(None, Some((4, "cinco")))]);
    }

    #[test]
    fn finds_conflicts() {
        let t = "a\n<<<<<<< HEAD\nnuestro\n=======\nsuyo\n>>>>>>> rama\nb\n=======\n";
        assert_eq!(conflicts(t), vec![(1, 3, 5)]);
    }
}
