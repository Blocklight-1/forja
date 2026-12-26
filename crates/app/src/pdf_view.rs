//! Visor de PDF: páginas seguidas con zoom, buscar, seleccionar (también entre páginas) y copiar texto, índice,
//! enlaces y contraseñas (abrir con ella, y ponerla o quitarla en una copia nueva). El trabajo lo
//! hace el motor (pdf.rs) en un proceso aparte; aquí solo se guardan las texturas de las páginas que se ven.

use super::*;
use crate::pdf::{self, Opened, Text};
use std::{
    collections::{HashMap, HashSet},
    io::Write,
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc,
};

enum Msg {
    Opened(Opened),
    Page(usize, egui::ColorImage),
    Text(Text),
    /// El PDF tiene contraseña; `true` si la que se dio no valía.
    Password(bool),
    Error(String),
}

/// Espacio entre páginas, en puntos de pantalla.
const GAP: f32 = 12.0;

pub(crate) fn is_pdf(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

pub(crate) struct PdfView {
    child: Arc<Mutex<Option<Child>>>,
    inp: Slot<ChildStdin>,
    rx: mpsc::Receiver<Msg>,
    doc: Option<Opened>,
    error: Option<String>,
    /// Páginas dibujadas que se ven: ancho en píxeles y textura. Las que dejan de verse se sueltan.
    tex: HashMap<usize, (u32, egui::TextureHandle)>,
    asked: HashMap<usize, u32>,
    texts: HashMap<usize, Text>,
    text_asked: HashSet<usize>,
    /// 1.0 = las páginas ocupan el ancho del panel.
    zoom: f32,
    goto: Option<usize>,
    /// Selección: (página, carácter) donde empezó y donde está ahora; puede abarcar varias páginas.
    sel: Option<((usize, usize), (usize, usize))>,
    dragging: bool,
    path: PathBuf,
    wake: Arc<dyn Fn() + Send + Sync>,
    /// Pide la contraseña (`true`: la anterior no valía) y lo que se va escribiendo.
    asking: Option<bool>,
    typed: String,
    /// La contraseña con la que se abrió: solo en memoria, mientras la pestaña está abierta.
    password: Option<String>,
    /// Ventanita de contraseña: nueva y repetida; el trabajo de la copia y su resultado.
    lock: Option<(String, String)>,
    rekey: Option<job::Job<Result<PathBuf, String>>>,
    note: Option<Result<String, String>>,
    query: String,
    hits: Vec<(usize, usize, usize)>,
    hit: usize,
    outline: bool,
    page_now: usize,
}

impl PdfView {
    pub(crate) fn open(path: &Path, wake: Arc<dyn Fn() + Send + Sync>) -> PdfView {
        let (tx, rx) = mpsc::channel();
        let (child, inp): (Arc<Mutex<Option<Child>>>, Slot<ChildStdin>) = Default::default();
        let (c, i, file, w2) = (child.clone(), inp.clone(), path.to_path_buf(), wake.clone());
        std::thread::spawn(move || {
            let send = |m: Msg| {
                let _ = tx.send(m);
                wake();
            };
            let started = pdf::library().and_then(|dll| {
                let exe = std::env::current_exe().map_err(|e| e.to_string())?;
                let mut cmd = Command::new(exe);
                cmd.arg("--motor-pdf").arg(dll).arg(&file).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
                cmd.spawn().map_err(|e| format!("No se pudo arrancar el motor de PDF: {e}"))
            });
            let mut out = match started {
                Ok(mut ch) => {
                    *i.lock().unwrap() = ch.stdin.take();
                    let out = ch.stdout.take().unwrap();
                    *c.lock().unwrap() = Some(ch);
                    out
                }
                Err(e) => return send(Msg::Error(e)),
            };
            while let Ok((tag, data)) = pdf::read_frame(&mut out) {
                let u32_at = |k: usize| u32::from_le_bytes(data[k..k + 4].try_into().unwrap()) as usize;
                send(match tag {
                    b'A' => serde_json::from_slice(&data).map_or_else(|e| Msg::Error(e.to_string()), Msg::Opened),
                    b'P' if data.len() >= 12 && data.len() == 12 + u32_at(4) * u32_at(8) * 4 => {
                        Msg::Page(u32_at(0), egui::ColorImage::from_rgba_unmultiplied([u32_at(4), u32_at(8)], &data[12..]))
                    }
                    b'T' => serde_json::from_slice(&data).map_or_else(|e| Msg::Error(e.to_string()), Msg::Text),
                    b'W' => Msg::Password(data == b"1"),
                    _ => Msg::Error(String::from_utf8_lossy(&data).into_owned()),
                });
            }
        });
        PdfView {
            child,
            inp,
            rx,
            doc: None,
            error: None,
            tex: HashMap::new(),
            asked: HashMap::new(),
            texts: HashMap::new(),
            text_asked: HashSet::new(),
            zoom: 1.0,
            goto: None,
            sel: None,
            dragging: false,
            path: path.to_path_buf(),
            wake: w2,
            asking: None,
            typed: String::new(),
            password: None,
            lock: None,
            rekey: None,
            note: None,
            query: String::new(),
            hits: vec![],
            hit: 0,
            outline: false,
            page_now: 0,
        }
    }

    /// Número de proceso del motor, para el panel de consumo.
    pub(crate) fn pid(&self) -> Option<u32> {
        self.child.lock().unwrap().as_ref().map(Child::id)
    }

    fn ask(&self, line: String) {
        if let Some(inp) = self.inp.lock().unwrap().as_mut() {
            let _ = writeln!(inp, "{line}");
        }
    }

    /// Busca `query` (sin distinguir mayúsculas) en el texto que ya ha llegado de cada página.
    fn find(&mut self) {
        let q: Vec<char> = self.query.trim().chars().flat_map(char::to_lowercase).collect();
        self.hits.clear();
        if q.is_empty() {
            return;
        }
        let mut pages: Vec<&Text> = self.texts.values().collect();
        pages.sort_by_key(|t| t.page);
        for t in pages {
            let low: Vec<char> = t.chars.iter().map(|c| c.0.to_lowercase().next().unwrap_or(c.0)).collect();
            self.hits.extend(low.windows(q.len()).enumerate().filter(|(_, w)| *w == &q[..]).map(|(k, _)| (t.page, k, k + q.len() - 1)));
        }
        self.hit = self.hit.min(self.hits.len().saturating_sub(1));
    }

    /// Caracteres seleccionados de la página `p` (primero y último), si la selección la toca.
    fn sel_in(&self, p: usize) -> Option<(usize, usize)> {
        sel_range(self.sel?, p, self.texts.get(&p)?.chars.len())
    }

    fn selected_text(&self) -> Option<String> {
        let (a, b) = self.sel?;
        let mut s = String::new();
        for p in a.0.min(b.0)..=a.0.max(b.0) {
            let (Some((x, y)), Some(t)) = (self.sel_in(p), self.texts.get(&p)) else { continue };
            if !s.is_empty() && !s.ends_with('\n') {
                s.push('\n'); // otra página
            }
            let mut prev: Option<[f32; 4]> = None;
            for (c, r) in &t.chars[x..=y] {
                // Un carácter más abajo que el anterior empieza línea.
                if prev.is_some_and(|q| r[1] > q[3] - 1.0) && !s.ends_with('\n') {
                    s.push('\n');
                }
                if *c != '\r' && *c != '\n' {
                    s.push(*c);
                }
                prev = Some(*r);
            }
        }
        Some(s)
    }

    /// Copia del PDF al lado del original con la contraseña nueva (o sin ninguna, si `new` está vacía), en otro
    /// proceso (`forja --pdf-clave`). El original no se toca.
    fn start_rekey(&mut self, new: String) {
        let stem = self.path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let out = self.path.with_file_name(format!("{stem} ({}).pdf", if new.is_empty() { "sin contraseña" } else { "protegido" }));
        if out.exists() {
            self.note = Some(Err(format!("Ya existe {}: bórralo o cámbialo de nombre antes", out.display())));
            return;
        }
        let (input, old) = (self.path.clone(), self.password.clone().unwrap_or_default());
        self.rekey = Some(job::Job::spawn("Creando la copia del PDF", self.wake.clone(), move |_| {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let mut child = Command::new(exe).arg("--pdf-clave").arg(&input).arg(&out).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
            let _ = writeln!(child.stdin.take().unwrap(), "{old}\n{new}");
            let res = child.wait_with_output().map_err(|e| e.to_string())?;
            if res.status.success() { Ok(out) } else { Err(String::from_utf8_lossy(&res.stderr).into_owned()) }
        }));
    }

    /// Pedir la contraseña al abrir.
    fn password_ui(&mut self, ui: &mut egui::Ui) {
        if let Some(wrong) = self.asking {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.strong(format!("{} Este PDF tiene contraseña", ph::LOCK));
                if wrong {
                    ui.colored_label(ui.visuals().error_fg_color, "No es correcta. Prueba otra vez.");
                }
                ui.horizontal(|ui| {
                    let r = ui.add(egui::TextEdit::singleline(&mut self.typed).password(true).hint_text("Contraseña").desired_width(220.0));
                    if ui.memory(|m| m.focused().is_none()) {
                        r.request_focus();
                    }
                    let go = ui.button("Abrir").clicked() || ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if go && !self.typed.is_empty() {
                        let pw = std::mem::take(&mut self.typed);
                        self.ask(format!("clave {pw}"));
                        (self.password, self.asking) = (Some(pw), None);
                    }
                });
                ui.weak("No se guarda: al cerrar la pestaña, se olvida.");
            });
        }
    }

    /// El cuadro del candado: poner o quitar la contraseña en una copia, y cómo fue.
    fn lock_ui(&mut self, ui: &mut egui::Ui) {
        if let Some(j) = &self.rekey {
            j.ui(ui);
            if let Some(r) = j.take() {
                self.note = Some(r.map(|p| format!("Copia creada: {}", p.display())));
                self.rekey = None;
            }
        }
        if let Some(n) = &self.note {
            match n {
                Ok(t) => ui.weak(t),
                Err(e) => ui.colored_label(ui.visuals().error_fg_color, e),
            };
        }
        let Some((new, again)) = &mut self.lock else { return };
        let mut action = None;
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.label("Se crea una copia al lado; el original no se toca.");
            if self.password.is_some() && ui.button(format!("{} Guardar una copia sin contraseña", ph::LOCK_OPEN)).clicked() {
                action = Some(String::new());
            }
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(new).password(true).hint_text("Contraseña nueva").desired_width(160.0));
                ui.add(egui::TextEdit::singleline(again).password(true).hint_text("Repítela").desired_width(160.0));
                let ok = !new.is_empty() && new == again;
                if ui.add_enabled(ok, egui::Button::new(format!("{} Crear copia protegida", ph::LOCK))).clicked() {
                    action = Some(new.clone());
                }
            });
            if !new.is_empty() && !again.is_empty() && new != again {
                ui.colored_label(ui.visuals().warn_fg_color, "No coinciden.");
            }
        });
        if let Some(pw) = action {
            self.lock = None;
            self.start_rekey(pw);
        }
    }

    pub(crate) fn ui(&mut self, ui: &mut egui::Ui) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Opened(o) => self.doc = Some(o),
                Msg::Page(i, img) => {
                    let w = img.width() as u32;
                    self.asked.remove(&i);
                    self.tex.insert(i, (w, ui.ctx().load_texture(format!("pdf-{i}"), img, egui::TextureOptions::LINEAR)));
                }
                Msg::Text(t) => {
                    self.texts.insert(t.page, t);
                    self.find();
                }
                Msg::Password(wrong) => (self.asking, self.password) = (Some(wrong), None),
                Msg::Error(e) => self.error = Some(e),
            }
        }
        self.password_ui(ui);
        if let Some(e) = &self.error {
            crate::parts::error_label(ui, "No se pudo abrir el PDF", e);
            if self.doc.is_none() {
                return;
            }
        }
        let Some(n) = self.doc.as_ref().map(|d| d.pages.len()) else {
            if self.asking.is_none() {
                ui.weak("Abriendo el PDF…");
            }
            return;
        };
        let has_outline = self.doc.as_ref().is_some_and(|d| !d.outline.is_empty());

        // Barra: índice, página, zoom y buscar.
        ui.horizontal(|ui| {
            if has_outline && ui.selectable_label(self.outline, ph::LIST_BULLETS).on_hover_text("Índice").clicked() {
                self.outline = !self.outline;
            }
            ui.weak(format!("Página {} de {n}", self.page_now + 1));
            ui.separator();
            let tip = if self.password.is_some() { "Quitar o cambiar la contraseña, en una copia" } else { "Poner contraseña, en una copia" };
            if ui.selectable_label(self.lock.is_some(), if self.password.is_some() { ph::LOCK } else { ph::LOCK_OPEN }).on_hover_text(tip).clicked() {
                self.lock = if self.lock.is_some() { None } else { Some(Default::default()) };
                self.note = None;
            }
            if parts::icon_button(ui, ph::MAGNIFYING_GLASS_MINUS, "Alejar (Ctrl+rueda)").clicked() {
                self.zoom = (self.zoom * 0.8).max(0.2);
            }
            if ui.selectable_label(self.zoom == 1.0, format!("{:.0} %", self.zoom * 100.0)).on_hover_text("Al ancho del panel").clicked() {
                self.zoom = 1.0;
            }
            if parts::icon_button(ui, ph::MAGNIFYING_GLASS_PLUS, "Acercar (Ctrl+rueda)").clicked() {
                self.zoom = (self.zoom * 1.25).min(5.0);
            }
            ui.separator();
            let r = ui.add(egui::TextEdit::singleline(&mut self.query).hint_text("Buscar en el PDF").desired_width(180.0));
            if r.changed() {
                // Para buscar hace falta el texto de todas las páginas: se pide una vez.
                for p in 0..n {
                    if self.text_asked.insert(p) {
                        self.ask(format!("texto {p}"));
                    }
                }
                (self.hit, self.sel) = (0, None);
                self.find();
                self.goto = self.hits.first().map(|h| h.0);
            }
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if !self.query.trim().is_empty() {
                ui.weak(if self.hits.is_empty() { "Sin resultados".to_owned() } else { format!("{} de {}", self.hit + 1, self.hits.len()) });
                let (up, down) = (parts::icon_button(ui, ph::CARET_UP, "Anterior").clicked(), parts::icon_button(ui, ph::CARET_DOWN, "Siguiente (Intro)").clicked() || enter);
                if (up || down) && !self.hits.is_empty() {
                    let k = self.hits.len();
                    self.hit = if down { (self.hit + 1) % k } else { (self.hit + k - 1) % k };
                    self.goto = Some(self.hits[self.hit].0);
                }
                if enter {
                    r.request_focus();
                }
            }
        });

        self.lock_ui(ui);

        if self.outline && has_outline {
            egui::Panel::left(ui.scope_id().with("indice")).resizable(true).default_size(220.0).show(ui, |ui| {
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    for (depth, title, page) in &self.doc.as_ref().unwrap().outline {
                        ui.horizontal(|ui| {
                            ui.add_space(*depth as f32 * 12.0);
                            let b = ui.add(egui::Button::selectable(false, title).truncate());
                            if let (true, Some(p)) = (b.clicked(), page) {
                                self.goto = Some(*p);
                            }
                        });
                    }
                });
            });
        }

        let zoom = ui.input(|i| i.zoom_delta());
        if zoom != 1.0 && ui.rect_contains_pointer(ui.available_rect_before_wrap()) {
            self.zoom = (self.zoom * zoom).clamp(0.2, 5.0);
        }
        // Copiar lo seleccionado.
        if ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy))) {
            if let Some(s) = self.selected_text() {
                ui.ctx().copy_text(s);
            }
        }

        let pages = self.doc.as_ref().unwrap().pages.clone();
        let avail = ui.available_width() - 2.0 * GAP;
        let w = (avail * self.zoom).max(80.0);
        let scale: Vec<f32> = pages.iter().map(|p| w / p[0].max(1.0)).collect();
        let mut tops = Vec::with_capacity(n);
        let mut y = GAP;
        for (p, s) in pages.iter().zip(&scale) {
            tops.push(y);
            y += p[1] * s + GAP;
        }
        let goto = self.goto.take();
        let ppp = ui.ctx().pixels_per_point();
        let sel_fill = ui.visuals().selection.bg_fill.gamma_multiply(0.6);
        let hit_fill = egui::Color32::from_rgba_unmultiplied(255, 200, 0, 90);
        egui::ScrollArea::both().auto_shrink(false).show_viewport(ui, |ui, vp| {
            let (rect, _) = ui.allocate_exact_size(egui::vec2((w + 2.0 * GAP).max(ui.available_width()), y), egui::Sense::hover());
            let left = rect.min.x + ((rect.width() - w) / 2.0).max(GAP);
            let mut visible = HashSet::new();
            for i in 0..n {
                let page = egui::Rect::from_min_size(egui::pos2(left, rect.min.y + tops[i]), egui::vec2(w, pages[i][1] * scale[i]));
                if goto == Some(i) {
                    ui.scroll_to_rect(page, Some(egui::Align::TOP));
                }
                let local = page.translate(-rect.min.to_vec2());
                if !local.intersects(vp) {
                    continue;
                }
                visible.insert(i);
                // Dibujada al ancho que se ve; mientras llega, la de antes estirada o una hoja en blanco.
                let want = (w * ppp).round() as u32;
                let fresh = self.tex.get(&i).is_some_and(|t| t.0.abs_diff(want) * 10 <= want);
                if !fresh && self.asked.get(&i) != Some(&want) {
                    self.asked.insert(i, want);
                    self.ask(format!("pagina {i} {want}"));
                }
                if self.text_asked.insert(i) {
                    self.ask(format!("texto {i}"));
                }
                let painter = ui.painter();
                painter.rect_filled(page.expand(1.0), 0.0, ui.visuals().widgets.noninteractive.bg_stroke.color);
                painter.rect_filled(page, 0.0, egui::Color32::WHITE);
                if let Some((_, t)) = self.tex.get(&i) {
                    painter.image(t.id(), page, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
                }
                let s = scale[i];
                let to_screen = |r: &[f32; 4]| egui::Rect::from_min_max(page.min + egui::vec2(r[0], r[1]) * s, page.min + egui::vec2(r[2], r[3]) * s);
                let Some(text) = self.texts.get(&i) else { continue };
                for &(p, a, b) in self.hits.iter().filter(|h| h.0 == i) {
                    let current = self.hits.get(self.hit) == Some(&(p, a, b));
                    for (_, r) in &text.chars[a..=b] {
                        painter.rect_filled(to_screen(r), 1.0, if current { hit_fill.gamma_multiply(2.5) } else { hit_fill });
                    }
                }
                if let Some((a, b)) = self.sel_in(i) {
                    for (_, r) in &text.chars[a..=b] {
                        painter.rect_filled(to_screen(r), 0.0, sel_fill);
                    }
                }
                // Ratón: enlaces con un clic, texto arrastrando.
                let resp = ui.interact(page, ui.scope_id().with(("pdf", i)), egui::Sense::click_and_drag());
                let near_at = |pos: egui::Pos2| {
                    let pt = (pos - page.min) / s;
                    let d = |r: &[f32; 4]| (pt.x - pt.x.clamp(r[0], r[2])).abs() * 0.2 + (pt.y - pt.y.clamp(r[1], r[3])).abs();
                    (0..text.chars.len()).min_by(|&a, &b| d(&text.chars[a].1).total_cmp(&d(&text.chars[b].1)))
                };
                // Arrastrando desde otra página: el extremo sigue al ratón por la página en la que está (y el hueco
                // de encima cuenta como su principio).
                if let (true, Some(p)) = (self.dragging, ui.input(|i| i.pointer.hover_pos())) {
                    if p.y >= page.min.y - GAP && p.y <= page.max.y {
                        if let (Some(sel), Some(c)) = (self.sel.as_mut(), near_at(p.max(page.min))) {
                            sel.1 = (i, c);
                        }
                    }
                }
                let Some(pos) = resp.interact_pointer_pos().or(resp.hover_pos()) else { continue };
                let pt = (pos - page.min) / s;
                let link = text.links.iter().find(|l| pt.x >= l.0[0] && pt.x <= l.0[2] && pt.y >= l.0[1] && pt.y <= l.0[3]);
                if let Some(l) = link {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    if let Some(u) = &l.2 {
                        resp.clone().on_hover_text_at_pointer(u);
                    }
                } else if !text.chars.is_empty() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
                }
                if resp.clicked() {
                    self.sel = None;
                    match link {
                        Some((_, Some(p), _)) => self.goto = Some(*p),
                        Some((_, None, Some(u))) => ui.ctx().open_url(egui::OpenUrl::new_tab(u)),
                        _ => {}
                    }
                } else if resp.drag_started() {
                    self.sel = near_at(pos).map(|c| ((i, c), (i, c)));
                    self.dragging = true;
                }
            }
            if !ui.input(|i| i.pointer.primary_down()) {
                self.dragging = false;
            }
            // Solo se guardan las páginas que se ven.
            self.tex.retain(|i, _| visible.contains(i));
            if let Some(first) = visible.iter().min() {
                self.page_now = (*first..=*visible.iter().max().unwrap()).find(|&i| rect.min.y + tops[i] + pages[i][1] * scale[i] / 2.0 >= rect.min.y + vp.min.y).unwrap_or(*first);
            }
        });
    }
}

/// Tramo (primer y último carácter) de la página `p`, de `len` caracteres, dentro de una selección que va de un
/// (página, carácter) a otro en cualquier sentido.
fn sel_range((a, b): ((usize, usize), (usize, usize)), p: usize, len: usize) -> Option<(usize, usize)> {
    let (start, end) = (a.min(b), a.max(b));
    if p < start.0 || p > end.0 || len == 0 {
        return None;
    }
    Some((if p == start.0 { start.1.min(len - 1) } else { 0 }, if p == end.0 { end.1.min(len - 1) } else { len - 1 }))
}

#[cfg(test)]
mod tests {
    #[test]
    fn selection_across_pages() {
        let sel = ((3, 5), (1, 2)); // arrastrada hacia arriba
        assert_eq!(super::sel_range(sel, 1, 10), Some((2, 9)));
        assert_eq!(super::sel_range(sel, 2, 10), Some((0, 9)), "una página entera en medio");
        assert_eq!(super::sel_range(sel, 3, 4), Some((0, 3)));
        assert_eq!(super::sel_range(sel, 0, 10), None);
        assert_eq!(super::sel_range(((0, 4), (0, 1)), 0, 10), Some((1, 4)));
    }
}

impl Drop for PdfView {
    /// Al cerrar la pestaña: se cierra la entrada del motor (acaba solo) y, por si acaso, se mata.
    fn drop(&mut self) {
        self.inp.lock().unwrap().take();
        if let Some(mut c) = self.child.lock().unwrap().take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}
