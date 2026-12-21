//! Chat con el agente: enviar, guardar, abrir, permisos y su panel.

use super::*;

impl App {
    pub(crate) fn chat_send(&mut self) {
        let text = std::mem::take(&mut self.chat.input);
        if text.trim().is_empty() || self.chat.busy {
            return;
        }
        let Some((prov, model)) = self.chat.model.clone() else { return };
        let Some(provider) = self.settings.providers.iter().find(|p| p.name == prov).cloned() else { return };
        // La conversación vive en el formato de cada API: otro proveedor empieza otra.
        if self.chat.agent.as_ref().is_some_and(|a| a.provider != prov) {
            self.chat.agent = None;
            self.chat.msgs.push((Who::Note, format!("Nueva conversación con {prov}")));
        }
        if self.chat.agent.is_none() {
            let root = self.root.clone().or_else(|| self.docs.get(self.active).map(|d| forja_lsp::project_root(&d.path, None)));
            let key = forja_agent::key::load(&prov);
            let past = std::mem::take(&mut self.chat.past);
            match forja_agent::Agent::start(&provider, key, root.unwrap_or_else(|| ".".into()), self.settings.permission, past, self.lsp.wake.clone()) {
                Ok(a) => {
                    a.set_locked(self.restricted());
                    self.chat.agent = Some(a);
                }
                Err(e) => return self.chat.msgs.push((Who::Note, format!("Error: {e}"))),
            }
        }
        // El archivo abierto va como contexto solo si se pide: cuesta tokens. Los adjuntos, siempre.
        let mut prompt = String::new();
        if let Some(d) = self.docs.get(self.active).filter(|d| self.chat.with_file && !d.help) {
            prompt += &format!("Archivo abierto: {}\n```\n{}\n```\n\n", d.path.display(), d.text.rope);
        }
        let mut shown = text.clone();
        let files = std::mem::take(&mut self.chat.attached);
        if !files.is_empty() {
            let names: Vec<String> = files.iter().map(|f| f.file_name().unwrap_or_default().to_string_lossy().into_owned()).collect();
            shown += &format!("\n\n{} {}", ph::PAPERCLIP, names.join(", "));
        }
        for f in files {
            match disk::read(&f) {
                Ok((t, _, None)) if t.len() <= ATTACH_MAX => prompt += &format!("Archivo adjunto: {}\n```\n{t}\n```\n\n", f.display()),
                Ok((t, _, None)) => self.toasts.error(format!("{} no se adjunta: ocupa {} KB y el máximo son {} KB", f.display(), t.len() / 1024, ATTACH_MAX / 1024)),
                Ok(_) => self.toasts.error(format!("{} no se adjunta: no es texto", f.display())),
                Err(e) => self.toasts.error(format!("{} no se adjunta: {e}", f.display())),
            }
        }
        prompt += &text;
        self.chat.msgs.push((Who::User, shown));
        (self.chat.busy, self.chat.plan_ready, self.chat.thinking) = (true, false, 0);
        self.chat.undo.clear();
        self.chat.agent.as_ref().unwrap().send(prompt, &model, self.settings.effort);
        if self.chat.saved.is_none() {
            let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            let dir = chats::dir(&self.project_dir().unwrap_or_default());
            self.chat.saved = Some(dir.join(chats::file_name(secs, &text)));
        }
        self.chat_save();
    }

    /// Guarda la conversación en su archivo (se crea al enviar el primer mensaje).
    pub(crate) fn chat_save(&mut self) {
        let (Some(file), Some((provider, model))) = (&self.chat.saved, &self.chat.model) else { return };
        let who = |w: &Who| match w {
            Who::User => "user",
            Who::Model => "model",
            Who::Note => "note",
        };
        let msgs = self.chat.msgs.iter().map(|(w, t)| (who(w).to_owned(), t.clone())).collect();
        let chat = chats::Chat { provider: provider.clone(), model: model.clone(), msgs };
        if let Err(e) = chats::save(file, &chat) {
            self.toasts.error(format!("No se pudo guardar la conversación: {e}"));
        }
    }

    /// Abre una conversación guardada: se ve entera y el modelo la retoma al enviar el siguiente mensaje.
    pub(crate) fn chat_open(&mut self, file: PathBuf) {
        let chat = match chats::load(&file) {
            Ok(c) => c,
            Err(e) => return self.toasts.error(format!("No se pudo abrir la conversación: {e}")),
        };
        let msgs: Vec<(Who, String)> = chat
            .msgs
            .into_iter()
            .map(|(w, t)| (match w.as_str() { "user" => Who::User, "model" => Who::Model, _ => Who::Note }, t))
            .collect();
        let c = &mut self.chat;
        c.past = msgs.iter().filter(|m| m.0 != Who::Note).map(|(w, t)| (*w == Who::User, t.clone())).collect();
        (c.agent, c.msgs, c.saved, c.context, c.plan_ready) = (None, msgs, Some(file), 0, false);
        (c.usage, c.undo) = (String::new(), Vec::new());
        if self.settings.providers.iter().any(|p| p.name == chat.provider) {
            c.model = Some((chat.provider, chat.model));
        }
    }

    /// Devuelve al agente la salida de sus comandos cuando acaban en el terminal.
    pub(crate) fn agent_runs(&mut self) {
        let procs = &self.procs;
        self.chat.runs.retain(|(title, reply)| match procs.iter().find(|p| &p.title == title) {
            Some(p) if p.running() => true,
            Some(p) => {
                let out = format!("código de salida {}\n{}", p.exit.unwrap_or(-1), p.lines.join("\n"));
                let _ = reply.send(out);
                false
            }
            None => {
                let _ = reply.send("el usuario cerró el terminal antes de que acabara".into());
                false
            }
        });
    }

    /// Deja los archivos como estaban antes de la última respuesta del agente.
    pub(crate) fn agent_undo(&mut self) {
        let n = self.chat.undo.len();
        for (path, old) in std::mem::take(&mut self.chat.undo) {
            let r = match old {
                Some(text) => fs::write(&path, text),
                None => fs::remove_file(&path),
            };
            if let Err(e) = r {
                self.toasts.error(&format!("No se pudo deshacer {}: {e}", path.display()));
            }
        }
        self.reload_clean();
        self.toasts.add(format!("Deshechos los cambios del agente en {n} archivos"));
    }

    pub(crate) fn set_permission(&mut self, p: forja_config::Permission) {
        self.settings.permission = p;
        if let Some(a) = &self.chat.agent {
            a.set_permission(p);
        }
        let _ = self.settings.save();
    }

    pub(crate) fn chat_events(&mut self) {
        let Some(a) = &self.chat.agent else { return };
        let events: Vec<_> = a.rx.try_iter().collect();
        for ev in events {
            match ev {
                forja_agent::Event::Text(t) => match self.chat.msgs.last_mut() {
                    Some((Who::Model, m)) => m.push_str(&t),
                    _ => self.chat.msgs.push((Who::Model, t)),
                },
                forja_agent::Event::Note(n) => self.chat.msgs.push((Who::Note, n)),
                forja_agent::Event::Ask { what, diff, reply } => self.chat.ask = Some((what, diff, reply)),
                forja_agent::Event::Before(path, old) => {
                    if !self.chat.undo.iter().any(|(p, _)| *p == path) {
                        self.chat.undo.push((path, old));
                    }
                }
                forja_agent::Event::Run { command, reply } => {
                    self.chat.run_n += 1;
                    let title = format!("Agente {}: {command}", self.chat.run_n);
                    self.run(&title, &command);
                    self.chat.runs.push((title, reply));
                }
                forja_agent::Event::Context(n) => self.chat.context = n,
                forja_agent::Event::Thinking(n) => self.chat.thinking = n,
                forja_agent::Event::Wrote(path) => {
                    if let Some(d) = self.docs.iter_mut().find(|d| d.path == path) {
                        if d.dirty {
                            let msg = format!("{} tenía cambios sin guardar: no lo recargo", d.name());
                            self.chat.msgs.push((Who::Note, msg));
                        } else if let Ok((text, disk, _)) = disk::read(&path) {
                            d.reload(&text, disk);
                            d.mtime = mtime(&path);
                        }
                    }
                    self.dirs.clear();
                }
                forja_agent::Event::Done(u) => {
                    (self.chat.busy, self.chat.usage) = (false, u);
                    self.chat.plan_ready = self.settings.permission == forja_config::Permission::Plan;
                    self.chat_save();
                }
                forja_agent::Event::Error(e) => {
                    self.chat.busy = false;
                    self.chat.msgs.push((Who::Note, format!("Error: {e}")));
                    self.chat_save();
                }
            }
        }
    }

    pub(crate) fn chat_panel(&mut self, ui: &mut egui::Ui) {
        if self.settings.providers.is_empty() {
            ui.label("Añade un proveedor de IA con tu API key (Anthropic, OpenAI, Gemini, Mistral, Ollama…) para usar el chat.");
            if ui.button("Añadir proveedor").clicked() {
                self.exec(Cmd::Models);
            }
            return;
        }
        let project = self.project_dir().unwrap_or_default();
        let c = &mut self.chat;
        let mut open_models = false;
        let mut close = false;
        let (mut open_chat, mut delete_chat) = (None, None);
        parts::header(ui, ph::CHAT_CIRCLE_DOTS, "Chat", |ui| {
            close = parts::icon_button(ui, ph::X, "Cerrar el chat (Ctrl+L)").clicked();
            if parts::icon_button(ui, ph::KEY, "Modelos y API keys").clicked() {
                open_models = true;
            }
            if parts::icon_button(ui, ph::PLUS, "Nueva conversación").clicked() && !c.busy {
                (c.agent, c.msgs, c.usage, c.saved, c.past, c.context) = (None, Vec::new(), String::new(), None, Vec::new(), 0);
            }
            // La lista se lee del disco solo con el menú abierto; cada conversación se carga al elegirla.
            ui.menu_button(ph::CLOCK_COUNTER_CLOCKWISE, |ui| {
                let list = chats::list(&project);
                if list.is_empty() {
                    ui.weak("Aún no hay conversaciones guardadas en esta carpeta.");
                }
                egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                    for (file, title, _) in list {
                        ui.horizontal(|ui| {
                            if parts::icon_button(ui, ph::TRASH, "Borrar esta conversación").clicked() {
                                delete_chat = Some(file.clone());
                            }
                            let current = c.saved.as_ref() == Some(&file);
                            let title = if title.is_empty() { "(sin título)".to_owned() } else { title };
                            if ui.add_enabled(!c.busy, egui::Button::selectable(current, title)).clicked() {
                                open_chat = Some(file);
                                ui.close();
                            }
                        });
                    }
                });
            })
            .response
            .on_hover_text("Conversaciones guardadas de esta carpeta");
        });
        c.open &= !close;
        if open_models {
            self.exec(Cmd::Models);
        }
        if let Some(f) = open_chat {
            self.chat_open(f);
        }
        if let Some(f) = delete_chat {
            let ask = MessageDialog::new().set_title("Forja").set_description("¿Borrar esta conversación? No se puede deshacer.").set_buttons(MessageButtons::YesNo);
            if ask.show() == MessageDialogResult::Yes {
                match fs::remove_file(&f) {
                    Ok(()) if self.chat.saved.as_ref() == Some(&f) => self.chat.saved = None,
                    Ok(()) => {}
                    Err(e) => self.toasts.error(format!("No se pudo borrar la conversación: {e}")),
                }
            }
        }
        use forja_config::{Effort, Permission};
        let mut effort = self.settings.effort;
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(ph::GAUGE).weak()).on_hover_text("Esfuerzo: cuánto piensa el modelo antes de responder");
            for (e, name) in [(Effort::Low, "Bajo"), (Effort::Medium, "Medio"), (Effort::High, "Alto"), (Effort::Max, "Máx.")] {
                ui.selectable_value(&mut effort, e, name);
            }
        });
        if effort != self.settings.effort {
            self.settings.effort = effort;
            let _ = self.settings.save();
        }
        // Contexto ocupado frente al máximo del modelo.
        let max = self.chat.model.as_ref().map_or(forja_config::DEFAULT_CONTEXT, |(p, m)| self.settings.context_of(p, m));
        let used = self.chat.context;
        let frac = (used as f32 / max.max(1) as f32).min(1.0);
        let mut compact = false;
        let mut new_max = None;
        ui.horizontal(|ui| {
            let k = |n: u64| if n >= 1000 { format!("{:.1}k", n as f32 / 1000.0) } else { n.to_string() };
            let bar = egui::ProgressBar::new(frac).desired_width(ui.available_width() - 60.0).desired_height(14.0).text(format!("Contexto {} / {}", k(used), k(max)));
            let bar = if frac > 0.8 { bar.fill(ui.visuals().warn_fg_color) } else { bar };
            ui.add(bar).on_hover_text("Tokens que ocupa la conversación frente a lo que admite el modelo");
            ui.menu_button(ph::DOTS_THREE, |ui| {
                ui.label("Tamaño de contexto de este modelo");
                let mut m = max;
                if ui.add(egui::DragValue::new(&mut m).range(1000..=10_000_000).speed(1000)).changed() {
                    new_max = Some(m);
                }
                compact = ui.button(format!("{}  Resumir la conversación", ph::ARROWS_IN_SIMPLE)).on_hover_text("El modelo la resume y se sigue con el resumen: libera contexto").clicked();
            });
            if frac > 0.8 && parts::icon_button(ui, ph::ARROWS_IN_SIMPLE, "Casi lleno: resumir la conversación").clicked() {
                compact = true;
            }
        });
        if let (Some(m), Some((p, model))) = (new_max, &self.chat.model) {
            self.settings.context.insert(format!("{p}/{model}"), m);
            let _ = self.settings.save();
        }
        if compact && !self.chat.busy {
            if let (Some(a), Some((_, model))) = (&self.chat.agent, &self.chat.model) {
                a.compact(model);
                self.chat.busy = true;
            }
        }
        let c = &mut self.chat;
        ui.checkbox(&mut c.with_file, "Incluir el archivo abierto");
        let chips = if c.attached.is_empty() { 0.0 } else { 28.0 };
        let bottom = 120.0 + chips + if c.ask.is_some() { 300.0 } else { 0.0 } + if c.undo.is_empty() && !c.plan_ready { 0.0 } else { 30.0 };
        egui::ScrollArea::vertical().stick_to_bottom(true).auto_shrink(false).max_height(ui.available_height() - bottom).show(ui, |ui| {
            for (who, text) in &c.msgs {
                match who {
                    Who::User => {
                        egui::Frame::group(ui.style()).show(ui, |ui| ui.label(text));
                    }
                    Who::Model => {
                        egui_commonmark::CommonMarkViewer::new().show(ui, &mut self.md, text);
                    }
                    Who::Note => {
                        ui.weak(text);
                    }
                }
            }
            if c.busy {
                ui.horizontal(|ui| {
                    ui.spinner();
                    // Mientras razona no hay texto: que se vea que está trabajando y cuánto.
                    if c.thinking > 0 && !matches!(c.msgs.last(), Some((Who::Model, _))) {
                        ui.weak(format!("Pensando… ({} caracteres de razonamiento)", c.thinking));
                    }
                });
            }
        });
        if let Some((what, diff, _)) = &c.ask {
            let mut answer = None;
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.label(egui::RichText::new(what).strong());
                egui::ScrollArea::both().id_salt("permiso").max_height(240.0).show(ui, |ui| {
                    let (add, del) = (egui::Color32::from_rgb(70, 150, 80), egui::Color32::from_rgb(200, 80, 70));
                    for line in diff.as_deref().unwrap_or("").lines() {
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
                ui.horizontal(|ui| {
                    if ui.button("Permitir").clicked() { answer = Some(true) }
                    if ui.button("Rechazar").clicked() { answer = Some(false) }
                });
            });
            if let Some(ok) = answer {
                let (_, _, reply) = c.ask.take().unwrap();
                let _ = reply.send(ok);
            }
        }
        let mut undo = false;
        let mut approve = false;
        ui.horizontal(|ui| {
            if !c.busy && !c.undo.is_empty() {
                undo = ui.button(format!("{}  Deshacer lo del agente ({} archivos)", ph::ARROW_COUNTER_CLOCKWISE, c.undo.len())).clicked();
            }
            if !c.busy && c.plan_ready {
                approve = ui.button(format!("{}  Aprobar el plan y ejecutarlo", ph::CHECK)).on_hover_text("Pasa a «Aceptar ediciones» y le dice que lo ejecute").clicked();
            }
        });
        ui.weak(&c.usage);
        // Adjuntos: cada uno con su × para quitarlo antes de enviar.
        if !c.attached.is_empty() {
            let mut remove = None;
            ui.horizontal_wrapped(|ui| {
                for (i, f) in c.attached.iter().enumerate() {
                    let name = f.file_name().unwrap_or_default().to_string_lossy();
                    if ui.small_button(format!("{} {name}  {}", ph::PAPERCLIP, ph::X)).on_hover_text(format!("{}\nQuitar", f.display())).clicked() {
                        remove = Some(i);
                    }
                }
            });
            if let Some(i) = remove {
                c.attached.remove(i);
            }
        }
        let input = egui::TextEdit::multiline(&mut c.input).desired_rows(3).desired_width(f32::INFINITY).hint_text("Pregunta al modelo (Ctrl+Intro envía)");
        let r = ui.add(input);
        take_focus(&mut self.zone_req, &mut self.zone, Zone::Chat, &r);
        let ctrl_enter = r.has_focus() && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter));
        let mut send = ctrl_enter;
        // Debajo de la caja: adjuntar, modelo y modo de permisos, y enviar a la derecha.
        let modes = [
            (Permission::Ask, ph::SHIELD_CHECK, "Preguntar siempre", "Lee libre; pide permiso para escribir y ejecutar"),
            (Permission::AcceptEdits, ph::PENCIL_SIMPLE, "Aceptar ediciones", "Escribe sin preguntar; los comandos piden permiso"),
            (Permission::Auto, ph::LIGHTNING, "Automático", "Hace todo sin preguntar"),
            (Permission::Plan, ph::LIST_CHECKS, "Planificación", "Solo lee y propone un plan para aprobar"),
        ];
        let mut mode = self.settings.permission;
        let mut attach = false;
        ui.horizontal(|ui| {
            attach = parts::icon_button(ui, ph::PAPERCLIP, "Adjuntar archivos de texto").clicked();
            let shown = c.model.as_ref().map_or("Elige un modelo".to_owned(), |(_, m)| m.clone());
            egui::ComboBox::from_id_salt("modelo").width(150.0).truncate().selected_text(shown).show_ui(ui, |ui| {
                for p in &self.settings.providers {
                    ui.strong(&p.name);
                    if p.models.is_empty() {
                        ui.weak("  sin modelos: cárgalos en Ajustes");
                    }
                    for m in p.models.iter().filter(|m| forja_agent::is_chat_model(m)) {
                        ui.selectable_value(&mut c.model, Some((p.name.clone(), m.clone())), format!("  {m}"));
                    }
                }
            });
            let (_, icon, name, _) = modes.iter().find(|m| m.0 == mode).unwrap();
            egui::ComboBox::from_id_salt("permisos").selected_text(*icon).show_ui(ui, |ui| {
                for (m, icon, name, tip) in modes {
                    ui.selectable_value(&mut mode, m, format!("{icon}  {name}")).on_hover_text(tip);
                }
            })
            .response
            .on_hover_text(format!("Permisos: {name}"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if c.busy {
                    if ui.button(format!("{} Parar", ph::STOP)).clicked() {
                        if let Some(a) = &c.agent { a.stop.store(true, std::sync::atomic::Ordering::Relaxed) }
                    }
                } else if ui.add_enabled(c.model.is_some(), egui::Button::new(format!("{} Enviar", ph::PAPER_PLANE_RIGHT))).on_disabled_hover_text("Elige antes un modelo").clicked() {
                    send = true;
                }
            });
        });
        if attach {
            if let Some(files) = FileDialog::new().set_directory(&project).pick_files() {
                self.chat.attached.extend(files);
            }
        }
        if mode != self.settings.permission {
            self.set_permission(mode);
        }
        if undo {
            self.agent_undo();
        }
        if approve {
            self.set_permission(forja_config::Permission::AcceptEdits);
            self.chat.input = "Adelante: ejecuta el plan.".into();
            send = true;
        }
        if send {
            self.chat_send();
        }
    }
}
