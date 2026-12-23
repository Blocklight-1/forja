//! Visor web: un panel al lado del código con WebView2, el motor de Edge que trae Windows. Abre archivos
//! .html y .svg y el servidor local, con JavaScript, recarga al guardar y anchos de móvil, tableta y escritorio.
//! Es una ventana nativa encima de la de egui: se oculta mientras hay menús o ventanas que caerían debajo.
//! Cerrado no existe (ni sus procesos); al cerrarlo se suelta todo.

use super::*;

pub(crate) struct Web {
    view: wry::WebView,
    _ctx: wry::WebContext,
    /// Lo que hay escrito en la caja de la dirección.
    pub(crate) edit: String,
    /// Ancho de la página en puntos (móvil, tableta) o todo el panel.
    width: Option<f32>,
    shown: bool,
}

/// Lo que se escribe en la caja, como dirección: un archivo que existe va como file:///, «localhost:3000» con http://.
pub(crate) fn to_url(s: &str) -> String {
    let s = s.trim();
    let p = Path::new(s);
    if p.is_absolute() && p.exists() {
        // shortcut: solo se escapan espacios y #; un archivo con % o ? en el nombre no se abriría bien.
        return format!("file:///{}", s.replace('\\', "/").replace(' ', "%20").replace('#', "%23"));
    }
    if s.contains("://") || s.starts_with("about:") { s.to_owned() } else { format!("http://{s}") }
}

impl Web {
    pub(crate) fn new(frame: &eframe::Frame, url: &str) -> Result<Web, String> {
        let mut ctx = wry::WebContext::new(Some(forja_config::dir().join("visor-web")));
        let view = wry::WebViewBuilder::new_with_web_context(&mut ctx)
            .with_url(to_url(url))
            .with_visible(false)
            .build_as_child(frame)
            .map_err(|e| format!("No se pudo abrir el visor web (hace falta WebView2, que viene con Windows 10 y 11): {e}"))?;
        Ok(Web { view, _ctx: ctx, edit: url.to_owned(), width: None, shown: false })
    }

    pub(crate) fn go(&mut self, url: &str) {
        self.edit = url.to_owned();
        let _ = self.view.load_url(&to_url(url));
    }

    pub(crate) fn reload(&self) {
        let _ = self.view.reload();
    }

    /// Dibuja el panel. `covered`: hay algo de egui que caería debajo de la página (menú, paleta, ventana).
    /// Devuelve `false` si se ha pulsado cerrar.
    pub(crate) fn ui(&mut self, ui: &mut egui::Ui, covered: bool) -> bool {
        let mut open = true;
        ui.horizontal(|ui| {
            if parts::icon_button(ui, ph::X, "Cerrar el visor web").clicked() {
                open = false;
            }
            if parts::icon_button(ui, ph::ARROWS_CLOCKWISE, "Recargar (también se recarga solo al guardar)").clicked() {
                self.reload();
            }
            for (w, name, tip) in [(None, ph::DESKTOP, "Escritorio: todo el ancho"), (Some(768.0), ph::DEVICE_TABLET, "Tableta: 768 px"), (Some(375.0), ph::DEVICE_MOBILE, "Móvil: 375 px")] {
                if ui.selectable_label(self.width == w, name).on_hover_text(tip).clicked() {
                    self.width = w;
                }
            }
            let r = ui.add(egui::TextEdit::singleline(&mut self.edit).hint_text("localhost:3000, un archivo .html…").desired_width(f32::INFINITY));
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                let _ = self.view.load_url(&to_url(&self.edit));
            }
        });
        let rect = ui.available_rect_before_wrap();
        ui.painter().rect_filled(rect, 0.0, ui.visuals().extreme_bg_color);
        let w = self.width.map_or(rect.width(), |w| w.min(rect.width()));
        let page = egui::Rect::from_center_size(rect.center(), egui::vec2(w, rect.height()));
        let ppp = ui.ctx().pixels_per_point();
        let bounds = wry::Rect {
            position: wry::dpi::PhysicalPosition::new((page.min.x * ppp).round() as i32, (page.min.y * ppp).round() as i32).into(),
            size: wry::dpi::PhysicalSize::new((page.width() * ppp).round() as u32, (page.height() * ppp).round() as u32).into(),
        };
        let _ = self.view.set_bounds(bounds);
        if self.shown == covered {
            self.shown = !covered;
            let _ = self.view.set_visible(self.shown);
        }
        open
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        assert_eq!(to_url("localhost:3000"), "http://localhost:3000");
        assert_eq!(to_url(" https://a.b/c "), "https://a.b/c");
        let f = std::env::temp_dir().join("forja web.html");
        fs::write(&f, "<p>hola</p>").unwrap();
        assert!(to_url(&f.display().to_string()).starts_with("file:///") && to_url(&f.display().to_string()).ends_with("forja%20web.html"));
    }
}
