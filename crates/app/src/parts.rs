//! Piezas de interfaz propias de Forja: pestañas, filas del árbol, botones de icono, cabeceras de panel y
//! avisos. Los cambios de color se animan con la duración de Ajustes › Apariencia (0 = sin animación);
//! egui solo vuelve a dibujar mientras dura una transición, así que en reposo no gastan CPU.

use crate::{look, seti};
use eframe::egui::{self, Color32, FontFamily, FontId, Id, Rect, Response, Sense, Stroke, Vec2};
pub use egui_phosphor::regular as ph;
use std::path::Path;

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, t.clamp(0.0, 1.0))
}

/// 0 → 1 al pasar el ratón por encima, con la duración de las animaciones.
fn hover_t(ui: &egui::Ui, id: Id, hovered: bool) -> f32 {
    ui.ctx().animate_bool_with_time(id.with("hover"), hovered, ui.style().animation_time)
}

pub(crate) fn accent(ui: &egui::Ui) -> Color32 {
    ui.visuals().hyperlink_color
}

fn hover_fill(ui: &egui::Ui) -> Color32 {
    ui.visuals().widgets.hovered.weak_bg_fill
}

/// Icono de tipo de archivo (Seti) con el color de su lenguaje.
pub fn file_icon(path: &Path, dark: bool) -> (char, Color32) {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    // pubspec es de Dart aunque sea YAML.
    let key = if name.starts_with("pubspec.") { ".dart".to_owned() } else { name.clone() };
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy().to_lowercase()));
    let hit = seti::ICONS.iter().find(|i| i.0 == key).or_else(|| ext.and_then(|e| seti::ICONS.iter().find(|i| i.0 == e)));
    let (c, d, l) = hit.map_or(seti::DEFAULT, |&(_, c, d, l)| (c, d, l));
    let rgb = if dark { d } else { l };
    (c, Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8))
}

fn paint_file_icon(ui: &egui::Ui, pos: egui::Pos2, path: &Path, size: f32) {
    let (c, color) = file_icon(path, ui.visuals().dark_mode);
    let font = FontId::new(size * 1.25, FontFamily::Name(look::FILE_ICONS.into()));
    ui.painter().text(pos, egui::Align2::CENTER_CENTER, c, font, color);
}

/// Botón cuadrado con un icono de Phosphor; el fondo aparece suavemente al pasar el ratón.
pub fn icon_button(ui: &mut egui::Ui, icon: &str, tip: &str) -> Response {
    let s = ui.spacing().interact_size.y;
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(s), Sense::click());
    focus_ring(ui, &r, rect);
    let t = hover_t(ui, r.id, r.hovered());
    let radius = ui.visuals().widgets.inactive.corner_radius;
    if t > 0.0 {
        ui.painter().rect_filled(rect, radius, hover_fill(ui).gamma_multiply(t));
    }
    let color = mix(ui.visuals().weak_text_color(), ui.visuals().text_color(), t);
    let size = ui.style().text_styles[&egui::TextStyle::Body].size * 1.15;
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, icon, FontId::proportional(size), color);
    r.on_hover_text(tip)
}

/// Cabecera de un panel: icono y título a la izquierda, botones a la derecha.
pub fn header(ui: &mut egui::Ui, icon: &str, title: &str, buttons: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(icon).color(accent(ui)));
        ui.label(egui::RichText::new(title).strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), buttons);
    });
    let r = ui.available_rect_before_wrap();
    ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color));
    ui.add_space(4.0);
}

/// Pestaña de la barra lateral (Archivos, Buscar, Git): icono, texto y subrayado de acento que crece.
pub fn side_tab(ui: &mut egui::Ui, icon: &str, label: &str, selected: bool) -> Response {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let text = if label.is_empty() { icon.to_owned() } else { format!("{icon} {label}") };
    let galley = ui.painter().layout_no_wrap(text, font, Color32::PLACEHOLDER);
    let size = galley.size() + Vec2::new(14.0, 10.0);
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    focus_ring(ui, &r, rect);
    let hover = hover_t(ui, r.id, r.hovered());
    let on = ui.ctx().animate_bool_with_time(r.id.with("sel"), selected, ui.style().animation_time);
    let text = mix(ui.visuals().weak_text_color(), ui.visuals().text_color(), hover.max(on));
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, text);
    if on > 0.0 {
        let w = rect.width() * on;
        let line = Rect::from_center_size(egui::pos2(rect.center().x, rect.bottom() - 1.0), Vec2::new(w, 2.0));
        ui.painter().rect_filled(line, 1.0, accent(ui));
    }
    r
}

/// Fila del árbol de archivos. `dir` es `Some(abierta)` para carpetas.
pub fn tree_row(ui: &mut egui::Ui, depth: usize, path: &Path, name: &str, selected: bool, dir: Option<bool>) -> Response {
    let h = ui.spacing().interact_size.y;
    let (rect, r) = ui.allocate_exact_size(Vec2::new(ui.available_width().max(120.0), h), Sense::click());
    focus_ring(ui, &r, rect);
    let t = hover_t(ui, r.id, r.hovered());
    let sel = ui.ctx().animate_bool_with_time(r.id.with("sel"), selected, ui.style().animation_time);
    let painter = ui.painter();
    if sel > 0.0 {
        painter.rect_filled(rect, 2.0, ui.visuals().selection.bg_fill.gamma_multiply(sel));
        painter.rect_filled(Rect::from_min_size(rect.min, Vec2::new(2.0, rect.height())), 0.0, accent(ui).gamma_multiply(sel));
    }
    if t > 0.0 && !selected {
        painter.rect_filled(rect, 2.0, hover_fill(ui).gamma_multiply(t * 0.7));
    }
    let size = ui.style().text_styles[&egui::TextStyle::Body].size;
    let mut x = rect.left() + 6.0 + depth as f32 * size * 1.1;
    let y = rect.center().y;
    let weak = ui.visuals().weak_text_color();
    match dir {
        Some(open) => {
            // La flecha gira al abrir y cerrar.
            let turn = ui.ctx().animate_bool_with_time(r.id.with("open"), open, ui.style().animation_time);
            let caret = if turn > 0.5 { ph::CARET_DOWN } else { ph::CARET_RIGHT };
            painter.text(egui::pos2(x + 5.0, y), egui::Align2::CENTER_CENTER, caret, FontId::proportional(size * 0.8), weak);
            x += size;
            let folder = if open { ph::FOLDER_OPEN } else { ph::FOLDER_SIMPLE };
            painter.text(egui::pos2(x + 7.0, y), egui::Align2::CENTER_CENTER, folder, FontId::proportional(size * 1.05), mix(weak, accent(ui), 0.55));
        }
        None => {
            x += size;
            paint_file_icon(ui, egui::pos2(x + 7.0, y), path, size);
        }
    }
    x += size * 1.5;
    let color = mix(ui.visuals().text_color(), ui.visuals().strong_text_color(), t);
    ui.painter().text(egui::pos2(x, y), egui::Align2::LEFT_CENTER, name, FontId::proportional(size), color);
    r
}

/// Pestaña de archivo: icono de su lenguaje, punto si hay cambios sin guardar y × que aparece al pasar el
/// ratón. Devuelve (clic en la pestaña, clic para cerrarla).
pub fn file_tab(ui: &mut egui::Ui, path: &Path, name: &str, selected: bool, dirty: bool) -> (Response, bool) {
    let size = ui.style().text_styles[&egui::TextStyle::Body].size;
    let font = FontId::proportional(size);
    let galley = ui.painter().layout_no_wrap(name.to_owned(), font.clone(), Color32::PLACEHOLDER);
    let w = galley.size().x + size * 4.2;
    let h = ui.spacing().interact_size.y + 8.0;
    let (rect, r) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    focus_ring(ui, &r, rect);
    let t = hover_t(ui, r.id, r.hovered());
    let on = ui.ctx().animate_bool_with_time(r.id.with("sel"), selected, ui.style().animation_time);
    let v = ui.visuals();
    let radius = v.widgets.inactive.corner_radius.nw.min(6);
    let shape = egui::CornerRadius { nw: radius, ne: radius, sw: 0, se: 0 };
    let base = mix(v.panel_fill, v.extreme_bg_color, on);
    ui.painter().rect_filled(rect, shape, mix(base, hover_fill(ui), t * (1.0 - on) * 0.6));
    if on > 0.0 {
        // Línea de acento arriba, que se extiende desde el centro.
        let line = Rect::from_center_size(egui::pos2(rect.center().x, rect.top() + 1.0), Vec2::new(rect.width() * on, 2.0));
        ui.painter().rect_filled(line, 0.0, accent(ui));
    }
    paint_file_icon(ui, egui::pos2(rect.left() + size * 1.1, rect.center().y), path, size);
    let text = mix(v.weak_text_color(), v.text_color(), on.max(t));
    ui.painter().galley(egui::pos2(rect.left() + size * 2.0, rect.center().y - galley.size().y / 2.0), galley, text);
    // A la derecha: punto de «sin guardar», que se convierte en × al pasar el ratón.
    let close_rect = Rect::from_center_size(egui::pos2(rect.right() - size * 0.95, rect.center().y), Vec2::splat(size * 1.3));
    let close = ui.interact(close_rect, r.id.with("cerrar"), Sense::click());
    let close_t = hover_t(ui, close.id, close.hovered());
    if close_t > 0.0 {
        ui.painter().rect_filled(close_rect, 3.0, hover_fill(ui).gamma_multiply(close_t));
    }
    if r.hovered() || close.hovered() || !dirty {
        let alpha = if dirty { 1.0 } else { t.max(on * 0.5) };
        ui.painter().text(close_rect.center(), egui::Align2::CENTER_CENTER, ph::X, FontId::proportional(size * 0.85), v.text_color().gamma_multiply(alpha));
    } else {
        ui.painter().circle_filled(close_rect.center(), size * 0.22, v.text_color());
    }
    let close_clicked = close.clicked() || r.middle_clicked();
    (r.on_hover_text(path.display().to_string()), close_clicked)
}

/// Avisos breves en la esquina inferior derecha que aparecen y se desvanecen. Los errores duran más y todo queda
/// en `log` para la campana de la barra de estado.
#[derive(Default)]
pub struct Toasts {
    live: Vec<(String, Option<f64>, bool, Option<String>)>,
    /// Lo avisado en esta sesión, lo último al final: (texto, es un error, detalles técnicos).
    pub log: Vec<(String, bool, Option<String>)>,
    /// Versión nueva que se puede instalar (sale en la campana con «Actualizar») y si se ha pulsado.
    pub update: Option<String>,
    pub update_clicked: bool,
    /// Detalles técnicos abiertos en su ventana («Ver detalles»).
    detail: Option<String>,
    /// Hay avisos que aún no se han mirado en la campana.
    pub unread: bool,
}

const TOAST_SECS: f64 = 2.6;
const ERROR_SECS: f64 = 7.0;

impl Toasts {
    /// La hora de inicio se pone al dibujarlo, en este mismo frame.
    pub fn add(&mut self, msg: impl Into<String>) {
        self.push(msg.into(), false, None);
    }

    /// Un fallo: sale en rojo, dura más y marca la campana.
    pub fn error(&mut self, msg: impl Into<String>) {
        self.push(msg.into(), true, None);
    }

    /// Un fallo con su causa técnica: sale una frase normal («No se pudo guardar x: no hay permiso…») y el texto
    /// completo queda tras «Ver detalles».
    pub fn fail(&mut self, what: impl Into<String>, e: impl std::fmt::Display) {
        let (what, detail) = (what.into(), e.to_string());
        let msg = match plain(&detail) {
            Some(why) => format!("{what}: {why}."),
            None => format!("{what}."),
        };
        self.push(msg, true, Some(detail));
    }

    fn push(&mut self, msg: String, err: bool, detail: Option<String>) {
        self.log.push((msg.clone(), err, detail.clone()));
        if self.log.len() > 200 {
            self.log.remove(0);
        }
        self.unread = true;
        self.live.push((msg, None, err, detail));
    }

    pub fn show(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let fade = ctx.style_of(ctx.theme()).animation_time as f64 * 2.0;
        for t in &mut self.live {
            t.1.get_or_insert(now);
        }
        let secs = |err: bool| if err { ERROR_SECS } else { TOAST_SECS };
        self.live.retain(|(_, t0, err, _)| now - t0.unwrap_or(now) < secs(*err) + fade);
        if let Some(d) = &self.detail {
            let mut open = true;
            egui::Window::new("Detalles del error").open(&mut open).collapsible(false).default_width(480.0).show(ctx, |ui| {
                ui.weak("La información técnica completa, por si hay que avisar del fallo:");
                egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                    ui.add(egui::Label::new(egui::RichText::new(d).monospace()).selectable(true));
                });
                if ui.button(format!("{} Copiar", ph::COPY)).clicked() {
                    ui.ctx().copy_text(d.clone());
                }
            });
            if !open {
                self.detail = None;
            }
        }
        if self.live.is_empty() {
            return;
        }
        egui::Area::new(Id::unique("avisos"))
            .anchor(egui::Align2::RIGHT_BOTTOM, Vec2::new(-16.0, -36.0))
            .order(egui::Order::Tooltip)
            .show(ctx, |ui| {
                for (msg, t0, err, detail) in &self.live {
                    let age = now - t0.unwrap_or(now);
                    let alpha = if fade <= 0.0 {
                        1.0
                    } else if age < fade {
                        age / fade
                    } else {
                        ((secs(*err) + fade - age) / fade).min(1.0)
                    };
                    ui.scope(|ui| {
                        ui.set_opacity(alpha.clamp(0.0, 1.0) as f32);
                        // Sube un poco mientras aparece.
                        ui.add_space(((1.0 - alpha.min(1.0)) * 8.0) as f32);
                        egui::Frame::popup(ui.style()).show(ui, |ui| {
                            ui.set_max_width(420.0);
                            ui.horizontal_wrapped(|ui| {
                                let (icon, color) = if *err { (ph::WARNING_CIRCLE, ui.visuals().error_fg_color) } else { (ph::CHECK_CIRCLE, accent(ui)) };
                                ui.label(egui::RichText::new(icon).color(color));
                                ui.label(msg);
                                if let Some(d) = detail && ui.small_button("Ver detalles").clicked() {
                                    self.detail = Some(d.clone());
                                }
                            });
                        });
                    });
                }
            });
        ctx.request_repaint_after(std::time::Duration::from_millis(16));
    }
}

/// Un error dentro de un panel: la frase normal en rojo y, debajo, «Ver detalles» con el texto técnico.
pub fn error_label(ui: &mut egui::Ui, what: &str, detail: &str) {
    let msg = match plain(detail) {
        Some(why) => format!("{what}: {why}."),
        None => format!("{what}."),
    };
    ui.colored_label(ui.visuals().error_fg_color, msg);
    egui::CollapsingHeader::new("Ver detalles").id_salt(("detalles", what)).show(ui, |ui| {
        ui.add(egui::Label::new(egui::RichText::new(detail).monospace()).selectable(true));
    });
}

/// La causa de un error del sistema en palabras normales, si se conoce (códigos de Windows y de Linux).
fn plain(detail: &str) -> Option<&'static str> {
    let d = detail.to_lowercase();
    let code = d.rsplit_once("os error ").and_then(|(_, c)| c.trim_end_matches(')').trim().parse::<i32>().ok());
    Some(match code {
        Some(2 | 3) => "no existe (puede que se haya movido o borrado)",
        Some(5 | 13) => "no hay permiso (el archivo o la carpeta son de solo lectura, o hace falta ser administrador)",
        Some(32 | 33) => "otro programa lo tiene abierto; ciérralo y vuelve a intentarlo",
        Some(112 | 28) => "el disco está lleno",
        Some(183 | 17) => "ya existe uno con ese nombre",
        _ if d.contains("timed out") || d.contains("tiempo de espera") => "la conexión tardó demasiado; mira si hay internet",
        _ if d.contains("dns") || d.contains("connect") || d.contains("conexión") => "no se pudo conectar; mira si hay internet",
        _ => return None,
    })
}

/// Campana de avisos: marcada con el acento mientras haya alguno sin mirar. Un clic abre o cierra la lista.
pub fn bell(ui: &mut egui::Ui, t: &Toasts, open: &mut bool) -> Response {
    let (icon, color) = if t.unread { (ph::BELL_RINGING, accent(ui)) } else { (ph::BELL, ui.visuals().weak_text_color()) };
    let r = ui.add(egui::Button::new(egui::RichText::new(icon).color(color)).frame(false)).on_hover_text("Avisos");
    if r.clicked() {
        *open = !*open;
    }
    r
}

/// Lista de avisos encima de la campana; se cierra con Esc, con la campana o con un clic fuera.
pub fn bell_list(ctx: &egui::Context, t: &mut Toasts, open: &mut bool, bell: Option<Rect>) {
    if !*open {
        return;
    }
    t.unread = false;
    let r = egui::Area::new(Id::unique("lista-avisos")).anchor(egui::Align2::RIGHT_BOTTOM, Vec2::new(-8.0, -30.0)).order(egui::Order::Foreground).show(ctx, |ui| {
      egui::Frame::popup(ui.style()).show(ui, |ui| {
        ui.set_width(420.0);
        ui.horizontal(|ui| {
            ui.strong("Avisos");
            if !t.log.is_empty() && ui.small_button("Borrar todos").clicked() {
                t.log.clear();
            }
        });
        if let Some(v) = &t.update {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(ph::ARROW_CIRCLE_UP).color(accent(ui)));
                ui.label(format!("Forja {v} está publicada"));
                if ui.button("Actualizar").on_hover_text("La baja, comprueba su huella y la cambia por esta; tus ajustes no se tocan").clicked() {
                    t.update_clicked = true;
                }
            });
            ui.separator();
        }
        if t.log.is_empty() && t.update.is_none() {
            ui.weak("No hay avisos.");
        }
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            let mut pick = None;
            for (msg, err, detail) in t.log.iter().rev() {
                ui.horizontal_wrapped(|ui| {
                    let (icon, color) = if *err { (ph::WARNING_CIRCLE, ui.visuals().error_fg_color) } else { (ph::CHECK_CIRCLE, ui.visuals().weak_text_color()) };
                    ui.label(egui::RichText::new(icon).color(color));
                    ui.label(msg);
                    if let Some(d) = detail && ui.small_button("Ver detalles").clicked() {
                        pick = Some(d.clone());
                    }
                });
            }
            if pick.is_some() {
                t.detail = pick;
            }
        });
      });
    });
    let outside = ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !r.response.rect.contains(p) && !bell.is_some_and(|b| b.contains(p))));
    if outside || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        *open = false;
    }
}

/// Botón de la barra de iconos vertical: el icono solo, con una raya de acento al lado si su panel está abierto.
pub fn rail_button(ui: &mut egui::Ui, icon: &str, tip: &str, selected: bool) -> Response {
    let size = Vec2::splat(ui.available_width().max(28.0));
    let (rect, r) = ui.allocate_exact_size(Vec2::new(size.x, size.x * 0.95), Sense::click());
    focus_ring(ui, &r, rect);
    let t = hover_t(ui, r.id, r.hovered());
    let on = ui.ctx().animate_bool_with_time(r.id.with("sel"), selected, ui.style().animation_time);
    if t > 0.0 {
        ui.painter().rect_filled(rect.shrink(2.0), 6.0, hover_fill(ui).gamma_multiply(t));
    }
    if on > 0.0 {
        let bar = Rect::from_center_size(egui::pos2(rect.left() + 1.0, rect.center().y), Vec2::new(2.5, rect.height() * 0.6 * on));
        ui.painter().rect_filled(bar, 1.0, accent(ui));
    }
    let color = mix(ui.visuals().weak_text_color(), accent(ui), on).lerp_to_gamma(ui.visuals().text_color(), t * (1.0 - on));
    let font = FontId::proportional(ui.style().text_styles[&egui::TextStyle::Body].size * 1.35);
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, icon, font, color);
    r.on_hover_text(tip)
}

/// Caja de búsqueda dibujada en `rect` de la barra de menús: parece un campo y abre la paleta al pulsarla.
pub fn search_box(ui: &mut egui::Ui, rect: Rect, hint: &str, keys: &str) -> Response {
    let r = ui.interact(rect, Id::unique("caja-busqueda"), Sense::click());
    focus_ring(ui, &r, rect);
    let t = hover_t(ui, r.id, r.hovered());
    let v = ui.visuals();
    let stroke = Stroke::new(1.0, mix(v.widgets.noninteractive.bg_stroke.color, accent(ui), t));
    ui.painter().rect(rect, 6.0, v.extreme_bg_color, stroke, egui::StrokeKind::Inside);
    let font = egui::TextStyle::Body.resolve(ui.style());
    let y = rect.center().y;
    ui.painter().text(egui::pos2(rect.left() + 10.0, y), egui::Align2::LEFT_CENTER, format!("{}  {hint}", ph::MAGNIFYING_GLASS), font.clone(), v.weak_text_color());
    let small = FontId::proportional(font.size * 0.85);
    ui.painter().text(egui::pos2(rect.right() - 10.0, y), egui::Align2::RIGHT_CENTER, keys, small, v.weak_text_color());
    r.on_hover_text("Paleta de comandos: todas las órdenes de Forja")
}

/// Un atajo dibujado como teclas: cada parte de «Ctrl+Mayús+P» en su tecla con canto inferior.
pub fn keycap(ui: &mut egui::Ui, keys: &str) {
    let v = ui.visuals().clone();
    let font = FontId::proportional(ui.style().text_styles[&egui::TextStyle::Body].size * 0.86);
    ui.spacing_mut().item_spacing.x = 3.0;
    for k in keys.split('+') {
        let g = ui.painter().layout_no_wrap(k.to_owned(), font.clone(), v.text_color());
        let size = Vec2::new((g.size().x + 12.0).max(g.size().y + 8.0), g.size().y + 8.0);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let rect = rect.translate(Vec2::new(0.0, -1.0));
        let r = 4.0;
        ui.painter().rect_filled(rect.translate(Vec2::new(0.0, 2.0)), r, v.widgets.noninteractive.bg_stroke.color);
        ui.painter().rect(rect, r, v.extreme_bg_color, Stroke::new(1.0, v.widgets.noninteractive.bg_stroke.color), egui::StrokeKind::Inside);
        ui.painter().galley(rect.center() - g.size() / 2.0, g, v.text_color());
    }
}

/// Anillo de foco de los componentes propios: sin él no se ve dónde está el teclado (Tab, flechas, F6).
fn focus_ring(ui: &egui::Ui, r: &Response, rect: Rect) {
    if r.has_focus() {
        ui.painter().rect_stroke(rect.shrink(0.5), 3.0, egui::Stroke::new(1.5, accent(ui)), egui::StrokeKind::Inside);
    }
}

#[cfg(test)]
mod plain_tests {
    #[test]
    fn plain() {
        assert_eq!(super::plain("Acceso denegado. (os error 5)"), Some("no hay permiso (el archivo o la carpeta son de solo lectura, o hace falta ser administrador)"));
        assert_eq!(super::plain("Permission denied (os error 13)").map(|s| &s[..9]), Some("no hay pe"));
        assert!(super::plain("error sending request: operation timed out").unwrap().contains("tardó"));
        assert_eq!(super::plain("wasm trap: unreachable"), None);
    }
}
