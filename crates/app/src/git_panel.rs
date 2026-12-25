//! Panel de git, historial y ventana de diferencias.

use super::*;

const READING: &str = "Leyendo el estado de git";
const LOADING: &str = "Leyendo el historial de git";

impl App {
    /// Lee el estado de git en otro hilo (si no se está leyendo ya); lo aplica `git_poll`.
    pub(crate) fn git_refresh(&mut self) {
        let Some(root) = self.root.clone() else { return };
        if self.git_jobs.iter().any(|j| j.title == READING) {
            return;
        }
        self.git_bg(READING, move || {
            let st = git::status(&root);
            let branches = if st.is_ok() { git::branches(&root) } else { vec![] };
            GitOut::Refresh(st, branches)
        });
    }

    pub(crate) fn git_bg(&mut self, title: &str, work: impl FnOnce() -> GitOut + Send + 'static) {
        self.git_jobs.push(job::Job::spawn(title, self.lsp.wake.clone(), move |_| work()));
    }

    /// Aplica lo que haya acabado de git. Lo cancelado se descarta: git no se puede parar a medias.
    pub(crate) fn git_poll(&mut self) {
        let mut done = vec![];
        self.git_jobs.retain(|j| match j.take() {
            Some(out) => {
                if !j.cancelled() {
                    done.push(out);
                }
                false
            }
            None => true,
        });
        for out in done {
            match out {
                GitOut::Refresh(st, branches) => {
                    if let Ok(s) = &st {
                        let present: HashSet<_> = s.files.iter().map(|(_, p)| p.clone()).collect();
                        self.git.checked.retain(|p| present.contains(p));
                        self.git.branches = branches;
                    }
                    self.git.status = Some(st);
                }
                GitOut::Note(note, committed) => {
                    if committed {
                        self.toasts.add(format!("Commit hecho ({} archivos)", self.git.checked.len()));
                        self.git.msg.clear();
                        self.git.checked.clear();
                    }
                    self.git.note = note;
                    self.git_refresh();
                    self.reload_clean();
                }
                GitOut::Diff(title, text) => self.git.diff = Some((title, text)),
                GitOut::Log(path, log) => self.history = Some((path, log)),
            }
        }
    }

    /// Progreso de lo que git tiene entre manos, con su botón de cancelar.
    fn git_jobs_ui(&mut self, ui: &mut egui::Ui) {
        for j in &self.git_jobs {
            if j.ui(ui) {
                j.cancel();
            }
        }
    }

    pub(crate) fn git_panel(&mut self, ui: &mut egui::Ui) {
        let Some(root) = self.root.clone() else {
            ui.weak("Abre una carpeta para usar git.");
            return;
        };
        if self.git.status.is_none() {
            self.git_refresh();
        }
        self.git_jobs_ui(ui);
        let mut refresh = false;
        let mut run = None;
        // Órdenes que cambian el repositorio: van a otro hilo después de dibujar.
        let mut bg: Vec<(String, Box<dyn FnOnce() -> GitOut + Send>)> = vec![];
        let g = &mut self.git;
        let Some(status) = g.status.as_ref() else { return };
        match status {
            Err(e) => {
                if e.contains("not a git repository") {
                    ui.label("Esta carpeta no es un repositorio git.");
                    if ui.button("Crear repositorio (git init)").clicked() {
                        let r = root.clone();
                        bg.push(("git init".into(), Box::new(move || GitOut::Note(git::git(&r, &["init"]).unwrap_or_else(|e| e), false))));
                    }
                } else {
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
            }
            Ok(st) => {
                ui.horizontal(|ui| {
                    ui.label("Rama");
                    let current = st.branch.split(' ').next().unwrap_or("").to_owned();
                    let mut pick = current.clone();
                    egui::ComboBox::from_id_salt("rama").selected_text(&st.branch).show_ui(ui, |ui| {
                        for b in &g.branches {
                            ui.selectable_value(&mut pick, b.clone(), b);
                        }
                    });
                    if pick != current {
                        let r = root.clone();
                        bg.push((format!("Cambiando a {pick}"), Box::new(move || GitOut::Note(git::git(&r, &["switch", &pick]).map(|_| format!("Ahora en {pick}")).unwrap_or_else(|e| e), false))));
                    }
                });
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut g.new_branch).hint_text("Nueva rama").desired_width(140.0));
                    let name = g.new_branch.trim().to_owned();
                    if ui.add_enabled(!name.is_empty(), egui::Button::new("Crear")).clicked() {
                        let r = root.clone();
                        bg.push((format!("Creando la rama {name}"), Box::new(move || GitOut::Note(git::git(&r, &["switch", "-c", &name]).map(|_| format!("Rama {name} creada")).unwrap_or_else(|e| e), false))));
                        g.new_branch.clear();
                    }
                });
                ui.horizontal(|ui| {
                    if ui.button(format!("{} Pull", ph::ARROW_DOWN)).clicked() { run = Some(Cmd::Pull) }
                    if ui.button(format!("{} Push", ph::ARROW_UP)).clicked() { run = Some(Cmd::Push) }
                    if parts::icon_button(ui, ph::ARROWS_CLOCKWISE, "Volver a leer el estado").clicked() { refresh = true }
                });
                if !g.note.is_empty() {
                    ui.weak(&g.note);
                }
                ui.separator();
                if st.files.is_empty() {
                    ui.weak("Sin cambios.");
                } else {
                    ui.horizontal(|ui| {
                        ui.strong(format!("Cambios ({})", st.files.len()));
                        if ui.small_button("Marcar todos").clicked() {
                            g.checked = st.files.iter().map(|(_, p)| p.clone()).collect();
                        }
                    });
                    egui::ScrollArea::vertical().id_salt("cambios").max_height(ui.available_height() - 140.0).show(ui, |ui| {
                        for (xy, path) in &st.files {
                            ui.horizontal(|ui| {
                                let mut on = g.checked.contains(path);
                                if ui.checkbox(&mut on, "").changed() {
                                    if on { g.checked.insert(path.clone()) } else { g.checked.remove(path) };
                                }
                                let label = egui::Label::new(format!("{xy}  {path}  {}", ph::GIT_DIFF)).sense(egui::Sense::click());
                                if ui.add(label).on_hover_text("Ver los cambios").clicked() {
                                    let (r, xy, path) = (root.clone(), xy.clone(), path.clone());
                                    bg.push(("Leyendo los cambios".into(), Box::new(move || GitOut::Diff(path.clone(), git::diff(&r, &xy, &path)))));
                                }
                            });
                        }
                    });
                    ui.add(egui::TextEdit::multiline(&mut g.msg).hint_text("Mensaje del commit").desired_rows(2).desired_width(f32::INFINITY));
                    let n = g.checked.len();
                    if ui.add_enabled(n > 0 && !g.msg.trim().is_empty(), egui::Button::new(format!("{} Commit ({n} archivos)", ph::GIT_COMMIT))).clicked() {
                        let (r, files, msg) = (root.clone(), g.checked.iter().cloned().collect::<Vec<_>>(), g.msg.trim().to_owned());
                        bg.push(("Haciendo el commit".into(), Box::new(move || match git::commit(&r, &files, &msg) {
                            Ok(out) => GitOut::Note(out.lines().next().unwrap_or("Commit hecho").to_owned(), true),
                            Err(e) => GitOut::Note(e, false),
                        })));
                    }
                }
            }
        }
        for (title, work) in bg {
            self.git_bg(&title, work);
        }
        if refresh {
            self.git_refresh();
            self.reload_clean();
        }
        if let Some(c) = run {
            self.exec(c);
        }
    }

    /// Commits de git que tocaron el archivo activo; uno con un clic muestra lo que cambió en él.
    pub(crate) fn history_panel(&mut self, ui: &mut egui::Ui) {
        let Some(path) = self.docs.get(self.active).filter(|d| !d.help).map(|d| d.path.clone()) else {
            ui.weak("Abre un archivo para ver su historial.");
            return;
        };
        let root = self.root.clone().unwrap_or_else(|| path.parent().map(Path::to_path_buf).unwrap_or_default());
        // shortcut: git log va en el hilo de la interfaz, como el resto de git; si tarda en repositorios enormes, a un hilo.
        if self.history.as_ref().is_none_or(|h| h.0 != path) {
            let (r, p) = (root.clone(), path.clone());
            self.history = Some((path.clone(), Err(LOADING.into())));
            self.git_bg(LOADING, move || GitOut::Log(p.clone(), git::log(&r, &p)));
        }
        self.git_jobs_ui(ui);
        if self.versions.as_ref().is_none_or(|v| v.0 != path) {
            self.versions = Some((path.clone(), backup::versions(&backup::root(), &path)));
        }
        let (mut show, mut local, mut restore) = (None, None, None);
        egui::ScrollArea::vertical().id_salt("historial").auto_shrink(false).show(ui, |ui| {
            ui.label(egui::RichText::new("Guardado en Forja").strong());
            let versions = &self.versions.as_ref().unwrap().1;
            if versions.is_empty() {
                ui.weak("Cada vez que guardas, Forja apunta una versión aquí (30 días).");
            }
            for (ms, file) in versions {
                ui.horizontal(|ui| {
                    if ui.add(egui::Button::selectable(false, backup::when(*ms))).on_hover_text("Ver qué cambia desde esta versión hasta lo que tienes ahora").clicked() {
                        local = Some((*ms, file.clone()));
                    }
                    if parts::icon_button(ui, ph::ARROW_COUNTER_CLOCKWISE, "Volver a esta versión (Ctrl+Z lo deshace)").clicked() {
                        restore = Some(file.clone());
                    }
                });
            }
            ui.add_space(8.0);
            ui.label(egui::RichText::new("Commits de git").strong());
            match &self.history.as_ref().unwrap().1 {
                Err(e) if e == LOADING => {}
                Err(e) if e.contains("not a git repository") => {
                    ui.weak("Este archivo no está en un repositorio git.");
                }
                Err(e) => {
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
                Ok(list) if list.is_empty() => {
                    ui.weak("Ningún commit ha tocado este archivo todavía.");
                }
                Ok(list) => {
                    for c in list {
                        let r = ui.add(egui::Button::selectable(false, egui::RichText::new(&c.subject).strong()).wrap()).on_hover_text("Ver lo que cambió en este commit");
                        ui.weak(format!("{}  {}  {}", c.date, c.author, c.hash));
                        ui.add_space(4.0);
                        if r.clicked() {
                            show = Some(c.hash.clone());
                        }
                    }
                }
            }
        });
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let now = self.docs.iter().find(|d| d.path == path).map(|d| d.text.rope.to_string()).unwrap_or_default();
        if let Some((ms, file)) = local {
            let old = fs::read_to_string(&file).unwrap_or_default();
            let diff = forja_agent::diff(&name, &old, &now);
            let diff = if diff.lines().count() <= 2 { "Sin diferencias con lo que tienes ahora.".to_owned() } else { diff };
            self.git.diff = Some((format!("{name}: del {} a ahora", backup::when(ms)), diff));
        }
        if let Some(text) = restore.and_then(|f| fs::read_to_string(f).ok()) {
            if let Some(d) = self.docs.iter_mut().find(|d| d.path == path) {
                d.text.set_text(0, &text);
                (d.dirty, d.changed) = (true, true);
                self.toasts.add(format!("{name}: vuelto a la versión elegida (sin guardar)"));
            }
        }
        if let Some(hash) = show {
            let (r, p) = (root.clone(), path.clone());
            self.git_bg("Leyendo el commit", move || GitOut::Diff(format!("{name} en {hash}"), git::show(&r, &hash, &p)));
        }
    }

    pub(crate) fn diff_window(&mut self, ctx: &egui::Context) {
        let Some((path, text)) = &self.git.diff else { return };
        let mut open = true;
        let (add, del) = (egui::Color32::from_rgb(70, 150, 80), egui::Color32::from_rgb(200, 80, 70));
        egui::Window::new(format!("Cambios: {path}")).open(&mut open).default_size([720.0, 480.0]).pivot(egui::Align2::CENTER_CENTER).default_pos(ctx.content_rect().center()).show(ctx, |ui| {
            egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
                for line in text.lines() {
                    let t = egui::RichText::new(line).monospace();
                    let t = match line.as_bytes().first() {
                        Some(b'+') if !line.starts_with("+++") => t.color(add),
                        Some(b'-') if !line.starts_with("---") => t.color(del),
                        Some(b'@') => t.weak(),
                        _ => t,
                    };
                    ui.add(egui::Label::new(t).wrap_mode(egui::TextWrapMode::Extend));
                }
            });
        });
        if !open {
            self.git.diff = None;
        }
    }
}
