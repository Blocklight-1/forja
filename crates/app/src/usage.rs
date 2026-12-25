//! Panel de consumo: RAM de Forja, de cada servidor de lenguaje, terminal, visor web y motor de PDF (cada uno con
//! sus procesos hijos), con un botón para parar cada uno. Solo mide mientras está abierto, una vez por segundo.

use super::*;
use std::collections::HashMap;

/// Procesos del sistema: número → (padre, nombre).
fn processes() -> HashMap<u32, (u32, String)> {
    let mut out = HashMap::new();
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::{
            Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
            System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS},
        };
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return out;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snap, &mut e) != 0;
        while ok {
            let n = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            out.insert(e.th32ProcessID, (e.th32ParentProcessID, String::from_utf16_lossy(&e.szExeFile[..n])));
            ok = Process32NextW(snap, &mut e) != 0;
        }
        CloseHandle(snap);
    }
    // En Linux: /proc/<n>/stat lleva el nombre entre paréntesis y, detrás, el estado y el padre.
    // shortcut: sin probar todavía en Linux.
    #[cfg(target_os = "linux")]
    for e in fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        let Ok(stat) = fs::read_to_string(e.path().join("stat")) else { continue };
        let (Some(a), Some(b)) = (stat.find('('), stat.rfind(')')) else { continue };
        let ppid = stat[b + 1..].split_whitespace().nth(1).and_then(|p| p.parse().ok()).unwrap_or(0);
        out.insert(pid, (ppid, stat[a + 1..b].to_owned()));
    }
    out
}

/// Memoria privada de un proceso, en bytes.
fn private(pid: u32) -> u64 {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::{
            Foundation::CloseHandle,
            System::{
                ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX},
                Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
            },
        };
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return 0;
        }
        let mut c: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
        c.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        let ok = GetProcessMemoryInfo(h, &mut c as *mut _ as *mut PROCESS_MEMORY_COUNTERS, c.cb) != 0;
        CloseHandle(h);
        if ok { c.PrivateUsage as u64 } else { 0 }
    }
    // Linux: la memoria anónima (la propia) de /proc/<n>/status, en kB.
    #[cfg(not(windows))]
    {
        let s = fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
        s.lines().find_map(|l| l.strip_prefix("RssAnon:")?.trim().strip_suffix("kB")?.trim().parse::<u64>().ok()).unwrap_or(0) * 1024
    }
}

/// Un proceso y todos los que cuelgan de él.
fn tree(procs: &HashMap<u32, (u32, String)>, root: u32) -> Vec<u32> {
    let mut out = vec![root];
    let mut i = 0;
    while i < out.len() {
        let p = out[i];
        out.extend(procs.iter().filter(|(c, (parent, _))| *parent == p && **c != p).map(|(c, _)| *c));
        i += 1;
    }
    out
}

/// Qué se para con el botón de cada fila.
#[derive(Clone)]
pub(crate) enum Stop {
    Server(String, PathBuf),
    Terminal(usize),
    Web,
    Pdf(PathBuf),
}

#[derive(Default)]
pub(crate) struct Usage {
    pub(crate) open: bool,
    /// Lo medido la última vez: (nombre, bytes, qué parar) y cuándo.
    rows: Vec<(String, u64, Option<Stop>)>,
    at: f64,
}

fn mb(b: u64) -> String {
    format!("{:.1} MB", b as f64 / 1_048_576.0)
}

impl App {
    fn measure(&mut self) -> Vec<(String, u64, Option<Stop>)> {
        let procs = processes();
        let me = std::process::id();
        let sum = |pids: &[u32]| pids.iter().map(|&p| private(p)).sum::<u64>();
        let mut rows = vec![];

        for (cmd, root, pid) in self.lsp.running() {
            let t = tree(&procs, pid);
            let name = cmd.split_whitespace().next().unwrap_or(&cmd).to_owned();
            rows.push((format!("Servidor {name} ({})", root.file_name().unwrap_or_default().to_string_lossy()), sum(&t), Some(Stop::Server(cmd, root))));
        }
        for (i, p) in self.procs.iter().enumerate() {
            let Some(pid) = p.pid().filter(|_| p.running()) else { continue };
            let t = tree(&procs, pid);
            rows.push((format!("Terminal: {}", p.title), sum(&t), Some(Stop::Terminal(i))));
        }
        for d in &self.docs {
            if let Some(pid) = d.pdf.as_ref().and_then(|v| v.pid()) {
                rows.push((format!("PDF: {}", d.name()), private(pid), Some(Stop::Pdf(d.path.clone()))));
            }
        }
        // El visor web: los procesos de WebView2 que cuelgan de Forja.
        if self.web.is_some() {
            let web: Vec<u32> = procs.iter().filter(|(_, (parent, name))| *parent == me && name.to_lowercase().starts_with("msedgewebview2")).flat_map(|(p, _)| tree(&procs, *p)).collect();
            rows.push(("Visor web".into(), sum(&web), Some(Stop::Web)));
        }
        rows.insert(0, ("Forja".into(), private(me), None));
        rows
    }

    /// La ventana del panel de consumo (Ver › Consumo).
    pub(crate) fn usage_ui(&mut self, ctx: &egui::Context) {
        if !self.usage.open {
            return;
        }
        let now = ctx.input(|i| i.time);
        if now - self.usage.at >= 1.0 || self.usage.rows.is_empty() {
            self.usage.rows = self.measure();
            self.usage.at = now;
        }
        ctx.request_repaint_after(std::time::Duration::from_secs(1));
        let mut open = true;
        let mut stop = None;
        egui::Window::new("Consumo").open(&mut open).resizable(false).collapsible(false).show(ctx, |ui| {
            egui::Grid::new("consumo").num_columns(3).spacing([16.0, 6.0]).striped(true).show(ui, |ui| {
                for (name, bytes, s) in &self.usage.rows {
                    ui.label(name);
                    ui.label(egui::RichText::new(mb(*bytes)).monospace());
                    match s {
                        Some(s) => {
                            if ui.small_button("Parar").on_hover_text("Lo cierra y devuelve su memoria").clicked() {
                                stop = Some(s.clone());
                            }
                        }
                        None => {
                            ui.label("");
                        }
                    }
                    ui.end_row();
                }
                let total: u64 = self.usage.rows.iter().map(|r| r.1).sum();
                ui.strong("Total");
                ui.label(egui::RichText::new(mb(total)).monospace().strong());
                ui.end_row();
            });
            let stopped = self.lsp.stopped();
            if !stopped.is_empty() {
                ui.separator();
                for (cmd, root) in stopped {
                    ui.horizontal(|ui| {
                        let name = cmd.split_whitespace().next().unwrap_or(&cmd).to_owned();
                        ui.weak(format!("Servidor {name} parado"));
                        if ui.small_button("Volver a arrancar").clicked() {
                            self.lsp.restart(&cmd, &root);
                        }
                    });
                }
            }
            ui.weak("Memoria privada de cada uno con sus procesos hijos; se mide cada segundo mientras esta ventana está abierta.");
        });
        self.usage.open = open;
        if stop.is_some() {
            self.usage.at = 0.0; // que se vea ya sin lo parado
        }
        match stop {
            Some(Stop::Server(cmd, root)) => self.lsp.stop(&cmd, &root),
            Some(Stop::Terminal(i)) => {
                if let Some(p) = self.procs.get_mut(i) {
                    p.kill();
                }
            }
            Some(Stop::Web) => self.web = None,
            Some(Stop::Pdf(path)) => {
                if let Some(i) = self.docs.iter().position(|d| d.path == path) {
                    self.close(i);
                }
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trees_and_own_memory() {
        let mut p = HashMap::new();
        p.insert(1, (0, "a".to_owned()));
        p.insert(2, (1, "b".to_owned()));
        p.insert(3, (2, "c".to_owned()));
        p.insert(4, (9, "d".to_owned()));
        let mut t = tree(&p, 1);
        t.sort();
        assert_eq!(t, [1, 2, 3]);
        assert!(processes().contains_key(&std::process::id()));
        assert!(private(std::process::id()) > 1_000_000, "este proceso gasta algo de memoria");
    }
}
