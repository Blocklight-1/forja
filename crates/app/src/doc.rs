//! Un documento abierto (pestaña) y lo que va con él: snippets, autocompletado y vista previa.

use super::*;

pub(crate) struct Doc {
    pub(crate) path: PathBuf,
    /// Texto, cursores de cada vista, pliegues y deshacer.
    pub(crate) text: Buffer,
    /// Solo lectura hasta que se pulse «Editar igualmente»: UTF-8 roto o binario.
    pub(crate) readonly: Option<Warn>,
    pub(crate) colors: forja_syntax::Colors,
    /// Caracteres de la línea más larga vista, para el ancho de la barra de desplazamiento.
    pub(crate) wide: usize,
    pub(crate) disk: Disk,
    pub(crate) dirty: bool,
    pub(crate) preview: bool,
    /// Mover el cursor aquí y hacerlo visible en el próximo frame.
    pub(crate) goto: Option<usize>,
    /// Seleccionar este rango y hacerlo visible sin quitar el foco a quien lo tenga (buscar).
    pub(crate) reveal: Option<(usize, usize)>,
    /// Texto de la vista previa de Markdown y la versión de la que salió.
    pub(crate) preview_text: Option<(u64, usize, String)>,
    /// Hay cambios que el servidor LSP aún no conoce.
    pub(crate) changed: bool,
    /// Fecha del archivo en disco cuando se leyó o guardó, para notar cambios de fuera.
    pub(crate) mtime: Option<std::time::SystemTime>,
    /// Cambió en disco mientras tenía cambios sin guardar aquí.
    pub(crate) conflict: bool,
    /// Es la guía de F1: se lee, no se edita ni se guarda.
    pub(crate) help: bool,
    /// Versión del texto que hay en la copia de lo no guardado (None: no hay copia).
    pub(crate) backup: Option<u64>,
    /// Última versión del texto vista y cuándo, para copiarla 2 s después de dejar de escribir.
    pub(crate) seen: (u64, f64),
    /// Profundidad de paréntesis al empezar cada línea, para colorearlos; vale hasta donde se ha calculado.
    pub(crate) depths: Vec<i32>,
    /// Columnas de un nivel de sangría (guías), calculado al abrir.
    pub(crate) unit: usize,
    /// Con ajuste de línea: (versión, columnas, plegados) y primera fila en pantalla de cada línea visible
    /// (más el total al final). Se rehace al cambiar cualquiera de las tres cosas.
    pub(crate) wrapped: Option<(u64, usize, Vec<(usize, usize)>, Vec<usize>)>,
    /// Es una imagen: se ve en el visor, no en el editor, y nunca se guarda.
    pub(crate) image: Option<crate::image_view::ImageView>,
    /// Es un PDF: se ve en su visor (con el motor en otro proceso) y nunca se guarda.
    pub(crate) pdf: Option<crate::pdf_view::PdfView>,
    /// Es un CSV y se ve como tabla (de serie); `None` en modo texto.
    pub(crate) csv: Option<crate::csv_view::CsvView>,
    /// Pistas en línea del servidor (línea, columna, texto), ordenadas, y la versión del texto de la que son.
    pub(crate) hints: Vec<(usize, usize, String)>,
    pub(crate) hints_ver: u64,
    /// Texto en el último commit (`Some(None)`: no está en git) y marcas del margen frente a él, de esta versión.
    pub(crate) git_base: Option<Option<String>>,
    pub(crate) git_marks: (u64, Vec<(usize, usize, crate::git::Mark)>),
    /// Autor de cada línea (git blame) del archivo en disco con esta fecha; solo con Ver › Autor de cada línea.
    pub(crate) blame: Option<(Option<std::time::SystemTime>, crate::git::Blame)>,
}

pub(crate) fn mtime(path: &Path) -> Option<std::time::SystemTime> {
    fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Huecos de un snippet que se recorren con Tab: grupos (un hueco repetido son varios sitios que se editan a la
/// vez con varios cursores) en el orden de recorrido, el grupo en que se está y el largo del texto al llegar a él.
pub(crate) struct SnipRun {
    pub(crate) path: PathBuf,
    pub(crate) groups: Vec<Vec<(usize, usize)>>,
    pub(crate) at: usize,
    pub(crate) len0: usize,
}

/// Grupos de huecos en el orden de Tab: 1, 2, 3… y el 0 el último (si no hay 0, el final del snippet). `at` dice
/// dónde acaba en el documento cada carácter del snippet (tras ajustar la sangría).
pub(crate) fn stop_groups(stops: &[(u32, usize, usize)], at: impl Fn(usize) -> usize, end: usize) -> Vec<Vec<(usize, usize)>> {
    let mut ids: Vec<u32> = stops.iter().map(|s| s.0).filter(|&i| i > 0).collect();
    ids.sort_unstable();
    ids.dedup();
    ids.push(0);
    ids.iter()
        .map(|&i| {
            let mut g: Vec<(usize, usize)> = stops.iter().filter(|s| s.0 == i).map(|s| (at(s.1), at(s.2))).collect();
            g.sort_unstable();
            if g.is_empty() { vec![(end, end)] } else { g }
        })
        .collect()
}

/// Tras escribir `delta` caracteres en total en el grupo `cur` (repartidos por igual entre sus sitios), mueve los
/// grupos de después. `false` si no cuadra (se escribió fuera de los huecos): entonces se deja de recorrer.
pub(crate) fn shift_groups(groups: &mut [Vec<(usize, usize)>], cur: usize, delta: isize) -> bool {
    let k = groups[cur].len() as isize;
    if delta % k != 0 {
        return false;
    }
    let (done, rest) = groups.split_at_mut(cur + 1);
    let mine = &done[cur];
    for (a, b) in rest.iter_mut().flatten() {
        let before = mine.iter().filter(|r| r.1 <= *a).count() as isize * (delta / k);
        (*a, *b) = ((*a as isize + before) as usize, (*b as isize + before) as usize);
    }
    true
}

/// Lista de autocompletado abierta. `start` es dónde empieza la palabra que se completa.
pub(crate) struct Popup {
    pub(crate) path: PathBuf,
    pub(crate) start: usize,
    pub(crate) items: Vec<Completion>,
    pub(crate) selected: usize,
}

pub(crate) fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Extensiones de archivo de los lenguajes de VS Code más habituales, para los snippets de extensiones que no
/// declaran su lenguaje (el lenguaje lo pone VS Code).
pub(crate) const LANG_EXTS: &[(&str, &str)] = &[
    ("rust", "rs"), ("dart", "dart"), ("python", "py pyw"), ("javascript", "js mjs cjs"), ("typescript", "ts mts cts"),
    ("javascriptreact", "jsx"), ("typescriptreact", "tsx"), ("java", "java"), ("kotlin", "kt kts"), ("c", "c h"),
    ("cpp", "cpp cc cxx hpp hh"), ("csharp", "cs"), ("go", "go"), ("php", "php"), ("ruby", "rb"), ("swift", "swift"),
    ("html", "html htm"), ("css", "css"), ("scss", "scss"), ("json", "json"), ("yaml", "yaml yml"), ("markdown", "md"),
    ("shellscript", "sh bash"), ("powershell", "ps1 psm1"), ("sql", "sql"), ("lua", "lua"), ("xml", "xml"),
];

/// Topes de la vista previa de Markdown. Solo se pintan los bloques visibles, pero una tabla o lista es un solo
/// bloque y se pinta entera (una tabla de 150 000 filas llenaba más de 1,5 GB; una de 11 000, 160 MB).
pub(crate) const PREVIEW_MAX: usize = 1024 * 1024;

pub(crate) const PREVIEW_BLOCK: usize = 2000;

/// Líneas seguidas sin una en blanco del bloque más largo (tabla, lista…).
pub(crate) fn longest_block(text: &str) -> usize {
    let (mut run, mut max) = (0, 0);
    for line in text.lines() {
        run = if line.trim().is_empty() { 0 } else { run + 1 };
        max = max.max(run);
    }
    max
}

/// Inicio (en caracteres) de la palabra que acaba en `cursor`.
pub(crate) fn word_start(r: &Rope, cursor: usize) -> usize {
    let mut i = cursor.min(r.len_chars());
    while i > 0 && is_word(r.char(i - 1)) {
        i -= 1;
    }
    i
}

/// Aplica ediciones LSP (formato, renombrar) a un documento abierto como un paso que se puede deshacer.
pub(crate) fn apply_lsp(d: &mut Doc, edits: &[forja_lsp::Edit]) {
    let r = &d.text.rope;
    let changes = edits.iter().map(|e| (from_lsp(r, e.start), from_lsp(r, e.end), e.text.clone())).collect();
    d.text.replace(0, changes);
    (d.dirty, d.changed) = (true, true);
}

impl Doc {
    pub(crate) fn new(path: PathBuf, text: &str, disk: Disk, readonly: Option<Warn>) -> Doc {
        let mtime = mtime(&path);
        let text = Buffer::new(text);
        let csv = crate::csv_view::is_csv(&path).then(Default::default);
        Doc { path, text, readonly, colors: Default::default(), wide: 0, disk, dirty: false, preview: false, goto: None, reveal: None, preview_text: None, changed: false, mtime, conflict: false, help: false, backup: None, seen: (0, 0.0), depths: vec![0], unit: 0, wrapped: None, image: None, pdf: None, csv, hints: vec![], hints_ver: u64::MAX, git_base: None, git_marks: (u64::MAX, vec![]), blame: None }
    }

    /// Cursor principal de la vista de la izquierda.
    pub(crate) fn cursor(&self) -> usize {
        self.text.primary(0).head
    }

    /// Recarga el texto del disco si es distinto (como un paso que se puede deshacer). `true` si cambió.
    pub(crate) fn reload(&mut self, text: &str, disk: Disk) -> bool {
        self.disk = disk;
        if self.text.rope == text {
            return false;
        }
        self.text.set_text(0, text);
        self.changed = true;
        true
    }

    pub(crate) fn name(&self) -> String {
        self.path.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }

    pub(crate) fn save(&mut self) -> io::Result<()> {
        if self.image.is_some() || self.pdf.is_some() {
            return Err(io::Error::other("Forja no edita imágenes ni PDF"));
        }
        if self.readonly.is_some() {
            return Err(io::Error::other("está en solo lectura; pulsa «Editar igualmente» arriba del editor si quieres guardarlo"));
        }
        let text = self.text.rope.to_string();
        disk::write(&self.path, &text, self.disk)?;
        self.dirty = false;
        // Historial local (aquí mismo, como el guardado: así la lista de versiones ya la tiene) y fuera la copia.
        let root = backup::root();
        if let Err(e) = backup::add_version(&root, &self.path, &text) {
            eprintln!("No se pudo guardar la versión de {}: {e}", self.path.display());
        }
        if self.backup.take().is_some() {
            backup::drop_unsaved(&root, &self.path);
        }
        self.conflict = false;
        self.mtime = mtime(&self.path);
        Ok(())
    }
}
