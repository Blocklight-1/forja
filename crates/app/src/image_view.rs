//! Visor de imágenes: .png, .jpg, .gif (primer fotograma), .bmp, .ico y .webp. Se decodifican en otro hilo y
//! van a la tarjeta gráfica; la memoria del programa solo las tiene mientras se suben. Al cerrar la pestaña se
//! suelta la textura.

use super::*;

pub(crate) const EXTS: &[&str] = &["png", "jpg", "jpeg", "gif", "bmp", "ico", "webp"];

pub(crate) fn is_image(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| EXTS.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

pub(crate) struct ImageView {
    slot: Slot<Result<(egui::ColorImage, [u32; 2]), String>>,
    tex: Option<Result<(egui::TextureHandle, [u32; 2]), String>>,
    /// Ajustada a la ventana (`None`) o a este tamaño (1.0 = un píxel de la imagen por píxel de pantalla).
    zoom: Option<f32>,
    bytes: u64,
}

/// Decodifica la imagen; si pasa del tamaño máximo de textura de la tarjeta, la reduce.
fn decode(path: &Path, max: u32) -> Result<(egui::ColorImage, [u32; 2]), String> {
    let img = image::ImageReader::open(path).map_err(|e| e.to_string())?.with_guessed_format().map_err(|e| e.to_string())?.decode().map_err(|e| e.to_string())?;
    let real = [img.width(), img.height()];
    let img = if real[0] > max || real[1] > max { img.thumbnail(max, max) } else { img };
    let rgba = img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Ok((egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()), real))
}

impl ImageView {
    /// Empieza a decodificarla en otro hilo; `wake` despierta la ventana al acabar.
    pub(crate) fn open(path: &Path, wake: Arc<dyn Fn() + Send + Sync>) -> ImageView {
        let slot: Slot<_> = Arc::new(Mutex::new(None));
        let (s, p) = (slot.clone(), path.to_path_buf());
        std::thread::spawn(move || {
            // shortcut: 8192 px de lado como máximo, lo que admite cualquier tarjeta; para más, preguntar a egui el máximo real.
            *s.lock().unwrap() = Some(decode(&p, 8192));
            wake();
        });
        ImageView { slot, tex: None, zoom: None, bytes: fs::metadata(path).map_or(0, |m| m.len()) }
    }

    pub(crate) fn ui(&mut self, ui: &mut egui::Ui, name: &str) {
        if self.tex.is_none() {
            match self.slot.lock().unwrap().take() {
                Some(Ok((img, real))) => self.tex = Some(Ok((ui.ctx().load_texture(name, img, egui::TextureOptions::LINEAR), real))),
                Some(Err(e)) => self.tex = Some(Err(e)),
                None => {
                    ui.weak("Abriendo la imagen…");
                    return;
                }
            }
        }
        let (tex, real) = match self.tex.as_ref().unwrap() {
            Ok((t, real)) => (t.clone(), *real),
            Err(e) => {
                ui.colored_label(ui.visuals().error_fg_color, format!("No se pudo abrir la imagen: {e}"));
                return;
            }
        };
        let size = tex.resolution_vec2();
        ui.horizontal(|ui| {
            ui.weak(format!("{} × {} px  ·  {:.0} KB", real[0], real[1], self.bytes as f64 / 1024.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.selectable_label(self.zoom == Some(1.0), "100 %").on_hover_text("Tamaño real").clicked() {
                    self.zoom = Some(1.0);
                }
                if ui.selectable_label(self.zoom.is_none(), "Ajustar").on_hover_text("Que quepa entera en la ventana").clicked() {
                    self.zoom = None;
                }
                if let Some(z) = self.zoom.filter(|z| *z != 1.0) {
                    ui.weak(format!("{:.0} %", z * 100.0));
                }
            });
        });
        // Ctrl+rueda acerca y aleja, como en el navegador.
        let avail = ui.available_size();
        let fit = (avail.x / size.x).min(avail.y / size.y).min(1.0);
        let wheel = ui.input(|i| i.zoom_delta());
        if wheel != 1.0 && ui.rect_contains_pointer(ui.available_rect_before_wrap()) {
            self.zoom = Some((self.zoom.unwrap_or(fit) * wheel).clamp(0.02, 32.0));
        }
        let shown = size * self.zoom.unwrap_or(fit);
        egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
            let full = shown.max(ui.available_size());
            let (rect, _) = ui.allocate_exact_size(full, egui::Sense::hover());
            let r = egui::Rect::from_center_size(rect.center(), shown);
            // Cuadros grises detrás, para ver lo transparente.
            let painter = ui.painter_at(rect);
            let cell = 8.0;
            let (a, b) = (egui::Color32::from_gray(205), egui::Color32::from_gray(235));
            painter.rect_filled(r, 0.0, b);
            let visible = r.intersect(ui.clip_rect());
            let (x0, y0) = (((visible.min.x - r.min.x) / cell).floor() as i32, ((visible.min.y - r.min.y) / cell).floor() as i32);
            let (x1, y1) = (((visible.max.x - r.min.x) / cell).ceil() as i32, ((visible.max.y - r.min.y) / cell).ceil() as i32);
            for y in y0.max(0)..y1 {
                for x in x0.max(0)..x1 {
                    if (x + y) % 2 == 0 {
                        let c = egui::Rect::from_min_size(r.min + egui::vec2(x as f32 * cell, y as f32 * cell), egui::vec2(cell, cell)).intersect(r);
                        painter.rect_filled(c, 0.0, a);
                    }
                }
            }
            painter.image(tex.id(), r, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_and_shrinks() {
        let p = std::env::temp_dir().join("forja-imagen.png");
        image::RgbaImage::from_pixel(40, 20, image::Rgba([255, 0, 0, 128])).save(&p).unwrap();
        let (img, real) = decode(&p, 10).unwrap();
        assert_eq!((real, img.resolution()), ([40, 20], [10, 5]));
        assert!(is_image(&p) && !is_image(Path::new("a.rs")));
        assert!(decode(Path::new("no-existe.png"), 10).is_err());
    }
}
