//! Trabajos largos en otro hilo (buscar, reemplazar, git), para que la ventana nunca espere: con progreso y un
//! botón de cancelar. El trabajo mira `Ctl::cancelled` entre paso y paso; git no se puede cortar a medias, así que
//! cancelarlo es dejar de esperarlo.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

type Wake = Arc<dyn Fn() + Send + Sync>;

/// Lo que ve el trabajo: cuánto lleva, si lo han cancelado y cómo despertar a la ventana.
pub struct Ctl {
    done: AtomicUsize,
    total: AtomicUsize,
    cancel: AtomicBool,
    wake: Wake,
    last: Mutex<Instant>,
}

impl Default for Ctl {
    /// Sin ventana a la que avisar (pruebas).
    fn default() -> Ctl {
        Ctl { done: 0.into(), total: 0.into(), cancel: false.into(), wake: Arc::new(|| {}), last: Mutex::new(Instant::now()) }
    }
}

impl Ctl {
    pub fn set_total(&self, n: usize) {
        self.total.store(n, Relaxed);
    }

    /// Un paso más; despierta a la ventana como mucho cada 100 ms para que se vea el progreso.
    pub fn step(&self) {
        self.done.fetch_add(1, Relaxed);
        let mut last = self.last.lock().unwrap();
        if last.elapsed() > Duration::from_millis(100) {
            *last = Instant::now();
            (self.wake)();
        }
    }

    pub fn cancelled(&self) -> bool {
        self.cancel.load(Relaxed)
    }
}

pub struct Job<T> {
    pub title: String,
    ctl: Arc<Ctl>,
    out: Arc<Mutex<Option<T>>>,
}

impl<T: Send + 'static> Job<T> {
    pub fn spawn(title: impl Into<String>, wake: Wake, work: impl FnOnce(&Ctl) -> T + Send + 'static) -> Job<T> {
        let ctl = Arc::new(Ctl { wake, ..Ctl::default() });
        let out = Arc::new(Mutex::new(None));
        let (c, o) = (ctl.clone(), out.clone());
        std::thread::spawn(move || {
            let r = work(&c);
            *o.lock().unwrap() = Some(r);
            (c.wake)();
        });
        Job { title: title.into(), ctl, out }
    }

    /// El resultado, si ya ha acabado.
    pub fn take(&self) -> Option<T> {
        self.out.lock().unwrap().take()
    }

    pub fn cancel(&self) {
        self.ctl.cancel.store(true, Relaxed);
    }

    pub fn cancelled(&self) -> bool {
        self.ctl.cancelled()
    }

    /// Barra de progreso (o rueda, si no se sabe el total) y botón de cancelar. `true` si se ha pulsado.
    pub fn ui(&self, ui: &mut eframe::egui::Ui) -> bool {
        let (done, total) = (self.ctl.done.load(Relaxed), self.ctl.total.load(Relaxed));
        ui.horizontal(|ui| {
            if total > 0 {
                let bar = eframe::egui::ProgressBar::new(done as f32 / total as f32).text(format!("{}: {done} de {total}", self.title)).desired_width(ui.available_width() - 90.0);
                ui.add(bar);
            } else {
                ui.spinner();
                ui.weak(&self.title);
            }
            ui.button("Cancelar").clicked()
        })
        .inner
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_reports_and_cancels() {
        let job = Job::spawn("contar", Arc::new(|| {}), |c| {
            c.set_total(1000);
            let mut n = 0;
            while !c.cancelled() && n < 1_000_000 {
                c.step();
                n += 1;
                std::thread::sleep(Duration::from_micros(10));
            }
            n
        });
        std::thread::sleep(Duration::from_millis(20));
        job.cancel();
        let mut r = None;
        for _ in 0..200 {
            r = job.take();
            if r.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let n = r.expect("acaba al cancelarlo");
        assert!(n > 0 && n < 1_000_000);
    }
}
