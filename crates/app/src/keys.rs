//! Teclado: atajos, saltar entre zonas, menús con Alt, diálogos y foco.

use super::*;

/// Si se ha pedido llevar el foco a `zone`, se lo da a `r` (su primer control). Suelta, para usarla mientras otro
/// campo de la app está prestado.
pub(crate) fn take_focus(req: &mut Option<Zone>, at: &mut Option<Zone>, zone: Zone, r: &egui::Response) {
    if *req == Some(zone) {
        r.request_focus();
        (*req, *at) = (None, Some(zone));
    }
}

impl App {
    pub(crate) fn shortcuts(&mut self, ctx: &egui::Context) {
        use egui::{Key, KeyboardShortcut as K, Modifiers as M};
        // Al consumir un atajo se quita también su letra como texto: con Alt, Windows la manda igualmente y el
        // editor la escribiría (Mayús+Alt+F dejaba una «F»).
        // Antes de que los atajos se coman sus teclas: Mayús+Alt+F no es «Alt sola».
        self.alt_tap(ctx);
        let pressed = |k: K| {
            ctx.input_mut(|i| {
                let hit = i.consume_shortcut(&k);
                if hit {
                    i.events.retain(|e| !matches!(e, egui::Event::Text(t) if t.eq_ignore_ascii_case(k.logical_key.name())));
                }
                hit
            })
        };
        // Con Mayús antes que sin ella: Ctrl+O también acepta Ctrl+Mayús+O.
        let cs = M::COMMAND | M::SHIFT;
        if pressed(K::new(cs, Key::P)) { self.palette = Some(Palette::new(Mode::Commands, String::new())) }
        // Teclado para todo: pestañas, zonas (F6) y la barra de menús con Alt.
        let n = self.docs.len();
        if pressed(K::new(cs, Key::Tab)) || pressed(K::new(M::COMMAND, Key::PageUp)) {
            if n > 0 {
                self.activate((self.active + n - 1) % n);
                self.zone_req = Some(Zone::Editor);
            }
        }
        if pressed(K::new(M::COMMAND, Key::Tab)) || pressed(K::new(M::COMMAND, Key::PageDown)) {
            if n > 0 {
                self.activate((self.active + 1) % n);
                self.zone_req = Some(Zone::Editor);
            }
        }
        // Atrás y adelante también con los botones laterales del ratón.
        let (mouse_back, mouse_fwd) = ctx.input(|i| (i.pointer.button_pressed(egui::PointerButton::Extra1), i.pointer.button_pressed(egui::PointerButton::Extra2)));
        if pressed(K::new(M::ALT, Key::ArrowLeft)) || mouse_back { self.go(true) }
        if pressed(K::new(M::ALT, Key::ArrowRight)) || mouse_fwd { self.go(false) }
        if pressed(K::new(M::NONE, Key::F1)) { self.help(None) }
        if pressed(K::new(M::SHIFT, Key::F6)) { self.cycle_zone(false) }
        if pressed(K::new(M::NONE, Key::F6)) { self.cycle_zone(true) }
        if pressed(K::new(M::ALT, Key::Z)) { self.exec(Cmd::Wrap) }
        if pressed(K::new(cs, Key::T)) { self.reopen() }
        if pressed(K::new(M::COMMAND, Key::T)) { self.palette = Some(Palette::new(Mode::Symbols, String::new())) }
        if pressed(K::new(M::COMMAND, Key::Period)) { self.request(Req::Actions) }
        if pressed(K::new(M::COMMAND, Key::Num1)) { self.zone_req = Some(Zone::Editor) }
        if pressed(K::new(M::COMMAND, Key::Num0)) { (self.side_open, self.zone_req) = (true, Some(Zone::Side)) }

        if pressed(K::new(M::COMMAND, Key::G)) { self.palette = Some(Palette::new(Mode::Line, String::new())) }
        if pressed(K::new(M::COMMAND, Key::F)) { self.exec(Cmd::Find(false)) }
        if pressed(K::new(M::COMMAND, Key::H)) { self.exec(Cmd::Find(true)) }
        // Ctrl+\ como VS Code, y Ctrl+Mayús+D porque en el teclado español la \ va con AltGr.
        if pressed(K::new(M::COMMAND, Key::Backslash)) || pressed(K::new(cs, Key::D)) { self.exec(Cmd::Split) }
        if pressed(K::new(M::SHIFT, Key::F12)) { self.exec(Cmd::References) }
        if pressed(K::new(M::NONE, Key::F2)) { self.start_rename() }
        if pressed(K::new(M::COMMAND, Key::P)) { self.exec(Cmd::GoToFile) }
        if pressed(K::new(cs, Key::F)) { self.exec(Cmd::Show(Tab::Search)) }
        if pressed(K::new(cs, Key::G)) { self.exec(Cmd::Show(Tab::Git)) }
        if pressed(K::new(cs, Key::E)) { self.exec(Cmd::Show(Tab::Files)) }
        if pressed(K::new(M::COMMAND, Key::B)) { self.exec(Cmd::Sidebar) }
        if pressed(K::new(M::COMMAND, Key::Comma)) { self.exec(Cmd::Look) }
        if pressed(K::new(cs, Key::O)) { self.open_folder_dialog() }
        if pressed(K::new(M::COMMAND, Key::O)) { self.open_file_dialog() }
        if pressed(K::new(M::COMMAND, Key::N)) { self.exec(Cmd::New(false)) }
        if pressed(K::new(M::COMMAND, Key::S)) { self.save_active() }
        if pressed(K::new(M::COMMAND, Key::W)) && !self.docs.is_empty() { self.close(self.active) }
        if pressed(K::new(M::COMMAND, Key::Space)) { self.request(Req::Completion) }
        if pressed(K::new(M::NONE, Key::F12)) { self.request(Req::Definition) }
        if pressed(K::new(M::SHIFT | M::ALT, Key::F)) { self.request(Req::Format) }
        // Ctrl+Mayús+L es del editor (todas las coincidencias): sin Mayús, el chat.
        if !ctx.input(|i| i.modifiers.shift) && pressed(K::new(M::COMMAND, Key::L)) { self.chat.open = !self.chat.open }
        if pressed(K::new(M::COMMAND, Key::J)) {
            self.term_open = !self.term_open;
            if self.term_open && self.procs.is_empty() { self.new_terminal() }
        }
    }

    /// F6 / Mayús+F6: lateral → editor → chat → terminal, saltando las cerradas.
    pub(crate) fn cycle_zone(&mut self, forward: bool) {
        let zones: Vec<Zone> = [(Zone::Side, self.side_open), (Zone::Editor, true), (Zone::Chat, self.chat.open), (Zone::Terminal, self.term_open)]
            .into_iter()
            .filter_map(|(z, open)| open.then_some(z))
            .collect();
        let at = zones.iter().position(|&z| Some(z) == self.zone.or(Some(Zone::Editor))).unwrap_or(0);
        let n = zones.len();
        self.zone_req = Some(zones[if forward { (at + 1) % n } else { (at + n - 1) % n }]);
    }

    /// Alt pulsada y soltada sola lleva el foco a la barra de menús, como en cualquier programa de Windows.
    /// Se mira la secuencia de eventos (una pulsación rápida cabe en un solo frame) y no cuenta si se combinó con
    /// otra tecla, con el ratón, con Ctrl (AltGr) o Mayús, o si la ventana perdió el foco (Alt+Tab).
    pub(crate) fn alt_tap(&mut self, ctx: &egui::Context) {
        let (focused, events) = ctx.input(|i| (i.focused, i.events.clone()));
        if !focused {
            self.alt_tap = None;
            return;
        }
        for e in &events {
            match e {
                // egui también manda la propia Alt como tecla: esa no cuenta como «otra tecla».
                egui::Event::Key { key: egui::Key::AltLeft | egui::Key::AltRight, .. } => {}
                egui::Event::ModifiersChanged(m) if m.alt && !m.ctrl && !m.shift => self.alt_tap = self.alt_tap.or(Some(true)),
                egui::Event::ModifiersChanged(m) if !m.alt && !m.ctrl && !m.shift => {
                    if self.alt_tap == Some(true) {
                        self.zone_req = Some(Zone::Menu);
                    }
                    self.alt_tap = None;
                }
                egui::Event::ModifiersChanged(_) | egui::Event::Key { .. } | egui::Event::Text(_) | egui::Event::PointerButton { .. } => {
                    self.alt_tap = self.alt_tap.map(|_| false)
                }
                _ => {}
            }
        }
    }

    /// Aviso en el centro que tapa la ventana hasta que se elige: archivo binario al abrirlo o al ir a editarlo.
    pub(crate) fn modal_ui(&mut self, ctx: &egui::Context) {
        let Some(m) = &self.modal else { return };
        let (path, title, body, safe, risky, key) = match m {
            Modal::Binary(p, ..) => (p, "Este archivo es binario", "No es texto: es un programa, una imagen, un archivo comprimido o algo parecido. Se puede mirar en solo lectura, pero lo que veas no tendrá mucho sentido.", "No abrir", "Abrir en solo lectura", "binario"),
            Modal::EditBinary(p) => (p, "¿Editar un archivo binario?", "Si lo cambias y lo guardas como texto, lo más probable es que se corrompa y deje de funcionar. Haz una copia antes si lo necesitas.", "Seguir en solo lectura", "Entiendo que puedo corromperlo", "editar-binario"),
        };
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let mut answer = None;
        let shown = egui::Modal::new(egui::Id::unique("aviso")).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(ph::WARNING_OCTAGON).size(30.0).color(ui.visuals().error_fg_color));
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new(title).size(18.0).strong());
                    ui.weak(&name);
                });
            });
            ui.add_space(10.0);
            ui.label(body);
            ui.add_space(14.0);
            ui.checkbox(&mut self.modal_mute, "No volver a mostrar este aviso");
            ui.add_space(10.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let risky_text = egui::RichText::new(risky).color(if key == "editar-binario" { ui.visuals().error_fg_color } else { ui.visuals().text_color() });
                if ui.button(risky_text).clicked() { answer = Some(true) }
                let s = ui.button(safe);
                // El teclado empieza en la opción segura: Intro la elige.
                if !ui.memory(|m| m.focused().is_some()) { s.request_focus() }
                if s.clicked() { answer = Some(false) }
            });
        });
        if shown.should_close() && answer.is_none() {
            answer = Some(false); // Esc o clic fuera: lo seguro
        }
        let Some(yes) = answer else { return };
        if self.modal_mute {
            self.settings.muted.push(key.into());
            if let Err(e) = self.settings.save() {
                self.toasts.error(&format!("No se pudieron guardar los ajustes: {e}"));
            }
        }
        match self.modal.take() {
            Some(Modal::Binary(path, text, disk)) if yes => {
                self.mark();
                forja_config::remember(&mut self.settings.recent_files, &path);
                self.docs.push(Doc::new(path, &text, disk, Some(Warn::Binary)));
                self.active = self.docs.len() - 1;
            }
            Some(Modal::EditBinary(path)) if yes => {
                if let Some(d) = self.docs.iter_mut().find(|d| d.path == path) {
                    d.readonly = None;
                }
            }
            _ => {}
        }
    }

    pub(crate) fn take_focus(&mut self, zone: Zone, r: &egui::Response) {
        take_focus(&mut self.zone_req, &mut self.zone, zone, r);
    }
}
