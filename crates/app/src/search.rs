//! Búsqueda y reemplazo en todo el proyecto, e «Ir a archivo» (Ctrl+P). Respeta .gitignore.

use crate::job::Ctl;
use regex::{Regex, RegexBuilder};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// Más resultados no caben en la vista y hacen lenta la búsqueda en proyectos enormes.
const MAX_HITS: usize = 5000;
const MAX_FILE: u64 = 2 * 1024 * 1024;

pub struct Hit {
    pub path: PathBuf,
    /// Línea y columna (en caracteres), desde 0.
    pub line: usize,
    pub col: usize,
    pub text: String,
}

pub fn pattern(query: &str, case: bool, word: bool, regex: bool) -> Result<Regex, regex::Error> {
    let mut p = if regex { query.to_owned() } else { regex::escape(query) };
    if word {
        p = format!(r"\b(?:{p})\b");
    }
    RegexBuilder::new(&p).case_insensitive(!case).multi_line(true).build()
}

/// Archivos del proyecto: sin lo que ignore .gitignore ni la carpeta .git.
pub fn files(root: &Path) -> Vec<PathBuf> {
    ignore::WalkBuilder::new(root)
        .hidden(false)
        .require_git(false)
        .filter_entry(|e| e.file_name() != ".git")
        .build()
        .flatten()
        .filter(|e| e.file_type().is_some_and(|t| t.is_file()))
        .map(|e| e.into_path())
        .collect()
}

fn text_of(p: &Path) -> Option<String> {
    fs::metadata(p).ok().filter(|m| m.len() <= MAX_FILE)?;
    fs::read_to_string(p).ok()
}

/// Busca en todo el proyecto, archivo a archivo, hasta acabar o hasta que lo cancelen.
pub fn find(root: &Path, re: &Regex, ctl: &Ctl) -> Vec<Hit> {
    let mut hits = Vec::new();
    let files = files(root);
    ctl.set_total(files.len());
    for path in files {
        if ctl.cancelled() {
            break;
        }
        ctl.step();
        let Some(text) = text_of(&path) else { continue };
        for (n, line) in text.lines().enumerate() {
            if let Some(m) = re.find(line) {
                let col = line[..m.start()].chars().count();
                hits.push(Hit { path: path.clone(), line: n, col, text: line.trim().chars().take(200).collect() });
                if hits.len() >= MAX_HITS {
                    return hits;
                }
            }
        }
    }
    hits
}

/// Reemplaza en estos archivos y devuelve cuántas coincidencias cambió. Respeta los saltos de línea del archivo.
/// Si lo cancelan, para entre un archivo y el siguiente: los ya hechos quedan hechos.
pub fn replace(paths: &[PathBuf], re: &Regex, with: &str, ctl: &Ctl) -> io::Result<usize> {
    let mut total = 0;
    ctl.set_total(paths.len());
    for p in paths {
        if ctl.cancelled() {
            break;
        }
        ctl.step();
        let Some(text) = text_of(p) else { continue };
        let n = re.find_iter(&text).count();
        if n > 0 {
            fs::write(p, re.replace_all(&text, with).as_bytes())?;
            total += n;
        }
    }
    Ok(total)
}

/// Puntuación de «Ir a archivo»: las letras de la consulta en orden; mejor si van seguidas y en el nombre.
pub fn fuzzy(path: &str, query: &str) -> Option<i32> {
    let (hay, q) = (path.to_lowercase(), query.to_lowercase());
    let name_start = hay.rfind(['\\', '/']).map_or(0, |i| i + 1);
    let mut score = 0;
    let mut last: Option<usize> = None;
    let mut from = 0;
    for qc in q.chars().filter(|c| !c.is_whitespace()) {
        let i = from + hay[from..].find(qc)?;
        score += if last.is_some_and(|l| l + 1 == i) { 5 } else { 1 };
        if i >= name_start {
            score += 2;
        }
        last = Some(i);
        from = i + qc.len_utf8();
    }
    Some(score * 100 - hay.len() as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn searches_replaces_and_respects_gitignore() {
        let tmp = std::env::temp_dir().join("forja_test_search");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("build")).unwrap();
        fs::write(tmp.join(".gitignore"), "build/\n").unwrap();
        fs::write(tmp.join("a.dart"), "final titulo = 42;\r\nprint(Titulo);\r\n").unwrap();
        fs::write(tmp.join("build").join("b.dart"), "titulo").unwrap();

        let re = pattern("titulo", false, true, false).unwrap();
        let hits = find(&tmp, &re, &Ctl::default());
        assert_eq!(hits.iter().map(|h| (h.line, h.col)).collect::<Vec<_>>(), [(0, 6), (1, 6)]);
        assert!(hits.iter().all(|h| !h.path.starts_with(tmp.join("build"))));
        assert!(pattern("tit", false, true, false).map(|r| find(&tmp, &r, &Ctl::default()).is_empty()).unwrap());
        assert_eq!(find(&tmp, &pattern("Titulo", true, false, false).unwrap(), &Ctl::default()).len(), 1);
        assert!(pattern("(", false, false, true).is_err());
        assert_eq!(find(&tmp, &pattern(r"=\s*\d+", false, false, true).unwrap(), &Ctl::default()).len(), 1);

        assert_eq!(replace(&[tmp.join("a.dart")], &re, "nombre", &Ctl::default()).unwrap(), 2);
        assert_eq!(fs::read_to_string(tmp.join("a.dart")).unwrap(), "final nombre = 42;\r\nprint(nombre);\r\n");
        fs::remove_dir_all(&tmp).unwrap();
    }

    #[test]
    fn fuzzy_prefers_names() {
        assert!(fuzzy(r"lib\main.dart", "mdart").is_some());
        assert!(fuzzy(r"lib\main.dart", "xyz").is_none());
        assert!(fuzzy(r"lib\main.dart", "main") > fuzzy(r"main_old\lib\x.dart", "main"));
    }
}
