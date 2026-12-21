//! Terminal y tareas del proyecto (y el modo restringido que las bloquea).

use super::*;

impl App {
    /// Lanza un comando en la carpeta del proyecto (o la del archivo activo) y lo muestra en el panel.
    pub(crate) fn run(&mut self, title: &str, cmd: &str) {
        let active_dir = self.docs.get(self.active).and_then(|d| d.path.parent()).map(Path::to_path_buf);
        let cwd = self.root.clone().or(active_dir).unwrap_or_else(|| ".".into());
        match forja_tasks::Proc::spawn(title, cmd, &cwd, self.lsp.wake.clone()) {
            Ok(p) => {
                self.procs.push(p);
                self.term = self.procs.len() - 1;
                self.term_open = true;
            }
            Err(e) => self.toasts.error(&format!("No se pudo lanzar {cmd}: {e}")),
        }
    }

    /// Una entrada `flutter run` por dispositivo; la lista se busca en segundo plano la primera vez.
    pub(crate) fn flutter_run_menu(&mut self, ui: &mut egui::Ui, root: &Path) {
        if self.devices.as_ref().is_none_or(|(r, _)| r != root) {
            let slot = Arc::new(Mutex::new(None));
            let (s, r, wake) = (slot.clone(), root.to_path_buf(), self.lsp.wake.clone());
            std::thread::spawn(move || {
                *s.lock().unwrap() = Some(forja_tasks::flutter_devices(&r));
                wake();
            });
            self.devices = Some((root.to_path_buf(), slot));
        }
        let list = self.devices.as_ref().unwrap().1.lock().unwrap().clone();
        match list {
            None => {
                ui.weak("flutter run: buscando dispositivos…");
            }
            Some(v) if v.is_empty() => {
                ui.weak("flutter run: no hay dispositivos (conecta un móvil o abre un emulador)");
            }
            Some(v) => {
                for (name, id) in v {
                    if ui.button(format!("{}  flutter run en {name}", ph::PLAY)).clicked() {
                        self.task(&format!("flutter run ({name})"), &format!("flutter run -d {id}"));
                    }
                }
            }
        }
        if ui.button("Volver a buscar dispositivos").clicked() {
            self.devices = None;
        }
        ui.separator();
    }

    /// Modo restringido: hay una carpeta abierta en la que aún no se ha dicho que se confía.
    // shortcut: un archivo suelto (sin carpeta abierta) no tiene modo restringido; si hace falta, mirar su proyecto.
    pub(crate) fn restricted(&self) -> bool {
        self.root.as_ref().is_some_and(|r| !self.settings.trusts(r))
    }

    /// Una tarea del proyecto (npm, gradlew, cargo, flutter…): ejecuta código de la carpeta, así que no en modo restringido.
    pub(crate) fn task(&mut self, title: &str, cmd: &str) {
        if self.restricted() {
            return self.toasts.error("Modo restringido: las tareas del proyecto están bloqueadas hasta que confíes en esta carpeta (aviso de arriba).");
        }
        self.run(title, cmd);
    }

    pub(crate) fn new_terminal(&mut self) {
        self.run("Terminal", "powershell -NoLogo -NoProfile -Command -");
        // PowerShell 5.1 no hace caso a chcp para su salida: hay que decírselo.
        if let Some(p) = self.procs.last_mut() {
            p.send("[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)\n");
        }
    }

    pub(crate) fn terminal_panel(&mut self, ui: &mut egui::Ui) {
        let mut close = None;
        let mut new_term = false;
        let mut open_ref = None;
        ui.horizontal(|ui| {
            for (i, p) in self.procs.iter().enumerate() {
                let title = if p.running() { format!("* {}", p.title) } else { p.title.clone() };
                if ui.selectable_label(i == self.term, title).clicked() { self.term = i }
                if parts::icon_button(ui, ph::X, "Cerrar (para el proceso)").clicked() { close = Some(i) }
                ui.separator();
            }
            if parts::icon_button(ui, ph::PLUS, "Nueva terminal").clicked() { new_term = true }
        });
        if let Some(p) = self.procs.get_mut(self.term) {
            ui.horizontal(|ui| {
                if p.running() {
                    if p.title.starts_with("flutter run") {
                        if ui.button(format!("{} Hot reload (r)", ph::LIGHTNING)).clicked() { p.send("r\n") }
                        if ui.button(format!("{} Hot restart (R)", ph::ARROWS_CLOCKWISE)).clicked() { p.send("R\n") }
                    }
                    if ui.button(format!("{} Parar", ph::STOP)).clicked() { p.kill() }
                } else {
                    ui.weak(format!("Terminado (código {})", p.exit.unwrap_or(-1)));
                }
            });
            let partial = p.partial();
            let total = p.lines.len() + partial.is_some() as usize;
            let row = ui.text_style_height(&egui::TextStyle::Name(look::TERMINAL.into())) + ui.spacing().item_spacing.y;
            egui::ScrollArea::both()
                .id_salt(("salida", self.term))
                .stick_to_bottom(true)
                .auto_shrink(false)
                .max_height((ui.available_height() - 30.0).max(40.0))
                .show_rows(ui, row, total, |ui, rows| {
                    for i in rows {
                        let line = p.lines.get(i).or(partial.as_ref()).map_or("", |s| s.as_str());
                        let text = egui::RichText::new(line).text_style(egui::TextStyle::Name(look::TERMINAL.into()));
                        match forja_tasks::file_ref(line) {
                            Some((f, l, c)) => {
                                // Sin ajuste de línea: `show_rows` cuenta una fila por línea.
                                let link = egui::Label::new(text.underline().color(ui.visuals().hyperlink_color))
                                    .wrap_mode(egui::TextWrapMode::Extend)
                                    .sense(egui::Sense::click());
                                if ui.add(link).on_hover_text("Abrir en el editor").clicked() {
                                    open_ref = Some((p.cwd.join(f), l, c));
                                }
                            }
                            None => {
                                ui.add(egui::Label::new(text).wrap_mode(egui::TextWrapMode::Extend));
                            }
                        }
                    }
                });
            let input = egui::TextEdit::singleline(&mut self.term_input)
                .font(egui::TextStyle::Name(look::TERMINAL.into()))
                .desired_width(f32::INFINITY)
                .hint_text("Escribe un comando o una respuesta y pulsa Intro");
            let r = ui.add_enabled(p.running(), input);
            take_focus(&mut self.zone_req, &mut self.zone, Zone::Terminal, &r);
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                let line = std::mem::take(&mut self.term_input);
                p.send(&format!("{line}\n"));
                p.lines.push(format!("> {line}"));
                r.request_focus();
            }
        }
        if let Some(i) = close {
            self.procs.remove(i); // al soltarlo se mata el proceso
            self.term = self.term.min(self.procs.len().saturating_sub(1));
        }
        if new_term {
            self.new_terminal();
        }
        if let Some((path, l, c)) = open_ref {
            self.open_at(path, l.saturating_sub(1) as usize, c.saturating_sub(1) as usize);
        }
    }
}
