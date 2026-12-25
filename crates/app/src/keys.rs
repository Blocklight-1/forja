//! Teclado: atajos, saltar entre zonas, menús con Alt, diálogos y foco.

use super::*;

/// Órdenes con atajo configurable (Ajustes › Atajos): (id, nombre, atajo de serie).
pub(crate) const BINDINGS: &[(&str, &str, &str)] = &[
    ("paleta", "Paleta de comandos", "Ctrl+Mayús+P"),
    ("ir-archivo", "Ir a archivo", "Ctrl+P"),
    ("ir-linea", "Ir a línea", "Ctrl+G"),
    ("simbolos", "Ir a un símbolo del proyecto", "Ctrl+T"),
    ("guardar", "Guardar", "Ctrl+S"),
    ("cerrar", "Cerrar pestaña", "Ctrl+W"),
    ("reabrir", "Reabrir la pestaña cerrada", "Ctrl+Mayús+T"),
    ("nuevo", "Nuevo archivo", "Ctrl+N"),
    ("abrir-archivo", "Abrir archivo", "Ctrl+O"),
    ("abrir-carpeta", "Abrir carpeta", "Ctrl+Mayús+O"),
    ("buscar", "Buscar en el archivo", "Ctrl+F"),
    ("reemplazar", "Reemplazar en el archivo", "Ctrl+H"),
    ("buscar-proyecto", "Buscar en el proyecto", "Ctrl+Mayús+F"),
    ("completar", "Autocompletar", "Ctrl+Espacio"),
    ("definicion", "Ir a definición", "F12"),
    ("referencias", "Referencias", "Mayús+F12"),
    ("renombrar", "Renombrar símbolo", "F2"),
    ("formatear", "Formatear documento", "Mayús+Alt+F"),
    ("arreglos", "Arreglos rápidos", "Ctrl+."),
    ("ajuste", "Ajuste de línea", "Alt+Z"),
    ("dividir", "Dividir el editor", "Ctrl+Mayús+D"),
    ("lateral", "Mostrar u ocultar el lateral", "Ctrl+B"),
    ("explorador", "Explorador", "Ctrl+Mayús+E"),
    ("git", "Git", "Ctrl+Mayús+G"),
    ("chat", "Chat", "Ctrl+L"),
    ("terminal", "Terminal", "Ctrl+J"),
    ("apariencia", "Ajustes de apariencia", "Ctrl+,"),
    ("ayuda", "Guía de Forja", "F1"),
    ("atras", "Atrás", "Alt+←"),
    ("adelante", "Adelante", "Alt+→"),
    ("zona-siguiente", "Zona siguiente", "F6"),
    ("zona-anterior", "Zona anterior", "Mayús+F6"),
    ("ir-editor", "Ir al editor", "Ctrl+1"),
    ("ir-lateral", "Ir al lateral", "Ctrl+0"),
];

/// Atajos del propio editor, también configurables: los atiende `view::key_press` con el editor enfocado.
pub(crate) const EDITOR: &[(&str, &str, &str)] = &[
    ("sig-coincidencia", "Añadir la siguiente coincidencia", "Ctrl+D"),
    ("todas-coincidencias", "Seleccionar todas las coincidencias", "Ctrl+Mayús+L"),
    ("comentar", "Comentar o descomentar", "Ctrl+/"),
    ("subir-lineas", "Subir líneas", "Alt+↑"),
    ("bajar-lineas", "Bajar líneas", "Alt+↓"),
    ("duplicar-lineas", "Duplicar líneas", "Mayús+Alt+↓"),
    ("cursor-arriba", "Añadir cursor arriba", "Ctrl+Alt+↑"),
    ("cursor-abajo", "Añadir cursor abajo", "Ctrl+Alt+↓"),
];

/// Todas las órdenes con atajo: las de la app y las del editor.
pub(crate) fn all() -> impl Iterator<Item = &'static (&'static str, &'static str, &'static str)> {
    BINDINGS.iter().chain(EDITOR)
}

/// Atajos vigentes del editor, ya leídos. Se rellena junto a `LABELS`.
pub(crate) static EDITOR_KEYS: std::sync::Mutex<Vec<(&str, egui::KeyboardShortcut)>> = std::sync::Mutex::new(Vec::new());

/// La orden del editor que corresponde a una tecla con sus modificadores.
pub(crate) fn editor_action(key: egui::Key, m: egui::Modifiers) -> Option<&'static str> {
    EDITOR_KEYS.lock().unwrap().iter().find(|(_, k)| {
        // En el teclado español la / va con Mayús (Ctrl+Mayús+7): se acepta con o sin ella.
        let shift_ok = k.modifiers.shift == m.shift || key == egui::Key::Slash;
        k.logical_key == key && k.modifiers.command == m.command && k.modifiers.alt == m.alt && shift_ok
    }).map(|(id, _)| *id)
}

/// Nombre de una tecla como se escribe en los atajos (en castellano donde hace falta).
fn key_name(k: egui::Key) -> String {
    use egui::Key::*;
    match k {
        Space => "Espacio".into(),
        ArrowLeft => "←".into(),
        ArrowRight => "→".into(),
        ArrowUp => "↑".into(),
        ArrowDown => "↓".into(),
        Comma => ",".into(),
        Period => ".".into(),
        Slash => "/".into(),
        Backslash => "\\".into(),
        Minus => "-".into(),
        Plus => "+".into(),
        Enter => "Intro".into(),
        Escape => "Esc".into(),
        Backspace => "Retroceso".into(),
        Delete => "Supr".into(),
        PageUp => "RePág".into(),
        PageDown => "AvPág".into(),
        Home => "Inicio".into(),
        End => "Fin".into(),
        Num0 | Num1 | Num2 | Num3 | Num4 | Num5 | Num6 | Num7 | Num8 | Num9 => k.name().trim_start_matches("Num").to_owned(),
        k => k.name().to_owned(),
    }
}

/// «Ctrl+Mayús+P» → atajo. `None` si está vacío o no se entiende.
pub(crate) fn parse(s: &str) -> Option<egui::KeyboardShortcut> {
    let mut m = egui::Modifiers::NONE;
    // La última parte es la tecla («Ctrl++» no se usa; «Ctrl+,» sí).
    let (mods, key) = s.rsplit_once('+').unwrap_or(("", s));
    for p in mods.split('+').filter(|p| !p.is_empty()) {
        match p {
            "Ctrl" => m = m | egui::Modifiers::COMMAND,
            "Mayús" => m = m | egui::Modifiers::SHIFT,
            "Alt" => m = m | egui::Modifiers::ALT,
            _ => return None,
        }
    }
    let k = KEYS.iter().copied().find(|k| key_name(*k) == key)?;
    Some(egui::KeyboardShortcut::new(m, k))
}

/// Atajo → «Ctrl+Mayús+P».
pub(crate) fn format(k: egui::KeyboardShortcut) -> String {
    let mut s = String::new();
    for (on, name) in [(k.modifiers.command || k.modifiers.ctrl, "Ctrl+"), (k.modifiers.shift, "Mayús+"), (k.modifiers.alt, "Alt+")] {
        if on {
            s.push_str(name);
        }
    }
    s + &key_name(k.logical_key)
}

/// Teclas que pueden ir en un atajo.
pub(crate) const KEYS: &[egui::Key] = {
    use egui::Key::*;
    &[
        A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z, Num0, Num1, Num2, Num3, Num4, Num5, Num6, Num7, Num8, Num9, F1, F2, F3, F4, F5, F6, F7, F8,
        F9, F10, F11, F12, Space, ArrowLeft, ArrowRight, ArrowUp, ArrowDown, Comma, Period, Slash, Backslash, Minus, Plus, Enter, Backspace, Delete, PageUp, PageDown, Home, End,
    ]
};

/// Etiqueta que se enseña junto a una orden en menús y paleta: si es un atajo de serie que el usuario cambió,
/// el nuevo. Se rellena al cargar y al cambiar los ajustes.
pub(crate) static LABELS: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

pub(crate) fn label(default: &str) -> String {
    LABELS.lock().unwrap().iter().find(|(d, _)| d == default).map_or_else(|| default.to_owned(), |(_, now)| now.clone())
}

/// Rehace `LABELS` con los atajos cambiados.
pub(crate) fn refresh_labels(keys: &HashMap<String, String>) {
    *LABELS.lock().unwrap() = all().filter_map(|(id, _, d)| Some((d.to_string(), keys.get(*id)?.clone()))).collect();
    let now = |id: &str, d: &str| keys.get(id).map_or(d, |s| s.as_str()).to_owned();
    *EDITOR_KEYS.lock().unwrap() = EDITOR.iter().filter_map(|(id, _, d)| Some((*id, parse(&now(id, d))?))).collect();
}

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
        // Mientras se apunta un atajo nuevo en Ajustes › Atajos, las teclas son para eso.
        if self.capturing.is_some() {
            return;
        }
        // Antes de que los atajos se coman sus teclas: Mayús+Alt+F no es «Alt sola».
        self.alt_tap(ctx);
        // Al consumir un atajo se quita también su letra como texto: con Alt, Windows la manda igualmente y el
        // editor la escribiría (Mayús+Alt+F dejaba una «F»). Los modificadores tienen que ser justo esos: sin
        // Mayús no vale con Mayús (Ctrl+Mayús+L es del editor; Ctrl+L, del chat).
        let pressed = |k: K| {
            ctx.input_mut(|i| {
                if (i.modifiers.shift && !k.modifiers.shift) || (i.modifiers.alt && !k.modifiers.alt) {
                    return false;
                }
                let hit = i.consume_shortcut(&k);
                if hit {
                    i.events.retain(|e| !matches!(e, egui::Event::Text(t) if t.eq_ignore_ascii_case(k.logical_key.name())));
                }
                hit
            })
        };
        // Fijos: pestañas siguiente y anterior, y los botones laterales del ratón.
        let cs = M::COMMAND | M::SHIFT;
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
        // Ctrl+\ como segundo atajo de dividir: en el teclado español la \ va con AltGr.
        if pressed(K::new(M::COMMAND, Key::Backslash)) { self.exec(Cmd::Split) }
        let (mouse_back, mouse_fwd) = ctx.input(|i| (i.pointer.button_pressed(egui::PointerButton::Extra1), i.pointer.button_pressed(egui::PointerButton::Extra2)));
        if mouse_back { self.go(true) }
        if mouse_fwd { self.go(false) }
        // Los configurables (Ajustes › Atajos), con más modificadores primero.
        let mut list: Vec<(&str, K)> = BINDINGS.iter().filter_map(|(id, _, _)| Some((*id, parse(&self.key_of(id))?))).collect();
        list.sort_by_key(|(_, k)| std::cmp::Reverse(k.modifiers.command as u8 + k.modifiers.shift as u8 + k.modifiers.alt as u8));
        for (id, k) in list {
            if pressed(k) {
                self.run_binding(id);
            }
        }
    }

    /// Atajo vigente de una orden: el que puso el usuario (vacío si lo quitó) o el de serie.
    pub(crate) fn key_of(&self, id: &str) -> String {
        self.settings.keys.get(id).cloned().unwrap_or_else(|| all().find(|b| b.0 == id).map_or(String::new(), |b| b.2.to_owned()))
    }

    fn run_binding(&mut self, id: &str) {
        match id {
            "paleta" => self.palette = Some(Palette::new(Mode::Commands, String::new())),
            "ir-archivo" => self.exec(Cmd::GoToFile),
            "ir-linea" => self.palette = Some(Palette::new(Mode::Line, String::new())),
            "buscar" => self.exec(Cmd::Find(false)),
            "reemplazar" => self.exec(Cmd::Find(true)),
            "dividir" => self.exec(Cmd::Split),
            "referencias" => self.exec(Cmd::References),
            "renombrar" => self.start_rename(),
            "buscar-proyecto" => self.exec(Cmd::Show(Tab::Search)),
            "git" => self.exec(Cmd::Show(Tab::Git)),
            "explorador" => self.exec(Cmd::Show(Tab::Files)),
            "lateral" => self.exec(Cmd::Sidebar),
            "apariencia" => self.exec(Cmd::Look),
            "abrir-carpeta" => self.open_folder_dialog(),
            "abrir-archivo" => self.open_file_dialog(),
            "nuevo" => self.exec(Cmd::New(false)),
            "guardar" => self.save_active(),
            "cerrar" => {
                if !self.docs.is_empty() {
                    self.close(self.active)
                }
            }
            "completar" => self.request(Req::Completion),
            "definicion" => self.request(Req::Definition),
            "formatear" => self.request(Req::Format),
            "chat" => self.chat.open = !self.chat.open,
            "terminal" => {
                self.term_open = !self.term_open;
                if self.term_open && self.procs.is_empty() {
                    self.new_terminal()
                }
            }
            "ajuste" => self.exec(Cmd::Wrap),
            "reabrir" => self.reopen(),
            "simbolos" => self.exec(Cmd::Symbols),
            "arreglos" => self.exec(Cmd::QuickFix),
            "ayuda" => self.help(None),
            "atras" => self.go(true),
            "adelante" => self.go(false),
            "zona-siguiente" => self.cycle_zone(true),
            "zona-anterior" => self.cycle_zone(false),
            "ir-editor" => self.zone_req = Some(Zone::Editor),
            "ir-lateral" => (self.side_open, self.zone_req) = (true, Some(Zone::Side)),
            _ => {}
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
        let (name, title, body, safe, risky, key) = match m {
            Modal::EditHex(p) => (
                p.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                "¿Editar este archivo byte a byte?",
                "Es arriesgado: un solo byte mal puesto puede dejar el archivo inservible (un programa que no arranca, una imagen que no se abre). Los cambios se escriben en el propio archivo al guardar. Antes de guardar el primero, Forja copia el original en su carpeta de copias y te dice dónde (se puede desactivar en Ajustes › General).",
                "Seguir solo mirando",
                "Entiendo el riesgo: editar",
                "editar-hex",
            ),
            Modal::NoHexBackup => (
                String::new(),
                "¿Editar binarios sin copia del original?",
                "Sin esa copia, si un cambio estropea un archivo NO HABRÁ FORMA DE RECUPERARLO desde Forja: los cambios se escriben en el propio archivo. Hazlo solo si guardas tú tus propias copias.",
                "Mantener la copia",
                "Quitar la copia igualmente",
                "",
            ),
        };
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
            if !key.is_empty() {
                ui.checkbox(&mut self.modal_mute, "No volver a mostrar este aviso");
            }
            ui.add_space(10.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let risky_text = egui::RichText::new(risky).color(ui.visuals().error_fg_color);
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
        if self.modal_mute && !key.is_empty() {
            self.settings.muted.push(key.into());
            if let Err(e) = self.settings.save() {
                self.toasts.error(&format!("No se pudieron guardar los ajustes: {e}"));
            }
        }
        match self.modal.take() {
            Some(Modal::EditHex(path)) if yes => {
                if let Some(h) = self.docs.iter_mut().find(|d| d.path == path).and_then(|d| d.hex.as_mut()) {
                    h.editing = true;
                }
            }
            Some(Modal::NoHexBackup) if yes => {
                self.settings.hex_no_backup = true;
                if let Err(e) = self.settings.save() {
                    self.toasts.error(&format!("No se pudieron guardar los ajustes: {e}"));
                }
            }
            _ => {}
        }
    }

    pub(crate) fn take_focus(&mut self, zone: Zone, r: &egui::Response) {
        take_focus(&mut self.zone_req, &mut self.zone, zone, r);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_round_trip() {
        for (_, _, d) in all() {
            let k = parse(d).unwrap_or_else(|| panic!("no se entiende {d}"));
            assert_eq!(&format(k), d);
        }
        assert!(parse("").is_none() && parse("Ctrl+Nada").is_none());
    }
}
