//! Medición de rendimiento (`forja --medir <segundos> <salida>`, la usa `medir-rendimiento.ps1`): abre la sesión de
//! siempre y apunta cuándo se ve la ventana, cuándo se puede escribir y cuánto tarda cada frame mientras baja por la
//! pestaña activa 40 líneas por frame (como AvPág seguido). Al acabar, escribe las cifras y cierra.

use super::*;
use std::time::Instant;

/// Cuándo empezó el proceso (lo pone `main` al arrancar).
pub(crate) static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
/// Pasos del arranque y cuándo acabó cada uno, en ms desde `START`.
static MARKS: std::sync::Mutex<Vec<(&'static str, f64)>> = std::sync::Mutex::new(Vec::new());

/// Midiendo (`--medir`): solo entonces se apuntan los pasos.
pub(crate) static ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Tiempo total coloreando (ns), para saber qué parte de cada frame es eso.
pub(crate) static COLOR_NS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Apunta que acaba de terminar un paso del arranque, si se está midiendo.
pub(crate) fn mark(step: &'static str) {
    if !ON.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let ms = START.get().map_or(0.0, |s| s.elapsed().as_secs_f64() * 1000.0);
    MARKS.lock().unwrap().push((step, ms));
}

pub(crate) struct Measure {
    until: f64,
    out: PathBuf,
    window: Option<f64>,
    ready: Option<f64>,
    frames: Vec<f64>,
    /// Lo que tardaron los dos primeros frames.
    first: Vec<f64>,
    step: usize,
}

impl Measure {
    pub(crate) fn new(secs: f64, out: PathBuf) -> Measure {
        Measure { until: secs, out, window: None, ready: None, frames: Vec::new(), first: Vec::new(), step: 0 }
    }
}

impl App {
    /// Tras cada frame: `t` es cuándo empezó.
    pub(crate) fn perf(&mut self, ctx: &egui::Context, t: Instant) {
        let Some(m) = self.measure.as_mut() else { return };
        let since = START.get().map_or(0.0, |s| s.elapsed().as_secs_f64() * 1000.0);
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        ctx.request_repaint();
        // eframe enseña la ventana al acabar el primer frame.
        if m.window.is_none() {
            (m.window, m.first) = (Some(since), vec![ms]);
            return;
        }
        let Some(d) = self.docs.get_mut(self.active) else { return };
        if m.ready.is_none() {
            m.ready = Some(since);
            m.first.push(ms);
            m.until += ctx.input(|i| i.time);
            return;
        }
        m.frames.push(ms);
        let line = (m.step * 40) % d.text.rope.len_lines().max(1);
        let b = d.text.rope.line_to_char(line);
        d.reveal = Some((b, b));
        m.step += 1;
        if m.frames.len() == 1 {
            COLOR_NS.store(0, std::sync::atomic::Ordering::Relaxed); // desde que empiezan los frames medidos
        }
        if ctx.input(|i| i.time) < m.until {
            return;
        }
        let mut f = m.frames.clone();
        f.sort_by(f64::total_cmp);
        let pct = |p: f64| f[((f.len() - 1) as f64 * p) as usize];
        let mut text: String = MARKS.lock().unwrap().iter().map(|(s, ms)| format!("{s} {ms:.0} ms\n")).collect();
        let color = COLOR_NS.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1e6 / f.len() as f64;
        text += &format!("colorear {color:.2} ms por frame\n");
        text += &format!("primer frame {:.0} ms\nsegundo frame {:.0} ms\n", m.first.first().unwrap_or(&0.0), m.first.get(1).unwrap_or(&0.0));
        text += &format!(
            "ventana {:.0} ms\nescribir {:.0} ms\nframes {}\nmedia {:.2} ms\np50 {:.2} ms\np95 {:.2} ms\nmax {:.2} ms\n",
            m.window.unwrap_or(0.0),
            m.ready.unwrap_or(0.0),
            f.len(),
            f.iter().sum::<f64>() / f.len() as f64,
            pct(0.5),
            pct(0.95),
            pct(1.0)
        );
        let _ = std::fs::write(&m.out, text);
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}
