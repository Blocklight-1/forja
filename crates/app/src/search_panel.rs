//! Buscar: en el proyecto (panel lateral) y dentro del archivo (barra del editor).

use super::*;

impl App {
    pub(crate) fn search_panel(&mut self, ui: &mut egui::Ui) {
        let Some(root) = self.project_dir() else {
            ui.weak("Abre una carpeta para buscar en ella.");
            return;
        };
        let s = &mut self.search;
        let r = ui.add(egui::TextEdit::singleline(&mut s.query).hint_text(format!("{} Buscar (Intro)", ph::MAGNIFYING_GLASS)).desired_width(f32::INFINITY));
        if std::mem::take(&mut s.focus) {
            r.request_focus();
        }
        let mut go = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        ui.horizontal(|ui| {
            ui.toggle_value(&mut s.case, "Aa").on_hover_text("Distinguir mayúsculas");
            ui.toggle_value(&mut s.word, "Palabra").on_hover_text("Solo palabras completas");
            ui.toggle_value(&mut s.regex, ".*").on_hover_text("Expresión regular");
            go |= parts::icon_button(ui, ph::MAGNIFYING_GLASS, "Buscar").clicked();
        });
        ui.add(egui::TextEdit::singleline(&mut s.replace).hint_text("Reemplazar por").desired_width(f32::INFINITY));
        let mut replace = false;
        ui.horizontal(|ui| {
            replace = ui.add_enabled(!s.hits.is_empty(), egui::Button::new("Reemplazar todo")).clicked();
            ui.weak(&s.msg);
        });
        let re = || search::pattern(&s.query, s.case, s.word, s.regex);
        if go && !s.query.is_empty() {
            match re() {
                Ok(re) => {
                    let r = root.clone();
                    if let Some(old) = &self.search_job {
                        old.cancel();
                    }
                    self.search_job = Some(job::Job::spawn("Buscando", self.lsp.wake.clone(), move |c| search::find(&r, &re, c)));
                }
                Err(e) => s.msg = format!("Expresión no válida: {e}"),
            }
        }
        // Lo que va en otro hilo: progreso, cancelar y, al acabar, el resultado.
        if let Some(j) = &self.search_job {
            if j.ui(ui) {
                j.cancel();
            }
            if let Some(hits) = j.take() {
                let files = hits.iter().map(|h| &h.path).collect::<HashSet<_>>().len();
                let cut = if j.cancelled() { " (cancelado)" } else { "" };
                self.search.msg = format!("{} resultados en {files} archivos{cut}", hits.len());
                (self.search.hits, self.search_job) = (hits, None);
            }
        }
        if let Some(j) = &self.replace_job {
            if j.ui(ui) {
                j.cancel();
            }
            if let Some(r) = j.take() {
                let cut = if j.cancelled() { " (cancelado: el resto de archivos queda sin tocar)" } else { "" };
                match r {
                    Ok(n) => {
                        self.search.hits.clear();
                        self.search.msg = format!("{n} reemplazos hechos{cut}");
                        self.toasts.add(format!("{n} reemplazos hechos{cut}"));
                    }
                    Err(e) => self.toasts.error(format!("No se pudo reemplazar: {e}")),
                }
                self.replace_job = None;
                self.reload_clean();
            }
        }
        if replace && self.replace_job.is_none() {
            self.replace_all();
            return;
        }
        ui.separator();
        let s = &self.search;
        let row = ui.text_style_height(&egui::TextStyle::Body) + ui.spacing().item_spacing.y;
        let mut open = None;
        egui::ScrollArea::both().id_salt("resultados").auto_shrink(false).show_rows(ui, row, s.hits.len(), |ui, rows| {
            for h in &s.hits[rows] {
                let name = h.path.file_name().unwrap_or_default().to_string_lossy();
                let (icon, color) = parts::file_icon(&h.path, ui.visuals().dark_mode);
                let mut job = egui::text::LayoutJob::default();
                let fam = egui::FontId::new(ui.style().text_styles[&egui::TextStyle::Body].size, egui::FontFamily::Name(look::FILE_ICONS.into()));
                job.append(&format!("{icon} "), 0.0, egui::TextFormat::simple(fam, color));
                let body = egui::TextStyle::Body.resolve(ui.style());
                job.append(&format!("{name}:{}  ", h.line + 1), 0.0, egui::TextFormat::simple(body.clone(), ui.visuals().weak_text_color()));
                job.append(&h.text, 0.0, egui::TextFormat::simple(body, ui.visuals().text_color()));
                let text = job;
                let label = egui::Label::new(text).wrap_mode(egui::TextWrapMode::Extend).sense(egui::Sense::click());
                if ui.add(label).on_hover_text(h.path.display().to_string()).clicked() {
                    open = Some((h.path.clone(), h.line, h.col));
                }
            }
        });
        if let Some((p, l, c)) = open {
            self.open_at(p, l, c);
        }
    }

    pub(crate) fn replace_all(&mut self) {
        let s = &self.search;
        let Ok(re) = search::pattern(&s.query, s.case, s.word, s.regex) else { return };
        let mut files: Vec<PathBuf> = s.hits.iter().map(|h| h.path.clone()).collect();
        files.dedup();
        // Un archivo con cambios sin guardar se saltaría al reemplazar en disco: mejor avisar y no tocarlo.
        let dirty: Vec<_> = self.docs.iter().filter(|d| d.dirty && files.contains(&d.path)).map(|d| d.name()).collect();
        if !dirty.is_empty() {
            return self.toasts.error(&format!("Guarda antes estos archivos: {}", dirty.join(", ")));
        }
        let ask = format!("¿Reemplazar {} coincidencias en {} archivos por «{}»? No se puede deshacer.", s.hits.len(), files.len(), s.replace);
        if MessageDialog::new().set_title("Forja").set_description(ask).set_buttons(MessageButtons::YesNo).show() != MessageDialogResult::Yes {
            return;
        }
        let with = if s.regex { s.replace.clone() } else { s.replace.replace('$', "$$") };
        self.replace_job = Some(job::Job::spawn("Reemplazando", self.lsp.wake.clone(), move |c| search::replace(&files, &re, &with, c)));
    }

    /// Recalcula las coincidencias si cambió el texto o la búsqueda.
    pub(crate) fn find_update(&mut self) {
        let (Some(f), Some(d)) = (self.find.as_mut(), self.docs.get(self.active)) else { return };
        let mut h = std::hash::DefaultHasher::new();
        std::hash::Hash::hash(&(&d.path, d.text.version, &f.query, f.case, f.word, f.regex), &mut h);
        let key = std::hash::Hasher::finish(&h);
        if key == f.key {
            return;
        }
        f.key = key;
        f.error = None;
        f.hits = if f.query.is_empty() {
            Vec::new()
        } else {
            match search::pattern(&f.query, f.case, f.word, f.regex) {
                Ok(re) => edit::matches(&d.text.rope.to_string(), &re),
                Err(e) => {
                    f.error = Some(e.to_string().lines().last().unwrap_or("").to_owned());
                    Vec::new()
                }
            }
        };
        f.current = f.current.min(f.hits.len().saturating_sub(1));
    }

    /// Salta a la siguiente (o anterior) coincidencia desde el cursor.
    pub(crate) fn find_step(&mut self, forward: bool) {
        // Al historial solo el sitio de antes de empezar a saltar entre coincidencias, no cada una.
        let on_hit = self.docs.get(self.active).zip(self.find.as_ref()).is_some_and(|(d, f)| {
            let s = d.text.primary(0);
            f.hits.contains(&(s.start(), s.end())) || d.reveal.is_some()
        });
        if !on_hit {
            self.mark();
        }
        let (Some(f), Some(d)) = (self.find.as_mut(), self.docs.get_mut(self.active)) else { return };
        if f.hits.is_empty() {
            return;
        }
        let at = d.reveal.map_or(d.cursor(), |r| r.1);
        f.current = if forward {
            f.hits.iter().position(|h| h.0 >= at).unwrap_or(0)
        } else {
            let before = d.reveal.map_or(d.cursor(), |r| r.0);
            f.hits.iter().rposition(|h| h.1 < before.max(1) || h.0 < before).unwrap_or(f.hits.len() - 1)
        };
        let (a, b) = f.hits[f.current];
        d.reveal = Some((a, b));
    }

    pub(crate) fn find_bar(&mut self, ui: &mut egui::Ui) {
        let mut next = None;
        let mut close = false;
        let mut replace_one = false;
        let mut replace_all = false;
        let Some(f) = self.find.as_mut() else { return };
        egui::Frame::group(ui.style()).inner_margin(egui::Margin::symmetric(8, 4)).show(ui, |ui| {
            ui.horizontal(|ui| {
                let r = ui.add(egui::TextEdit::singleline(&mut f.query).hint_text(format!("{} Buscar en el archivo", ph::MAGNIFYING_GLASS)).desired_width(260.0));
                if std::mem::take(&mut f.focus) {
                    r.request_focus();
                }
                if r.has_focus() || r.lost_focus() {
                    let (enter, shift) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.modifiers.shift));
                    if enter {
                        next = Some(!shift);
                        r.request_focus();
                    }
                }
                // Esc cierra la barra esté el foco en ella o en el editor (el TextEdit suelta el foco con Esc).
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    close = true;
                }
                ui.toggle_value(&mut f.case, "Aa").on_hover_text("Distinguir mayúsculas");
                ui.toggle_value(&mut f.word, "Palabra").on_hover_text("Solo palabras completas");
                ui.toggle_value(&mut f.regex, ".*").on_hover_text("Expresión regular");
                let count = match (&f.error, f.hits.len()) {
                    (Some(e), _) => e.clone(),
                    (None, 0) if !f.query.is_empty() => "Sin resultados".into(),
                    (None, 0) => String::new(),
                    (None, n) => format!("{} de {n}", f.current + 1),
                };
                ui.weak(count);
                if parts::icon_button(ui, ph::ARROW_UP, "Anterior (Mayús+Intro)").clicked() { next = Some(false) }
                if parts::icon_button(ui, ph::ARROW_DOWN, "Siguiente (Intro)").clicked() { next = Some(true) }
                if parts::icon_button(ui, ph::SWAP, "Mostrar reemplazar (Ctrl+H)").clicked() { f.replace = !f.replace }
                if parts::icon_button(ui, ph::X, "Cerrar (Esc)").clicked() { close = true }
            });
            if f.replace {
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut f.with).hint_text("Reemplazar por").desired_width(260.0));
                    replace_one = ui.add_enabled(!f.hits.is_empty(), egui::Button::new("Reemplazar")).clicked();
                    replace_all = ui.add_enabled(!f.hits.is_empty(), egui::Button::new("Reemplazar todo")).clicked();
                });
            }
        });
        if ui.input(|i| i.key_pressed(egui::Key::F3)) {
            next = Some(!ui.input(|i| i.modifiers.shift));
        }
        if close {
            self.find = None;
            return;
        }
        if replace_one || replace_all {
            self.find_replace(replace_all);
        }
        if let Some(fwd) = next {
            self.find_update();
            self.find_step(fwd);
        }
    }

    pub(crate) fn find_replace(&mut self, all: bool) {
        let (Some(f), Some(d)) = (self.find.as_mut(), self.docs.get_mut(self.active)) else { return };
        let Ok(re) = search::pattern(&f.query, f.case, f.word, f.regex) else { return };
        if d.readonly.is_some() {
            return;
        }
        // Sin expresión regular, «$1» en el reemplazo es texto, no una referencia a un grupo.
        let with = if f.regex { f.with.clone() } else { f.with.replace('$', "$$") };
        if all {
            let n = f.hits.len();
            let new = re.replace_all(&d.text.rope.to_string(), with.as_str()).into_owned();
            d.text.set_text(0, &new);
            self.toasts.add(format!("{n} reemplazos en {}", d.name()));
        } else if let Some(&(a, b)) = f.hits.get(f.current) {
            let new = re.replace(&d.text.rope.slice(a..b).to_string(), with.as_str()).into_owned();
            d.text.replace(0, vec![(a, b, new.clone())]);
            let end = a + new.chars().count();
            d.text.select(0, end, end);
            d.reveal = None;
        }
        (d.dirty, d.changed) = (true, true);
        self.find_update();
        if !all {
            self.find_step(true);
        }
    }
}

/// Las marcas que busca «Pendientes», además de las que se añadan en Ajustes › General.
pub(crate) const TODO_WORDS: [&str; 4] = ["TODO", "FIXME", "HACK", "XXX"];

/// Expresión de «Pendientes»: cualquiera de las marcas como palabra entera, distinguiendo mayúsculas.
pub(crate) fn todo_pattern(extra: &[String]) -> regex::Regex {
    let words: Vec<String> = TODO_WORDS.iter().map(|w| w.to_string()).chain(extra.iter().map(|w| w.trim().to_owned()).filter(|w| !w.is_empty())).map(|w| regex::escape(&w)).collect();
    search::pattern(&words.join("|"), true, true, true).expect("palabras escapadas")
}

/// Filas de la lista: la cabecera de cada archivo (`true`) y sus resultados, con el índice en `hits`.
fn todo_rows(hits: &[search::Hit]) -> Vec<(bool, usize)> {
    let mut rows = Vec::new();
    for (i, h) in hits.iter().enumerate() {
        if i == 0 || hits[i - 1].path != h.path {
            rows.push((true, i));
        }
        rows.push((false, i));
    }
    rows
}

impl App {
    /// Pendientes: TODO, FIXME… del proyecto, agrupados por archivo. Se buscan en otro hilo al abrir el panel y
    /// con el botón de volver a buscar.
    pub(crate) fn todo_panel(&mut self, ui: &mut egui::Ui, again: bool) {
        let Some(root) = self.project_dir() else {
            ui.weak("Abre una carpeta para ver sus pendientes.");
            return;
        };
        if (again || self.todos.is_none()) && self.todo_job.is_none() {
            let re = todo_pattern(&self.settings.todo_words);
            self.todos = Some((Vec::new(), Vec::new()));
            let r = root.clone();
            self.todo_job = Some(job::Job::spawn("Buscando pendientes", self.lsp.wake.clone(), move |c| search::find(&r, &re, c)));
        }
        if let Some(j) = &self.todo_job {
            if j.ui(ui) {
                j.cancel();
            }
            if let Some(hits) = j.take() {
                self.todos = Some((todo_rows(&hits), hits));
                self.todo_job = None;
            }
        }
        let Some((rows, hits)) = &self.todos else { return };
        if self.todo_job.is_none() && hits.is_empty() {
            ui.weak(format!("No hay {} en el proyecto.", TODO_WORDS.join(", ")));
            return;
        }
        let row = ui.text_style_height(&egui::TextStyle::Body) + ui.spacing().item_spacing.y;
        let mut open = None;
        egui::ScrollArea::both().id_salt("pendientes").auto_shrink(false).show_rows(ui, row, rows.len(), |ui, range| {
            for &(header, i) in &rows[range] {
                let h = &hits[i];
                if header {
                    let (icon, color) = parts::file_icon(&h.path, ui.visuals().dark_mode);
                    let rel = h.path.strip_prefix(&root).unwrap_or(&h.path).display().to_string();
                    let mut job = egui::text::LayoutJob::default();
                    let fam = egui::FontId::new(ui.style().text_styles[&egui::TextStyle::Body].size, egui::FontFamily::Name(look::FILE_ICONS.into()));
                    job.append(&format!("{icon} "), 0.0, egui::TextFormat::simple(fam, color));
                    job.append(&rel, 0.0, egui::TextFormat::simple(egui::TextStyle::Body.resolve(ui.style()), ui.visuals().strong_text_color()));
                    ui.add(egui::Label::new(job).wrap_mode(egui::TextWrapMode::Extend));
                    continue;
                }
                let text = format!("    {}  {}", h.line + 1, h.text);
                let label = egui::Label::new(text).wrap_mode(egui::TextWrapMode::Extend).sense(egui::Sense::click());
                if ui.add(label).clicked() {
                    open = Some((h.path.clone(), h.line, h.col));
                }
            }
        });
        if let Some((p, l, c)) = open {
            self.open_at(p, l, c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn todo_marks() {
        let re = todo_pattern(&["NOTA".into(), " ".into()]);
        assert!(re.is_match("// TODO: algo") && re.is_match("# FIXME") && re.is_match("NOTA: x"));
        assert!(!re.is_match("todo bien") && !re.is_match("TODOS") && !re.is_match("XXXL"));
        let hit = |p: &str| search::Hit { path: p.into(), line: 0, col: 0, text: String::new() };
        assert_eq!(todo_rows(&[hit("a"), hit("a"), hit("b")]), [(true, 0), (false, 0), (false, 1), (true, 2), (false, 2)]);
    }
}
