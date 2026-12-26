//! Guía de la primera vez (sin `ajustes.json` todavía; se puede saltar): claro u oscuro y diseño, instalar en el
//! equipo (si no lo está), añadir una IA y abrir una carpeta, con dónde están F1 y la paleta.

use super::*;
use forja_config::Mode as Look;

pub(crate) struct Guide {
    step: usize,
    /// Instalar al acabar, y con acceso en el escritorio.
    install: bool,
    desktop: bool,
    /// Si se ofrece el paso de instalar (no lo está, no es portátil…).
    offer: bool,
}

impl Guide {
    pub(crate) fn new() -> Guide {
        let offer = install::offer();
        Guide { step: 0, install: offer, desktop: false, offer }
    }
}

/// Lo que se hace al cerrar la guía.
enum End {
    Skip,
    Done,
    Models,
    Folder,
}

impl App {
    pub(crate) fn guide(&mut self, ctx: &egui::Context) {
        let Some(mut g) = self.first_run.take() else { return };
        // Los pasos que tocan: el de instalar solo si se ofrece.
        let steps: Vec<usize> = (0..4).filter(|&s| s != 1 || g.offer).collect();
        let at = steps.iter().position(|&s| s == g.step).unwrap_or(0);
        let mut end = None;
        let mut restyle = false;
        let palette = self.key_of("paleta");
        egui::Window::new("Bienvenida a Forja").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.set_width(460.0);
            // Progreso: un punto por paso, el actual con el acento.
            ui.horizontal(|ui| {
                for i in 0..steps.len() {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                    let c = if i == at { parts::accent(ui) } else { ui.visuals().widgets.noninteractive.bg_stroke.color };
                    ui.painter().circle_filled(r.center(), if i == at { 4.0 } else { 3.0 }, c);
                }
                ui.weak(format!("Paso {} de {}", at + 1, steps.len()));
            });
            ui.add_space(6.0);
            match g.step {
                0 => {
                    ui.heading("¿Cómo la quieres ver?");
                    ui.horizontal(|ui| {
                        for (m, name) in [(Look::Light, "Claro"), (Look::Dark, "Oscuro"), (Look::System, "Como Windows")] {
                            restyle |= ui.radio_value(&mut self.settings.mode, m, name).changed();
                        }
                    });
                    ui.add_space(6.0);
                    ui.label("Diseño (se cambia cuando quieras en Ajustes › Apariencia):");
                    let dark = ui.visuals().dark_mode;
                    ui.horizontal_wrapped(|ui| {
                        for l in forja_config::builtin() {
                            ui.vertical(|ui| {
                                let (rect, r) = ui.allocate_exact_size(egui::vec2(104.0, 62.0), egui::Sense::click());
                                look::thumb(ui.painter(), rect, &l, dark, self.settings.look.name == l.name);
                                ui.small(&l.name);
                                if r.on_hover_text(format!("Usar «{}»", l.name)).clicked() {
                                    self.settings.look = l.clone();
                                    restyle = true;
                                }
                            });
                        }
                    });
                }
                1 => {
                    ui.heading("Instalar Forja en este equipo");
                    let dir = install::target().and_then(|t| t.parent().map(|p| p.display().to_string())).unwrap_or_default();
                    ui.label(format!("Se copia en {dir}, con acceso en el menú Inicio y en «Abrir con», y se desinstala desde Configuración › Aplicaciones. Sin administrador."));
                    ui.checkbox(&mut g.install, "Instalar al acabar la guía");
                    ui.add_enabled(g.install, egui::Checkbox::new(&mut g.desktop, "Acceso también en el escritorio"));
                }
                2 => {
                    ui.heading("Añadir una IA (opcional)");
                    ui.label("El chat (Ctrl+L) y el mensaje de commit usan un modelo de IA con tu clave de API. Se configura en Ajustes › Modelos y API keys; sin ella, todo lo demás funciona igual.");
                    if ui.button(format!("{} Añadir una IA ahora", ph::CHAT_CIRCLE_DOTS)).clicked() {
                        end = Some(End::Models);
                    }
                }
                _ => {
                    ui.heading("Abrir un proyecto");
                    ui.label("Abre la carpeta de un proyecto para ver sus archivos, buscar en ellos y usar git.");
                    if ui.button(format!("{} Abrir carpeta…", ph::FOLDER_OPEN)).clicked() {
                        end = Some(End::Folder);
                    }
                    ui.add_space(6.0);
                    ui.label(format!("F1 abre la guía completa de Forja, y {} la paleta: desde ella se llega a todo escribiendo lo que buscas.", palette));
                }
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.button("Saltar la guía").clicked() {
                    end = Some(End::Skip);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let last = at + 1 == steps.len();
                    let next = egui::Button::new(egui::RichText::new(if last { "Empezar" } else { "Siguiente" }).color(ui.visuals().strong_text_color())).fill(parts::accent(ui).gamma_multiply(0.35));
                    if ui.add(next).clicked() {
                        if last { end = Some(End::Done) } else { g.step = steps[at + 1] }
                    }
                    if at > 0 && ui.button("Atrás").clicked() {
                        g.step = steps[at - 1];
                    }
                });
            });
        });
        if restyle {
            look::apply(ctx, &self.settings);
        }
        let Some(end) = end else {
            self.first_run = Some(g);
            return;
        };
        if let Err(e) = self.settings.save() {
            self.toasts.fail("No se pudieron guardar los ajustes", e);
        }
        if matches!(end, End::Skip) {
            return;
        }
        match end {
            End::Models => self.exec(Cmd::Models),
            End::Folder => self.open_folder_dialog(),
            _ => {}
        }
        // Sin reiniciar: esta sigue abierta y las próximas veces se abre la instalada.
        if g.offer && g.install {
            match install::install(g.desktop) {
                Ok(exe) => self.toasts.add(format!("Forja instalada en {}. Las próximas veces, ábrela desde el menú Inicio.", exe.display())),
                Err(e) => self.toasts.fail("No se pudo instalar Forja", e),
            }
        }
    }
}
