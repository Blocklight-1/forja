//! Editor de código propio sobre `forja-core`: maqueta, colorea y dibuja solo las líneas que se ven.

use crate::{Doc, parts::ph, severity_color};
use eframe::egui::{
    self, Align2, Color32, Event, FontId, Galley, ImeEvent, Key, Modifiers, Pos2, Rect, Sense, Stroke, TextFormat,
    pos2,
    text::{CCursor, LayoutJob},
    vec2,
};
use forja_core::{Buffer, Sel, bracket_pair, can_fold, comment_tokens, from_lsp, is_word, line_len};
use forja_lsp::Diagnostic;
use std::sync::Arc;

/// Clave de memoria con la que la ventana pide el foco para el editor (F6, Ctrl+1, cambiar de pestaña).
pub const FOCUS: &str = "forja:foco-editor";

/// Lo que el editor toma de la apariencia.
pub struct Opts {
    pub theme: String,
    /// Alto de línea en puntos.
    pub line_height: f32,
    pub numbers: bool,
    /// Ajuste de línea (Alt+Z): las líneas largas siguen debajo en vez de salirse por la derecha.
    pub wrap: bool,
}

/// Línea del documento que se ve en la fila `row`, saltando las plegadas (`hidden`, ordenadas).
fn line_of_row(hidden: &[(usize, usize)], row: usize) -> usize {
    let mut l = row;
    for &(a, b) in hidden {
        if a > l {
            break;
        }
        l += b - a + 1;
    }
    l
}

/// Fila en pantalla de una línea; si está oculta, la de su línea plegada.
fn row_of_line(hidden: &[(usize, usize)], line: usize) -> usize {
    let mut r = line;
    for &(a, b) in hidden {
        if b < line {
            r -= b - a + 1;
        } else {
            if a <= line {
                r -= line - a + 1;
            }
            break;
        }
    }
    r
}

/// Líneas con más caracteres que esto solo se maquetan en el tramo que se ve: una línea de 70 000 caracteres
/// entera son decenas de MB de glifos y vértices, y dibujarla en cada frame atasca el desplazamiento.
const LONG: usize = 2000;

/// Columnas `(desde, hasta)` que se maquetan de una línea de `n` caracteres si se ven las columnas `vis`.
/// Van en bloques de 256 para que egui reutilice lo maquetado mientras se desplaza en horizontal.
fn window(n: usize, vis: (usize, usize)) -> (usize, usize) {
    if n <= LONG {
        return (0, n);
    }
    let c0 = (vis.0.saturating_sub(64) / 256 * 256).min(n);
    (c0, ((vis.1 + 64) / 256 * 256 + 256).clamp(c0, n))
}

/// Una línea maquetada: entera, o solo `c0..c0 + len` si es larga. Fuera de ese tramo se supone que cada
/// carácter mide `cw`.
// shortcut: en líneas largas con tabuladores o caracteres anchos antes del tramo visible, las x son aproximadas.
struct Row {
    g: Arc<Galley>,
    c0: usize,
    len: usize,
    cw: f32,
}

impl Row {
    /// x de la columna `col`, desde donde empieza el texto.
    fn x(&self, col: usize) -> f32 {
        let start = self.c0 as f32 * self.cw;
        if col < self.c0 {
            col as f32 * self.cw
        } else if col <= self.c0 + self.len {
            start + self.g.pos_from_cursor(CCursor::new(col - self.c0)).min.x
        } else {
            start + self.g.size().x + (col - self.c0 - self.len) as f32 * self.cw
        }
    }

    /// Columna más cercana a `x` (puede pasar del final de la línea).
    fn col(&self, x: f32, lh: f32) -> usize {
        let start = self.c0 as f32 * self.cw;
        let rel = x - start;
        if rel < 0.0 {
            (x / self.cw).round().max(0.0) as usize
        } else if rel > self.g.size().x {
            self.c0 + self.len + ((rel - self.g.size().x) / self.cw).round() as usize
        } else {
            self.c0 + usize::from(self.g.cursor_from_pos(vec2(rel, lh * 0.5)).index)
        }
    }
}

/// Colores de los paréntesis según lo anidados que están.
const BRACKETS: [Color32; 3] = [Color32::from_rgb(0xC0, 0x84, 0x1A), Color32::from_rgb(0x2B, 0x93, 0x86), Color32::from_rgb(0x95, 0x63, 0xC4)];

fn bracket_delta(c: char) -> i32 {
    match c {
        '(' | '[' | '{' => 1,
        ')' | ']' | '}' => -1,
        _ => 0,
    }
}

/// Profundidad de paréntesis al empezar `line`, calculando (y guardando) lo que falte desde la última conocida.
// shortcut: cuenta también los de cadenas y comentarios; para afinarlo, guardar en los tramos de color si son de código.
fn depth_at(d: &mut Doc, line: usize) -> i32 {
    while d.depths.len() <= line {
        let l = d.depths.len() - 1;
        let next = d.depths[l] + d.text.rope.line(l).chars().map(bracket_delta).sum::<i32>();
        d.depths.push(next);
    }
    d.depths[line]
}

/// Una línea con sus colores (si ya están), sin el salto; si es larga, solo el tramo de las columnas `vis`.
/// Con `depth` (profundidad al empezar la línea), los paréntesis de código van de colores.
/// egui guarda en caché el resultado por contenido.
#[allow(clippy::too_many_arguments)]
fn lay(ui: &egui::Ui, d: &Doc, line: usize, font: &FontId, plain: Color32, lh: f32, cw: f32, vis: (usize, usize), depth: Option<i32>, seg: Option<(usize, usize)>) -> Row {
    let r = &d.text.rope;
    let a = r.line_to_char(line);
    let (c0, c1) = seg.unwrap_or_else(|| window(line_len(r, line), vis));
    let text = r.slice(a + c0..a + c1).to_string();
    // Los tramos de color van en bytes desde el principio de la línea.
    let skip = r.char_to_byte(a + c0) - r.char_to_byte(a);
    let fmt = |color: Color32, italics: bool, underline: bool| TextFormat {
        line_height: Some(lh),
        italics,
        underline: if underline { Stroke::new(1.0, color) } else { Stroke::NONE },
        ..TextFormat::simple(font.clone(), color)
    };
    let mut job = LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    let mut depth = depth.map(|d0| d0 + r.slice(a..a + c0).chars().map(bracket_delta).sum::<i32>());
    // Un tramo de texto; con colores de paréntesis, partido en cada uno. Los tramos que parecen cadena o
    // comentario (llevan comillas o empiezan como un comentario) se dejan como están.
    let mut push = |job: &mut LayoutJob, s: &str, f: TextFormat| {
        let code = !s.contains(['"', '\'', '`']) && !["//", "/*", "#", "--", "<!--"].iter().any(|c| s.trim_start().starts_with(c));
        let Some(dp) = depth.as_mut() else { return job.append(s, 0.0, f) };
        let mut start = 0;
        for (i, ch) in s.char_indices() {
            let delta = bracket_delta(ch);
            if delta == 0 {
                continue;
            }
            if !code {
                *dp += delta;
                continue;
            }
            if i > start {
                job.append(&s[start..i], 0.0, f.clone());
            }
            let level = if delta < 0 { *dp - 1 } else { *dp };
            job.append(&s[i..i + 1], 0.0, TextFormat { color: BRACKETS[level.rem_euclid(3) as usize], ..f.clone() });
            *dp += delta;
            start = i + 1;
        }
        if start < s.len() {
            job.append(&s[start..], 0.0, f);
        }
    };
    let (mut b, mut pos) = (0, 0);
    for s in d.colors.line(line).unwrap_or_default() {
        let (sa, se) = (pos, pos + s.len as usize);
        pos = se;
        if se <= skip {
            continue;
        }
        let e = (se - skip).min(text.len());
        if sa.saturating_sub(skip) > b || !text.is_char_boundary(e) {
            break; // colores de otra versión del texto: el resto va sin colores hasta el próximo frame
        }
        if e > b {
            push(&mut job, &text[b..e], fmt(s.color, s.italic, s.underline));
        }
        b = e;
        if b == text.len() {
            break;
        }
    }
    if b < text.len() || text.is_empty() {
        push(&mut job, &text[b..], fmt(plain, false, false));
    }
    // Pistas en línea: un hueco antes del carácter de su columna (se pinta encima, en `editor`). Así las columnas
    // y los clics siguen cuadrando con el texto.
    let i0 = d.hints.partition_point(|h| h.0 < line);
    for (_, col, hint) in d.hints[i0..].iter().take_while(|h| h.0 == line).filter(|h| (c0..=c1).contains(&h.1)) {
        let w = hint_width(ui, hint, font);
        let at = egui::text::ByteIndex(text.char_indices().nth(col - c0).map_or(text.len(), |(i, _)| i));
        match job.sections.iter().position(|s| s.byte_range.contains(&at)) {
            Some(i) if job.sections[i].byte_range.start == at => job.sections[i].leading_space += w,
            Some(i) => {
                let mut second = job.sections[i].clone();
                (second.byte_range.start, second.leading_space) = (at, w);
                job.sections[i].byte_range.end = at;
                job.sections.insert(i + 1, second);
            }
            None => {
                let mut end = job.sections.last().cloned().unwrap_or_else(|| egui::text::LayoutSection { leading_space: 0.0, wrap_indent: 0.0, byte_range: egui::text::ByteIndex(0)..egui::text::ByteIndex(0), format: fmt(plain, false, false) });
                (end.byte_range, end.leading_space) = (egui::text::ByteIndex(text.len())..egui::text::ByteIndex(text.len()), w);
                job.sections.push(end);
            }
        }
    }
    Row { g: ui.fonts_mut(|f| f.layout_job(job)), c0, len: c1 - c0, cw }
}

/// «hace 3 días», «hace 2 meses»… de una diferencia en segundos.
fn ago(secs: i64) -> String {
    let (n, unit) = match secs.max(0) {
        s if s < 3600 => (s / 60, "minuto"),
        s if s < 86_400 => (s / 3600, "hora"),
        s if s < 30 * 86_400 => (s / 86_400, "día"),
        s if s < 365 * 86_400 => (s / (30 * 86_400), "mes"),
        s => (s / (365 * 86_400), "año"),
    };
    let plural = if n == 1 { "" } else if unit == "mes" { "es" } else { "s" };
    format!("hace {n} {unit}{plural}")
}

/// Letra de las pistas en línea: algo menor que la del código.
fn hint_font(font: &FontId) -> FontId {
    FontId::new(font.size * 0.85, font.family.clone())
}

/// Ancho del hueco de una pista: su texto más un poco de margen a cada lado.
fn hint_width(ui: &egui::Ui, hint: &str, font: &FontId) -> f32 {
    ui.fonts_mut(|f| f.layout_no_wrap(hint.to_owned(), hint_font(font), Color32::WHITE).size().x) + 6.0
}

/// Teclas del editor. `true` si cambió el texto o algún cursor.
/// `wrap`: columnas de cada fila con el ajuste de línea (↑↓ van entonces por filas).
#[allow(clippy::too_many_arguments)]
fn key_press(b: &mut Buffer, v: usize, key: Key, m: Modifiers, page: isize, ro: bool, comment: (&str, &str), wrap: Option<(usize, forja_core::ColsOf)>) -> bool {
    let (ctrl, shift, alt) = (m.command, m.shift, m.alt);
    // Los del editor configurables (Ajustes › Atajos).
    if let Some(id) = crate::keys::editor_action(key, m) {
        // Solo lectura: se puede mover el cursor y seleccionar, nada más.
        if ro && matches!(id, "comentar" | "subir-lineas" | "bajar-lineas" | "duplicar-lineas") {
            return false;
        }
        match id {
            "sig-coincidencia" => return b.add_next(v).is_some(),
            "todas-coincidencias" => return b.select_all_matches(v),
            "comentar" => { b.toggle_comment(v, comment); }
            "subir-lineas" => { b.move_lines(v, true); }
            "bajar-lineas" => { b.move_lines(v, false); }
            "duplicar-lineas" => { b.duplicate_lines(v); }
            "cursor-arriba" => { b.add_cursor_vertical(v, false); }
            "cursor-abajo" => { b.add_cursor_vertical(v, true); }
            _ => return false,
        }
        return true;
    }
    if ro && matches!(key, Key::Backspace | Key::Delete | Key::Enter | Key::Tab | Key::Z | Key::Y) {
        return false;
    }
    let vert = |b: &mut Buffer, n: isize| match wrap {
        Some((w, cols_of)) => b.vertical_rows(v, shift, n, w, cols_of),
        None => b.vertical(v, shift, n),
    };
    match key {
        Key::ArrowLeft => b.left(v, shift, ctrl),
        Key::ArrowRight => b.right(v, shift, ctrl),
        Key::ArrowUp | Key::ArrowDown if ctrl || alt => return false,
        Key::ArrowUp => vert(b, -1),
        Key::ArrowDown => vert(b, 1),
        Key::PageUp => vert(b, -page),
        Key::PageDown => vert(b, page),
        Key::Home if ctrl => b.edge(v, shift, false),
        Key::End if ctrl => b.edge(v, shift, true),
        Key::Home => b.home(v, shift),
        Key::End => b.end(v, shift),
        Key::Backspace => b.backspace(v, ctrl),
        Key::Delete => b.delete(v, ctrl),
        Key::Enter if !ctrl && !alt => b.enter(v),
        Key::Tab if shift && !ctrl => b.indent(v, true),
        Key::Tab if !ctrl && !alt => b.tab(v),
        Key::Escape => return b.single(v),
        Key::A if ctrl && !alt => b.select_all(v),
        Key::Z if ctrl && shift => return b.redo(v),
        Key::Z if ctrl && !alt => return b.undo(v),
        Key::Y if ctrl && !alt => return b.redo(v),
        _ => return false,
    }
    true
}

/// Un evento con el editor enfocado. `true` si cambió el texto o algún cursor.
#[allow(clippy::too_many_arguments)]
fn handle(ui: &egui::Ui, b: &mut Buffer, v: usize, e: &Event, page: isize, preedit: &mut Option<String>, ro: bool, comment: (&str, &str), wrap: Option<(usize, forja_core::ColsOf)>) -> bool {
    match e {
        Event::Text(_) | Event::Paste(_) | Event::Ime(_) if ro => return false,
        Event::Text(t) if t != "\n" && t != "\r" => b.type_text(v, t),
        Event::Paste(t) => b.paste(v, &t.replace("\r\n", "\n")),
        Event::Copy | Event::Cut => {
            let s = b.selected_text(v);
            if s.is_empty() {
                return false;
            }
            ui.ctx().copy_text(s);
            if matches!(e, Event::Cut) && !ro {
                b.paste(v, "");
            }
        }
        // La composición del IME (tildes con teclados asiáticos o el de Windows) se dibuja encima del cursor y
        // solo entra en el texto al confirmarla, así no ensucia el deshacer.
        Event::Ime(ImeEvent::Preedit { text, .. }) => *preedit = Some(text.clone()).filter(|t| !t.is_empty()),
        Event::Ime(ImeEvent::Commit(t)) => {
            *preedit = None;
            if t.is_empty() || t == "\n" || t == "\r" {
                return false;
            }
            b.type_text(v, t);
        }
        Event::Key { key, pressed: true, modifiers, .. } => return key_press(b, v, *key, *modifiers, page, ro, comment, wrap),
        _ => return false,
    }
    true
}

/// Dibuja y edita una vista (`pane` 0 o 1) del documento. Devuelve el rectángulo del cursor en pantalla
/// (para la lista de autocompletado), si se cambió el texto y el carácter de una palabra bajo el ratón.
#[allow(clippy::too_many_arguments)]
pub fn editor(
    ui: &mut egui::Ui,
    d: &mut Doc,
    hl: &forja_syntax::Highlighter,
    diags: &[Diagnostic],
    opts: &Opts,
    marks: &[(usize, usize)],
    current: Option<(usize, usize)>,
    occ: &[(usize, usize)],
    pane: u8,
) -> (Rect, bool, Option<usize>) {
    let v = pane as usize;
    let id = ui.make_persistent_id((&d.path, pane));
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let lh = opts.line_height;
    let char_w = ui.fonts_mut(|f| f.glyph_width(&font, '0'));
    // Columnas de un carácter al partir filas: lo que mide con la fuente frente a un «0» (un carácter sin glifo sale
    // como un cuadro de una columna). El tabulador, 4, como lo dibuja egui.
    let ctx = ui.ctx().clone();
    let cols_of = &|c: char| match c {
        '\t' => 4,
        c if c.is_ascii() => 1,
        c => (ctx.fonts_mut(|f| f.glyph_width(&font, c)) / char_w).round().max(1.0) as usize,
    };
    let version = d.text.version;

    let goto = d.goto.take();
    let reveal = d.reveal.take();
    if let Some(c) = goto {
        d.text.select(v, c, c);
        ui.memory_mut(|m| m.request_focus(id));
    }
    if pane == 0 && ui.data_mut(|m| m.remove_temp::<bool>(egui::Id::NULL.with(FOCUS))).is_some() {
        ui.memory_mut(|m| m.request_focus(id));
    }
    if let Some((a, b)) = reveal {
        d.text.select(v, a, b);
    }
    let center = goto.is_some() || reveal.is_some();
    let mut moved = center;
    let focused = ui.memory(|m| m.has_focus(id));
    let mut preedit: Option<String> = ui.data(|m| m.get_temp(id)).flatten();
    if focused {
        let filter = egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true };
        ui.memory_mut(|m| m.set_focus_lock_filter(id, filter));
        let page = ((ui.available_height() / lh) as isize - 2).max(1);
        let ext = d.path.extension().or(d.path.file_name()).unwrap_or_default().to_string_lossy().into_owned();
        let comment = comment_tokens(&ext);
        // Ancho de fila del frame anterior: el de este se calcula después, al dibujar.
        let wrap = d.wrapped.as_ref().filter(|_| opts.wrap).map(|w| (w.1, cols_of as forja_core::ColsOf));
        let locked = d.locked();
        for e in ui.input(|i| i.filtered_events(&filter)) {
            moved |= handle(ui, &mut d.text, v, &e, page, &mut preedit, locked, comment, wrap);
        }
    }
    if moved {
        d.text.unfold_cursors(v);
    }
    let typed = d.text.version != version;
    if typed {
        (d.dirty, d.changed) = (true, true);
    }
    if let Some(l) = d.text.take_changed() {
        d.colors.invalidate(l);
        d.depths.truncate(l + 1);
    }

    let total = d.text.rope.len_lines();
    let hidden = d.text.hidden(v).to_vec();
    let rows = total - hidden.iter().map(|(a, b)| b - a + 1).sum::<usize>();
    if d.wide == 0 {
        d.wide = d.text.rope.lines().map(|l| l.len_chars()).max().unwrap_or(0) + 1;
        // shortcut: un tabulador cuenta como 4 columnas, como lo dibuja egui.
        d.unit = forja_core::indent_unit(&d.text.rope).replace('\t', "    ").len();
    }
    let num_w = if opts.numbers { (total.to_string().len().max(3) + 1) as f32 * char_w } else { 0.0 };
    let fold_w = char_w * 2.0;
    let gutter = num_w + fold_w + char_w * 0.5;
    let fg = hl.foreground(&opts.theme);
    // Ajuste de línea: columnas que caben (cada carácter mide lo que un «0») y la primera fila de cada línea visible.
    // Al partir, un tabulador ocupa 4 columnas y un carácter ancho 2 (forja_core::row_starts).
    let wrap_cols = opts.wrap.then(|| (((ui.available_width() - gutter - 16.0) / char_w).floor() as usize).max(20));
    let mut wrapped = d.wrapped.take().filter(|w| Some(w.1) == wrap_cols && w.0 == d.text.version && w.2 == hidden);
    if let (Some(w), None) = (wrap_cols, &wrapped) {
        let (mut v, mut acc, mut l, mut hi) = (Vec::with_capacity(rows + 1), 0, 0, hidden.iter().peekable());
        while l < total {
            if let Some(&&(a, b)) = hi.peek().filter(|h| h.0 == l) {
                (l, _) = (b + 1, hi.next());
                let _ = a;
                continue;
            }
            v.push(acc);
            acc += forja_core::row_starts(&d.text.rope, l, w, cols_of).len();
            l += 1;
        }
        v.push(acc);
        wrapped = Some((d.text.version, w, hidden.clone(), v));
    }
    let pre = wrapped.as_ref().map(|w| &w.3);
    let vrows = pre.map_or(rows, |p| *p.last().unwrap()).max(1);
    // Fila en pantalla → (línea, tramo de la línea); con ajuste, el tramo n va de n·columnas a (n+1)·columnas.
    let to_line = |row: usize| match pre {
        None => (line_of_row(&hidden, row), 0),
        Some(p) => {
            let vi = p.partition_point(|&s| s <= row).saturating_sub(1);
            (line_of_row(&hidden, vi), row - p[vi])
        }
    };
    let seg_range = |d: &Doc, seg: usize, line: usize| {
        let n = line_len(&d.text.rope, line);
        wrap_cols.map_or((0, n), |w| {
            let st = forja_core::row_starts(&d.text.rope, line, w, cols_of);
            (st.get(seg).copied().unwrap_or(n), st.get(seg + 1).copied().unwrap_or(n))
        })
    };

    let out = egui::ScrollArea::both().id_salt((&d.path, pane)).auto_shrink(false).show_viewport(ui, |ui, viewport| {
        let avail = ui.available_size();
        // Con ajuste, todo el ancho que se ve (y lo que ocupan las columnas): así recibe los clics de toda la fila.
        let width = match wrap_cols {
            Some(w) => avail.x.max(viewport.width()).max(gutter + (w + 1) as f32 * char_w),
            None => (gutter + (d.wide as f32 + 4.0) * char_w).max(avail.x),
        };
        let size = vec2(width, ((vrows + 3) as f32 * lh).max(avail.y));
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let resp = ui.interact(rect, id, Sense::click_and_drag());
        let origin = rect.min;
        let text_x = origin.x + gutter;
        // El margen se queda fijo a la izquierda de lo que se ve aunque el texto se desplace en horizontal.
        let gx = origin.x + viewport.min.x;
        let text_left = gx + gutter;
        // Columnas que se ven, para maquetar solo ese tramo de las líneas largas.
        let cols = (((viewport.min.x - gutter) / char_w).max(0.0) as usize, ((viewport.max.x - gutter) / char_w).max(0.0) as usize + 1);
        let row_at = |y: f32| (((y - origin.y) / lh).floor().max(0.0) as usize).min(vrows - 1);
        // Tramo de línea de una fila: (línea, columnas del tramo, desplazamiento en x de su principio).
        let row_seg = |d: &Doc, row: usize| {
            let (line, seg) = to_line(row);
            let (s0, s1) = seg_range(d, seg, line);
            (line, seg, s0, s1, if wrap_cols.is_some() { s0 as f32 * char_w } else { 0.0 })
        };
        let char_at = |ui: &egui::Ui, d: &Doc, p: Pos2| {
            let (line, _, s0, s1, off) = row_seg(d, row_at(p.y));
            let seg = wrap_cols.map(|_| (s0, s1));
            let col = lay(ui, d, line, &font, fg, lh, char_w, cols, None, seg).col(p.x - text_x + off, lh);
            d.text.rope.line_to_char(line) + col.clamp(s0, s1)
        };

        // Ratón: clic (Mayús extiende, Alt añade un cursor), arrastre, doble y triple clic, flechas de plegado.
        if let Some(p) = ui.ctx().pointer_interact_pos().filter(|_| resp.hovered() || resp.dragged()) {
            let in_gutter = p.x < text_left;
            if resp.hovered() && !in_gutter {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
            }
            // Los modificadores del propio clic: si Alt o Mayús se sueltan en el mismo frame, `i.modifiers` ya no los tiene.
            let (pressed, m, from_gutter) = ui.input(|i| {
                let m = i.events.iter().find_map(|e| match e {
                    Event::PointerButton { button: egui::PointerButton::Primary, pressed: true, modifiers, .. } => Some(*modifiers),
                    _ => None,
                });
                (i.pointer.primary_pressed(), m.unwrap_or(i.modifiers), i.pointer.press_origin().is_some_and(|o| o.x < text_left))
            });
            if pressed && resp.hovered() {
                ui.memory_mut(|mem| {
                    mem.request_focus(id);
                    mem.interrupt_ime();
                });
                let (line, _, s0, s1, off) = row_seg(d, row_at(p.y));
                let last_seg = s1 == line_len(&d.text.rope, line);
                let folded = hidden.iter().any(|h| h.0 == line + 1);
                if in_gutter && p.x >= gx + num_w {
                    if folded || can_fold(&d.text.rope, line) {
                        d.text.toggle_fold(v, line);
                        ui.ctx().request_repaint();
                    }
                } else if in_gutter {
                    d.text.select_line(v, d.text.rope.line_to_char(line));
                } else if folded && last_seg && p.x > text_x - off + lay(ui, d, line, &font, fg, lh, char_w, cols, None, wrap_cols.map(|_| (s0, s1))).x(s1) + char_w * 0.5 {
                    d.text.toggle_fold(v, line); // clic en «⋯»
                    ui.ctx().request_repaint();
                } else if m.shift && m.alt {
                    // Mayús+Alt: selección en columna desde aquí (línea y columna en pantalla).
                    let c = char_at(ui, d, p);
                    d.text.click(v, c, false, false);
                    ui.data_mut(|m| m.insert_temp(id.with("columna"), (line, s0 + ((p.x - text_x) / char_w).round().max(0.0) as usize)));
                } else {
                    ui.data_mut(|m| m.remove_temp::<(usize, usize)>(id.with("columna")));
                    let c = char_at(ui, d, p);
                    d.text.click(v, c, m.shift, m.alt);
                }
            } else if let Some((l0, c0)) = ui.data(|m| m.get_temp::<(usize, usize)>(id.with("columna"))).filter(|_| resp.dragged_by(egui::PointerButton::Primary)) {
                // shortcut: la columna sale de la x como si todo carácter midiera lo mismo; con tabuladores o caracteres anchos se desvía.
                let (l1, _, s0, _, _) = row_seg(d, row_at(p.y));
                let c1 = s0 + ((p.x - text_x) / char_w).round().max(0.0) as usize;
                let r = &d.text.rope;
                let sels = (l0.min(l1)..=l0.max(l1))
                    .filter(|&l| !hidden.iter().any(|h| (h.0..=h.1).contains(&l)))
                    .map(|l| {
                        let (a, n) = (r.line_to_char(l), line_len(r, l));
                        Sel::new(a + c0.min(n), a + c1.min(n))
                    })
                    .collect();
                d.text.set_sels(v, sels);
                moved = true;
            } else if resp.dragged_by(egui::PointerButton::Primary) && !from_gutter {
                let c = char_at(ui, d, p);
                d.text.drag(v, c);
                moved = true;
            }
            if !in_gutter && !m.alt {
                if resp.triple_clicked() {
                    let c = char_at(ui, d, p);
                    d.text.select_line(v, c);
                } else if resp.double_clicked() {
                    let c = char_at(ui, d, p);
                    d.text.select_word(v, c);
                }
            }
        }

        let first_row = ((viewport.min.y / lh).floor().max(0.0) as usize).min(vrows - 1);
        let last_row = ((viewport.max.y / lh).ceil() as usize).min(vrows - 1);
        let (first_line, last_line) = (to_line(first_row).0, to_line(last_row).0);
        let t = std::time::Instant::now();
        let done = hl.prepare(&mut d.colors, &d.text.rope, &d.path, &opts.theme, first_line, last_line);
        crate::medir::COLOR_NS.fetch_add(t.elapsed().as_nanos() as u64, std::sync::atomic::Ordering::Relaxed);
        if !done {
            ui.ctx().request_repaint(); // faltan colores: siguen en el próximo frame
        }

        // Profundidad de paréntesis y sangría (guías) de las líneas que se ven. Una línea en blanco toma la sangría
        // menor de las que la rodean, para que las guías no se corten en ella.
        let depths: Vec<i32> = (first_row..=last_row).map(|row| depth_at(d, to_line(row).0)).collect();
        let ws = |l: usize| {
            let line = d.text.rope.line(l);
            let n: usize = line.chars().take_while(|c| *c == ' ' || *c == '\t').map(|c| if c == '\t' { 4 } else { 1 }).sum();
            (n < line.len_chars() && !line.chars().all(char::is_whitespace)).then_some(n)
        };
        let near = |from: usize, up: bool| {
            let mut l = from;
            for _ in 0..200 {
                if up { l = l.checked_sub(1)? } else { l += 1; if l >= total { return None } }
                if let Some(n) = ws(l) { return Some(n) }
            }
            None
        };
        let unit = d.unit.max(1);
        let guides: Vec<usize> = (first_row..=last_row)
            .map(|row| {
                let (l, seg) = to_line(row);
                if seg > 0 {
                    return 0; // la continuación de una línea ajustada va sin guías
                }
                ws(l).unwrap_or_else(|| near(l, true).unwrap_or(0).min(near(l, false).unwrap_or(0))) / unit
            })
            .collect();
        let vis = ui.visuals().clone();
        let painter = ui.painter();
        let (weak, strong) = (vis.weak_text_color(), vis.text_color());
        let sels = d.text.views[v].sels.clone();
        let primary = d.text.primary(v);
        let rope = &d.text.rope;
        let cur_line = rope.char_to_line(primary.head);
        let pair = if focused && sels.len() == 1 { bracket_pair(rope, primary.head) } else { None };
        let diag_spans: Vec<(usize, usize, &Diagnostic)> = diags
            .iter()
            .map(|g| {
                let a = from_lsp(rope, g.start);
                (a, from_lsp(rope, g.end).max(a + 1), g)
            })
            .collect();
        let hover = ui.ctx().pointer_hover_pos().filter(|_| resp.hovered());
        let gutter_hover = hover.is_some_and(|p| p.x < text_left);
        let mut margin = Vec::new();
        let mark_fill = vis.hyperlink_color.gamma_multiply(0.25);
        let mut over_diag = false;
        let mut hovered = None;
        let mut wide = d.wide;

        for row in first_row..=last_row {
            let (line, seg, s0, s1, off) = row_seg(d, row);
            let y = origin.y + row as f32 * lh;
            let ls = rope.line_to_char(line);
            let n = line_len(rope, line);
            let le = ls + n;
            // Lo que se ve en esta fila: la línea entera o, con ajuste, su tramo.
            let (sa, sb, last_seg) = (ls + s0, ls + s1, s1 == n);
            wide = wide.max(n + 1);
            let g = lay(ui, d, line, &font, fg, lh, char_w, cols, Some(depths[row - first_row]), wrap_cols.map(|_| (s0, s1)));
            let x_of = |col: usize| text_x + g.x(col) - off;
            // Guías de sangría: una raya fina por nivel.
            for k in 0..guides[row - first_row] {
                let x = (text_x + (k * unit) as f32 * char_w).round() + 0.5;
                painter.vline(x, egui::Rangef::new(y, y + lh), Stroke::new(1.0, weak.gamma_multiply(0.25)));
            }
            let span = |a: usize, b: usize, min: f32| {
                let x0 = x_of(a.max(sa) - ls);
                Rect::from_min_max(pos2(x0, y), pos2(x_of(b.min(sb) - ls).max(x0 + min), y + lh))
            };

            // Otras apariciones del símbolo del cursor, debajo de la selección.
            for &(a, b) in occ.iter().filter(|o| o.0 <= sb && o.1 > sa) {
                let r = span(a, b, 2.0);
                painter.rect_filled(r, 2.0, vis.selection.bg_fill.gamma_multiply(0.7));
                painter.rect_stroke(r, 2.0, Stroke::new(1.0, vis.selection.bg_fill), egui::StrokeKind::Inside);
            }
            for s in sels.iter().filter(|s| !s.is_empty() && s.start() <= sb && s.end() > sa) {
                let mut r = span(s.start(), s.end(), 0.0);
                if s.end() > le && last_seg {
                    r.max.x += char_w * 0.5; // el salto de línea también va seleccionado
                }
                painter.rect_filled(r, 0.0, vis.selection.bg_fill);
            }
            // Coincidencias de «Buscar en el archivo» (ordenadas): solo las de esta línea.
            let i0 = marks.partition_point(|m| m.1 < sa);
            for &(a, b) in marks[i0..].iter().take_while(|m| m.0 <= sb) {
                let r = span(a, b, 3.0);
                let is_current = current == Some((a, b));
                painter.rect_filled(r, 2.0, if is_current { mark_fill.gamma_multiply(2.4) } else { mark_fill });
                if is_current {
                    painter.rect_stroke(r, 2.0, Stroke::new(1.0, vis.hyperlink_color), egui::StrokeKind::Outside);
                }
            }
            for p in pair.into_iter().flat_map(|(p, q)| [p, q]).filter(|p| (sa..sb).contains(p)) {
                painter.rect_stroke(span(p, p + 1, 4.0), 1.0, Stroke::new(1.0, weak), egui::StrokeKind::Inside);
            }
            painter.galley(pos2(text_x + g.x(g.c0) - off, y), g.g.clone(), fg);
            // Pistas en línea, en el hueco que les deja `lay`, con un fondo suave.
            let i0 = d.hints.partition_point(|h| h.0 < line);
            for (_, col, hint) in d.hints[i0..].iter().take_while(|h| h.0 == line).filter(|h| (s0..=s1).contains(&h.1)) {
                let w = hint_width(ui, hint, &font);
                let x = x_of(*col) - w;
                let r = Rect::from_min_size(pos2(x + 1.0, y + lh * 0.12), vec2(w - 2.0, lh * 0.76));
                painter.rect_filled(r, 3.0, vis.faint_bg_color);
                painter.text(r.center(), Align2::CENTER_CENTER, hint, hint_font(&font), weak);
            }

            // Errores: subrayado y el mensaje al pasar el ratón.
            for (a, b, diag) in diag_spans.iter().filter(|(a, b, _)| *a <= sb && *b > sa) {
                let r = span(*a, *b, 4.0);
                painter.hline(r.x_range(), y + lh - 1.5, Stroke::new(1.5, severity_color(diag.severity)));
                if hover.is_some_and(|p| r.contains(p)) {
                    resp.clone().on_hover_text_at_pointer(&diag.message);
                    over_diag = true;
                }
            }

            let folded = last_seg && hidden.iter().any(|h| h.0 == line + 1);
            if folded {
                let x = x_of(n) + char_w * 0.6;
                let pill = Rect::from_min_size(pos2(x, y + lh * 0.18), vec2(char_w * 2.6, lh * 0.64));
                painter.rect_filled(pill, lh * 0.32, vis.selection.bg_fill);
                painter.text(pill.center(), Align2::CENTER_CENTER, "⋯", font.clone(), strong);
            }
            if focused {
                for s in sels.iter().filter(|s| (sa..sb).contains(&s.head) || s.head == sb && last_seg) {
                    let w = if *s == primary { vis.text_cursor.stroke.width } else { vis.text_cursor.stroke.width * 0.75 };
                    painter.rect_filled(Rect::from_min_size(pos2(x_of(s.head - ls), y), vec2(w, lh)), 0.0, vis.text_cursor.stroke.color);
                }
            }

            if seg == 0 {
                margin.push((line, y, hidden.iter().any(|h| h.0 == line + 1)));
            }

            // Carácter de una palabra bajo el ratón, para pedir su documentación.
            if let Some(p) = hover.filter(|p| p.x >= text_left && p.y >= y && p.y < y + lh) {
                let near = g.col(p.x - text_x + off, lh).clamp(s0, s1);
                let c = if p.x < x_of(near) { near.checked_sub(1) } else { Some(near) };
                if let Some(c) = c.filter(|&c| c < n && x_of(c) <= p.x && p.x <= x_of(c + 1)) {
                    hovered = is_word(rope.char(ls + c)).then_some(ls + c);
                }
            }
        }
        d.wide = wide;

        // Margen encima del texto que pasa por debajo al desplazarse: número (el de la línea del cursor más claro)
        // y flecha de plegado. La raya solo aparece cuando hay texto escondido detrás.
        let band = Rect::from_min_max(pos2(gx, origin.y + viewport.min.y), pos2(text_left, origin.y + viewport.max.y));
        painter.rect_filled(band, 0.0, vis.extreme_bg_color);
        if viewport.min.x > 0.0 {
            painter.vline(text_left, band.y_range(), vis.widgets.noninteractive.bg_stroke);
        }
        let http = crate::http::is_http(&d.path);
        let now_secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_secs() as i64);
        for (line, y, folded) in margin {
            // Cambios frente al último commit: barra verde (añadido) o azul (cambiado), triángulo rojo (borrado).
            for &(start, n, mark) in d.git_marks.1.iter().filter(|m| (m.0..m.0 + m.1.max(1)).contains(&line)) {
                let x = gx + num_w + 1.0;
                match mark {
                    crate::git::Mark::Deleted if start == line => {
                        let t = [pos2(x, y - 3.0), pos2(x + 5.0, y), pos2(x, y + 3.0)];
                        painter.add(egui::Shape::convex_polygon(t.to_vec(), Color32::from_rgb(200, 80, 70), Stroke::NONE));
                    }
                    crate::git::Mark::Deleted => {}
                    m => {
                        let c = if m == crate::git::Mark::Added { Color32::from_rgb(80, 160, 90) } else { Color32::from_rgb(70, 130, 200) };
                        painter.rect_filled(Rect::from_min_size(pos2(x, y), vec2(3.0, lh)), 0.0, c);
                    }
                }
                let _ = n;
            }
            // .http: «▶ Enviar» al final (en letra proporcional: la monoespaciada no lleva los iconos) de cada `###` (encima de su petición) y de la primera línea.
            if http && crate::http::is_lens(&rope.line(line).chars().take(3).collect::<String>(), line) {
                let g = lay(ui, d, line, &font, fg, lh, char_w, cols, None, None);
                let x = text_x + g.x(line_len(rope, line)) + char_w * 2.0;
                let r = painter.text(pos2(x, y + lh * 0.5), Align2::LEFT_CENTER, format!("{} Enviar", ph::PLAY), FontId::proportional(font.size * 0.85), vis.hyperlink_color);
                let (hover, click) = ui.input(|i| (i.pointer.hover_pos().is_some_and(|p| r.contains(p)), i.pointer.primary_clicked()));
                if hover {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    if click {
                        d.send = Some(line);
                    }
                }
            }
            // Autor de la línea del cursor (git blame), en gris al final de la línea.
            if let (true, false, Some((_, b))) = (line == cur_line, d.dirty, &d.blame) {
                let text = match b.get(line) {
                    Some(Some((who, t, msg))) => format!("{who}, {}  ·  {msg}", ago(now_secs - t)),
                    _ => "Sin commit todavía".to_owned(),
                };
                if !b.is_empty() {
                    let g = lay(ui, d, line, &font, fg, lh, char_w, cols, None, None);
                    let x = text_x + g.x(line_len(rope, line)) + char_w * 3.0;
                    painter.text(pos2(x, y + lh * 0.5), Align2::LEFT_CENTER, text, hint_font(&font), weak.gamma_multiply(0.8));
                }
            }
            if opts.numbers {
                let color = if line == cur_line { strong } else { weak };
                let job = LayoutJob::simple_singleline((line + 1).to_string(), font.clone(), color);
                let ng = ui.fonts_mut(|f| f.layout_job(job));
                painter.galley(pos2(gx + num_w - char_w * 0.5 - ng.size().x, y + (lh - ng.size().y) * 0.5), ng, color);
            }
            if folded || gutter_hover && can_fold(rope, line) {
                let icon = if folded { ph::CARET_RIGHT } else { ph::CARET_DOWN };
                let c = pos2(gx + num_w + fold_w * 0.5, y + lh * 0.5);
                painter.text(c, Align2::CENTER_CENTER, icon, FontId::proportional(font.size * 0.9), if folded { strong } else { weak });
            }
        }

        // Rectángulo del cursor principal, aunque esté fuera de la vista.
        let col = primary.head - d.text.rope.line_to_char(cur_line);
        let seg = wrap_cols.map_or(0, |w| forja_core::row_starts(&d.text.rope, cur_line, w, cols_of).partition_point(|&s| s <= col) - 1);
        let row = pre.map_or(row_of_line(&hidden, cur_line), |p| p[row_of_line(&hidden, cur_line)]) + seg;
        let (s0, s1) = seg_range(d, seg, cur_line);
        let off = if wrap_cols.is_some() { s0 as f32 * char_w } else { 0.0 };
        let g = lay(ui, d, cur_line, &font, fg, lh, char_w, cols, None, wrap_cols.map(|_| (s0, s1)));
        let x = text_x + g.x(col) - off;
        let cursor = Rect::from_min_size(pos2(x, origin.y + row as f32 * lh), vec2(2.0, lh));
        if focused {
            if let Some(t) = &preedit {
                let job = LayoutJob::simple_singleline(t.clone(), font.clone(), strong);
                let pg = ui.fonts_mut(|f| f.layout_job(job));
                let r = Rect::from_min_size(cursor.min, vec2(pg.size().x, lh));
                ui.painter().rect_filled(r, 0.0, vis.extreme_bg_color);
                ui.painter().galley(pos2(r.min.x, r.min.y + (lh - pg.size().y) * 0.5), pg, strong);
                ui.painter().hline(r.x_range(), r.max.y - 1.0, Stroke::new(1.0, strong));
            }
            let to_global = ui.ctx().layer_transform_to_global(ui.layer_id()).unwrap_or_default();
            ui.output_mut(|o| {
                o.ime = Some(egui::output::IMEOutput {
                    purpose: egui::IMEPurpose::Normal,
                    rect: to_global * ui.clip_rect(),
                    cursor_rect: to_global * cursor,
                    should_interrupt_composition: false,
                })
            });
        }
        // Lector de pantalla: las filas visibles con el cursor y la selección principal. Sin lector activo, egui no
        // crea nodos y esto no hace nada.
        // shortcut: solo lo que se ve, como la «página» accesible de VS Code; leer el archivo entero de golpe no se puede.
        if ui.ctx().accesskit_node_builder(id, |b| b.set_role(egui::Role::MultilineTextInput)).is_some() {
            let r = &d.text.rope;
            let (mut text, mut starts, mut n) = (String::new(), Vec::new(), 0);
            for row in first_row..=last_row {
                let (line, seg) = to_line(row);
                if seg > 0 {
                    continue;
                }
                let a = r.line_to_char(line);
                let (c0, c1) = window(line_len(r, line), cols);
                starts.push((line, n, c0, c1));
                text.extend(r.slice(a + c0..a + c1).chars());
                text.push('\n');
                n += c1 - c0 + 1;
            }
            let at = |p: usize| {
                let l = r.char_to_line(p);
                let col = p - r.line_to_char(l);
                starts.iter().find(|s| s.0 == l && (s.2..=s.3).contains(&col)).map(|s| CCursor::new(s.1 + col - s.2))
            };
            let range = at(primary.anchor).zip(at(primary.head)).map(|(a, h)| egui::text::CCursorRange::two(a, h));
            resp.widget_info(|| egui::WidgetInfo::text_edit(true, &text, &text, ""));
            let mut job = LayoutJob::single_section(text, TextFormat { line_height: Some(lh), ..TextFormat::simple(font.clone(), fg) });
            job.wrap.max_width = f32::INFINITY;
            let g = ui.fonts_mut(|f| f.layout_job(job));
            let at_top = egui::emath::TSTransform::from_translation(vec2(text_x, origin.y + first_row as f32 * lh));
            egui::text_selection::accesskit_text::update_accesskit_for_text_widget(ui.ctx(), id, range, at_top, &g);
        }
        if moved {
            let align = center.then_some(egui::Align::Center);
            // Sin animación: cada tecla es un solo frame, no una decena.
            // Con el margen a la izquierda: el cursor no debe quedar escondido debajo de él.
            let target = Rect::from_min_max(pos2(cursor.min.x - gutter - char_w * 2.0, cursor.min.y), pos2(cursor.max.x + char_w * 2.0, cursor.max.y));
            ui.scroll_to_rect_animation(target, align, egui::style::ScrollAnimation::none());
        }
        (cursor, hovered.filter(|_| !over_diag))
    });
    ui.data_mut(|m| m.insert_temp(id, preedit));
    d.wrapped = wrapped;
    let (cursor, hovered) = out.inner;
    (cursor, typed, hovered)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_lines_lay_out_only_what_is_seen() {
        assert_eq!(window(100, (500, 600)), (0, 100), "las cortas, enteras");
        assert_eq!(window(70_000, (0, 150)), (0, 256));
        assert_eq!(window(70_000, (1000, 1150)), (768, 1280));
        assert_eq!(window(70_000, (1010, 1160)), (768, 1280), "un poco de desplazamiento reutiliza el mismo tramo");
        assert_eq!(window(70_000, (69_990, 70_100)), (69_888, 70_000));
        assert_eq!(window(3000, (9000, 9100)), (3000, 3000), "más allá del final: tramo vacío");
    }

    #[test]
    fn rows_skip_folded_lines() {
        let hidden = [(2, 4), (8, 8)];
        let lines: Vec<usize> = (0..6).map(|r| line_of_row(&hidden, r)).collect();
        assert_eq!(lines, [0, 1, 5, 6, 7, 9]);
        for (r, &l) in lines.iter().enumerate() {
            assert_eq!(row_of_line(&hidden, l), r);
        }
        assert_eq!(row_of_line(&hidden, 3), 1, "una línea oculta cae en su línea plegada");
    }
}
