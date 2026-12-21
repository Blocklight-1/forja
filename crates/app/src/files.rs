//! Archivos: abrir, guardar, cerrar, el árbol, la carpeta del proyecto y la pantalla de bienvenida.

use super::*;

pub(crate) fn read_dir_sorted(dir: &Path) -> Vec<(PathBuf, bool)> {
    let mut v: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name() != ".git")
        .map(|e| (e.path(), e.file_type().is_ok_and(|t| t.is_dir())))
        .collect();
    v.sort_by_key(|(p, is_dir)| (!is_dir, p.file_name().unwrap_or_default().to_string_lossy().to_lowercase()));
    v
}

/// Ruta de lo que se crea al escribir `name` en `dir`: relativa a ella, sin salirse («..», rutas absolutas) y que
/// no exista ya. Admite subcarpetas («src/nuevo.rs»).
pub(crate) fn new_path(dir: &Path, name: &str) -> Result<PathBuf, &'static str> {
    let rel = Path::new(name.trim());
    if name.trim().is_empty() {
        return Err("Escribe el nombre");
    }
    if !rel.components().all(|c| matches!(c, std::path::Component::Normal(_))) || name.contains([':', '*', '?', '"', '<', '>', '|']) {
        return Err("Ese nombre no vale: sin «..», sin unidad y sin : * ? \" < > |");
    }
    let p = dir.join(rel);
    if p.exists() { Err("Ya existe uno con ese nombre") } else { Ok(p) }
}

impl App {
    pub(crate) fn open(&mut self, path: PathBuf) {
        if self.docs.get(self.active).is_none_or(|d| d.path != path) {
            self.mark();
        }
        self.show(path);
    }

    /// Lleva a la pestaña del archivo (abriéndolo si hace falta) sin apuntarlo en el historial de Alt+←.
    pub(crate) fn show(&mut self, path: PathBuf) {
        self.settings_open = false; // abrir un archivo vuelve al editor
        if let Some(i) = self.docs.iter().position(|d| d.path == path) {
            self.active = i;
            return;
        }
        match disk::read(&path) {
            Ok((text, disk, Some(Warn::Binary))) if !self.muted("binario") => {
                (self.modal, self.modal_mute) = (Some(Modal::Binary(path, text, disk)), false);
            }
            Ok((text, disk, warn)) => {
                forja_config::remember(&mut self.settings.recent_files, &path);
                self.docs.push(Doc::new(path, &text, disk, warn));
                self.active = self.docs.len() - 1;
            }
            Err(e) => self.toasts.error(&format!("No se pudo abrir {}: {e}", path.display())),
        }
    }

    /// Pide el nombre de un archivo o carpeta nuevos. Se crea junto al archivo activo si está en la carpeta abierta;
    /// si no, en la carpeta abierta.
    pub(crate) fn new_item(&mut self, folder: bool) {
        let Some(root) = self.root.clone() else {
            return self.toasts.error("Abre antes una carpeta (Ctrl+Mayús+O) para crear archivos en ella.");
        };
        let here = self.docs.get(self.active).and_then(|d| d.path.parent()).filter(|p| p.starts_with(&root));
        self.new_in = here.map_or(root, Path::to_path_buf);
        self.palette = Some(Palette::new(Mode::New(folder), String::new()));
    }

    pub(crate) fn create(&mut self, path: PathBuf, folder: bool) {
        let made = if folder {
            fs::create_dir_all(&path)
        } else {
            fs::create_dir_all(path.parent().unwrap_or(&path)).and_then(|()| fs::File::create_new(&path).map(drop))
        };
        if let Err(e) = made {
            return self.toasts.error(format!("No se pudo crear {}: {e}", path.display()));
        }
        // Que se vea en el árbol: se releen las carpetas y se despliegan las que lo contienen.
        self.dirs.clear();
        let root = self.root.clone().unwrap_or_default();
        for a in path.ancestors().skip(1).take_while(|a| a.starts_with(&root) && *a != root) {
            self.expanded.insert(a.to_path_buf());
        }
        if folder {
            self.expanded.insert(path);
        } else {
            self.open(path);
        }
    }

    /// Cambia de pestaña apuntando de dónde se viene.
    pub(crate) fn activate(&mut self, i: usize) {
        if i != self.active {
            self.mark();
            self.active = i;
        }
    }

    /// Apunta dónde está el cursor antes de un salto, para volver con Alt+←.
    pub(crate) fn mark(&mut self) {
        let Some(d) = self.docs.get(self.active) else { return };
        let here = (d.path.clone(), d.cursor());
        if self.back.last() != Some(&here) {
            self.back.push(here);
        }
        // shortcut: las posiciones son caracteres y no siguen a las ediciones posteriores; si molesta, guardar línea y columna.
        if self.back.len() > 100 {
            self.back.remove(0);
        }
        self.fwd.clear();
    }

    /// Alt+← (`back`) o Alt+→: al sitio anterior o siguiente del historial.
    pub(crate) fn go(&mut self, back: bool) {
        let (from, to) = if back { (&mut self.back, &mut self.fwd) } else { (&mut self.fwd, &mut self.back) };
        let Some((path, pos)) = from.pop() else { return };
        if let Some(d) = self.docs.get(self.active) {
            to.push((d.path.clone(), d.cursor()));
        }
        self.show(path.clone());
        if let Some(d) = self.docs.get_mut(self.active).filter(|d| d.path == path) {
            d.goto = Some(pos.min(d.text.len()));
        }
    }

    pub(crate) fn save_active(&mut self) {
        if let Some(d) = self.docs.get_mut(self.active).filter(|d| !d.help) {
            match d.save() {
                Ok(()) => {
                    self.toasts.add(format!("Guardado {}", d.name()));
                    self.versions = None;
                }
                Err(e) => self.toasts.error(&format!("No se pudo guardar {}: {e}", d.path.display())),
            }
        }
        self.git_refresh();
    }

    /// Pregunta qué hacer con cambios sin guardar. `true` = se puede cerrar.
    pub(crate) fn confirm_discard(&mut self, i: usize) -> bool {
        let d = &mut self.docs[i];
        if !d.dirty {
            return true;
        }
        let answer = MessageDialog::new()
            .set_title("Forja")
            .set_description(format!("¿Guardar los cambios de {}?", d.name()))
            .set_buttons(MessageButtons::YesNoCancel)
            .show();
        match answer {
            MessageDialogResult::Yes => match d.save() {
                Ok(()) => true,
                Err(e) => {
                    self.toasts.error(&format!("No se pudo guardar {}: {e}", d.path.display()));
                    false
                }
            },
            MessageDialogResult::No => true,
            _ => false,
        }
    }

    /// Copia lo no guardado 2 s después de dejar de escribir (en otro hilo) y borra la copia de lo que ya no
    /// tiene cambios. En reposo no hace nada: solo pide otro frame mientras queda una copia pendiente.
    pub(crate) fn backups(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        for d in self.docs.iter_mut().filter(|d| !d.help) {
            let v = d.text.version;
            if !d.dirty {
                if d.backup.take().is_some() {
                    backup::drop_unsaved(&backup::root(), &d.path);
                }
                continue;
            }
            if d.backup == Some(v) {
                continue;
            }
            if d.seen.0 != v {
                d.seen = (v, now);
            }
            let wait = d.seen.1 + 2.0 - now;
            if wait > 0.0 {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
                continue;
            }
            d.backup = Some(v);
            let (path, rope) = (d.path.clone(), d.text.rope.clone());
            std::thread::spawn(move || {
                if let Err(e) = backup::save_unsaved(&backup::root(), &path, &rope.to_string()) {
                    eprintln!("No se pudo copiar lo no guardado de {}: {e}", path.display());
                }
            });
        }
    }

    /// Al cerrar la ventana: copia ya (sin esperar) lo no guardado. Si una copia falla, se pregunta como antes.
    pub(crate) fn hot_exit(&mut self) -> bool {
        let root = backup::root();
        for i in 0..self.docs.len() {
            let d = &mut self.docs[i];
            if !d.dirty || d.help || d.backup == Some(d.text.version) {
                continue;
            }
            match backup::save_unsaved(&root, &d.path, &d.text.rope.to_string()) {
                Ok(()) => d.backup = Some(d.text.version),
                Err(e) => {
                    self.toasts.error(&format!("No se pudo copiar lo no guardado de {}: {e}", d.path.display()));
                    if !self.confirm_discard(i) {
                        return false;
                    }
                }
            }
        }
        true
    }

    /// Al abrir: vuelve a poner en su pestaña lo que quedó sin guardar (al cerrar o tras un cierre de golpe).
    pub(crate) fn recover(&mut self) {
        let root = backup::root();
        let mut n = 0;
        for (path, text) in backup::unsaved(&root) {
            if path.is_file() {
                self.show(path.clone());
            } else {
                // Se borró fuera de Forja o nunca se guardó: la pestaña vuelve y al guardar se crea.
                self.docs.push(Doc::new(path.clone(), "", Disk::default(), None));
            }
            match self.docs.iter_mut().find(|d| d.path == path) {
                Some(d) if d.text.rope != text.as_str() => {
                    d.text.set_text(0, &text);
                    (d.dirty, d.changed, d.backup) = (true, true, Some(d.text.version));
                    n += 1;
                }
                // Igual que en disco (se guardó justo antes de morir) o no se pudo abrir: la copia sobra.
                _ => backup::drop_unsaved(&root, &path),
            }
        }
        if n > 0 {
            self.active = self.docs.len() - 1;
            self.toasts.add(format!("Recuperados {n} archivos con cambios sin guardar"));
        }
    }

    pub(crate) fn close(&mut self, i: usize) {
        if self.confirm_discard(i) {
            let d = self.docs.remove(i);
            if d.backup.is_some() {
                backup::drop_unsaved(&backup::root(), &d.path); // cerrada sin guardar: lo descartado no vuelve
            }
            self.split = self.split.and_then(|j| if j == i { None } else { Some(if j > i { j - 1 } else { j }) });
            if let Some(s) = self.lsp.get(&d.path) {
                s.close(&d.path);
            }
            if self.active >= i && self.active > 0 {
                self.active -= 1;
            }
        }
    }

    pub(crate) fn set_root(&mut self, dir: PathBuf) {
        forja_config::remember(&mut self.settings.recent_folders, &dir);
        self.dirs.clear();
        self.root = Some(dir);
        self.search.hits.clear();
        self.git_refresh();
    }

    pub(crate) fn open_folder_dialog(&mut self) {
        if let Some(dir) = FileDialog::new().pick_folder() {
            self.set_root(dir);
        }
    }

    /// Abre un archivo y pone el cursor en esa línea y columna (desde 0, columna en caracteres).
    pub(crate) fn open_at(&mut self, path: PathBuf, line: usize, col: usize) {
        self.mark();
        self.open(path.clone());
        if let Some(d) = self.docs.get_mut(self.active).filter(|d| d.path == path) {
            d.goto = Some(line_col(&d.text.rope, line, col));
        }
    }

    /// Vuelve a leer del disco los archivos abiertos sin cambios (tras un reemplazo, un pull o un cambio de rama).
    pub(crate) fn reload_clean(&mut self) {
        for d in self.docs.iter_mut().filter(|d| !d.dirty) {
            if let Ok((text, disk, _)) = disk::read(&d.path) {
                d.reload(&text, disk);
                d.mtime = mtime(&d.path);
            }
        }
        self.dirs.clear();
    }

    pub(crate) fn open_file_dialog(&mut self) {
        if let Some(f) = FileDialog::new().pick_file() {
            self.open(f);
        }
    }

    pub(crate) fn tree(&mut self, ui: &mut egui::Ui, dir: &Path, depth: usize, parent: Option<egui::Id>) {
        let entries = self.dirs.entry(dir.to_path_buf()).or_insert_with(|| read_dir_sorted(dir)).clone();
        let active = self.docs.get(self.active).map(|d| d.path.clone());
        for (path, is_dir) in entries {
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let open = is_dir && self.expanded.contains(&path);
            let r = ui.push_id(&path, |ui| parts::tree_row(ui, depth, &path, &name, active.as_ref() == Some(&path), is_dir.then_some(open))).inner;
            // Con teclado: ↑↓ (las mueve egui), → abre la carpeta, ← la cierra o sube a la carpeta de arriba.
            if r.has_focus() {
                let (left, right) = ui.input_mut(|i| (i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft), i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight)));
                if right && is_dir && !open {
                    self.expanded.insert(path.clone());
                } else if left && open {
                    self.expanded.remove(&path);
                } else if let (true, Some(p)) = (left, parent) {
                    ui.memory_mut(|m| m.request_focus(p));
                }
            }
            if r.clicked() {
                if !is_dir {
                    self.open(path.clone());
                } else if open {
                    self.expanded.remove(&path);
                } else {
                    self.expanded.insert(path.clone());
                }
            }
            if open {
                self.tree(ui, &path, depth + 1, Some(r.id));
            }
        }
    }

    pub(crate) fn project_dir(&self) -> Option<PathBuf> {
        self.root.clone().or_else(|| self.docs.get(self.active).map(|d| forja_lsp::project_root(&d.path, None)))
    }

    /// Sin pestañas: logo de fondo, abrir carpeta o archivo, lo reciente y los atajos principales dibujados como teclas.
    pub(crate) fn welcome(&mut self, ui: &mut egui::Ui) {
        let full = ui.max_rect();
        let logo = self.logo.get_or_insert_with(|| {
            let mut r = png::Decoder::new(std::io::Cursor::new(&include_bytes!("../assets/forja.png")[..])).read_info().expect("logo");
            let mut buf = vec![0; r.output_buffer_size().unwrap_or(0)];
            let info = r.next_frame(&mut buf).expect("logo");
            let img = egui::ColorImage::from_rgba_unmultiplied([info.width as usize, info.height as usize], &buf[..info.buffer_size()]);
            ui.ctx().load_texture("logo", img, egui::TextureOptions::LINEAR)
        });
        // El logo, grande y casi transparente, asoma por la derecha.
        let side = (full.height() * 0.7).min(full.width() * 0.5);
        let at = egui::Rect::from_center_size(egui::pos2(full.right() - side * 0.38, full.center().y), egui::vec2(side, side));
        let tint = egui::Color32::from_white_alpha(if ui.visuals().dark_mode { 14 } else { 22 });
        ui.painter_at(full).image(logo.id(), at, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), tint);

        let left = full.left() + (full.width() * 0.08).max(24.0);
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(egui::Rect::from_min_max(egui::pos2(left, full.top() + full.height() * 0.12), full.max)));
        ui.set_max_width(720.0);
        ui.label(egui::RichText::new("Forja").size(40.0).strong());
        ui.weak("Abre una carpeta para trabajar en un proyecto, o sigue con algo reciente.");
        ui.add_space(22.0);
        let mut open: Option<(PathBuf, bool)> = None;
        ui.columns(2, |c| {
            let ui = &mut c[0];
            ui.strong("Empezar");
            ui.add_space(4.0);
            if ui.add(egui::Button::new(format!("{}  Abrir carpeta…", ph::FOLDER_OPEN)).frame(false)).clicked() {
                self.open_folder_dialog();
            }
            if ui.add(egui::Button::new(format!("{}  Abrir archivo…", ph::FILE_PLUS)).frame(false)).clicked() {
                self.open_file_dialog();
            }
            if ui.add(egui::Button::new(format!("{}  Guía de Forja", ph::QUESTION)).frame(false)).clicked() {
                self.help(None);
            }
            for (title, list, dir) in [("Carpetas recientes", &self.settings.recent_folders, true), ("Archivos recientes", &self.settings.recent_files, false)] {
                ui.add_space(16.0);
                ui.strong(title);
                ui.add_space(4.0);
                let mut any = false;
                for p in list.iter().filter(|p| if dir { p.is_dir() } else { p.is_file() }).take(6) {
                    any = true;
                    let name = p.file_name().unwrap_or_default().to_string_lossy();
                    let icon = if dir { ph::FOLDER_SIMPLE } else { ph::FILE };
                    ui.horizontal(|ui| {
                        if ui.add(egui::Button::new(format!("{icon}  {name}")).frame(false)).on_hover_text(p.display().to_string()).clicked() {
                            open = Some((p.clone(), dir));
                        }
                        let parent = p.parent().map(|q| q.display().to_string()).unwrap_or_default();
                        ui.add(egui::Label::new(egui::RichText::new(parent).weak().small()).truncate());
                    });
                }
                if !any {
                    ui.weak("Nada todavía.");
                }
            }

            let ui = &mut c[1];
            ui.strong("Atajos");
            ui.add_space(6.0);
            let keys = [
                ("Ctrl+Mayús+P", "Todas las órdenes"),
                ("Ctrl+P", "Ir a un archivo"),
                ("Ctrl+Mayús+F", "Buscar en el proyecto"),
                ("Ctrl+Mayús+O", "Abrir carpeta"),
                ("Ctrl+L", "Chat"),
                ("Ctrl+J", "Terminal"),
                ("Ctrl+,", "Apariencia"),
                ("F1", "Guía"),
            ];
            egui::Grid::new("atajos").num_columns(2).spacing([14.0, 10.0]).show(ui, |ui| {
                for (k, what) in keys {
                    ui.horizontal(|ui| parts::keycap(ui, k));
                    ui.label(what);
                    ui.end_row();
                }
            });
        });
        match open {
            Some((p, true)) => self.set_root(p),
            Some((p, false)) => self.open(p),
            None => {}
        }
    }

    /// Recarga los archivos abiertos que han cambiado fuera de Forja. Si además tienen cambios sin
    /// guardar aquí, no los toca y avisa encima del editor.
    pub(crate) fn check_disk(&mut self) {
        for d in &mut self.docs {
            let now = mtime(&d.path);
            if now.is_none() || now == d.mtime {
                continue;
            }
            if d.dirty {
                d.conflict = true;
                continue;
            }
            if let Ok((text, disk, _)) = disk::read(&d.path) {
                if d.reload(&text, disk) {
                    self.toasts.add(format!("{} cambió en disco: recargado", d.name()));
                }
            }
            d.mtime = now;
        }
    }
}
