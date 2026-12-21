//! Panel de git, historial y ventana de diferencias.

use super::*;

impl App {
    pub(crate) fn git_refresh(&mut self) {
        let Some(root) = &self.root else { return };
        let st = git::status(root);
        if let Ok(s) = &st {
            let present: HashSet<_> = s.files.iter().map(|(_, p)| p.clone()).collect();
            self.git.checked.retain(|p| present.contains(p));
            self.git.branches = git::branches(root);
        }
        self.git.status = Some(st);
    }

    pub(crate) fn git_panel(&mut self, ui: &mut egui::Ui) {
        let Some(root) = self.root.clone() else {
            ui.weak("Abre una carpeta para usar git.");
            return;
        };
        if self.git.status.is_none() {
            self.git_refresh();
        }
        let mut refresh = false;
        let mut run = None;
        let g = &mut self.git;
        match g.status.as_ref().unwrap() {
            Err(e) => {
                if e.contains("not a git repository") {
                    ui.label("Esta carpeta no es un repositorio git.");
                    if ui.button("Crear repositorio (git init)").clicked() {
                        g.note = git::git(&root, &["init"]).unwrap_or_else(|e| e);
                        refresh = true;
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
                        g.note = git::git(&root, &["switch", &pick]).map(|_| format!("Ahora en {pick}")).unwrap_or_else(|e| e);
                        refresh = true;
                    }
                });
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut g.new_branch).hint_text("Nueva rama").desired_width(140.0));
                    let name = g.new_branch.trim().to_owned();
                    if ui.add_enabled(!name.is_empty(), egui::Button::new("Crear")).clicked() {
                        g.note = git::git(&root, &["switch", "-c", &name]).map(|_| format!("Rama {name} creada")).unwrap_or_else(|e| e);
                        g.new_branch.clear();
                        refresh = true;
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
                                    g.diff = Some((path.clone(), git::diff(&root, xy, path)));
                                }
                            });
                        }
                    });
                    ui.add(egui::TextEdit::multiline(&mut g.msg).hint_text("Mensaje del commit").desired_rows(2).desired_width(f32::INFINITY));
                    let n = g.checked.len();
                    if ui.add_enabled(n > 0 && !g.msg.trim().is_empty(), egui::Button::new(format!("{} Commit ({n} archivos)", ph::GIT_COMMIT))).clicked() {
                        let files: Vec<_> = g.checked.iter().cloned().collect();
                        match git::commit(&root, &files, g.msg.trim()) {
                            Ok(out) => {
                                g.note = out.lines().next().unwrap_or("Commit hecho").to_owned();
                                self.toasts.add(format!("Commit hecho ({n} archivos)"));
                                g.msg.clear();
                                g.checked.clear();
                            }
                            Err(e) => g.note = e,
                        }
                        refresh = true;
                    }
                }
            }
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
            self.history = Some((path.clone(), git::log(&root, &path)));
        }
        let mut show = None;
        match &self.history.as_ref().unwrap().1 {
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
                egui::ScrollArea::vertical().id_salt("historial").auto_shrink(false).show(ui, |ui| {
                    for c in list {
                        let r = ui.add(egui::Button::selectable(false, egui::RichText::new(&c.subject).strong()).wrap()).on_hover_text("Ver lo que cambió en este commit");
                        ui.weak(format!("{}  {}  {}", c.date, c.author, c.hash));
                        ui.add_space(4.0);
                        if r.clicked() {
                            show = Some(c.hash.clone());
                        }
                    }
                });
            }
        }
        if let Some(hash) = show {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            self.git.diff = Some((format!("{name} en {hash}"), git::show(&root, &hash, &path)));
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
