//! La pantalla de un terminal de verdad (vt100 sobre ConPTY o pty): rejilla de celdas con sus colores, cursor,
//! historia con la rueda, selección para copiar y las teclas convertidas en lo que espera un terminal.

use super::*;
use eframe::egui::{Color32, Event, Key, Modifiers, Rect, Sense, Stroke, pos2, text::LayoutJob, vec2};
use forja_tasks::{Proc, vt100};

/// Color de una celda. Los 16 primeros, ajustados para leerse sobre fondo claro u oscuro.
fn color(c: vt100::Color, fg: bool, dark: bool, default: Color32) -> Color32 {
    const LIGHT: [u32; 16] = [0x1F1F1F, 0xB3261E, 0x2E7D32, 0x8A6D00, 0x1F5FBF, 0x8E3FA8, 0x00797C, 0x6B6B6B, 0x5C5C5C, 0xD32F2F, 0x388E3C, 0xA07E00, 0x2F6FDB, 0xA24DBE, 0x00898C, 0x3A3A3A];
    const DARK: [u32; 16] = [0x2A2A2A, 0xE06C6C, 0x8CC265, 0xD9B44A, 0x61A0E8, 0xC678DD, 0x4EC1C9, 0xCFCFCF, 0x6E6E6E, 0xFF7B7B, 0xA5D97C, 0xF0CC60, 0x7FB4F5, 0xD894EC, 0x6CD6DE, 0xFFFFFF];
    let hex = |v: u32| Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8);
    match c {
        vt100::Color::Default => default,
        vt100::Color::Idx(i @ 0..16) => hex(if dark { DARK } else { LIGHT }[i as usize]),
        // Cubo de 6×6×6 y grises, como en xterm.
        vt100::Color::Idx(i @ 16..232) => {
            let l = [0, 95, 135, 175, 215, 255];
            let i = i - 16;
            Color32::from_rgb(l[(i / 36) as usize], l[(i / 6 % 6) as usize], l[(i % 6) as usize])
        }
        vt100::Color::Idx(i) => {
            let g = 8 + 10 * (i - 232);
            Color32::from_rgb(g, g, g)
        }
        vt100::Color::Rgb(r, g, b) => {
            let _ = fg;
            Color32::from_rgb(r, g, b)
        }
    }
}

/// Un evento de ratón como lo espera un programa a pantalla completa (htop, vim, mc…): botón (0 izquierdo, 1 central,
/// 2 derecho, +32 si se mueve, 64/65 rueda arriba/abajo), columna y fila desde 0.
fn mouse_bytes(enc: vt100::MouseProtocolEncoding, button: u8, col: u16, row: u16, release: bool) -> String {
    use vt100::MouseProtocolEncoding as E;
    match enc {
        E::Sgr => format!("\x1b[<{button};{};{}{}", col + 1, row + 1, if release { 'm' } else { 'M' }),
        // Los antiguos no dicen qué botón se suelta (3).
        // shortcut: el antiguo (X10) solo hasta la columna y fila 95, porque más allá son bytes sueltos que no caben en
        // texto; casi todos los programas piden SGR. Si alguno lo necesita, mandar bytes en vez de texto.
        enc => {
            let b = if release { 3 } else { button };
            let v = |n: u16| char::from_u32(32 + n as u32 + 1).unwrap_or(' ');
            if enc == E::Default && (col > 94 || row > 94) {
                return String::new();
            }
            format!("\x1b[M{}{}{}", char::from(32 + b), v(col), v(row))
        }
    }
}

/// Lo que manda una tecla al terminal; `None` si no le toca a él.
fn key_bytes(key: Key, m: Modifiers, app_cursor: bool) -> Option<String> {
    let arrow = |c: char| {
        if m.ctrl {
            format!("\x1b[1;5{c}")
        } else if app_cursor {
            format!("\x1bO{c}")
        } else {
            format!("\x1b[{c}")
        }
    };
    Some(match key {
        Key::Enter => "\r".into(),
        Key::Backspace if m.ctrl => "\x17".into(),
        Key::Backspace => "\x7f".into(),
        Key::Tab if m.shift => "\x1b[Z".into(),
        Key::Tab => "\t".into(),
        Key::Escape => "\x1b".into(),
        Key::ArrowUp => arrow('A'),
        Key::ArrowDown => arrow('B'),
        Key::ArrowRight => arrow('C'),
        Key::ArrowLeft => arrow('D'),
        Key::Home => "\x1b[H".into(),
        Key::End => "\x1b[F".into(),
        Key::PageUp => "\x1b[5~".into(),
        Key::PageDown => "\x1b[6~".into(),
        Key::Delete => "\x1b[3~".into(),
        Key::Insert => "\x1b[2~".into(),
        Key::F1 => "\x1bOP".into(),
        Key::F2 => "\x1bOQ".into(),
        Key::F3 => "\x1bOR".into(),
        Key::F4 => "\x1bOS".into(),
        Key::F5 => "\x1b[15~".into(),
        Key::F7 => "\x1b[18~".into(),
        Key::F8 => "\x1b[19~".into(),
        Key::F9 => "\x1b[20~".into(),
        Key::F10 => "\x1b[21~".into(),
        Key::F11 => "\x1b[23~".into(),
        // Ctrl+letra: el carácter de control (Ctrl+C interrumpe, Ctrl+D acaba, Ctrl+R busca…).
        k if m.ctrl && !m.alt => {
            let name = k.name();
            let c = name.chars().next().filter(|c| name.len() == 1 && c.is_ascii_alphabetic())?;
            ((c.to_ascii_uppercase() as u8 - b'A' + 1) as char).to_string()
        }
        _ => return None,
    })
}

/// Dibuja y maneja un terminal. Devuelve la respuesta (para el foco) y la referencia a archivo pulsada, si hay.
pub(crate) fn terminal(ui: &mut egui::Ui, p: &mut Proc, id: egui::Id) -> (egui::Response, Option<(PathBuf, u32, u32)>) {
    let font = egui::TextStyle::Name(look::TERMINAL.into()).resolve(ui.style());
    let (cw, lh) = ui.fonts_mut(|f| (f.glyph_width(&font, '0'), f.row_height(&font)));
    let area = ui.available_rect_before_wrap();
    let (rows, cols) = (((area.height() / lh) as u16).max(2), ((area.width() / cw) as u16).max(2));
    p.resize(rows, cols);
    let (rect, _) = ui.allocate_exact_size(area.size(), Sense::hover());
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    if resp.clicked() || resp.drag_started() {
        ui.memory_mut(|m| m.request_focus(id));
    }
    let focused = ui.memory(|m| m.has_focus(id));
    let cell_at = |pos: egui::Pos2| {
        let r = (((pos.y - rect.min.y) / lh).floor().max(0.0) as u16).min(rows - 1);
        let c = (((pos.x - rect.min.x) / cw).round().max(0.0) as u16).min(cols);
        (r, c)
    };

    // Ratón para el programa, si lo ha pedido (htop, vim, mc…). Con Mayús, el ratón vuelve a ser de Forja
    // (seleccionar para copiar), como en otros terminales.
    let mode = p.vt.screen().mouse_protocol_mode();
    if mode != vt100::MouseProtocolMode::None && !ui.input(|i| i.modifiers.shift) {
        use vt100::MouseProtocolMode as M;
        let enc = p.vt.screen().mouse_protocol_encoding();
        let held_id = id.with("raton");
        let mut held: Option<(u8, (u16, u16))> = ui.data(|d| d.get_temp(held_id)).flatten();
        let mut out = String::new();
        for e in ui.input(|i| i.events.clone()) {
            match e {
                Event::PointerButton { pos, button, pressed, .. } if rect.contains(pos) || !pressed && held.is_some() => {
                    let b = match button {
                        egui::PointerButton::Primary => 0,
                        egui::PointerButton::Middle => 1,
                        egui::PointerButton::Secondary => 2,
                        _ => continue,
                    };
                    let (r, c) = cell_at(pos);
                    if pressed || mode != M::Press {
                        out.push_str(&mouse_bytes(enc, b, c.min(cols - 1), r, !pressed));
                    }
                    held = pressed.then_some((b, (r, c)));
                }
                Event::PointerMoved(pos) if rect.contains(pos) && (mode == M::AnyMotion || mode == M::ButtonMotion && held.is_some()) => {
                    let at = cell_at(pos);
                    if held.is_none_or(|h| h.1 != at) {
                        out.push_str(&mouse_bytes(enc, held.map_or(3, |h| h.0) + 32, at.1.min(cols - 1), at.0, false));
                        if let Some(h) = held.as_mut() {
                            h.1 = at;
                        }
                    }
                }
                Event::MouseWheel { delta, .. } if resp.hovered() && delta.y != 0.0 => {
                    if let Some(pos) = resp.hover_pos() {
                        let (r, c) = cell_at(pos);
                        out.push_str(&mouse_bytes(enc, if delta.y > 0.0 { 64 } else { 65 }, c.min(cols - 1), r, false));
                    }
                }
                _ => {}
            }
        }
        ui.data_mut(|d| d.insert_temp(held_id, held));
        if !out.is_empty() {
            p.send(&out);
        }
    }
    let app_mouse = mode != vt100::MouseProtocolMode::None && !ui.input(|i| i.modifiers.shift);

    // Selección (arrastrando) para copiar; se guarda en la memoria de egui con el terminal.
    let sel_id = id.with("seleccion");
    let mut sel: Option<((u16, u16), (u16, u16))> = ui.data(|d| d.get_temp(sel_id));
    if let (true, Some(pos)) = (resp.drag_started() && !app_mouse, resp.interact_pointer_pos()) {
        let at = cell_at(pos);
        sel = Some((at, at));
    } else if let (true, Some(pos), Some(s)) = (resp.dragged(), resp.interact_pointer_pos(), sel.as_mut()) {
        s.1 = cell_at(pos);
    }
    let mut link = None;
    if resp.clicked() {
        sel = None;
        // Un clic en una línea con «archivo:línea» la abre.
        if let Some(pos) = resp.interact_pointer_pos() {
            let (r, _) = cell_at(pos);
            let line = p.vt.screen().contents_between(r, 0, r, cols);
            if let Some((f, l, c)) = forja_tasks::file_ref(&line) {
                link = Some((p.cwd.join(f), l, c));
            }
        }
    }

    // Rueda: historia (si el programa no quiere el ratón).
    if resp.hovered() && !app_mouse {
        // La rueda llega suavizada en trozos: se acumula hasta completar filas.
        let acc_id = id.with("rueda");
        let acc = ui.data(|d| d.get_temp::<f32>(acc_id).unwrap_or(0.0)) + ui.input(|i| i.smooth_scroll_delta.y);
        let steps = (acc / lh).trunc();
        ui.data_mut(|d| d.insert_temp(acc_id, acc - steps * lh));
        if steps != 0.0 {
            let s = p.vt.screen_mut();
            let at = s.scrollback() as isize + steps as isize;
            s.set_scrollback(at.max(0) as usize);
        }
    }

    if focused {
        let filter = egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true };
        ui.memory_mut(|m| m.set_focus_lock_filter(id, filter));
        let app_cursor = p.vt.screen().application_cursor();
        let mut out = String::new();
        for e in ui.input(|i| i.filtered_events(&filter)) {
            match e {
                Event::Text(t) => out.push_str(&t),
                Event::Paste(t) => {
                    let t = t.replace("\r\n", "\r").replace('\n', "\r");
                    if p.vt.screen().bracketed_paste() {
                        out.push_str(&format!("\x1b[200~{t}\x1b[201~"));
                    } else {
                        out.push_str(&t);
                    }
                }
                // Ctrl+C: copia si hay algo seleccionado; si no, interrumpe (como en cualquier terminal).
                Event::Copy => match sel.take() {
                    Some((a, b)) if a != b => {
                        let (a, b) = if a <= b { (a, b) } else { (b, a) };
                        ui.ctx().copy_text(p.vt.screen().contents_between(a.0, a.1, b.0, b.1));
                    }
                    _ => out.push('\x03'),
                },
                Event::Cut => out.push('\x18'),
                Event::Key { key, pressed: true, modifiers, .. } => {
                    if let Some(b) = key_bytes(key, modifiers, app_cursor) {
                        out.push_str(&b);
                    }
                }
                _ => {}
            }
        }
        if !out.is_empty() {
            p.vt.screen_mut().set_scrollback(0); // al escribir se vuelve abajo
            p.send(&out);
        }
    }
    ui.data_mut(|d| d.insert_temp(sel_id, sel));

    // La rejilla: cada fila en tramos del mismo estilo; los fondos, antes que el texto.
    let vis = ui.visuals().clone();
    let (dark, fg0) = (vis.dark_mode, vis.text_color());
    let painter = ui.painter_at(rect);
    let screen = p.vt.screen();
    let norm = sel.map(|(a, b)| if a <= b { (a, b) } else { (b, a) });
    for r in 0..rows {
        let y = rect.min.y + r as f32 * lh;
        let mut job = LayoutJob::default();
        let mut c = 0;
        while c < cols {
            let Some(cell) = screen.cell(r, c) else { break };
            if cell.is_wide_continuation() {
                c += 1;
                continue;
            }
            let (mut fg, mut bg) = (color(cell.fgcolor(), true, dark, fg0), color(cell.bgcolor(), false, dark, Color32::TRANSPARENT));
            if cell.bold() {
                if let vt100::Color::Idx(i @ 0..8) = cell.fgcolor() {
                    fg = color(vt100::Color::Idx(i + 8), true, dark, fg0);
                }
            }
            if cell.inverse() {
                (fg, bg) = (if bg == Color32::TRANSPARENT { vis.extreme_bg_color } else { bg }, fg);
            }
            let w = if cell.is_wide() { 2.0 } else { 1.0 };
            let selected = norm.is_some_and(|(a, b)| (r, c) >= a && (r, c) < b);
            if selected {
                bg = vis.selection.bg_fill;
            }
            if bg != Color32::TRANSPARENT {
                painter.rect_filled(Rect::from_min_size(pos2(rect.min.x + c as f32 * cw, y), vec2(cw * w, lh)), 0.0, bg);
            }
            let text = if cell.has_contents() { cell.contents() } else { " " };
            let mut f = egui::TextFormat::simple(font.clone(), fg);
            f.italics = cell.italic();
            f.underline = if cell.underline() { Stroke::new(1.0, fg) } else { Stroke::NONE };
            job.append(text, 0.0, f);
            c += w as u16;
        }
        // Monoespaciada: cada carácter cae en su columna (los anchos ocupan dos).
        let g = ui.fonts_mut(|f| f.layout_job(job));
        painter.galley(pos2(rect.min.x, y), g, fg0);
    }
    if focused && !screen.hide_cursor() && screen.scrollback() == 0 {
        let (r, c) = screen.cursor_position();
        let at = Rect::from_min_size(pos2(rect.min.x + c as f32 * cw, rect.min.y + r as f32 * lh), vec2(cw, lh));
        painter.rect_stroke(at, 0.0, Stroke::new(1.5, vis.text_cursor.stroke.color), egui::StrokeKind::Inside);
    }
    (resp, link)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_for_the_terminal() {
        assert_eq!(key_bytes(Key::C, Modifiers::CTRL, false).as_deref(), Some("\x03"));
        use vt100::MouseProtocolEncoding as E;
        assert_eq!(mouse_bytes(E::Sgr, 0, 4, 2, false), "\x1b[<0;5;3M");
        assert_eq!(mouse_bytes(E::Sgr, 0, 4, 2, true), "\x1b[<0;5;3m");
        assert_eq!(mouse_bytes(E::Default, 64, 0, 0, false), "\x1b[M`!!");
        assert_eq!(mouse_bytes(E::Default, 2, 9, 1, true), "\x1b[M#*\"", "al soltar, botón 3");
        assert_eq!(mouse_bytes(E::Default, 0, 300, 0, false), "", "fuera de lo que cabe en un byte");
        assert_eq!(mouse_bytes(E::Utf8, 0, 300, 0, false).chars().nth(4), char::from_u32(333));
        assert_eq!(key_bytes(Key::ArrowUp, Modifiers::NONE, false).as_deref(), Some("\x1b[A"));
        assert_eq!(key_bytes(Key::ArrowUp, Modifiers::NONE, true).as_deref(), Some("\x1bOA"));
        assert_eq!(key_bytes(Key::Enter, Modifiers::NONE, false).as_deref(), Some("\r"));
        assert_eq!(key_bytes(Key::Num1, Modifiers::NONE, false), None);
        assert_eq!(color(vt100::Color::Idx(196), true, true, Color32::WHITE), Color32::from_rgb(255, 0, 0));
    }
}
