//! Extensiones: cargarlas, sus órdenes, sus snippets y su página de Ajustes.

use super::*;

impl App {
    /// Lo que se lee de las extensiones activas (de VS Code: solo datos): temas de color, snippets y gramáticas.
    pub(crate) fn load_extensions(&mut self) {
        let base = forja_config::ext::dir();
        let names: Vec<String> = forja_config::ext::list(&base).into_iter().filter(|n| !self.settings.ext_off.contains(n)).collect();
        // Primero los lenguajes de todas: una extensión puede traer la gramática y otra declarar el lenguaje.
        let langs: Vec<(String, Vec<String>)> = names.iter().flat_map(|n| forja_syntax::vscode::languages(&base.join(n))).collect();
        let exts_of = |lang: &str| -> Vec<String> {
            let mut v: Vec<String> = langs.iter().filter(|l| l.0 == lang).flat_map(|l| l.1.clone()).collect();
            v.extend(LANG_EXTS.iter().filter(|l| l.0 == lang).flat_map(|l| l.1.split(' ')).map(String::from));
            v
        };
        let (mut themes, mut snips, mut grammars) = (Vec::new(), Vec::new(), Vec::new());
        self.exts.clear();
        for name in &names {
            let dir = base.join(name);
            match ext::manifest(&dir) {
                Some(Ok(m)) => self.exts.push((name.clone(), m)),
                Some(Err(e)) => self.toasts.error(format!("Extensión {name}: {e}")),
                None => {}
            }
            for t in forja_syntax::vscode::themes(&dir) {
                match t {
                    Ok(t) => themes.push(t),
                    Err(e) => self.toasts.error(format!("Extensión {name}: no se pudo leer un tema: {e}")),
                }
            }
            for s in forja_syntax::vscode::snippets(&dir) {
                match s {
                    Ok(s) => snips.push(s),
                    Err(e) => self.toasts.error(format!("Extensión {name}: no se pudieron leer sus snippets: {e}")),
                }
            }
            for g in forja_syntax::vscode::grammars(&dir, &exts_of) {
                match g {
                    Ok(g) => grammars.push(g),
                    Err(e) => self.toasts.error(format!("Extensión {name}: no se pudo leer una gramática: {e}")),
                }
            }
        }
        self.hl.set_extra(themes);
        self.hl.set_grammars(grammars);
        // Los colores guardados de cada archivo son de las gramáticas de antes.
        for d in &mut self.docs {
            d.colors = Default::default();
        }
        // Cada snippet con las extensiones de archivo de su lenguaje: las que declaren las extensiones y las habituales.
        self.snippets = snips.into_iter().map(|s| (exts_of(&s.lang), s)).collect();
    }

    /// Snippets para el lenguaje de `path`, como entradas de la lista de autocompletado.
    pub(crate) fn snippet_items(&self, path: &Path) -> Vec<Completion> {
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        self.snippets
            .iter()
            .filter(|(exts, _)| exts.contains(&ext))
            .map(|(_, s)| Completion { label: s.prefix.clone(), detail: format!("{} {}", ph::PUZZLE_PIECE, s.name), insert: s.body.clone(), stops: s.stops.clone() })
            .collect()
    }

    /// Lanza una orden de extensión en otro hilo con el texto y la selección del archivo activo.
    pub(crate) fn run_ext(&mut self, name: &str, id: &str) {
        let Some((_, m)) = self.exts.iter().find(|e| e.0 == name) else { return };
        let wasm = match fs::read(&m.wasm) {
            Ok(w) => w,
            Err(e) => return self.toasts.error(format!("Extensión {}: no se pudo leer {}: {e}", m.title, m.wasm.display())),
        };
        // Solo los permisos que pide y que el usuario ha aprobado.
        let approved = self.settings.ext_perms.get(name).cloned().unwrap_or_default();
        let perms = m.perms.iter().filter(|p| approved.contains(p)).cloned().collect();
        let d = self.docs.get(self.active).filter(|d| !d.help);
        let sel = d.map_or((0, 0), |d| (d.text.primary(0).start(), d.text.primary(0).end()));
        let job = ext::Job {
            command: id.to_owned(),
            text: d.map(|d| d.text.rope.to_string()).unwrap_or_default(),
            selection: d.map(|d| d.text.rope.slice(sel.0..sel.1).to_string()).unwrap_or_default(),
            root: self.root.clone(),
            perms,
            restricted: self.restricted(),
        };
        let slot: Slot<ext::Out> = Arc::new(Mutex::new(None));
        let (s, wake) = (slot.clone(), self.lsp.wake.clone());
        std::thread::spawn(move || {
            *s.lock().unwrap() = Some(ext::run(&wasm, job));
            wake();
        });
        self.ext_jobs.push((d.map(|d| d.path.clone()), d.map_or(0, |d| d.text.version), sel, slot));
        self.editor_next = true; // desde un menú o la paleta, el teclado vuelve al editor (Ctrl+Z deshace lo de la extensión)
    }

    /// Aplica lo que pidieron las órdenes de extensión que han acabado.
    pub(crate) fn ext_results(&mut self) {
        let done: Vec<_> = self.ext_jobs.extract_if(.., |j| j.3.lock().unwrap().is_some()).collect();
        for (path, version, (a, b), slot) in done {
            let out = slot.lock().unwrap().take().unwrap();
            if let Some(e) = out.error {
                self.toasts.error(format!("La extensión falló: {e}"));
            }
            for n in out.notes {
                self.toasts.add(n);
            }
            if out.text.is_some() || out.selection.is_some() {
                match self.docs.iter_mut().find(|d| Some(&d.path) == path.as_ref()) {
                    Some(d) if d.text.version == version && d.readonly.is_none() => {
                        if let Some(t) = out.text {
                            d.text.set_text(0, &t);
                        } else if let Some(s) = out.selection {
                            let end = a + s.chars().count();
                            d.text.replace(0, vec![(a, b, s)]);
                            d.text.select(0, a, end);
                        }
                        (d.dirty, d.changed) = (true, true);
                    }
                    _ => self.toasts.error("La extensión no ha cambiado el texto: cambió mientras trabajaba, se cerró o es de solo lectura."),
                }
            }
            for cmd in out.runs {
                self.task(&format!("Extensión: {cmd}"), &cmd);
            }
        }
    }

    /// Pregunta si se dan a una extensión recién instalada los permisos que pide.
    pub(crate) fn ext_ask_ui(&mut self, ctx: &egui::Context) {
        let Some((name, perms)) = &self.ext_ask else { return };
        let mut answer = None;
        egui::Modal::new(egui::Id::unique("permisos-extension")).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.label(egui::RichText::new(format!("{}  La extensión {name} pide permiso para:", ph::SHIELD_WARNING)).size(16.0).strong());
            ui.add_space(6.0);
            for p in perms {
                let what = ext::PERMS.iter().find(|k| k.0 == p).map_or("", |k| k.1);
                ui.label(format!("•  {what}"));
            }
            ui.add_space(6.0);
            ui.weak("Dáselos solo si confías en quien la hizo. Se pueden cambiar luego en Ajustes › Extensiones.");
            ui.add_space(10.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Permitir").clicked() { answer = Some(true) }
                if ui.button("No permitir").clicked() { answer = Some(false) }
            });
        });
        if let Some(yes) = answer {
            let (name, perms) = self.ext_ask.take().unwrap();
            self.settings.ext_perms.insert(name, if yes { perms } else { Vec::new() });
            let _ = self.settings.save();
        }
    }

    /// Ajustes › Extensiones: instalar eligiendo un archivo o una carpeta (se copia a la carpeta de Forja), activar y quitar.
    pub(crate) fn extensions_page(&mut self, ui: &mut egui::Ui) {
        ui.heading("Extensiones");
        ui.weak("Elige la extensión donde la hayas descargado: Forja guarda una copia y desde entonces el original ya no hace falta.");
        ui.add_space(8.0);
        let base = forja_config::ext::dir();
        let mut src = None;
        ui.horizontal(|ui| {
            if ui.button(format!("{}  Instalar desde un archivo…", ph::FILE_PLUS)).on_hover_text(".wasm, .zip o .vsix").clicked() {
                src = FileDialog::new().add_filter("Extensión", &["wasm", "zip", "vsix"]).pick_file();
            }
            if ui.button(format!("{}  Instalar desde una carpeta…", ph::FOLDER_OPEN)).clicked() {
                src = FileDialog::new().pick_folder();
            }
        });
        if let Some(src) = src {
            match forja_config::ext::install(&base, &src) {
                Ok(name) => {
                    self.load_extensions();
                    // Si pide permisos, se pregunta ahora; hasta que se aprueben, no los tiene.
                    if let Some(Ok(m)) = ext::manifest(&base.join(&name)).filter(|m| m.as_ref().is_ok_and(|m| !m.perms.is_empty())) {
                        self.ext_ask = Some((name.clone(), m.perms));
                    }
                    let n = forja_syntax::vscode::themes(&base.join(&name)).len();
                    self.toasts.add(if n > 0 { format!("Extensión instalada: {name} ({n} temas de color, en Ajustes › Apariencia)") } else { format!("Extensión instalada: {name}") });
                }
                Err(e) => self.toasts.error(format!("No se pudo instalar {}: {e}", src.display())),
            }
        }
        ui.add_space(10.0);
        let list = forja_config::ext::list(&base);
        if list.is_empty() {
            ui.weak("No hay ninguna extensión instalada.");
        }
        let (mut toggle, mut remove) = (None, None);
        let mut perm_change = None;
        for name in &list {
            ui.horizontal(|ui| {
                let mut on = !self.settings.ext_off.contains(name);
                if ui.checkbox(&mut on, name).changed() {
                    toggle = Some(name.clone());
                }
                if parts::icon_button(ui, ph::TRASH, "Quitar esta extensión").clicked() {
                    remove = Some(name.clone());
                }
            });
            // Permisos que pide, cada uno con su casilla: marcada = aprobado.
            let Some((_, m)) = self.exts.iter().find(|e| &e.0 == name) else { continue };
            for p in &m.perms {
                let what = ext::PERMS.iter().find(|k| k.0 == p).map_or("", |k| k.1);
                let mut ok = self.settings.ext_perms.get(name).is_some_and(|v| v.contains(p));
                ui.horizontal(|ui| {
                    ui.add_space(24.0);
                    if ui.checkbox(&mut ok, format!("Permiso: {p} ({what})")).changed() {
                        perm_change = Some((name.clone(), p.clone(), ok));
                    }
                });
            }
        }
        if let Some((n, p, ok)) = perm_change {
            let v = self.settings.ext_perms.entry(n).or_default();
            if ok { v.push(p) } else { v.retain(|x| *x != p) }
            let _ = self.settings.save();
        }
        if let Some(n) = toggle {
            if let Some(i) = self.settings.ext_off.iter().position(|x| *x == n) { self.settings.ext_off.remove(i); } else { self.settings.ext_off.push(n) }
            let _ = self.settings.save();
            self.load_extensions();
        }
        if let Some(n) = remove {
            let ask = MessageDialog::new().set_title("Forja").set_description(format!("¿Quitar la extensión {n}? Se borra la copia de Forja; tu archivo original no se toca.")).set_buttons(MessageButtons::YesNo);
            if ask.show() == MessageDialogResult::Yes {
                match forja_config::ext::remove(&base, &n) {
                    Ok(()) => {
                        self.settings.ext_perms.remove(&n);
                        let _ = self.settings.save();
                        self.load_extensions();
                        self.toasts.add(format!("Extensión quitada: {n}"));
                    }
                    Err(e) => self.toasts.error(format!("No se pudo quitar {n}: {e}")),
                }
            }
        }
    }
}
