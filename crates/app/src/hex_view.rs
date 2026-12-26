//! Visor hexadecimal para binarios: posición, bytes y texto; ir a una posición y buscar. Lee del disco solo los
//! trozos que se ven, así que abre archivos enormes. Se puede editar sobrescribiendo bytes (sin insertar ni borrar),
//! tras un aviso; antes de guardar el primer cambio copia el original en la carpeta de copias de Forja, salvo que se
//! haya desactivado en Ajustes › General.
// Guardar va en otro hilo (copiar el original de un archivo de varios GB tarda segundos).
// shortcut: si se cierra Forja a media copia, la copia queda a medias y los cambios sin guardar (el original intacto).

use super::*;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom, Write};

/// Lo que se lee de una vez del disco.
const CHUNK: u64 = 64 * 1024;
const ROW: u64 = 16;

pub(crate) struct HexView {
    path: PathBuf,
    len: u64,
    /// Trozos leídos que se ven, por número de trozo.
    chunks: HashMap<u64, Vec<u8>>,
    /// Bytes cambiados y aún sin guardar.
    pub(crate) edits: BTreeMap<u64, u8>,
    pub(crate) editing: bool,
    /// Con la copia del original antes de guardar (Ajustes › General); ya hecha en esta pestaña.
    pub(crate) backup: bool,
    backed_up: bool,
    cursor: u64,
    /// Primera cifra de un byte a medio escribir.
    nibble: Option<u8>,
    /// Dar el foco al visor en el frame siguiente: en el del clic, egui lo quita al final (clic fuera del enfocado).
    focus_next: bool,
    goto: String,
    query: String,
    search: Option<job::Job<Option<u64>>>,
    /// Guardando en otro hilo: el trabajo y los cambios que escribe (se siguen viendo hasta que acabe).
    saving: Option<(job::Job<io::Result<Option<PathBuf>>>, BTreeMap<u64, u8>)>,
    scroll_to: Option<u64>,
    note: Option<Result<String, String>>,
    wake: forja_agent::Wake,
}

/// Escribe los bytes cambiados en su sitio; si `backup`, antes copia el original y devuelve dónde.
fn write_edits(path: &Path, edits: &BTreeMap<u64, u8>, backup: bool) -> io::Result<Option<PathBuf>> {
    let mut dest = None;
    if backup {
        let dir = backup::root().join("originales");
        fs::create_dir_all(&dir)?;
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_secs());
        let d = dir.join(format!("{secs}-{}", path.file_name().unwrap_or_default().to_string_lossy()));
        fs::copy(path, &d)?;
        dest = Some(d);
    }
    let mut f = fs::OpenOptions::new().write(true).open(path)?;
    for (off, b) in edits {
        f.seek(SeekFrom::Start(*off))?;
        f.write_all(&[*b])?;
    }
    f.flush()?;
    Ok(dest)
}

/// ¿Es binario? Por sus primeros 64 KB, con la misma regla que al abrir texto.
pub(crate) fn looks_binary(path: &Path) -> bool {
    let mut head = Vec::new();
    let ok = fs::File::open(path).and_then(|f| f.take(64 * 1024).read_to_end(&mut head)).is_ok();
    ok && disk::decode(&head).2 == Some(Warn::Binary)
}

/// Posición escrita por el usuario: `0x1F`, `1Fh` o en decimal.
fn parse_offset(s: &str) -> Option<u64> {
    let s = s.trim();
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")).or_else(|| s.strip_suffix('h')) {
        return u64::from_str_radix(h, 16).ok();
    }
    s.parse().ok()
}

/// Lo que se busca: bytes en hexadecimal («FF 00 1a», «0xFF00») o, si no lo parece, el texto en UTF-8.
fn needle(q: &str) -> Vec<u8> {
    let h: String = q.trim().trim_start_matches("0x").chars().filter(|c| !c.is_whitespace()).collect();
    let pairs = q.trim().starts_with("0x") || q.split_whitespace().all(|w| w.len() == 2);
    if pairs && !h.is_empty() && h.len() % 2 == 0 && h.chars().all(|c| c.is_ascii_hexdigit()) {
        return (0..h.len()).step_by(2).map(|i| u8::from_str_radix(&h[i..i + 2], 16).unwrap()).collect();
    }
    q.as_bytes().to_vec()
}

/// Primera aparición de `n` desde `from` hasta el final y, si no, desde el principio. Por bloques de 1 MB que se
/// solapan lo justo para no perder una aparición partida entre dos.
fn find_in(path: &Path, n: &[u8], from: u64, ctl: &job::Ctl) -> Option<u64> {
    let mut f = fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let block = 1 << 20;
    ctl.set_total((len / block + 1) as usize);
    for (start, end) in [(from, len), (0, from.min(len))] {
        let mut at = start;
        while at < end && !ctl.cancelled() {
            ctl.step();
            f.seek(SeekFrom::Start(at)).ok()?;
            let mut buf = vec![0; (block + n.len() as u64 - 1).min(len - at) as usize];
            f.read_exact(&mut buf).ok()?;
            if let Some(i) = buf.windows(n.len()).position(|w| w == n) {
                return Some(at + i as u64);
            }
            at += block;
        }
    }
    None
}

impl HexView {
    pub(crate) fn open(path: &Path, wake: forja_agent::Wake) -> HexView {
        HexView {
            path: path.to_path_buf(),
            len: doc::file_len(path),
            chunks: HashMap::new(),
            edits: BTreeMap::new(),
            editing: false,
            backup: true,
            backed_up: false,
            cursor: 0,
            nibble: None,
            focus_next: false,
            goto: String::new(),
            query: String::new(),
            search: None,
            saving: None,
            scroll_to: None,
            note: None,
            wake,
        }
    }

    /// El byte de `off`: el cambiado si lo hay; si no, el del disco (leyendo su trozo si hace falta).
    fn byte(&mut self, off: u64, used: &mut HashSet<u64>) -> Option<u8> {
        if let Some(b) = self.edits.get(&off).or_else(|| self.saving.as_ref()?.1.get(&off)) {
            return Some(*b);
        }
        let c = off / CHUNK;
        used.insert(c);
        if !self.chunks.contains_key(&c) {
            let mut buf = Vec::new();
            if let Ok(mut f) = fs::File::open(&self.path) {
                let _ = f.seek(SeekFrom::Start(c * CHUNK)).and_then(|_| f.take(CHUNK).read_to_end(&mut buf));
            }
            self.chunks.insert(c, buf);
        }
        self.chunks[&c].get((off - c * CHUNK) as usize).copied()
    }

    /// Escribe los cambios en el archivo, en otro hilo; el resultado se ve en el visor. La primera vez, antes, la
    /// copia del original.
    pub(crate) fn save(&mut self) -> io::Result<()> {
        if self.edits.is_empty() || self.saving.is_some() {
            return Ok(());
        }
        let edits = std::mem::take(&mut self.edits);
        let (path, backup, e) = (self.path.clone(), self.backup && !self.backed_up, edits.clone());
        let job = job::Job::spawn("Guardando", self.wake.clone(), move |_| write_edits(&path, &e, backup));
        self.saving = Some((job, edits));
        Ok(())
    }

    /// Dibuja el visor. `true` si se pide editar (la app enseña antes el aviso).
    pub(crate) fn ui(&mut self, ui: &mut egui::Ui) -> bool {
        let mut want_edit = false;
        ui.horizontal(|ui| {
            ui.weak(format!("{} bytes", self.len));
            ui.separator();
            let r = ui.add(egui::TextEdit::singleline(&mut self.goto).hint_text("Ir a (0x1F00 o 7936)").desired_width(150.0));
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                match parse_offset(&self.goto).filter(|&o| o < self.len.max(1)) {
                    Some(o) => (self.cursor, self.scroll_to, self.note) = (o, Some(o), None),
                    None => self.note = Some(Err(format!("«{}» no es una posición del archivo", self.goto.trim()))),
                }
            }
            let r = ui.add(egui::TextEdit::singleline(&mut self.query).hint_text("Buscar texto o bytes (FF 00)").desired_width(180.0));
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !self.query.is_empty() && self.search.is_none() {
                let (p, n, from) = (self.path.clone(), needle(&self.query), self.cursor + 1);
                self.search = Some(job::Job::spawn("Buscando en el archivo", self.wake.clone(), move |c| find_in(&p, &n, from, c)));
            }
            ui.separator();
            if self.editing {
                ui.colored_label(ui.visuals().warn_fg_color, format!("{} Editando: escribe cifras hexadecimales sobre el byte marcado", ph::WARNING));
                if !self.edits.is_empty() && ui.button(format!("Descartar {} cambios", self.edits.len())).clicked() {
                    self.edits.clear();
                }
            } else if ui.button(format!("{} Editar", ph::PENCIL_SIMPLE)).on_hover_text("Cambiar bytes a mano. Es arriesgado: Forja avisa antes").clicked() {
                want_edit = true;
            }
        });
        if let Some(r) = self.saving.as_ref().and_then(|(j, _)| j.take()) {
            let (_, done) = self.saving.take().unwrap();
            match r {
                Ok(dest) => {
                    if let Some(dest) = dest {
                        self.backed_up = true;
                        self.note = Some(Ok(format!("Copia del original antes del primer cambio: {}", dest.display())));
                    }
                    self.chunks.clear();
                }
                Err(e) => {
                    // Vuelven a quedar sin guardar (los escritos después mandan).
                    for (o, b) in done {
                        self.edits.entry(o).or_insert(b);
                    }
                    self.note = Some(Err(format!("No se pudo guardar: {e}")));
                }
            }
        } else if self.saving.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak("Guardando…");
            });
        }
        if let Some(j) = &self.search {
            if j.ui(ui) {
                j.cancel();
            }
            if let Some(r) = j.take() {
                match r {
                    Some(o) => (self.cursor, self.scroll_to, self.note) = (o, Some(o), None),
                    None => self.note = Some(Err("No aparece en el archivo".into())),
                }
                self.search = None;
            }
        }
        match &self.note {
            Some(Ok(t)) => {
                ui.weak(t);
            }
            Some(Err(e)) => {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            None => {}
        }
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        let cw = ui.fonts_mut(|f| f.glyph_width(&font, '0'));
        let rh = ui.text_style_height(&egui::TextStyle::Monospace) + 2.0;
        let rows = self.len.div_ceil(ROW).max(1);
        let digits = if self.len > u32::MAX as u64 { 12 } else { 8 };
        let vis = ui.visuals().clone();
        let (weak, text, edited) = (vis.weak_text_color(), vis.text_color(), vis.warn_fg_color);
        let id = ui.make_persistent_id(("hex", &self.path));
        // Sin un control con este id, egui suelta el foco: uno invisible debajo de la tabla, que no quita clics.
        ui.interact(ui.available_rect_before_wrap(), id, egui::Sense::focusable_noninteractive());
        if std::mem::take(&mut self.focus_next) {
            ui.memory_mut(|m| m.request_focus(id));
        }
        let focused = ui.memory(|m| m.has_focus(id));
        if focused && self.editing {
            let filter = egui::EventFilter { tab: false, horizontal_arrows: true, vertical_arrows: true, escape: false };
            ui.memory_mut(|m| m.set_focus_lock_filter(id, filter));
            for e in ui.input(|i| i.filtered_events(&filter)) {
                match e {
                    egui::Event::Text(t) => {
                        for d in t.chars().filter_map(|c| c.to_digit(16)) {
                            match self.nibble.take() {
                                None => self.nibble = Some(d as u8),
                                Some(hi) if self.cursor < self.len => {
                                    self.edits.insert(self.cursor, hi << 4 | d as u8);
                                    self.cursor = (self.cursor + 1).min(self.len - 1);
                                }
                                Some(_) => {}
                            }
                        }
                    }
                    egui::Event::Key { key, pressed: true, .. } => {
                        let step: i64 = match key {
                            egui::Key::ArrowLeft => -1,
                            egui::Key::ArrowRight => 1,
                            egui::Key::ArrowUp => -(ROW as i64),
                            egui::Key::ArrowDown => ROW as i64,
                            egui::Key::PageUp => -(ROW as i64) * 32,
                            egui::Key::PageDown => ROW as i64 * 32,
                            _ => 0,
                        };
                        if step != 0 {
                            self.cursor = (self.cursor as i64 + step).clamp(0, self.len.saturating_sub(1) as i64) as u64;
                            (self.nibble, self.scroll_to) = (None, Some(self.cursor));
                        }
                    }
                    _ => {}
                }
            }
        }
        let mut used = HashSet::new();
        let mut area = egui::ScrollArea::both().id_salt("hex").auto_shrink(false);
        if let Some(o) = self.scroll_to.take() {
            // Que la fila quede a la vista, con algo de margen arriba (show_rows suma el espacio entre filas).
            area = area.vertical_scroll_offset(((o / ROW).saturating_sub(4)) as f32 * (rh + ui.spacing().item_spacing.y));
        }
        area.show_rows(ui, rh, rows as usize, |ui, range| {
            ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
            for row in range {
                let base = row as u64 * ROW;
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(egui::vec2((digits + 2) as f32 * cw, rh), egui::Sense::hover());
                    ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, format!("{base:0digits$X}"), font.clone(), weak);
                    let mut ascii = String::new();
                    let mut ascii_cols = Vec::new();
                    for k in 0..ROW {
                        let off = base + k;
                        let w = if k == 7 { 3.5 * cw } else { 3.0 * cw };
                        let (r, resp) = ui.allocate_exact_size(egui::vec2(w, rh), egui::Sense::click());
                        let Some(b) = (off < self.len).then(|| self.byte(off, &mut used)).flatten() else { continue };
                        let changed = self.edits.contains_key(&off);
                        if off == self.cursor {
                            let cell = egui::Rect::from_min_size(r.min, egui::vec2(2.2 * cw, rh));
                            let fill = vis.selection.bg_fill;
                            ui.painter().rect_filled(cell, 2.0, if self.editing && focused { fill } else { fill.gamma_multiply(0.4) });
                        }
                        let shown = match (off == self.cursor, self.nibble) {
                            (true, Some(hi)) => format!("{hi:X}_"),
                            _ => format!("{b:02X}"),
                        };
                        ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, shown, font.clone(), if changed { edited } else { text });
                        if resp.clicked() {
                            (self.cursor, self.nibble, self.focus_next) = (off, None, true);
                            ui.ctx().request_repaint();
                        }
                        ascii.push(if (0x20..0x7f).contains(&b) { b as char } else { '·' });
                        ascii_cols.push(changed);
                    }
                    ui.add_space(cw);
                    let mut job = egui::text::LayoutJob::default();
                    for (c, changed) in ascii.chars().zip(ascii_cols) {
                        job.append(&c.to_string(), 0.0, egui::TextFormat::simple(font.clone(), if changed { edited } else { weak }));
                    }
                    ui.label(job);
                });
            }
        });
        // Solo se guardan los trozos que se ven.
        self.chunks.retain(|c, _| used.contains(c));
        want_edit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_and_needles() {
        assert_eq!(parse_offset("0x1F"), Some(31));
        assert_eq!(parse_offset("1Fh"), Some(31));
        assert_eq!(parse_offset(" 40 "), Some(40));
        assert_eq!(parse_offset("zz"), None);
        assert_eq!(needle("FF 00 1a"), [0xFF, 0x00, 0x1A]);
        assert_eq!(needle("0xCAFE"), [0xCA, 0xFE]);
        assert_eq!(needle("PK"), b"PK", "dos letras que no son cifras: texto");
        assert_eq!(needle("hola"), b"hola");
    }

    #[test]
    fn find_and_save_in_place() {
        let p = std::env::temp_dir().join(format!("forja-hex-{}.bin", std::process::id()));
        let mut data = vec![0u8; 3 << 20];
        data[(1 << 20) - 1..(1 << 20) + 2].copy_from_slice(b"abc"); // partido entre dos bloques
        fs::write(&p, &data).unwrap();
        let ctl = job::Ctl::default();
        assert_eq!(find_in(&p, b"abc", 0, &ctl), Some((1 << 20) - 1));
        assert_eq!(find_in(&p, b"abc", 1 << 20, &ctl), Some((1 << 20) - 1), "da la vuelta");
        let mut h = HexView::open(&p, Arc::new(|| {}));
        h.backup = false;
        h.edits.insert(5, 0x7F);
        h.save().unwrap();
        assert_eq!(h.byte(5, &mut HashSet::new()), Some(0x7F), "mientras se guarda se sigue viendo el cambio");
        let r = loop {
            if let Some(r) = h.saving.as_ref().unwrap().0.take() {
                break r;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert!(r.unwrap().is_none(), "sin copia del original");
        let back = fs::read(&p).unwrap();
        assert_eq!((back[5], back.len()), (0x7F, data.len()), "en su sitio, sin cambiar el tamaño");
        fs::remove_file(&p).unwrap();
    }
}
