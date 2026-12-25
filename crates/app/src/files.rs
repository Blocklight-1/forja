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
        if image_view::is_image(&path) || pdf_view::is_pdf(&path) {
            let mut d = Doc::new(path.clone(), "", Disk::default(), None);
            if pdf_view::is_pdf(&path) {
                d.pdf = Some(pdf_view::PdfView::open(&path, self.lsp.wake.clone()));
            } else {
                d.image = Some(image_view::ImageView::open(&path, self.lsp.wake.clone()));
            }
            forja_config::remember(&mut self.settings.recent_files, &path);
            self.docs.push(d);
            self.active = self.docs.len() - 1;
            return;
        }
        // Un .log enorme: solo su final, para seguirlo sin llenar la memoria.
        if doc::is_log(&path) && doc::file_len(&path) > doc::TAIL {
            match doc::read_tail(&path, doc::TAIL) {
                Ok((text, len)) => {
                    let mut d = Doc::new(path.clone(), &text, Disk::default(), None);
                    d.follow = Some(doc::Follow { on: true, len, partial: true });
                    forja_config::remember(&mut self.settings.recent_files, &path);
                    self.docs.push(d);
                    self.active = self.docs.len() - 1;
                    self.toasts.add(format!("{} ocupa {} MB: se ve solo el final ({} MB), en solo lectura", path.display(), len >> 20, doc::TAIL >> 20));
                }
                Err(e) => self.toasts.error(&format!("No se pudo abrir {}: {e}", path.display())),
            }
            return;
        }
        // Binario (mirando solo el principio, para no leer entero uno enorme): al visor hexadecimal.
        if hex_view::looks_binary(&path) {
            return self.open_hex(path);
        }
        match disk::read(&path) {
            Ok((_, _, Some(Warn::Binary))) => self.open_hex(path),
            Ok((text, disk, warn)) => {
                // Un .svg se ve en el visor web y su código en la pestaña.
                if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg")) {
                    self.open_web(path.display().to_string());
                }
                forja_config::remember(&mut self.settings.recent_files, &path);
                self.docs.push(Doc::new(path, &text, disk, warn));
                self.active = self.docs.len() - 1;
            }
            Err(e) => self.toasts.error(&format!("No se pudo abrir {}: {e}", path.display())),
        }
    }

    fn open_hex(&mut self, path: PathBuf) {
        let mut d = Doc::new(path.clone(), "", Disk::default(), None);
        d.hex = Some(hex_view::HexView::open(&path, self.lsp.wake.clone()));
        forja_config::remember(&mut self.settings.recent_files, &path);
        self.docs.push(d);
        self.active = self.docs.len() - 1;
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
                    if let Some(w) = &self.web {
                        w.reload();
                    }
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
            // Guardar automáticamente: 1 s después de dejar de escribir (lo mide `seen`, como la copia).
            if self.settings.autosave && d.dirty && d.readonly.is_none() {
                if d.seen.0 != v {
                    d.seen = (v, now);
                }
                let wait = d.seen.1 + 1.0 - now;
                if wait > 0.0 {
                    ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
                } else if let Err(e) = d.save() {
                    self.toasts.error(format!("No se pudo guardar {}: {e}", d.path.display()));
                    self.settings.autosave = false; // que no lo reintente en cada frame
                } else {
                    self.versions = None;
                    if let Some(w) = &self.web {
                        w.reload();
                    }
                }
            }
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
            if !d.help {
                self.closed.push(d.path.clone());
                if self.closed.len() > 20 {
                    self.closed.remove(0); // solo las últimas: si no, crece sin fin
                }
            }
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

    /// Las pestañas de ahora, con su cursor, para guardarlas.
    pub(crate) fn snapshot(&self) -> forja_config::Session {
        let docs: Vec<&Doc> = self.docs.iter().filter(|d| !d.help).collect();
        let active = self.docs.get(self.active).and_then(|a| docs.iter().position(|d| d.path == a.path)).unwrap_or(0);
        forja_config::Session {
            root: self.root.clone(),
            files: docs.iter().map(|d| d.path.clone()).collect(),
            active,
            cursors: docs.iter().map(|d| d.text.primary(0).head).collect(),
        }
    }

    /// Reabre las pestañas guardadas (las que aún existen), cada una con su cursor.
    pub(crate) fn restore(&mut self, s: &forja_config::Session) {
        for (i, f) in s.files.iter().enumerate().filter(|(_, f)| f.is_file()) {
            self.show(f.clone());
            if let (Some(&c), Some(d)) = (s.cursors.get(i), self.docs.iter_mut().find(|d| d.path == *f)) {
                d.goto = Some(c.min(d.text.len()));
            }
        }
        let want = s.files.get(s.active);
        self.active = self.docs.iter().position(|d| Some(&d.path) == want).unwrap_or(self.docs.len().saturating_sub(1));
    }

    /// Abre una carpeta. Al cambiar de una a otra, la de antes guarda sus pestañas y se cierran las que no tienen
    /// cambios (las que sí, se quedan: no se pierde nada); luego vuelven las que tenía la nueva.
    pub(crate) fn set_root(&mut self, dir: PathBuf) {
        let switching = self.root.as_ref() != Some(&dir);
        if let Some(old) = self.root.clone().filter(|_| switching) {
            let s = self.snapshot();
            self.settings.projects.insert(old, s);
            for i in (0..self.docs.len()).rev() {
                if !self.docs[i].dirty && !self.docs[i].help {
                    self.close(i);
                }
            }
        }
        forja_config::remember(&mut self.settings.recent_folders, &dir);
        self.dirs.clear();
        self.root = Some(dir.clone());
        self.search.hits.clear();
        self.todos = None;
        self.git_refresh();
        if let Some(s) = self.settings.projects.get(&dir).cloned().filter(|_| switching) {
            self.restore(&s);
        }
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

    /// Abre una dirección o archivo en el visor web (lo crea si no estaba).
    pub(crate) fn open_web(&mut self, url: String) {
        match &mut self.web {
            Some(w) => w.go(&url),
            None => self.web_req = Some(url),
        }
    }

    /// Ctrl+Mayús+T: vuelve a abrir la última pestaña cerrada.
    pub(crate) fn reopen(&mut self) {
        while let Some(p) = self.closed.pop() {
            if p.is_file() {
                return self.open(p);
            }
        }
    }

    /// Renombra o mueve un archivo o carpeta; las pestañas abiertas de dentro pasan a la ruta nueva.
    pub(crate) fn move_path(&mut self, from: &Path, to: &Path) {
        if let Err(e) = fs::create_dir_all(to.parent().unwrap_or(to)).and_then(|()| fs::rename(from, to)) {
            return self.toasts.error(format!("No se pudo renombrar {}: {e}", from.display()));
        }
        for d in self.docs.iter_mut().filter(|d| d.path.starts_with(from)) {
            if let Some(s) = self.lsp.get(&d.path) {
                s.close(&d.path);
            }
            d.path = to.join(d.path.strip_prefix(from).unwrap_or(Path::new("")));
            d.changed = true;
        }
        self.dirs.clear();
        self.toasts.add(format!("Renombrado a {}", to.file_name().unwrap_or_default().to_string_lossy()));
    }

    /// Manda un archivo o carpeta a la Papelera, después de preguntar. Sus pestañas sin cambios se cierran.
    pub(crate) fn trash(&mut self, path: &Path) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let ok = MessageDialog::new().set_title("Forja").set_description(format!("¿Mandar {name} a la Papelera?")).set_buttons(MessageButtons::YesNo).show();
        if ok != MessageDialogResult::Yes {
            return;
        }
        if let Err(e) = to_trash(path) {
            return self.toasts.error(format!("No se pudo mandar {name} a la Papelera: {e}"));
        }
        while let Some(i) = self.docs.iter().position(|d| d.path.starts_with(path) && !d.dirty) {
            self.close(i);
        }
        self.dirs.clear();
        self.toasts.add(format!("{name} está en la Papelera"));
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
            // Clic derecho: lo que se puede hacer con ese archivo o carpeta.
            r.context_menu(|ui| {
                let here = if is_dir { path.clone() } else { path.parent().map(Path::to_path_buf).unwrap_or_default() };
                if item(ui, ph::FILE_PLUS, "Nuevo archivo aquí…", "") {
                    self.new_in = here.clone();
                    self.palette = Some(Palette::new(Mode::New(false), String::new()));
                }
                if item(ui, ph::FOLDER_PLUS, "Nueva carpeta aquí…", "") {
                    self.new_in = here;
                    self.palette = Some(Palette::new(Mode::New(true), String::new()));
                }
                ui.separator();
                if item(ui, ph::PENCIL_SIMPLE, "Renombrar…", "") {
                    self.new_in = path.clone();
                    self.palette = Some(Palette::new(Mode::Move, name.clone()));
                }
                if item(ui, ph::TRASH, "Mandar a la Papelera", "") {
                    self.trash(&path);
                }
                ui.separator();
                if item(ui, ph::COPY, "Copiar la ruta", "") {
                    ui.ctx().copy_text(path.display().to_string());
                }
                if let Some(rel) = self.root.as_ref().and_then(|r| path.strip_prefix(r).ok()) {
                    if item(ui, ph::COPY_SIMPLE, "Copiar la ruta relativa", "") {
                        ui.ctx().copy_text(rel.display().to_string());
                    }
                }
                if web_page(&path) && item(ui, ph::GLOBE, "Abrir en el visor web", "") {
                    self.open_web(path.display().to_string());
                }
                if item(ui, ph::FOLDER_OPEN, "Mostrar en la carpeta", "") {
                    reveal(&path);
                }
            });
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

    /// Registros que se siguen: cada medio segundo, lo añadido al final. Solo pide frames mientras se sigue alguno.
    pub(crate) fn follow_logs(&mut self, ctx: &egui::Context) {
        if !self.docs.iter().any(|d| d.follow.as_ref().is_some_and(|f| f.on)) {
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(500));
        let now = ctx.input(|i| i.time);
        if now - self.follow_at < 0.5 {
            return;
        }
        self.follow_at = now;
        for d in &mut self.docs {
            let Some(f) = d.follow.as_mut().filter(|f| f.on) else { continue };
            match doc::read_new(&d.path, f.len) {
                Ok(Some((text, len))) => {
                    // shortcut: lo añadido entra en el deshacer; si un registro muy hablador lo hace pesar, añadir sin historial.
                    let end = d.text.len();
                    d.text.replace(0, vec![(end, end, text)]);
                    f.len = len;
                    d.reveal = Some((d.text.len(), d.text.len()));
                    (d.changed, d.mtime) = (true, mtime(&d.path));
                }
                Ok(None) => {}
                // Se vació o rotó: se vuelve a leer desde el principio (o su final, si es enorme).
                Err(_) => {
                    let Ok((text, len)) = doc::read_tail(&d.path, doc::TAIL) else { continue };
                    d.text.set_text(0, &text);
                    (f.len, f.partial) = (len, f.partial || len > doc::TAIL);
                    d.reveal = Some((d.text.len(), d.text.len()));
                    d.changed = true;
                }
            }
        }
    }

    /// Recarga los archivos abiertos que han cambiado fuera de Forja. Si además tienen cambios sin
    /// guardar aquí, no los toca y avisa encima del editor.
    pub(crate) fn check_disk(&mut self) {
        for d in &mut self.docs {
            let now = mtime(&d.path);
            if now.is_none() || now == d.mtime || d.follow.as_ref().is_some_and(|f| f.on || f.partial) {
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

/// Se puede ver en el visor web: .html, .htm y .svg.
pub(crate) fn web_page(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| ["html", "htm", "svg"].iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// Papelera de Windows: la misma que usa el Explorador, así que se puede recuperar desde allí.
#[cfg(windows)]
fn to_trash(p: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, SHFILEOPSTRUCTW, SHFileOperationW};
    let from: Vec<u16> = p.as_os_str().encode_wide().chain([0, 0]).collect();
    let mut op: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    op.wFunc = FO_DELETE;
    op.pFrom = from.as_ptr();
    op.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT) as _;
    match unsafe { SHFileOperationW(&mut op) } {
        0 if op.fAnyOperationsAborted == 0 => Ok(()),
        0 => Err(io::Error::other("cancelado")),
        e => Err(io::Error::other(format!("Windows devolvió el código {e:#x}"))),
    }
}

/// En Linux, la papelera del escritorio con `gio trash` (GNOME, y casi todos los demás lo traen).
#[cfg(not(windows))]
fn to_trash(p: &Path) -> io::Result<()> {
    let out = std::process::Command::new("gio").arg("trash").arg(p).output()?;
    if out.status.success() { Ok(()) } else { Err(io::Error::other(String::from_utf8_lossy(&out.stderr).trim().to_owned())) }
}

/// Abre el gestor de archivos con `path` a la vista: marcado en Windows; en Linux, su carpeta.
fn reveal(path: &Path) {
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer").arg(format!("/select,{}", path.display())).spawn();
    #[cfg(not(windows))]
    let _ = std::process::Command::new("xdg-open").arg(path.parent().unwrap_or(path)).spawn();
}
