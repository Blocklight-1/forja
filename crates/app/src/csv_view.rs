//! CSV como tabla: ver y editar celdas (doble clic), cabecera fija y ordenar al verla (el archivo no cambia de orden).
//! No guarda una copia de la tabla: cada frame lee del texto solo las filas que se ven. Una fila puede ocupar varias
//! líneas (celdas entre comillas con saltos de línea dentro): se apunta en qué línea empieza cada una.

use eframe::egui::{self, Align2, Color32, Rect, Sense, vec2};
use forja_core::{Buffer, Sel};
use std::path::Path;

/// Lo que recuerda la tabla de un CSV abierto en modo tabla.
#[derive(Default)]
pub struct CsvView {
    /// Columna por la que se ordena, si es ascendente, la versión del texto y el orden de las líneas para ella.
    sort: Option<(usize, bool, u64, Vec<u32>)>,
    /// Celda que se edita: línea, columna y texto; `true` la primera vez, para darle el foco.
    edit: Option<(usize, usize, String, bool)>,
    /// Ancho de cada columna, calculado con las primeras filas.
    widths: Vec<f32>,
    /// Versión del texto y línea en la que empieza cada fila (la 0, la cabecera), más una de cierre.
    index: (u64, Vec<u32>),
}

/// Línea en la que empieza cada fila, y al final la línea donde acabaría una más: un salto de línea entre comillas
/// no corta la fila. La última línea vacía (el salto final) no es una fila.
fn records(r: &forja_core::Rope) -> Vec<u32> {
    let (mut v, mut line, mut quoted) = (vec![0u32], 0u32, false);
    for ch in r.chunks() {
        for c in ch.bytes() {
            match c {
                b'"' => quoted = !quoted,
                b'\n' => {
                    line += 1;
                    if !quoted {
                        v.push(line);
                    }
                }
                _ => {}
            }
        }
    }
    if *v.last().unwrap() as usize != r.len_lines() - 1 || forja_core::line_len(r, r.len_lines() - 1) > 0 {
        v.push(r.len_lines() as u32);
    }
    v
}

pub fn is_csv(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("csv") || e.eq_ignore_ascii_case("tsv"))
}

/// Separador: tabulador en .tsv; si no, el que más aparezca en la cabecera entre coma y punto y coma (Excel en
/// español guarda con «;»).
pub fn delimiter(path: &Path, header: &str) -> char {
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("tsv")) {
        return '\t';
    }
    if header.matches(';').count() > header.matches(',').count() { ';' } else { ',' }
}

/// Celdas de una línea, con comillas ("a,b" y "" dentro de ellas).
pub fn fields(line: &str, d: char) -> Vec<String> {
    let (mut out, mut cur, mut quoted) = (Vec::new(), String::new(), false);
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cur.push('"');
                chars.next();
            }
            '"' if quoted => quoted = false,
            '"' if cur.is_empty() => quoted = true,
            c if c == d && !quoted => out.push(std::mem::take(&mut cur)),
            c => cur.push(c),
        }
    }
    out.push(cur);
    out
}

/// Línea a partir de sus celdas, con comillas solo donde hacen falta.
pub fn join(cells: &[String], d: char) -> String {
    let q = |c: &String| if c.contains([d, '"', '\n']) || c.starts_with(' ') { format!("\"{}\"", c.replace('"', "\"\"")) } else { c.clone() };
    cells.iter().map(q).collect::<Vec<_>>().join(&d.to_string())
}

/// Caracteres de la fila que va de la línea `a` a la `b` (sin incluirla), sin el salto final.
fn span(b: &Buffer, a: usize, z: usize) -> (usize, usize) {
    let r = &b.rope;
    (r.line_to_char(a), r.line_to_char(z - 1) + forja_core::line_len(r, z - 1))
}

/// Texto de la fila que va de la línea `a` a la `z` (sin incluirla).
fn record(b: &Buffer, a: usize, z: usize) -> String {
    let (s, e) = span(b, a, z);
    b.rope.slice(s..e).to_string().replace("\r\n", "\n").trim_end_matches('\r').to_owned()
}

/// Para ordenar: como números si lo son las dos, si no como texto sin distinguir mayúsculas.
fn compare(a: &str, b: &str) -> std::cmp::Ordering {
    match (a.trim().replace(',', ".").parse::<f64>(), b.trim().replace(',', ".").parse::<f64>()) {
        (Ok(x), Ok(y)) => x.total_cmp(&y),
        _ => a.to_lowercase().cmp(&b.to_lowercase()),
    }
}

impl CsvView {
    /// Dibuja la tabla. `true` si se cambió alguna celda.
    pub fn ui(&mut self, ui: &mut egui::Ui, b: &mut Buffer, path: &Path, readonly: bool) -> bool {
        let version = b.version;
        if self.index.0 != version || self.index.1.is_empty() {
            self.index = (version, records(&b.rope));
        }
        let ix = &self.index.1;
        let lines = ix.len() - 1;
        if lines == 0 || b.rope.len_chars() == 0 {
            ui.weak("El archivo está vacío.");
            return false;
        }
        let line = |b: &Buffer, i: usize| record(b, ix[i] as usize, ix[i + 1] as usize);
        let header_text = line(b, 0);
        let d = delimiter(path, &header_text);
        let header = fields(&header_text, d);
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        let cw = ui.fonts_mut(|f| f.glyph_width(&font, '0'));
        if self.widths.len() != header.len() {
            let mut w: Vec<usize> = header.iter().map(|h| h.chars().count() + 2).collect();
            for l in 1..lines.min(200) {
                for (i, c) in fields(&line(b, l), d).iter().enumerate().take(w.len()) {
                    w[i] = w[i].max(c.chars().count());
                }
            }
            self.widths = w.iter().map(|&n| (n.clamp(3, 40) as f32 + 1.5) * cw).collect();
        }
        let rows = lines - 1;
        if let Some((col, asc, v, order)) = &mut self.sort {
            if *v != version {
                let keys: Vec<String> = (1..lines).map(|l| fields(&line(b, l), d).into_iter().nth(*col).unwrap_or_default()).collect();
                let mut o: Vec<u32> = (1..lines as u32).collect();
                o.sort_by(|&x, &y| compare(&keys[x as usize - 1], &keys[y as usize - 1]));
                if !*asc {
                    o.reverse();
                }
                (*v, *order) = (version, o);
            }
        }
        let rh = ui.text_style_height(&egui::TextStyle::Monospace) + 6.0;
        let (grid, weak, strong) = (ui.visuals().widgets.noninteractive.bg_stroke, ui.visuals().weak_text_color(), ui.visuals().strong_text_color());
        let text = ui.visuals().text_color();
        let total: f32 = self.widths.iter().sum::<f32>() + 8.0 * cw;
        let mut commit = None;
        let mut sort_by = None;
        ui.weak(format!("{rows} filas, {} columnas. Doble clic en una celda para cambiarla; un clic en la cabecera ordena la vista (el archivo no cambia).", header.len()));
        egui::ScrollArea::horizontal().id_salt("csv-h").auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            // Cabecera fija: fuera del desplazamiento vertical.
            ui.horizontal(|ui| {
                let (num, _) = ui.allocate_exact_size(vec2(8.0 * cw, rh), Sense::hover());
                ui.painter().rect_filled(num, 0.0, ui.visuals().faint_bg_color);
                for (i, h) in header.iter().enumerate() {
                    let (rect, resp) = ui.allocate_exact_size(vec2(self.widths[i], rh), Sense::click());
                    ui.painter().rect_filled(rect, 0.0, ui.visuals().faint_bg_color);
                    let arrow = match &self.sort {
                        Some((c, asc, ..)) if *c == i => if *asc { " ▲" } else { " ▼" },
                        _ => "",
                    };
                    cell(ui, rect, &format!("{h}{arrow}"), &font, strong, grid);
                    if resp.on_hover_text("Ordenar por esta columna").clicked() {
                        sort_by = Some(i);
                    }
                }
            });
            egui::ScrollArea::vertical().id_salt("csv-v").auto_shrink(false).min_scrolled_width(total).show_rows(ui, rh, rows, |ui, range| {
                for row in range {
                    let l = self.sort.as_ref().map_or(row + 1, |s| s.3.get(row).map_or(row + 1, |&x| x as usize));
                    let cells = fields(&line(b, l), d);
                    ui.horizontal(|ui| {
                        let (num, _) = ui.allocate_exact_size(vec2(8.0 * cw, rh), Sense::hover());
                        // El número de línea del archivo donde empieza la fila.
                        ui.painter().text(num.right_center() - vec2(cw, 0.0), Align2::RIGHT_CENTER, (ix[l] + 1).to_string(), font.clone(), weak);
                        for (i, w) in self.widths.iter().enumerate() {
                            let (rect, resp) = ui.allocate_exact_size(vec2(*w, rh), Sense::click());
                            let value = cells.get(i).map_or("", |s| s.as_str());
                            match &mut self.edit {
                                Some((el, ec, t, first)) if *el == l && *ec == i => {
                                    let te = if t.contains('\n') { egui::TextEdit::multiline(t) } else { egui::TextEdit::singleline(t) };
                                    let te = ui.put(rect, te.font(font.clone()).margin(vec2(4.0, 2.0)));
                                    if std::mem::take(first) {
                                        te.request_focus();
                                    }
                                    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                                        commit = Some(None);
                                    } else if te.lost_focus() {
                                        commit = Some(Some((l, i, t.clone())));
                                    }
                                }
                                _ => {
                                    cell(ui, rect, &value.replace('\n', " ↵ "), &font, text, grid);
                                    let resp = if value.chars().count() as f32 * cw > *w { resp.on_hover_text(value) } else { resp };
                                    if resp.double_clicked() && !readonly {
                                        self.edit = Some((l, i, value.to_owned(), true));
                                    }
                                }
                            }
                        }
                    });
                }
            });
        });
        if let Some(i) = sort_by {
            self.sort = match self.sort.take() {
                Some((c, true, ..)) if c == i => Some((i, false, u64::MAX, vec![])),
                Some((c, false, ..)) if c == i => None,
                _ => Some((i, true, u64::MAX, vec![])),
            };
        }
        match commit {
            Some(None) => self.edit = None,
            Some(Some((l, col, value))) => {
                self.edit = None;
                let mut cells = fields(&line(b, l), d);
                if cells.get(col) == Some(&value) {
                    return false;
                }
                cells.resize(cells.len().max(col + 1), String::new());
                cells[col] = value;
                let (a, end) = span(b, ix[l] as usize, ix[l + 1] as usize);
                b.set_sels(0, vec![Sel::new(a, end)]);
                b.paste(0, &join(&cells, d));
                return true;
            }
            None => {}
        }
        false
    }
}

/// Una celda: su texto recortado al ancho y la rejilla a la derecha y abajo.
fn cell(ui: &egui::Ui, rect: Rect, text: &str, font: &egui::FontId, color: Color32, grid: egui::Stroke) {
    let p = ui.painter().with_clip_rect(rect.shrink2(vec2(2.0, 0.0)));
    p.text(rect.left_center() + vec2(5.0, 0.0), Align2::LEFT_CENTER, text, font.clone(), color);
    ui.painter().line_segment([rect.right_top(), rect.right_bottom()], grid);
    ui.painter().line_segment([rect.left_bottom(), rect.right_bottom()], grid);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_fields() {
        assert_eq!(fields(r#"a,"b,c","di""jo",,e"#, ','), ["a", "b,c", "di\"jo", "", "e"]);
        assert_eq!(fields("x;y", ';'), ["x", "y"]);
        let cells: Vec<String> = ["a", "b,c", "di\"jo", ""].map(String::from).to_vec();
        assert_eq!(join(&cells, ','), r#"a,"b,c","di""jo","#);
        assert_eq!(fields(&join(&cells, ','), ','), cells);
        assert_eq!(delimiter(Path::new("x.csv"), "a;b;c,d"), ';');
        assert_eq!(compare("10", "9"), std::cmp::Ordering::Greater);
        assert_eq!(compare("b", "A"), std::cmp::Ordering::Greater);
    }

    #[test]
    fn rows_with_line_breaks_inside_quotes() {
        let b = Buffer::new("n,v\nuno,\"a\nb\"\ndos,2\n");
        assert_eq!(records(&b.rope), [0, 1, 3, 4]);
        assert_eq!(fields(&record(&b, 1, 3), ','), ["uno", "a\nb"]);
        assert_eq!(records(&Buffer::new("n,v\nuno,1").rope), [0, 1, 2], "sin salto final");
    }

    #[test]
    fn edit_cell_keeps_the_rest() {
        let mut b = Buffer::new("n,v\nuno,1\ndos,2\n");
        let mut cells = fields(&record(&b, 2, 3), ',');
        cells[1] = "3,5".into();
        let a = b.rope.line_to_char(2);
        b.set_sels(0, vec![Sel::new(a, a + 5)]);
        b.paste(0, &join(&cells, ','));
        assert_eq!(b.rope.to_string(), "n,v\nuno,1\ndos,\"3,5\"\n");
    }
}
