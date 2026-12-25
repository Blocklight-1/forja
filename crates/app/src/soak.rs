//! Prueba de uso largo (`forja --prueba-larga <segundos>`): repite un ciclo de uso sobre la carpeta de la sesión
//! para que `prueba-larga.ps1` vea si la memoria crece. Cada frame da un paso; al acabar, cierra la ventana.

use super::*;

pub(crate) struct Soak {
    pub(crate) until: f64,
    step: usize,
}

impl Soak {
    pub(crate) fn new(secs: f64) -> Soak {
        Soak { until: secs, step: 0 }
    }
}

impl App {
    pub(crate) fn soak(&mut self, ctx: &egui::Context) {
        let Some(s) = self.soak.as_mut() else { return };
        let now = ctx.input(|i| i.time);
        if now >= s.until {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        ctx.request_repaint();
        let step = s.step;
        s.step += 1;
        let Some(root) = self.root.clone() else { return };
        let files: Vec<PathBuf> = read_dir_sorted(&root).into_iter().filter(|(_, dir)| !dir).map(|(p, _)| p).take(6).collect();
        // Un ciclo de 40 pasos: abrirlo todo, escribir y deshacer en cada texto, una terminal, cerrarlo todo.
        match step % 40 {
            0 => {
                for f in &files {
                    self.open(f.clone());
                }
            }
            1..=20 => {
                for d in self.docs.iter_mut().filter(|d| d.image.is_none() && d.pdf.is_none() && !d.help) {
                    d.text.type_text(0, &"forja ".repeat(20));
                    (d.dirty, d.changed) = (true, true);
                }
            }
            21..=30 => {
                for d in self.docs.iter_mut().filter(|d| d.image.is_none() && d.pdf.is_none() && !d.help) {
                    while d.text.undo(0) {}
                    d.goto = Some(d.text.len());
                }
            }
            31 => self.new_terminal(),
            32 => {
                if let Some(p) = self.procs.last_mut() {
                    p.send("echo prueba\r");
                }
            }
            39 => {
                self.procs.clear();
                // El texto ha vuelto a como estaba: se cierra sin preguntar.
                for d in &mut self.docs {
                    d.dirty = false;
                }
                while !self.docs.is_empty() {
                    self.close(0);
                }
            }
            _ => {}
        }
    }
}
