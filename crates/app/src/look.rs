//! Apariencia: aplica un `Look` (colores, fuentes, tamaños, densidad, esquinas) a egui, y la página
//! Ajustes › Apariencia con su vista previa. Nada cambia en Forja hasta pulsar «Aplicar».

use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle, Theme, Vec2};
use forja_config::{Colors, Look, Mode, Settings, Side};
use std::{path::PathBuf, sync::Arc};

const ARCHIVO: &[u8] = include_bytes!("../fonts/Archivo.ttf");
const MARTIAN: &[u8] = include_bytes!("../fonts/MartianMono.ttf");
const SETI: &[u8] = include_bytes!("../fonts/seti.ttf");
/// Familia de los iconos de tipo de archivo (Seti); los de la interfaz (Phosphor) van mezclados con el texto.
pub const FILE_ICONS: &str = "seti";
/// Fuentes de la vista previa, para verlas antes de aplicarlas.
const PREVIEW_UI: &str = "vista-ui";
const PREVIEW_MONO: &str = "vista-mono";
pub const TERMINAL: &str = "terminal";

/// Duración de las animaciones para cada ajuste: sin animación, rápidas, normales, suaves.
pub const MOTION: [f32; 4] = [0.0, 0.08, 0.16, 0.28];

pub fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// Texto legible encima del acento: blanco o casi negro, el que más contraste.
fn on(c: Color32) -> Color32 {
    let l = 0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32;
    if l > 150.0 { Color32::from_rgb(25, 25, 25) } else { Color32::WHITE }
}

pub fn colors(l: &Look, dark: bool) -> &Colors {
    if dark { &l.dark } else { &l.light }
}

fn font_dirs() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        let mut v = vec![PathBuf::from(std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into())).join("Fonts")];
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            v.push(PathBuf::from(local).join(r"Microsoft\Windows\Fonts"));
        }
        v
    }
    // shortcut: las carpetas de fuentes de siempre en Linux, sin preguntar a fontconfig.
    #[cfg(not(windows))]
    {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        vec!["/usr/share/fonts".into(), "/usr/local/share/fonts".into(), home.join(".local/share/fonts"), home.join(".fonts")]
    }
}

/// Fuentes que se pueden elegir: las dos de Forja, la de egui y todas las instaladas en Windows.
pub fn font_choices() -> Vec<String> {
    let mut files: Vec<String> = font_dirs()
        .iter()
        .flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| {
            let n = n.to_lowercase();
            n.ends_with(".ttf") || n.ends_with(".otf")
        })
        .collect();
    files.sort_by_key(|n| n.to_lowercase());
    files.dedup();
    ["Archivo", "Martian Mono", "egui"].into_iter().map(String::from).chain(files).collect()
}

/// `None` = la de egui (o una fuente que ya no está instalada).
fn font_data(name: &str) -> Option<FontData> {
    match name {
        "Archivo" => Some(FontData::from_static(ARCHIVO)),
        "Martian Mono" => Some(FontData::from_static(MARTIAN)),
        _ => font_dirs().iter().find_map(|d| std::fs::read(d.join(name)).ok()).map(FontData::from_owned),
    }
}

/// Fuentes del diseño aplicado y, aparte, las del borrador para la vista previa.
pub fn set_fonts(ctx: &egui::Context, applied: &Look, draft: &Look) {
    let mut defs = FontDefinitions::default();
    let fams = [
        (FontFamily::Proportional, &applied.ui_font),
        (FontFamily::Monospace, &applied.editor_font),
        (FontFamily::Name(PREVIEW_UI.into()), &draft.ui_font),
        (FontFamily::Name(PREVIEW_MONO.into()), &draft.editor_font),
    ];
    for (fam, name) in fams {
        // Detrás, las de egui: tienen los símbolos que a la fuente elegida le falten.
        let base = if fam == FontFamily::Monospace || matches!(&fam, FontFamily::Name(n) if &**n == PREVIEW_MONO) {
            defs.families[&FontFamily::Monospace].clone()
        } else {
            defs.families[&FontFamily::Proportional].clone()
        };
        let mut list = base;
        if !defs.font_data.contains_key(name.as_str()) {
            if let Some(data) = font_data(name) {
                defs.font_data.insert(name.clone(), Arc::new(data));
            }
        }
        if defs.font_data.contains_key(name.as_str()) {
            list.insert(0, name.clone());
        }
        defs.families.insert(fam, list);
    }
    // Detrás de la fuente de texto, para poder poner iconos dentro de cualquier etiqueta.
    egui_phosphor::add_to_fonts(&mut defs, egui_phosphor::Variant::Regular);
    if let Some(f) = defs.families.get_mut(&FontFamily::Name(PREVIEW_UI.into())) {
        f.push("phosphor".into());
    }
    defs.font_data.insert(FILE_ICONS.into(), Arc::new(FontData::from_static(SETI)));
    defs.families.insert(FontFamily::Name(FILE_ICONS.into()), vec![FILE_ICONS.into()]);
    ctx.set_fonts(defs);
}

fn visuals(l: &Look, dark: bool) -> egui::Visuals {
    let c = colors(l, dark);
    let (ed, panel, bars, text, dim, acc, line, sel) =
        (rgb(c.editor), rgb(c.panel), rgb(c.bars), rgb(c.text), rgb(c.dim), rgb(c.accent), rgb(c.line), rgb(c.selection));
    let mut v = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    let border = Stroke::new(l.borders, line);
    let r = CornerRadius::same(l.corners);
    v.override_text_color = Some(text);
    v.weak_text_color = Some(dim);
    v.panel_fill = panel;
    v.window_fill = panel;
    v.extreme_bg_color = ed;
    v.text_edit_bg_color = Some(ed);
    v.faint_bg_color = mix(panel, ed, 0.5);
    v.hyperlink_color = acc;
    v.selection.bg_fill = sel;
    v.selection.stroke = Stroke::new(1.0, text);
    v.window_stroke = border;
    v.window_corner_radius = r;
    v.menu_corner_radius = r;
    v.text_cursor.stroke = Stroke::new(2.0, acc);
    let w = &mut v.widgets;
    for s in [&mut w.noninteractive, &mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
        s.corner_radius = r;
        s.fg_stroke = Stroke::new(1.0, text);
    }
    w.noninteractive.bg_fill = panel;
    w.noninteractive.weak_bg_fill = panel;
    w.noninteractive.bg_stroke = border;
    w.noninteractive.fg_stroke = Stroke::new(1.0, text);
    w.inactive.bg_fill = bars;
    w.inactive.weak_bg_fill = bars;
    // Los campos de texto usan este borde: tiene que verse sobre los paneles.
    w.inactive.bg_stroke = if l.borders > 0.0 { Stroke::new(l.borders, mix(line, dim, 0.4)) } else { Stroke::NONE };
    w.hovered.bg_fill = mix(bars, acc, 0.22);
    w.hovered.weak_bg_fill = mix(bars, acc, 0.22);
    w.hovered.bg_stroke = Stroke::new(l.borders.max(1.0), acc);
    // egui saca de aquí el color del texto en negrita: tiene que ser el del texto, no uno sobre el acento.
    w.active.bg_fill = mix(bars, acc, 0.4);
    w.active.weak_bg_fill = mix(bars, acc, 0.4);
    w.active.bg_stroke = Stroke::new(l.borders.max(1.0), acc);
    w.open.bg_fill = mix(bars, acc, 0.15);
    w.open.weak_bg_fill = mix(bars, acc, 0.15);
    w.open.bg_stroke = border;
    v
}

fn style(st: &mut egui::Style, l: &Look) {
    let (item, pad, h) = match l.density {
        0 => (Vec2::new(6.0, 2.0), Vec2::new(4.0, 1.0), 18.0),
        2 => (Vec2::new(10.0, 7.0), Vec2::new(10.0, 5.0), 26.0),
        _ => (Vec2::new(8.0, 4.0), Vec2::new(6.0, 3.0), 20.0),
    };
    st.spacing.item_spacing = item;
    st.spacing.button_padding = pad;
    st.spacing.interact_size.y = h;
    st.animation_time = MOTION[l.motion.min(3) as usize];
    let ui = l.ui_size;
    st.text_styles = [
        (TextStyle::Small, FontId::proportional(ui * 0.8)),
        (TextStyle::Body, FontId::proportional(ui)),
        (TextStyle::Button, FontId::proportional(ui)),
        (TextStyle::Heading, FontId::proportional(ui * 1.5)),
        (TextStyle::Monospace, FontId::monospace(l.editor_size)),
        (TextStyle::Name(TERMINAL.into()), FontId::monospace(l.terminal_size)),
    ]
    .into();
}

/// Aplica a toda la ventana el diseño y el modo de los ajustes.
pub fn apply(ctx: &egui::Context, s: &Settings) {
    set_fonts(ctx, &s.look, &s.look);
    for (theme, dark) in [(Theme::Light, false), (Theme::Dark, true)] {
        ctx.set_visuals_of(theme, visuals(&s.look, dark));
        ctx.style_mut_of(theme, |st| style(st, &s.look));
    }
    ctx.set_theme(match s.mode {
        Mode::Light => egui::ThemePreference::Light,
        Mode::Dark => egui::ThemePreference::Dark,
        Mode::System => egui::ThemePreference::System,
    });
    // La barra de título la pinta el sistema: se le pide el mismo modo que Forja (en Windows, DWM).
    ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(match s.mode {
        Mode::Light => egui::SystemTheme::Light,
        Mode::Dark => egui::SystemTheme::Dark,
        Mode::System => egui::SystemTheme::SystemDefault,
    }));
    ctx.set_zoom_factor(s.look.zoom);
}

/// Estado de la página de Apariencia mientras está abierta.
pub struct Page {
    pub draft: Look,
    pub mode: Mode,
    /// Colores de qué modo se editan y se ven en la vista previa.
    pub dark: bool,
    fonts: Vec<String>,
    save_name: String,
    /// Fuentes de la vista previa ya cargadas.
    loaded: (String, String),
    /// Temas del código: los de Forja y los de las extensiones activas.
    themes: Vec<String>,
}

impl Page {
    pub fn new(s: &Settings, dark_now: bool, extra_themes: Vec<String>) -> Page {
        let l = s.look.clone();
        let loaded = (l.ui_font.clone(), l.editor_font.clone());
        let themes = forja_syntax::Highlighter::themes().into_iter().map(String::from).chain(extra_themes).collect();
        Page { draft: l, mode: s.mode, dark: dark_now, fonts: font_choices(), save_name: String::new(), loaded, themes }
    }
}

fn section(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(egui::RichText::new(title).strong().size(ui.style().text_styles[&TextStyle::Body].size * 1.15));
        ui.add_space(4.0);
        add(ui);
    });
}

fn pick<T: PartialEq + Copy>(ui: &mut egui::Ui, value: &mut T, opts: &[(T, &str)]) {
    ui.horizontal(|ui| {
        for &(v, name) in opts {
            ui.selectable_value(value, v, name);
        }
    });
}

fn combo(ui: &mut egui::Ui, id: &str, value: &mut String, opts: &[String]) {
    egui::ComboBox::from_id_salt(id).width(190.0).selected_text(value.as_str()).show_ui(ui, |ui| {
        for o in opts {
            ui.selectable_value(value, o.clone(), o);
        }
    });
}

/// La página. Devuelve `true` si hay que aplicar y guardar los ajustes.
pub fn page(ui: &mut egui::Ui, p: &mut Page, s: &mut Settings) -> bool {
    let mut apply = false;
    if p.loaded != (p.draft.ui_font.clone(), p.draft.editor_font.clone()) {
        set_fonts(ui.ctx(), &s.look, &p.draft);
        p.loaded = (p.draft.ui_font.clone(), p.draft.editor_font.clone());
    }
    ui.heading("Apariencia");
    ui.weak("Elige un diseño y cambia lo que quieras. La vista previa cambia al momento; Forja no cambia hasta que pulses Aplicar.");
    ui.add_space(6.0);
    let preview_w = 440.0;
    ui.horizontal_top(|ui| {
        let left_w = (ui.available_width() - preview_w - 24.0).max(420.0);
        ui.vertical(|ui| {
            ui.set_width(left_w);
            section(ui, "Diseño", |ui| {
                let builtin = forja_config::builtin();
                let mut remove = None;
                ui.horizontal_wrapped(|ui| {
                    for (i, l) in builtin.iter().chain(&s.mine).enumerate() {
                        let mine = i >= builtin.len();
                        ui.vertical(|ui| {
                            let (rect, r) = ui.allocate_exact_size(Vec2::new(118.0, 64.0), egui::Sense::click());
                            thumb(ui.painter(), rect, l, p.dark, p.draft.name == l.name);
                            let r = r.on_hover_text(format!("Usar {} como punto de partida", l.name));
                            if r.clicked() {
                                p.draft = l.clone();
                            }
                            ui.horizontal(|ui| {
                                ui.label(if i == 0 { format!("{} (predeterminado)", l.name) } else { l.name.clone() });
                                if mine && ui.small_button("×").on_hover_text("Borrar este diseño").clicked() {
                                    remove = Some(i - builtin.len());
                                }
                            });
                        });
                    }
                });
                if let Some(i) = remove {
                    s.mine.remove(i);
                    apply = true;
                }
            });
            ui.horizontal(|ui| {
                ui.strong("Modo");
                pick(ui, &mut p.mode, &[(Mode::Light, "Claro"), (Mode::Dark, "Oscuro"), (Mode::System, "Del sistema")]);
                ui.weak("Con «Del sistema», Forja sigue el modo de Windows.");
            });
            ui.add_space(4.0);
            ui.columns(2, |c| {
                section(&mut c[0], "Colores", |ui| colors_ui(ui, p));
                section(&mut c[1], "Fuentes y tamaños", |ui| {
                    let d = &mut p.draft;
                    egui::Grid::new("fuentes").num_columns(2).show(ui, |ui| {
                        ui.label("Interfaz");
                        combo(ui, "f-ui", &mut d.ui_font, &p.fonts);
                        ui.end_row();
                        ui.label("Editor");
                        combo(ui, "f-ed", &mut d.editor_font, &p.fonts);
                        ui.end_row();
                        let num = |ui: &mut egui::Ui, name: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>, step: f64| {
                            ui.label(name);
                            ui.add(egui::DragValue::new(v).range(range).speed(step).max_decimals(2));
                            ui.end_row();
                        };
                        num(ui, "Tamaño de la interfaz", &mut d.ui_size, 9.0..=28.0, 0.5);
                        num(ui, "Tamaño del editor", &mut d.editor_size, 8.0..=32.0, 0.5);
                        num(ui, "Tamaño del terminal", &mut d.terminal_size, 8.0..=28.0, 0.5);
                        num(ui, "Interlineado", &mut d.line_height, 1.0..=2.5, 0.05);
                        num(ui, "Zoom general", &mut d.zoom, 0.6..=2.5, 0.05);
                    });
                });
                section(&mut c[0], "Distribución", |ui| {
                    let d = &mut p.draft;
                    let sides = [(Side::Left, "Izquierda"), (Side::Right, "Derecha"), (Side::Hidden, "Oculto")];
                    ui.horizontal(|ui| {
                        ui.label("Barra lateral");
                        pick(ui, &mut d.explorer, &sides);
                    });
                    ui.horizontal(|ui| {
                        ui.label("Chat");
                        pick(ui, &mut d.chat, &sides[..2]);
                    });
                    ui.checkbox(&mut d.status_bar, "Barra de estado");
                    let (mut cards, mut rail) = (d.cards(), d.rail());
                    ui.checkbox(&mut cards, "Paneles como tarjetas").on_hover_text("Esquinas redondeadas y un poco de separación entre paneles");
                    ui.checkbox(&mut rail, "Barra de iconos vertical").on_hover_text("En lugar de las pestañas arriba de la barra lateral");
                    (d.cards, d.rail) = (Some(cards), Some(rail));
                    ui.checkbox(&mut d.line_numbers, "Números de línea");
                });
                section(&mut c[1], "Densidad y forma", |ui| {
                    let d = &mut p.draft;
                    ui.horizontal(|ui| {
                        ui.label("Densidad");
                        pick(ui, &mut d.density, &[(0, "Compacta"), (1, "Normal"), (2, "Espaciosa")]);
                    });
                    ui.horizontal(|ui| {
                        ui.label("Esquinas");
                        pick(ui, &mut d.corners, &[(0, "Rectas"), (3, "Suaves"), (8, "Redondeadas")]);
                    });
                    ui.horizontal(|ui| {
                        ui.label("Bordes");
                        pick(ui, &mut d.borders, &[(0.0, "Sin bordes"), (1.0, "Finos"), (2.0, "Gruesos")]);
                    });
                    ui.horizontal(|ui| {
                        ui.label("Animaciones");
                        pick(ui, &mut d.motion, &[(0, "Sin animación"), (1, "Rápidas"), (2, "Normales"), (3, "Suaves")]);
                    });
                });
            });
        });

        ui.vertical(|ui| {
            ui.set_width(preview_w);
            ui.strong("Vista previa");
            let (rect, _) = ui.allocate_exact_size(Vec2::new(preview_w, 300.0), egui::Sense::hover());
            preview(ui.painter(), rect, &p.draft, p.dark);
            let changed = p.draft != s.look || p.mode != s.mode;
            ui.weak(if changed { "Hay cambios sin aplicar." } else { "Es el diseño que usa Forja ahora." });
            ui.add_space(6.0);
            if ui.add_enabled(changed, egui::Button::new("Aplicar a Forja")).clicked() {
                s.look = p.draft.clone();
                s.mode = p.mode;
                apply = true;
            }
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut p.save_name).hint_text("Nombre, p. ej. Mi noche").desired_width(200.0));
                let name = p.save_name.trim().to_owned();
                let taken = forja_config::builtin().iter().any(|l| l.name == name);
                if ui.add_enabled(!name.is_empty() && !taken, egui::Button::new("Guardar como diseño propio")).clicked() {
                    p.draft.name = name.clone();
                    match s.mine.iter_mut().find(|l| l.name == name) {
                        Some(l) => *l = p.draft.clone(),
                        None => s.mine.push(p.draft.clone()),
                    }
                    p.save_name.clear();
                    apply = true;
                }
            });
            if ui.add_enabled(changed, egui::Button::new("Descartar cambios")).clicked() {
                (p.draft, p.mode) = (s.look.clone(), s.mode);
            }
            if ui.button("Volver al predeterminado (7. Mezcla)").clicked() {
                p.draft = Look::default();
            }
        });
    });
    apply
}

fn colors_ui(ui: &mut egui::Ui, p: &mut Page) {
    ui.horizontal(|ui| {
        ui.label("Editar los colores del modo");
        pick(ui, &mut p.dark, &[(false, "claro"), (true, "oscuro")]);
    });
    let c = if p.dark { &mut p.draft.dark } else { &mut p.draft.light };
    egui::Grid::new("colores").num_columns(4).show(ui, |ui| {
        let rows: [(&str, &mut [u8; 3]); 8] = [
            ("Acento", &mut c.accent),
            ("Fondo del editor", &mut c.editor),
            ("Paneles", &mut c.panel),
            ("Barras y botones", &mut c.bars),
            ("Texto", &mut c.text),
            ("Texto secundario", &mut c.dim),
            ("Líneas y bordes", &mut c.line),
            ("Selección", &mut c.selection),
        ];
        for (i, (name, v)) in rows.into_iter().enumerate() {
            ui.label(name);
            ui.color_edit_button_srgb(v);
            if i % 2 == 1 { ui.end_row() }
        }
    });
    ui.horizontal(|ui| {
        ui.label("Colores del código");
        let t = if p.dark { &mut p.draft.syntax_dark } else { &mut p.draft.syntax_light };
        combo(ui, "sintaxis", t, &p.themes);
    });
}

/// Miniatura de un diseño para elegirlo.
pub(crate) fn thumb(painter: &egui::Painter, rect: egui::Rect, l: &Look, dark: bool, selected: bool) {
    let c = colors(l, dark);
    let r = CornerRadius::same(l.corners.min(6));
    painter.rect_filled(rect, r, rgb(c.editor));
    let side = |x0: f32, w: f32| egui::Rect::from_min_size(egui::pos2(x0, rect.top() + 8.0), Vec2::new(w, rect.height() - 8.0));
    painter.rect_filled(egui::Rect::from_min_size(rect.min, Vec2::new(rect.width(), 8.0)), 0.0, rgb(c.bars));
    match l.explorer {
        Side::Left => _ = painter.rect_filled(side(rect.left(), 24.0), 0.0, rgb(c.panel)),
        Side::Right => _ = painter.rect_filled(side(rect.right() - 24.0, 24.0), 0.0, rgb(c.panel)),
        Side::Hidden => {}
    }
    let x = rect.left() + if l.explorer == Side::Left { 30.0 } else { 8.0 };
    for (i, (w, col)) in [(50.0, c.accent), (64.0, c.text), (40.0, c.dim)].into_iter().enumerate() {
        painter.rect_filled(egui::Rect::from_min_size(egui::pos2(x, rect.top() + 16.0 + i as f32 * 9.0), Vec2::new(w, 3.0)), 0.0, rgb(col));
    }
    let stroke = if selected { Stroke::new(2.5, rgb(c.accent)) } else { Stroke::new(1.0, rgb(c.line)) };
    painter.rect_stroke(rect, r, stroke, egui::StrokeKind::Outside);
}

/// Forja en pequeño con el borrador: colores, distribución, esquinas, fuentes y tamaños.
fn preview(painter: &egui::Painter, rect: egui::Rect, l: &Look, dark: bool) {
    let c = colors(l, dark);
    let scale = 0.7;
    let ui_font = FontId::new(l.ui_size * scale, FontFamily::Name(PREVIEW_UI.into()));
    let mono = FontId::new(l.editor_size * scale, FontFamily::Name(PREVIEW_MONO.into()));
    let r = CornerRadius::same(l.corners);
    let txt = |pos: egui::Pos2, s: &str, font: &FontId, col: [u8; 3]| {
        painter.text(pos, egui::Align2::LEFT_TOP, s, font.clone(), rgb(col));
    };
    painter.rect_filled(rect, r, rgb(c.editor));
    painter.rect_stroke(rect, r, Stroke::new(1.0, rgb(c.line)), egui::StrokeKind::Inside);
    let bar_h = l.ui_size * scale + 8.0;
    let top = egui::Rect::from_min_size(rect.min, Vec2::new(rect.width(), bar_h));
    painter.rect_filled(top, CornerRadius { nw: r.nw, ne: r.ne, sw: 0, se: 0 }, rgb(c.bars));
    txt(top.min + Vec2::new(8.0, 4.0), "Archivo   Código   Chat   Tareas   Ajustes", &ui_font, c.text);
    let status_h = if l.status_bar { bar_h } else { 0.0 };
    let body = egui::Rect::from_min_max(egui::pos2(rect.left(), top.bottom()), egui::pos2(rect.right(), rect.bottom() - status_h));
    if l.status_bar {
        let st = egui::Rect::from_min_max(egui::pos2(rect.left(), body.bottom()), rect.max);
        painter.rect_filled(st, CornerRadius { nw: 0, ne: 0, sw: r.sw, se: r.se }, rgb(c.bars));
        txt(st.min + Vec2::new(8.0, 4.0), "main   Errores: 1   Línea 10", &ui_font, c.dim);
    }
    // Barra lateral y chat donde digan los ajustes; con tarjetas, separados y redondeados sobre el color de las barras.
    let (mut left, mut right) = (body.left(), body.right());
    let (cards, gap) = (l.cards(), if l.cards() { 3.0 } else { 0.0 });
    if cards {
        painter.rect_filled(body, 0.0, rgb(c.bars));
    }
    if l.rail() && l.explorer != Side::Hidden {
        let w = 16.0;
        let x = if l.explorer == Side::Left { left } else { right - w };
        for i in 0..4 {
            let dot = egui::Rect::from_center_size(egui::pos2(x + w / 2.0, body.top() + 12.0 + i as f32 * 14.0), Vec2::splat(6.0));
            painter.rect_filled(dot, 1.5, rgb(if i == 0 { c.accent } else { c.dim }));
        }
        if l.explorer == Side::Left { left += w } else { right -= w }
    }
    let mut panel = |side: Side, w: f32, title: &str, lines: &[&str]| {
        let x = match side {
            Side::Left => {
                left += w;
                left - w
            }
            Side::Right => {
                right -= w;
                right
            }
            Side::Hidden => return,
        };
        let pr = egui::Rect::from_min_size(egui::pos2(x, body.top()), Vec2::new(w, body.height())).shrink(gap);
        if cards {
            painter.rect_filled(pr, 6.0, rgb(c.panel));
        } else {
            painter.rect_filled(pr, 0.0, rgb(c.panel));
            painter.vline(if side == Side::Left { pr.right() } else { pr.left() }, pr.y_range(), Stroke::new(l.borders, rgb(c.line)));
        }
        txt(pr.min + Vec2::new(6.0, 6.0), title, &ui_font, c.text);
        for (i, s) in lines.iter().enumerate() {
            txt(pr.min + Vec2::new(6.0, 10.0 + (i + 1) as f32 * l.ui_size * scale * 1.5), s, &ui_font, c.dim);
        }
    };
    panel(l.explorer, 96.0, "PRUEBA", &["lib", "main.dart", "pubspec.yaml"]);
    panel(l.chat, 104.0, "Chat", &["¿Por qué falla", "la línea 10?"]);
    if cards {
        painter.rect_filled(egui::Rect::from_min_max(egui::pos2(left, body.top()), egui::pos2(right, body.bottom())).shrink(gap), 6.0, rgb(c.editor));
    }
    // Pestaña y código.
    let tab = egui::Rect::from_min_size(egui::pos2(left + 6.0, body.top() + 4.0), Vec2::new(70.0, l.ui_size * scale + 8.0));
    painter.rect_filled(tab, CornerRadius { nw: r.nw.min(4), ne: r.ne.min(4), sw: 0, se: 0 }, rgb(c.selection));
    painter.hline(tab.x_range(), tab.top(), Stroke::new(2.0, rgb(c.accent)));
    txt(tab.min + Vec2::new(6.0, 3.0), "main.dart", &ui_font, c.text);
    let code: [&[(&str, [u8; 3])]; 6] = [
        &[("class ", c.accent), ("Inicio ", c.text), ("{", c.dim)],
        &[("  final ", c.accent), ("String titulo = ", c.text), ("42", c.accent), (";", c.dim)],
        &[("  // comentario", c.dim)],
        &[("  Widget ", c.text), ("build", c.accent), ("() {", c.dim)],
        &[("    return ", c.accent), ("Text(titulo);", c.text)],
        &[("  }", c.dim)],
    ];
    let lh = l.editor_size * scale * l.line_height;
    let y0 = tab.bottom() + 6.0;
    let sel = egui::Rect::from_min_size(egui::pos2(left, y0 + lh), Vec2::new(right - left, lh));
    painter.rect_filled(sel, 0.0, rgb(c.selection));
    for (i, toks) in code.iter().enumerate() {
        let y = y0 + i as f32 * lh;
        let mut x = left + 6.0;
        if l.line_numbers {
            txt(egui::pos2(x, y), &(i + 9).to_string(), &mono, c.dim);
            x += mono.size * 1.8;
        }
        for (s, col) in toks.iter() {
            let g = painter.layout_no_wrap(s.to_string(), mono.clone(), rgb(*col));
            let w = g.size().x;
            painter.galley(egui::pos2(x, y), g, rgb(*col));
            x += w;
        }
    }
    // Botón con el acento, como «Aplicar» o «Hot reload».
    let btn = egui::Rect::from_min_size(egui::pos2(left + 8.0, body.bottom() - bar_h - 10.0), Vec2::new(86.0, bar_h + 2.0));
    painter.rect_filled(btn, r, rgb(c.accent));
    painter.text(btn.center(), egui::Align2::CENTER_CENTER, "Hot reload", ui_font.clone(), on(rgb(c.accent)));
}
