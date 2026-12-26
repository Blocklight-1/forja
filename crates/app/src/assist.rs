//! Más ayuda del servidor de lenguaje: arreglos rápidos (Ctrl+.), ayuda de parámetros al escribir, otras
//! apariciones del símbolo del cursor y la ruta (archivo › clase › función) encima del editor.

use super::*;

/// Apariciones del símbolo del cursor: de qué versión y posición son, cuándo se movió el cursor y los tramos.
#[derive(Default)]
pub(crate) struct Occ {
    key: (PathBuf, u64, usize),
    since: f64,
    asked: bool,
    pub(crate) list: Vec<(usize, usize)>,
}

impl App {
    pub(crate) fn occ_path(&self) -> PathBuf {
        self.occ.key.0.clone()
    }

    /// Pide el esquema del archivo activo cuando cambia (como mucho cada medio segundo); lo usan el panel
    /// Esquema y la ruta encima del editor.
    pub(crate) fn want_outline(&mut self, ctx: &egui::Context) {
        let Some(d) = self.docs.get(self.active).filter(|d| !d.help) else { return };
        let key = (d.path.clone(), d.text.version);
        if self.outline.key == key || self.lsp.get(&key.0).is_none() {
            return;
        }
        let now = ctx.input(|i| i.time);
        if now - self.outline.asked < 0.5 {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(0.5 - (now - self.outline.asked)));
            return;
        }
        if self.outline.key.0 != key.0 {
            self.outline.list.clear();
        }
        self.sync_lsp();
        if let Some(s) = self.lsp.get(&key.0) {
            s.symbols(&key.0);
        }
        (self.outline.key, self.outline.asked) = (key, now);
    }

    /// Ruta encima del editor: los símbolos que contienen al cursor. Un clic lleva a cada uno.
    pub(crate) fn breadcrumb(&mut self, ui: &mut egui::Ui) {
        self.want_outline(ui.ctx());
        let Some(d) = self.docs.get(self.active).filter(|d| !d.help && d.image.is_none() && d.pdf.is_none()) else { return };
        let cursor = lsp_pos(&d.text.rope, d.cursor());
        let chain: Vec<&forja_lsp::Symbol> = if self.outline.key.0 == d.path {
            self.outline.list.iter().filter(|s| s.range.0 <= cursor && cursor <= s.range.1).collect()
        } else {
            vec![]
        };
        // La ruta, solo si el archivo está en una subcarpeta (si no, repite la pestaña) o hay símbolos que enseñar.
        let rel = self.root.as_ref().and_then(|r| d.path.strip_prefix(r).ok()).filter(|p| p.components().count() > 1);
        if rel.is_none() && chain.is_empty() {
            return;
        }
        let place = rel.map_or(d.name(), |p| p.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join(&format!(" {} ", ph::CARET_RIGHT)));
        let mut go = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let weak = ui.visuals().weak_text_color();
            ui.label(egui::RichText::new(place).color(weak).small());
            for s in &chain {
                ui.label(egui::RichText::new(ph::CARET_RIGHT).color(weak).small());
                if ui.add(egui::Label::new(egui::RichText::new(&s.name).small()).sense(egui::Sense::click())).on_hover_text("Ir aquí").clicked() {
                    go = Some(s.pos);
                }
            }
        });
        if let Some(p) = go {
            let d = &mut self.docs[self.active];
            d.goto = Some(from_lsp(&d.text.rope, p));
        }
    }

    /// Lo que va después de dibujar el editor: ayuda de parámetros, apariciones y la lista de arreglos.
    pub(crate) fn assist(&mut self, ctx: &egui::Context, cursor_rect: Option<egui::Rect>, typed: bool) {
        let Some(d) = self.docs.get(self.active).filter(|d| !d.help && d.image.is_none() && d.pdf.is_none()) else {
            (self.signature, self.actions) = (None, None);
            return;
        };
        let (path, c, version) = (d.path.clone(), d.cursor(), d.text.version);
        let before = (c > 0).then(|| d.text.rope.char(c - 1));
        let line = d.text.rope.char_to_line(c) as u32;
        // Ayuda de parámetros: al abrir un paréntesis o escribir una coma; se quita al cerrarlo o con Esc.
        if typed {
            match before {
                Some('(' | ',') => self.request(Req::Signature),
                Some(')') => self.signature = None,
                _ => {}
            }
        }
        // Se quita al irse a otra línea u otro archivo (y con Esc, en `action_keys`).
        if self.signature.as_ref().is_some_and(|s| s.0 != path || s.1 != line) {
            self.signature = None;
        }
        if let (Some((_, _, label, active)), Some(r)) = (&self.signature, cursor_rect) {
            let mut job = egui::text::LayoutJob::default();
            let font = egui::TextStyle::Monospace.resolve(&ctx.style_of(ctx.theme()));
            let (normal, strong) = (ctx.style_of(ctx.theme()).visuals.text_color(), ctx.style_of(ctx.theme()).visuals.strong_text_color());
            let chars: Vec<char> = label.chars().collect();
            let (a, b) = active.unwrap_or((0, 0));
            for (k, part) in [(0, a.min(chars.len())), (a.min(chars.len()), b.min(chars.len())), (b.min(chars.len()), chars.len())].into_iter().enumerate() {
                let text: String = chars[part.0..part.1].iter().collect();
                let mut f = egui::TextFormat::simple(font.clone(), if k == 1 { strong } else { normal });
                f.underline = if k == 1 { egui::Stroke::new(1.0, strong) } else { egui::Stroke::NONE };
                job.append(&text, 0.0, f);
            }
            egui::Area::new(egui::Id::unique("firma")).fixed_pos(r.left_top() - egui::vec2(0.0, 34.0)).order(egui::Order::Tooltip).interactable(false).show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.label(job);
                });
            });
        }

        // Otras apariciones del símbolo: 0,3 s después de que el cursor se quede quieto.
        let now = ctx.input(|i| i.time);
        let key = (path.clone(), version, c);
        if self.occ.key != key {
            let inside = self.occ.key.0 == path && self.occ.key.1 == version && self.occ.list.iter().any(|&(a, b)| (a..=b).contains(&c));
            if !inside {
                self.occ.list.clear();
            }
            (self.occ.key, self.occ.since, self.occ.asked) = (key, now, inside);
        }
        if !self.occ.asked && self.lsp.get(&path).is_some() {
            if now - self.occ.since >= 0.3 {
                self.occ.asked = true;
                self.request(Req::Highlights);
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(310));
            }
        }

        // Pistas en línea: medio segundo después del último cambio, de todo el archivo. Al escribir se quitan (sus
        // posiciones dejarían de cuadrar) hasta que llegan las nuevas.
        // shortcut: solo en archivos de hasta 5000 líneas; para más, pedir solo las líneas que se ven.
        let lines = self.docs[self.active].text.rope.len_lines();
        if self.docs[self.active].hints_ver != version && lines <= 5000 && self.lsp.get(&path).is_some() {
            if self.hint_wait.0 != version {
                self.hint_wait = (version, now);
                self.docs[self.active].hints.clear();
            }
            if now - self.hint_wait.1 >= 0.5 {
                self.docs[self.active].hints_ver = version;
                self.sync_lsp();
                if let Some(s) = self.lsp.get(&path) {
                    s.hints(&path, (0, lines as u32));
                }
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(510));
            }
        }

        // Lista de arreglos (Ctrl+.): un clic (las teclas, en `action_keys`).
        let Some((apath, list, sel)) = &mut self.actions else { return };
        if *apath != path {
            self.actions = None;
            return;
        }
        let mut pick = None;
        let at = cursor_rect.map_or(egui::pos2(200.0, 200.0), |r| r.left_bottom());
        egui::Area::new(egui::Id::unique("arreglos")).fixed_pos(at).order(egui::Order::Foreground).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                for (i, a) in list.iter().enumerate() {
                    if ui.add(egui::Button::selectable(i == *sel, format!("{}  {}", ph::LIGHTBULB, a.title))).clicked() {
                        pick = Some(i);
                    }
                }
            });
        });
        if let Some(i) = pick {
            self.apply_action(i);
        }
    }

    /// Teclas de la lista de arreglos: ↑↓, Intro y Esc. Va antes que el editor, para que no las reciba él también.
    pub(crate) fn action_keys(&mut self, ctx: &egui::Context) {
        // Antes que nadie se quede el Esc: también cierra la ayuda de parámetros.
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.signature = None;
        }
        let Some((_, list, sel)) = &mut self.actions else { return };
        let key = |k| ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, k));
        let (down, up, enter, esc) = (key(egui::Key::ArrowDown), key(egui::Key::ArrowUp), key(egui::Key::Enter), key(egui::Key::Escape));
        if down {
            *sel = (*sel + 1) % list.len();
        }
        if up {
            *sel = (*sel + list.len() - 1) % list.len();
        }
        if esc {
            self.actions = None;
        } else if enter {
            let i = *sel;
            self.apply_action(i);
        }
    }

    fn apply_action(&mut self, i: usize) {
        let Some((path, mut list, _)) = self.actions.take() else { return };
        let a = list.swap_remove(i);
        if !a.edits.is_empty() {
            self.apply_changes(a.edits, &a.title);
        }
        if let (Some(cmd), Some(s)) = (a.command, self.lsp.get(&path)) {
            s.execute(&cmd);
        }
    }
}
