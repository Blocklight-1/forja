//! Procesos del proyecto (terminal, flutter run, gradle, cargo, npm…) con la salida por líneas,
//! y las tareas que se ofrecen según los archivos de la carpeta.

use portable_pty::{CommandBuilder, MasterPty, PtySize};
pub use vt100;
use std::{
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::{
        Arc,
        mpsc::{Receiver, channel},
    },
};

/// Líneas de historia por terminal, con sus colores. Cada celda ocupa 32 bytes: 1000 líneas de 120 columnas son
/// unos 4 MB, solo si se llenan.
// shortcut: 1000 líneas; para más sin gastar tanto, guardar la historia vieja como texto con tramos de color.
const SCROLLBACK: usize = 1000;

pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// Un proceso en un terminal de verdad (ConPTY en Windows, pty en Linux): colores, cursor y programas a pantalla
/// completa. La pantalla y su historia las lleva `vt`.
pub struct Proc {
    pub title: String,
    /// Carpeta donde se lanzó: las rutas relativas de la salida son respecto a ella.
    pub cwd: PathBuf,
    child: Box<dyn portable_pty::Child + Send + Sync>,
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    rx: Receiver<Vec<u8>>,
    pub vt: vt100::Parser,
    pub exit: Option<i32>,
}

impl Proc {
    /// Lanza `cmd` con el intérprete del sistema, así funcionan .bat/.cmd (flutter, gradlew, npm) y el PATH.
    pub fn spawn(title: &str, cmd: &str, cwd: &Path, wake: Wake) -> io::Result<Proc> {
        #[cfg(windows)]
        let mut c = {
            let mut c = CommandBuilder::new("cmd");
            // UTF-8 para los acentos de los programas que escriben con la página de códigos de la consola.
            c.args(["/D", "/C", &format!("chcp 65001 >nul & {cmd}")]);
            c
        };
        #[cfg(not(windows))]
        let mut c = {
            let mut c = CommandBuilder::new("sh");
            c.args(["-c", cmd]);
            c
        };
        c.cwd(cwd);
        Self::start(title, c, cwd, wake)
    }

    /// Una terminal para escribir en ella: PowerShell en Windows, el intérprete del usuario en Linux.
    pub fn shell(cwd: &Path, wake: Wake) -> io::Result<Proc> {
        #[cfg(windows)]
        let mut c = {
            let mut c = CommandBuilder::new("powershell");
            c.arg("-NoLogo");
            c
        };
        #[cfg(not(windows))]
        let mut c = CommandBuilder::new(std::env::var("SHELL").unwrap_or_else(|_| "sh".into()));
        c.cwd(cwd);
        Self::start("Terminal", c, cwd, wake)
    }

    fn start(title: &str, cmd: CommandBuilder, cwd: &Path, wake: Wake) -> io::Result<Proc> {
        let size = PtySize { rows: 24, cols: 100, pixel_width: 0, pixel_height: 0 };
        let pair = portable_pty::native_pty_system().openpty(size).map_err(err)?;
        let child = pair.slave.spawn_command(cmd).map_err(err)?;
        drop(pair.slave); // si no, el lector no ve el final cuando acaba el proceso
        let mut reader = pair.master.try_clone_reader().map_err(err)?;
        let writer = pair.master.take_writer().map_err(err)?;
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let mut buf = [0; 8192];
            while let Ok(n @ 1..) = reader.read(&mut buf) {
                if tx.send(buf[..n].to_vec()).is_err() {
                    break;
                }
                wake();
            }
            wake(); // para que la interfaz vea que ha terminado
        });
        Ok(Proc {
            title: title.to_owned(),
            cwd: cwd.to_path_buf(),
            child,
            master: pair.master,
            writer,
            rx,
            vt: vt100::Parser::new(nz(size.rows), nz(size.cols), SCROLLBACK),
            exit: None,
        })
    }

    pub fn running(&self) -> bool {
        self.exit.is_none()
    }

    /// Escribe en el terminal: lo tecleado, una línea, o `r` para hot reload.
    pub fn send(&mut self, s: &str) {
        let _ = self.writer.write_all(s.as_bytes()).and_then(|_| self.writer.flush());
    }

    /// Cambia el tamaño en filas y columnas (al cambiar el del panel).
    pub fn resize(&mut self, rows: u16, cols: u16) {
        if self.vt.screen().size() != (nz(rows), nz(cols)) && rows > 1 && cols > 1 {
            self.vt.screen_mut().set_size(nz(rows), nz(cols));
            let _ = self.master.resize(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 });
        }
    }

    pub fn poll(&mut self) {
        while let Ok(chunk) = self.rx.try_recv() {
            self.vt.process(&chunk);
            // «¿Dónde está el cursor?» (ConPTY lo pregunta al arrancar y espera la respuesta; algunos programas también).
            if chunk.windows(4).any(|w| w == b"\x1b[6n") {
                let (r, c) = self.vt.screen().cursor_position();
                self.send(&format!("\x1b[{};{}R", r + 1, c + 1));
            }
        }
        if self.exit.is_none() {
            if let Ok(Some(status)) = self.child.try_wait() {
                self.exit = Some(status.exit_code() as i32);
            }
        }
    }

    /// Todo el texto del terminal (historia y pantalla), sin colores ni líneas vacías al final.
    pub fn text(&mut self) -> String {
        let (rows, cols) = self.vt.screen().size();
        let (rows, cols) = (rows.get(), cols);
        let screen = self.vt.screen_mut();
        let at = screen.scrollback();
        screen.set_scrollback(usize::MAX);
        let old = screen.scrollback();
        let mut lines = Vec::new();
        // De la más vieja a la pantalla: cada vista de `rows` filas, quedándose con lo nuevo de cada una.
        let mut k = old;
        loop {
            screen.set_scrollback(k);
            let take = if k == old { rows as usize } else { (rows as usize).min(old - k) };
            let skip = rows as usize - take.min(rows as usize);
            let page: Vec<String> = screen.rows(0, cols.get()).collect();
            lines.extend(page.into_iter().skip(if k == old { 0 } else { skip }));
            if k == 0 {
                break;
            }
            k = k.saturating_sub(rows as usize);
        }
        screen.set_scrollback(at);
        while lines.last().is_some_and(|l| l.trim().is_empty()) {
            lines.pop();
        }
        lines.iter().map(|l| l.trim_end()).collect::<Vec<_>>().join("\n")
    }

    /// Mata el proceso y todos sus hijos (flutter y gradle lanzan varios).
    pub fn kill(&mut self) {
        if self.running() {
            if let Some(pid) = self.child.process_id() {
                kill_pid_tree(pid);
            }
            let _ = self.child.kill();
        }
    }

    /// Número de proceso, para el panel de consumo.
    pub fn pid(&self) -> Option<u32> {
        self.child.process_id()
    }
}

/// Mata un proceso por su número y todo lo que cuelga de él.
fn kill_pid_tree(pid: u32) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("taskkill").args(["/T", "/F", "/PID", &pid.to_string()]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).creation_flags(0x0800_0000).status();
    }
    // shortcut: en Linux solo se mata el primero (lo hace child.kill()); para los hijos, matar su grupo de procesos.
    #[cfg(not(windows))]
    let _ = pid;
}

/// Mata un proceso y todos sus descendientes: `child.kill()` solo mata al primero (cmd.exe, python…)
/// y deja vivos a los de verdad (java, dart).
fn nz(n: u16) -> std::num::NonZeroU16 {
    std::num::NonZeroU16::new(n.max(1)).unwrap()
}

fn err(e: impl std::fmt::Display) -> io::Error {
    io::Error::other(e.to_string())
}

pub fn kill_tree(child: &mut Child) {
    kill_pid_tree(child.id());
    let _ = child.kill();
}

impl Drop for Proc {
    fn drop(&mut self) {
        self.kill();
    }
}

/// Referencia `archivo.ext:línea[:columna]` dentro de una línea de salida (errores de Dart, Java, Rust, TS…).
pub fn file_ref(line: &str) -> Option<(&str, u32, u32)> {
    let bytes = line.as_bytes();
    for (i, _) in line.match_indices(':') {
        let digits = bytes[i + 1..].iter().take_while(|b| b.is_ascii_digit()).count();
        if digits == 0 {
            continue;
        }
        // El nombre empieza tras el último separador (espacio, comillas, paréntesis…).
        let start = line[..i].rfind(|c: char| c.is_whitespace() || "\"'(<[".contains(c)).map_or(0, |p| p + 1);
        let path = &line[start..i];
        // Extensión de verdad: corta, alfanumérica y que empiece por letra (así `127.0.0.1:8080` no cuenta).
        let ext_ok = |e: &std::ffi::OsStr| {
            let e = e.to_string_lossy();
            e.len() <= 6 && e.starts_with(|c: char| c.is_ascii_alphabetic()) && e.chars().all(|c| c.is_ascii_alphanumeric())
        };
        let has_ext = !path.contains("://") && Path::new(path).extension().is_some_and(ext_ok);
        if !has_ext {
            continue;
        }
        let ln = line[i + 1..i + 1 + digits].parse().ok()?;
        let rest = &line[i + 1 + digits..];
        let col = rest.strip_prefix(':').map(|r| r.chars().take_while(char::is_ascii_digit).collect::<String>());
        return Some((path, ln, col.and_then(|c| c.parse().ok()).unwrap_or(1)));
    }
    None
}

/// Tareas que tienen sentido en esta carpeta: (nombre en el menú, comando).
pub fn detect(root: &Path) -> Vec<(String, String)> {
    let mut v = Vec::new();
    let mut add = |name: &str, cmd: &str| v.push((name.to_owned(), cmd.to_owned()));
    if root.join("pubspec.yaml").is_file() {
        // `flutter run` va aparte, uno por dispositivo: ver `flutter_devices`.
        for t in ["flutter pub get", "flutter test", "flutter build apk"] {
            add(t, t);
        }
    }
    if root.join("gradlew.bat").is_file() || root.join("gradlew").is_file() {
        let g = if cfg!(windows) { "gradlew.bat" } else { "./gradlew" };
        for t in ["build", "clean", "test", "assembleDebug"] {
            add(&format!("gradle {t}"), &format!("{g} {t}"));
        }
    }
    if root.join("Cargo.toml").is_file() {
        for t in ["cargo build", "cargo run", "cargo test"] {
            add(t, t);
        }
    }
    if let Ok(pkg) = std::fs::read_to_string(root.join("package.json")) {
        add("npm install", "npm install");
        let json: serde_json::Value = serde_json::from_str(&pkg).unwrap_or_default();
        for name in json["scripts"].as_object().into_iter().flat_map(|o| o.keys()) {
            add(&format!("npm run {name}"), &format!("npm run {name}"));
        }
    }
    v
}

/// Dispositivos para `flutter run` como (nombre, id). Sin terminal, Flutter no pregunta cuál usar si hay varios.
/// Tarda unos segundos: llamar fuera del hilo de la interfaz.
pub fn flutter_devices(root: &Path) -> Vec<(String, String)> {
    // Sin terminal: su salida es JSON y un terminal la partiría a lo ancho.
    #[cfg(windows)]
    let mut c = {
        use std::os::windows::process::CommandExt;
        let mut c = Command::new("cmd");
        c.args(["/D", "/C", "flutter devices --machine"]).creation_flags(0x0800_0000);
        c
    };
    #[cfg(not(windows))]
    let mut c = {
        let mut c = Command::new("sh");
        c.args(["-c", "flutter devices --machine"]);
        c
    };
    c.current_dir(root).output().map(|o| parse_devices(&String::from_utf8_lossy(&o.stdout))).unwrap_or_default()
}

fn parse_devices(out: &str) -> Vec<(String, String)> {
    // Puede haber avisos antes o después del JSON.
    let json = out.find('[').zip(out.rfind(']')).and_then(|(a, b)| serde_json::from_str::<serde_json::Value>(&out[a..=b]).ok());
    let list = json.as_ref().and_then(|j| j.as_array()).into_iter().flatten();
    list.filter_map(|d| Some((d["name"].as_str()?.to_owned(), d["id"].as_str()?.to_owned()))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_file_references() {
        assert_eq!(file_ref("lib/main.dart:12:5: Error: Expected ';'"), Some(("lib/main.dart", 12, 5)));
        assert_eq!(file_ref(r"C:\proj\src\Foo.java:30: error: x"), Some((r"C:\proj\src\Foo.java", 30, 1)));
        assert_eq!(file_ref("  --> src/main.rs:7:9"), Some(("src/main.rs", 7, 9)));
        assert_eq!(file_ref("at (lib/a.dart:3:1)"), Some(("lib/a.dart", 3, 1)));
        assert_eq!(file_ref("Tiempo: 12:30 hecho"), None);
        assert_eq!(file_ref("http://localhost:8080"), None);
        assert_eq!(file_ref("at: http://127.0.0.1:59481/abc=/"), None);
        assert_eq!(file_ref("127.0.0.1:59481"), None);
    }

    #[test]
    fn parses_flutter_devices() {
        let out = "Aviso: algo\n[{\"name\": \"Windows\", \"id\": \"windows\"}, {\"name\": \"Pixel 7\", \"id\": \"emulator-5554\"}]\n";
        assert_eq!(parse_devices(out), [("Windows".into(), "windows".into()), ("Pixel 7".into(), "emulator-5554".into())]);
        assert!(parse_devices("flutter no está").is_empty());
    }

    #[test]
    fn runs_and_reads_output() {
        let mut p = Proc::spawn("eco", "echo hola", Path::new("."), Arc::new(|| {})).unwrap();
        for _ in 0..100 {
            p.poll();
            if !p.running() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        p.poll();
        assert_eq!(p.exit, Some(0));
        assert!(p.text().lines().any(|l| l.trim() == "hola"), "{:?}", p.text());
    }

    /// Comprueba que `r` llega a `flutter run` por la tubería. Lento y necesita Flutter y un proyecto:
    /// `FORJA_FLUTTER_APP=<carpeta> cargo test -p forja-tasks -- --ignored`
    #[test]
    #[ignore]
    fn flutter_hot_reload() {
        let dir = std::env::var("FORJA_FLUTTER_APP").expect("falta FORJA_FLUTTER_APP");
        let mut p = Proc::spawn("flutter run", "flutter run -d web-server", Path::new(&dir), Arc::new(|| {})).unwrap();
        let wait = |p: &mut Proc, what: &str| {
            for _ in 0..3000 {
                p.poll();
                if p.text().contains(what) {
                    return;
                }
                assert!(p.running(), "flutter terminó:\n{}", p.text());
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            panic!("no apareció {what:?}:\n{}", p.text());
        };
        wait(&mut p, "Flutter run key commands");
        p.send("r\n");
        wait(&mut p, "eload"); // "Reloaded…" o "…hot reload…" según la versión
        // Lo que hace el botón Parar: matar el árbol (con web-server sin navegador, `q` no sale).
        p.kill();
        std::thread::sleep(std::time::Duration::from_millis(500));
        p.poll();
        assert!(!p.running(), "Parar no detuvo flutter");
    }

    #[test]
    fn detects_project_tasks() {
        let dir = std::env::temp_dir().join("forja_test_tareas");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("pubspec.yaml"), "").unwrap();
        std::fs::write(dir.join("gradlew.bat"), "").unwrap();
        std::fs::write(dir.join("package.json"), r#"{"scripts": {"dev": "vite"}}"#).unwrap();
        let names: Vec<_> = detect(&dir).into_iter().map(|t| t.0).collect();
        for n in ["flutter pub get", "gradle build", "npm install", "npm run dev"] {
            assert!(names.iter().any(|x| x == n), "falta {n}: {names:?}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
