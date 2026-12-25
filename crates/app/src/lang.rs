//! Ayuda de lenguaje (LSP): peticiones, autocompletado, snippets, info al pasar el ratón, renombrar y esquema.

use super::*;

impl App {
    /// Abre en el servidor LSP los documentos nuevos y le manda los cambios pendientes.
    pub(crate) fn sync_lsp(&mut self) {
        self.lsp.folder = self.root.clone();
        for d in &mut self.docs {
            if let Some((s, lang)) = self.lsp.server(&d.path) {
                if !s.is_open(&d.path) {
                    s.open(&d.path, &lang, &d.text.rope.to_string());
                } else if d.changed {
                    s.change(&d.path, &d.text.rope.to_string());
                }
            }
            d.changed = false;
        }
    }

    pub(crate) fn request(&mut self, req: Req) {
        self.sync_lsp(); // el servidor tiene que ver el texto actual antes de contestar
        let Some(d) = self.docs.get(self.active) else { return };
        let pos = lsp_pos(&d.text.rope, d.cursor());
        let Some(s) = self.lsp.get(&d.path) else {
            // Sin servidor de lenguaje, la lista lleva solo los snippets de las extensiones.
            if matches!(req, Req::Completion) {
                let (path, start) = (d.path.clone(), word_start(&d.text.rope, d.cursor()));
                let items = self.snippet_items(&path);
                if !items.is_empty() {
                    self.popup = Some(Popup { path, start, items, selected: 0 });
                }
            }
            return;
        };
        match req {
            Req::Completion => s.completion(&d.path, pos),
            Req::Definition => s.definition(&d.path, pos),
            Req::Format => s.formatting(&d.path),
            Req::Rename(name) => s.rename(&d.path, pos, &name),
            Req::References => s.references(&d.path, pos),
            Req::Actions => {
                let sel = d.text.primary(0);
                s.code_actions(&d.path, lsp_pos(&d.text.rope, sel.start()), lsp_pos(&d.text.rope, sel.end()));
            }
            Req::Signature => s.signature(&d.path, pos),
            Req::Highlights => s.highlights(&d.path, pos),
        }
    }

    /// Aplica a cada archivo los cambios de un renombrado: en memoria si está abierto, en disco si no.
    /// Aplica cambios del servidor en varios archivos: los abiertos como un paso que se deshace, los demás en disco.
    pub(crate) fn apply_changes(&mut self, changes: Vec<(PathBuf, Vec<forja_lsp::Edit>)>, what: &str) {
        let (mut files, mut edits) = (0, 0);
        for (path, list) in changes.into_iter().filter(|c| !c.1.is_empty()) {
            edits += list.len();
            files += 1;
            if let Some(d) = self.docs.iter_mut().find(|d| d.path == path) {
                apply_lsp(d, &list);
            } else if let Ok((mut text, disk, None)) = disk::read(&path) {
                forja_lsp::apply_edits(&mut text, &list);
                if let Err(e) = disk::write(&path, &text, disk) {
                    self.toasts.error(&format!("No se pudo escribir {}: {e}", path.display()));
                }
            }
        }
        self.toasts.add(format!("{what}: {edits} cambios en {files} archivos"));
    }

    /// Las referencias van a la lista de resultados de la barra lateral.
    pub(crate) fn show_references(&mut self, refs: Vec<(PathBuf, forja_lsp::Pos)>) {
        let hits: Vec<search::Hit> = refs
            .into_iter()
            .map(|(path, (l, c))| {
                let text = match self.docs.iter().find(|d| d.path == path) {
                    Some(d) => d.text.rope.to_string(),
                    None => fs::read_to_string(&path).unwrap_or_default(),
                };
                let line = text.lines().nth(l as usize).unwrap_or("").to_owned();
                let col = forja_lsp::locate(&line, &[(0, 0)], (0, c)).1;
                search::Hit { path, line: l as usize, col, text: line.trim().chars().take(200).collect() }
            })
            .collect();
        self.search.msg = format!("{} referencias", hits.len());
        self.search.hits = hits;
        (self.side, self.side_open) = (Tab::Search, true);
    }

    pub(crate) fn handle_lsp(&mut self) {
        for ev in self.lsp.poll() {
            match ev {
                Event::Completion(path, mut items) => {
                    items.extend(self.snippet_items(&path));
                    let Some(d) = self.docs.get(self.active).filter(|d| d.path == path) else { continue };
                    if !items.is_empty() {
                        self.popup = Some(Popup { path, start: word_start(&d.text.rope, d.cursor()), items, selected: 0 });
                    }
                }
                Event::Definition(path, pos) => {
                    self.mark();
                    self.open(path.clone());
                    if let Some(d) = self.docs.get_mut(self.active).filter(|d| d.path == path) {
                        d.goto = Some(from_lsp(&d.text.rope, pos));
                    }
                }
                Event::Formatting(path, edits) => {
                    if let Some(d) = self.docs.iter_mut().find(|d| d.path == path).filter(|_| !edits.is_empty()) {
                        apply_lsp(d, &edits);
                    }
                }
                Event::Hover(path, pos, text) => {
                    if self.hover.path == path {
                        self.hover.doc = Some((pos, text));
                    }
                }
                Event::Rename(changes) => self.apply_changes(changes, "Cambios del servidor"),
                Event::Actions(path, list) => {
                    if list.is_empty() {
                        self.toasts.add("No hay arreglos ni refactorizaciones aquí");
                    } else if self.docs.get(self.active).is_some_and(|d| d.path == path) {
                        self.actions = Some((path, list, 0));
                    }
                }
                Event::Signature(path, at, label, active) => self.signature = Some((path, at.0, label, active)),
                Event::Highlights(path, at, list) => {
                    let Some(d) = self.docs.get(self.active).filter(|d| d.path == path) else { continue };
                    if lsp_pos(&d.text.rope, d.cursor()) == at {
                        self.occ.list = list.into_iter().map(|(a, b)| (from_lsp(&d.text.rope, a), from_lsp(&d.text.rope, b))).filter(|(a, b)| a < b).collect();
                    }
                }
                Event::WorkspaceSymbols(query, mut list) => {
                    if self.ws_symbols.0 == query {
                        // Primero lo que empieza por lo escrito y lo del proyecto (el servidor da también los de sus bibliotecas).
                        let (q, root) = (query.to_lowercase(), self.root.clone().unwrap_or_default());
                        list.sort_by_key(|s| (!s.name.to_lowercase().starts_with(&q), !s.path.starts_with(&root), s.name.len()));
                        self.ws_symbols.1 = list;
                        (self.lsp.wake)(); // la paleta ya se dibujó en este frame: que vuelva a dibujarse con la lista
                    }
                }
                Event::Hints(path, _, list) => {
                    let Some(d) = self.docs.iter_mut().find(|d| d.path == path) else { continue };
                    let r = &d.text.rope;
                    let mut hints: Vec<_> = list
                        .into_iter()
                        .map(|(p, t)| {
                            let c = from_lsp(r, p);
                            let line = r.char_to_line(c);
                            (line, c - r.line_to_char(line), t)
                        })
                        .collect();
                    hints.sort_by_key(|h| (h.0, h.1));
                    d.hints = hints;
                }
                Event::References(refs) => self.show_references(refs),
                Event::Symbols(path, list) => {
                    if self.outline.key.0 == path {
                        self.outline.list = list;
                    }
                }
                Event::Failed(e) => self.toasts.add(format!("El servidor de lenguaje dice: {e}")),
            }
        }
    }

    /// Lo que se ha escrito desde que se abrió la lista; `None` si el cursor ya salió de esa palabra.
    pub(crate) fn popup_prefix(&self) -> Option<String> {
        let p = self.popup.as_ref()?;
        let d = self.docs.get(self.active).filter(|d| d.path == p.path)?;
        let c = d.cursor();
        if c < p.start || p.start > d.text.len() {
            return None;
        }
        let pre = d.text.rope.slice(p.start..c).to_string();
        pre.chars().all(is_word).then_some(pre)
    }

    pub(crate) fn visible_items(&self, prefix: &str) -> Vec<usize> {
        let pre = prefix.to_lowercase();
        let items = self.popup.as_ref().map_or(&[][..], |p| &p.items);
        items.iter().enumerate().filter(|(_, c)| c.label.to_lowercase().starts_with(&pre)).map(|(i, _)| i).take(50).collect()
    }

    pub(crate) fn accept(&mut self, item: usize) {
        let Some(p) = self.popup.take() else { return };
        let Some(d) = self.docs.get_mut(self.active) else { return };
        let item = &p.items[item];
        // Varias líneas (snippets): las siguientes con la sangría de la línea y los tabuladores como la del archivo.
        // `map` dice dónde queda cada carácter del original, para los huecos.
        let r = &d.text.rope;
        let indent: String = r.line(r.char_to_line(p.start)).chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let unit = forja_core::indent_unit(r);
        let (mut insert, mut map) = (String::new(), Vec::new());
        for ch in item.insert.chars() {
            map.push(insert.chars().count());
            match ch {
                '\t' if item.insert.contains('\n') => insert.push_str(&unit),
                '\n' => {
                    insert.push('\n');
                    insert.push_str(&indent);
                }
                c => insert.push(c),
            }
        }
        let n = insert.chars().count();
        map.push(n);
        let c = d.cursor().max(p.start);
        d.text.replace(0, vec![(p.start, c, insert)]);
        let end = p.start + n;
        d.text.select(0, end, end);
        (d.dirty, d.changed) = (true, true);
        if !item.stops.is_empty() {
            let groups = stop_groups(&item.stops, |i| p.start + map[i.min(n)], end);
            self.snip = Some(SnipRun { path: d.path.clone(), groups, at: 0, len0: d.text.len() });
            self.snip_select();
        }
    }

    /// Selecciona los sitios del hueco actual (varios cursores si se repite). Si es el último, se acaba el recorrido.
    pub(crate) fn snip_select(&mut self) {
        let Some(s) = &mut self.snip else { return };
        let Some(d) = self.docs.get_mut(self.active).filter(|d| d.path == s.path) else { return };
        let sels = s.groups[s.at].iter().map(|&(a, b)| forja_core::Sel::new(a, b)).collect();
        d.text.set_sels(0, sels);
        s.len0 = d.text.len();
        if s.at + 1 == s.groups.len() {
            self.snip = None;
        }
    }

    /// Con huecos pendientes, Tab salta al siguiente y Esc deja de recorrerlos.
    // shortcut: sin Mayús+Tab para volver atrás; si se echa de menos, guardar también los grupos anteriores.
    pub(crate) fn snip_keys(&mut self, ctx: &egui::Context) {
        let Some(s) = &mut self.snip else { return };
        let doc = self.docs.get(self.active).filter(|d| d.path == s.path);
        if doc.is_none() || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.snip = None;
            return;
        }
        if !ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Tab)) {
            return;
        }
        let delta = doc.unwrap().text.len() as isize - s.len0 as isize;
        if shift_groups(&mut s.groups, s.at, delta) {
            s.at += 1;
            self.snip_select();
        } else {
            // Se escribió fuera de los huecos: el Tab hace lo de siempre.
            self.snip = None;
            if let Some(d) = self.docs.get_mut(self.active) {
                d.text.tab(0);
                (d.dirty, d.changed) = (true, true);
            }
        }
    }

    /// Con la lista abierta, flechas/Intro/Tab/Esc son para ella y no llegan al editor.
    pub(crate) fn popup_keys(&mut self, ctx: &egui::Context) {
        let Some(prefix) = self.popup_prefix() else {
            self.popup = None;
            return;
        };
        let visible = self.visible_items(&prefix);
        if visible.is_empty() {
            self.popup = None;
            return;
        }
        let key = |k| ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, k));
        let p = self.popup.as_mut().unwrap();
        p.selected = p.selected.min(visible.len() - 1);
        if key(egui::Key::ArrowDown) { p.selected = (p.selected + 1) % visible.len() }
        if key(egui::Key::ArrowUp) { p.selected = (p.selected + visible.len() - 1) % visible.len() }
        if key(egui::Key::Escape) {
            self.popup = None;
        } else if key(egui::Key::Enter) || key(egui::Key::Tab) {
            let i = visible[p.selected];
            self.accept(i);
        }
    }

    /// Documentación al dejar el ratón medio segundo sobre una palabra; desaparece al moverlo fuera.
    pub(crate) fn hover_ui(&mut self, ctx: &egui::Context, hovered: Option<usize>) {
        let (Some(ch), Some(d)) = (hovered, self.docs.get(self.active)) else {
            self.hover = Hover::default();
            return;
        };
        let now = ctx.input(|i| i.time);
        let h = &mut self.hover;
        // Misma palabra que antes: se mantiene; otra: vuelve a empezar la espera.
        let same_word = h.path == d.path && {
            let (a, b) = (h.ch.min(ch), h.ch.max(ch));
            b < d.text.len() && d.text.rope.slice(a..=b).chars().all(is_word)
        };
        if !same_word {
            *h = Hover { path: d.path.clone(), ch, since: now, asked: false, doc: None };
        }
        if !h.asked {
            if now - h.since < 0.45 {
                ctx.request_repaint_after(std::time::Duration::from_millis(460));
                return;
            }
            h.asked = true;
            let (pos, path) = (lsp_pos(&d.text.rope, ch), d.path.clone());
            self.sync_lsp();
            if let Some(s) = self.lsp.get(&path) {
                s.hover(&path, pos);
            }
            return;
        }
        let Some((_, text)) = &self.hover.doc else { return };
        let Some(p) = ctx.pointer_hover_pos() else { return };
        egui::Area::new(egui::Id::unique("documentacion"))
            .fixed_pos(p + egui::vec2(12.0, 16.0))
            .order(egui::Order::Tooltip)
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(560.0);
                    egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                        egui_commonmark::CommonMarkViewer::new().show(ui, &mut self.md, text);
                    });
                });
            });
    }

    /// F2: abre el cuadro con el nombre actual del símbolo seleccionado para cambiarlo.
    pub(crate) fn start_rename(&mut self) {
        let Some(d) = self.docs.get(self.active) else { return };
        let start = word_start(&d.text.rope, d.cursor());
        let word: String = d.text.rope.chars_at(start).take_while(|&c| is_word(c)).collect();
        if !word.is_empty() {
            self.palette = Some(Palette::new(Mode::Rename, word));
        }
    }

    /// Funciones, clases… del archivo activo según su servidor de lenguaje. Se vuelve a pedir cuando cambia el texto,
    /// como mucho dos veces por segundo; la fila del símbolo donde está el cursor va marcada.
    pub(crate) fn outline_panel(&mut self, ui: &mut egui::Ui) {
        let Some(d) = self.docs.get(self.active).filter(|d| !d.help) else {
            ui.weak("Abre un archivo para ver su esquema.");
            return;
        };
        let (key, cursor) = ((d.path.clone(), d.text.version), lsp_pos(&d.text.rope, d.cursor()));
        if self.lsp.get(&key.0).is_none() {
            ui.weak("Este archivo no tiene servidor de lenguaje, y el esquema sale de él.");
            return;
        }
        let _ = key;
        self.want_outline(ui.ctx());
        let list = &self.outline.list;
        if list.is_empty() {
            ui.weak("Sin símbolos (o el servidor aún no ha contestado).");
            return;
        }
        let here = list.iter().rposition(|s| s.pos <= cursor);
        let mut go = None;
        egui::ScrollArea::both().id_salt("esquema").auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (i, s) in list.iter().enumerate() {
                let icon = match s.kind {
                    5 | 10 | 11 | 23 => ph::CUBE,
                    6 | 9 | 12 => ph::FUNCTION,
                    2..=4 => ph::PACKAGE,
                    14 | 22 => ph::HASH_STRAIGHT,
                    _ => ph::DOT_OUTLINE,
                };
                ui.horizontal(|ui| {
                    ui.add_space(s.depth as f32 * 14.0);
                    let text = format!("{icon}  {}", s.name);
                    if ui.selectable_label(Some(i) == here, text).clicked() {
                        go = Some(s.pos);
                    }
                });
            }
        });
        if let Some(pos) = go {
            self.mark();
            if let Some(d) = self.docs.get_mut(self.active) {
                d.goto = Some(from_lsp(&d.text.rope, pos));
            }
        }
    }
}
