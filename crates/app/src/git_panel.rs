//! Panel de git, historial y ventana de diferencias.

use super::*;

const READING: &str = "Leyendo el estado de git";
const LOADING: &str = "Leyendo el historial de git";
const WRITING: &str = "Escribiendo el mensaje del commit";
/// Lo que se manda como mucho al escribir el mensaje del commit (unos 10 000 tokens).
const MAX_DIFF: usize = 40_000;

/// Recorta `s` a `max` bytes (sin partir un carácter); `true` si recortó.
fn cut_diff(s: &str, max: usize) -> (String, bool) {
    if s.len() <= max {
        return (s.to_owned(), false);
    }
    let end = (0..=max).rev().find(|&i| s.is_char_boundary(i)).unwrap_or(0);
    (format!("{}\n[… recortado]", &s[..end]), true)
}

/// Pide el mensaje del commit al modelo del chat, en una conversación aparte, sin herramientas que escriban.
fn write_message(provider: &forja_config::Provider, model: &str, effort: forja_agent::Effort, root: &Path, diffs: &str, past: &str, wake: forja_agent::Wake) -> Result<String, String> {
    use forja_agent::Event;
    let key = forja_agent::key::load(&provider.name);
    let agent = forja_agent::Agent::start(provider, key, root.to_path_buf(), forja_config::Permission::Plan, vec![], wake)?;
    agent.set_locked(true);
    let prompt = format!(
        "Escribe el mensaje de commit para estas diferencias. Una primera línea de 72 caracteres como mucho que diga qué \
         cambia y, si hace falta, una línea en blanco y unas pocas líneas más. En el idioma y el estilo de los últimos \
         mensajes del repositorio:\n{past}\nResponde solo con el mensaje, sin comillas ni explicaciones, y sin usar \
         herramientas.\n\n{diffs}"
    );
    agent.send(prompt, model, effort);
    let mut text = String::new();
    while let Ok(e) = agent.rx.recv() {
        match e {
            Event::Text(t) => text.push_str(&t),
            Event::Ask { reply, .. } => drop(reply.send(false)),
            Event::Run { reply, .. } => drop(reply.send(String::new())),
            Event::Done(_) => break,
            Event::Error(e) => return Err(e),
            _ => {}
        }
    }
    Ok(text.trim().trim_matches('`').trim().to_owned())
}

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
                    // Puede haber cambiado el último commit (commit, otra rama): las marcas del margen se rehacen.
                    for d in &mut self.docs {
                        (d.git_base, d.git_marks.0, d.blame) = (None, u64::MAX, None);
                    }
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
                GitOut::Message(Ok(msg), cut) => {
                    self.git.msg = msg;
                    if cut {
                        self.toasts.add("Las diferencias eran muy grandes: la IA solo vio el principio. Revisa el mensaje");
                    }
                }
                GitOut::Message(Err(e), _) => self.toasts.error(format!("No se pudo escribir el mensaje: {e}")),
                GitOut::Hub(o) => self.hub_done(o),
            }
        }
    }

    /// Marcas del margen del archivo activo (medio segundo después de escribir) y su git blame, en otro hilo.
    pub(crate) fn git_lines(&mut self, ctx: &egui::Context) {
        if let Some((path, v, base, marks)) = self.marks_job.as_ref().and_then(|j| j.take()) {
            self.marks_job = None;
            if let Some(d) = self.docs.iter_mut().find(|d| d.path == path) {
                (d.git_base, d.git_marks) = (Some(base), (v, marks));
            }
        }
        if let Some((path, key, b)) = self.blame_job.as_ref().and_then(|j| j.take()) {
            self.blame_job = None;
            if let Some(d) = self.docs.iter_mut().find(|d| d.path == path).filter(|_| self.settings.blame) {
                d.blame = Some((key, b));
            }
        }
        let Some(root) = self.root.clone() else { return };
        let Some(d) = self.docs.get(self.active).filter(|d| !d.help && d.image.is_none() && d.pdf.is_none()) else { return };
        let (path, version, now) = (d.path.clone(), d.text.version, ctx.input(|i| i.time));
        if d.git_marks.0 != version && self.marks_job.is_none() && d.git_base != Some(None) {
            if self.marks_wait.0 != version {
                self.marks_wait = (version, now);
            }
            if now - self.marks_wait.1 >= 0.5 {
                let (base, rope, wake) = (d.git_base.clone(), d.text.rope.clone(), self.lsp.wake.clone());
                self.marks_job = Some(job::Job::spawn("marcas", wake, move |_| {
                    let base = base.unwrap_or_else(|| git::head_text(&root, &path));
                    let marks = base.as_ref().map(|b| git::line_marks(b, &rope.to_string())).unwrap_or_default();
                    (path, version, base, marks)
                }));
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(510));
            }
            return;
        }
        if self.settings.blame && !d.dirty && self.blame_job.is_none() && d.blame.as_ref().map(|b| b.0) != Some(d.mtime) {
            let (root, path, key) = (self.root.clone().unwrap_or_default(), d.path.clone(), d.mtime);
            self.blame_job = Some(job::Job::spawn("blame", self.lsp.wake.clone(), move |_| {
                let b = git::blame(&root, &path).unwrap_or_default();
                (path, key, b)
            }));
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
        // Para «Escribir el mensaje»: el modelo del chat y su proveedor.
        let ai = self.chat.model.clone().and_then(|(p, m)| Some((self.settings.providers.iter().find(|x| x.name == p)?.clone(), m)));
        let (effort, wake) = (self.settings.effort, self.lsp.wake.clone());
        let writing = self.git_jobs.iter().any(|j| j.title == WRITING);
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
                    let tip = if ai.is_none() { "Elige antes un modelo en el chat" } else { "La IA del chat escribe el mensaje a partir de las diferencias de los archivos marcados (se mandan al proveedor, como en el chat). Revísalo antes del commit" };
                    let b = egui::Button::new(format!("{} Escribir el mensaje", ph::SPARKLE));
                    if ui.add_enabled(n > 0 && ai.is_some() && !writing, b).on_hover_text(tip).on_disabled_hover_text(tip).clicked() {
                        let (r, (provider, model)) = (root.clone(), ai.clone().unwrap());
                        let files: Vec<(String, String)> = st.files.iter().filter(|(_, p)| g.checked.contains(p)).cloned().collect();
                        bg.push((WRITING.into(), Box::new(move || {
                            let diffs: String = files.iter().map(|(xy, p)| format!("--- {p}\n{}\n", git::diff(&r, xy, p))).collect();
                            let (diffs, cut) = cut_diff(&diffs, MAX_DIFF);
                            let past = git::git(&r, &["log", "-5", "--format=%s"]).unwrap_or_default();
                            GitOut::Message(write_message(&provider, &model, effort, &r, &diffs, &past, wake), cut)
                        })));
                    }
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
                Err(e) if e.contains("not a git repository") || e.contains("outside repository") => {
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

    /// Diferencias en dos columnas: antes a la izquierda y después a la derecha, con lo borrado en rojo, lo
    /// añadido en verde y las líneas cambiadas una frente a otra.
    pub(crate) fn diff_window(&mut self, ctx: &egui::Context) {
        let Some((title, text)) = &self.git.diff else { return };
        // shortcut: se vuelve a partir en cada frame mientras está abierta; si pesa con diferencias enormes, guardarlo.
        let (head, rows) = git::side_by_side(text);
        let mut open = true;
        let (add, del) = (egui::Color32::from_rgba_unmultiplied(70, 150, 80, 40), egui::Color32::from_rgba_unmultiplied(200, 80, 70, 40));
        egui::Window::new(format!("Cambios: {title}")).open(&mut open).default_size([960.0, 560.0]).pivot(egui::Align2::CENTER_CENTER).default_pos(ctx.content_rect().center()).show(ctx, |ui| {
            for h in head.iter().filter(|h| !h.starts_with("diff --git") && !h.starts_with("index ") && !h.starts_with("---") && !h.starts_with("+++")) {
                ui.weak(h);
            }
            if rows.is_empty() {
                ui.weak("Sin cambios.");
                return;
            }
            let font = egui::TextStyle::Monospace.resolve(ui.style());
            let row_h = ui.fonts_mut(|f| f.row_height(&font)) + 2.0;
            egui::ScrollArea::both().auto_shrink(false).show_rows(ui, row_h, rows.len(), |ui, range| {
                let w = ui.available_width().max(600.0);
                for r in &rows[range] {
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, row_h), egui::Sense::hover());
                    let half = w / 2.0;
                    let changed = r.left.as_ref().map(|l| &l.1) != r.right.as_ref().map(|d| &d.1);
                    for (k, side) in [&r.left, &r.right].into_iter().enumerate() {
                        let x = rect.min.x + half * k as f32;
                        let cell = egui::Rect::from_min_size(egui::pos2(x, rect.min.y), egui::vec2(half - 4.0, row_h));
                        let Some((n, t)) = side else {
                            if changed {
                                ui.painter().rect_filled(cell, 0.0, ui.visuals().faint_bg_color);
                            }
                            continue;
                        };
                        if changed {
                            ui.painter().rect_filled(cell, 0.0, if k == 0 { del } else { add });
                        }
                        let p = ui.painter_at(cell);
                        p.text(egui::pos2(x + 4.0, rect.center().y), egui::Align2::LEFT_CENTER, format!("{n:>5}"), font.clone(), ui.visuals().weak_text_color());
                        p.text(egui::pos2(x + 4.0 + 7.0 * font.size * 0.6, rect.center().y), egui::Align2::LEFT_CENTER, t, font.clone(), ui.visuals().text_color());
                    }
                }
            });
        });
        if !open {
            self.git.diff = None;
        }
    }

    /// Barra encima del editor si el archivo tiene conflictos de un merge: quedarse con lo de aquí, con lo que
    /// llega o con los dos, en el conflicto del cursor (o el primero). Se deshace con Ctrl+Z.
    pub(crate) fn conflict_bar(&mut self, ui: &mut egui::Ui) {
        let Some(d) = self.docs.get(self.active).filter(|d| !d.help && d.image.is_none() && d.pdf.is_none()) else { return };
        if self.conflicts.0 != d.path || self.conflicts.1 != d.text.version {
            let list = if forja_core::find_from(&d.text.rope, "<<<<<<<", 0).is_some() { git::conflicts(&d.text.rope.to_string()) } else { vec![] };
            self.conflicts = (d.path.clone(), d.text.version, list);
        }
        let list = &self.conflicts.2;
        if list.is_empty() {
            return;
        }
        let line = d.text.rope.char_to_line(d.cursor());
        let k = list.iter().position(|c| (c.0..=c.2).contains(&line)).unwrap_or(0);
        let (a, m, z) = list[k];
        let mut pick = None;
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(format!("{} Conflicto {} de {}", ph::GIT_MERGE, k + 1, list.len())).strong());
            if ui.button("Quedarse con lo de aquí").on_hover_text("Lo que había en esta rama (entre <<<<<<< y =======)").clicked() {
                pick = Some(0);
            }
            if ui.button("Con lo que llega").on_hover_text("Lo de la otra rama (entre ======= y >>>>>>>)").clicked() {
                pick = Some(1);
            }
            if ui.button("Con los dos").clicked() {
                pick = Some(2);
            }
            if list.len() > 1 && parts::icon_button(ui, ph::CARET_DOWN, "Ir al siguiente conflicto").clicked() {
                pick = Some(3);
            }
        });
        let d = &mut self.docs[self.active];
        let r = &d.text.rope;
        let lines = |from: usize, to: usize| -> String { (from..to).map(|l| r.line(l).to_string()).collect() };
        let text = match pick {
            Some(0) => lines(a + 1, m),
            Some(1) => lines(m + 1, z),
            Some(2) => lines(a + 1, m) + &lines(m + 1, z),
            Some(3) => {
                let next = list[(k + 1) % list.len()].0;
                d.goto = Some(r.line_to_char(next));
                return;
            }
            _ => return,
        };
        let (from, to) = (r.line_to_char(a), r.line_to_char((z + 1).min(r.len_lines())));
        d.text.replace(0, vec![(from, to, text)]);
        (d.dirty, d.changed) = (true, true);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn diff_is_cut_on_a_char() {
        assert_eq!(super::cut_diff("abc", 5), ("abc".to_owned(), false));
        let (s, cut) = super::cut_diff("añb", 2);
        assert!(cut && s.starts_with("a\n"));
    }
}
