//! Procesos del proyecto (terminal, flutter run, gradle, cargo, npm…) con la salida por líneas,
//! y las tareas que se ofrecen según los archivos de la carpeta.

use std::{
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Arc,
        mpsc::{Receiver, channel},
    },
};

/// Líneas que se guardan por proceso; las más antiguas se descartan.
const MAX_LINES: usize = 10_000;

pub type Wake = Arc<dyn Fn() + Send + Sync>;

pub struct Proc {
    pub title: String,
    /// Carpeta donde se lanzó: las rutas relativas de la salida son respecto a ella.
    pub cwd: PathBuf,
    child: Child,
    stdin: Option<ChildStdin>,
    rx: Receiver<Vec<u8>>,
    pub lines: Vec<String>,
    /// Última línea aún sin salto (avisos como "¿qué dispositivo?" no lo llevan).
    partial: Vec<u8>,
    pub exit: Option<i32>,
}

impl Proc {
    /// Lanza `cmd` con el intérprete del sistema, así funcionan .bat/.cmd (flutter, gradlew, npm) y el PATH.
    // shortcut: tuberías, no un terminal de verdad (ConPTY): programas a pantalla completa (vim, htop) no funcionan.
    pub fn spawn(title: &str, cmd: &str, cwd: &Path, wake: Wake) -> io::Result<Proc> {
        #[cfg(windows)]
        let mut command = {
            use std::os::windows::process::CommandExt;
            let mut c = Command::new("cmd");
            // La consola oculta de una app de ventana usa la página de códigos antigua: pasarla a UTF-8 para los acentos.
            c.args(["/D", "/C"]).raw_arg(format!("chcp 65001 >nul & {cmd}")).creation_flags(0x0800_0000); // sin ventana de consola
            c
        };
        #[cfg(not(windows))]
        let mut command = {
            let mut c = Command::new("sh");
            c.args(["-c", cmd]);
            c
        };
        let mut child = command.current_dir(cwd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
        let (tx, rx) = channel();
        let out: [Box<dyn Read + Send>; 2] = [Box::new(child.stdout.take().unwrap()), Box::new(child.stderr.take().unwrap())];
        for mut r in out {
            let (tx, wake) = (tx.clone(), wake.clone());
            std::thread::spawn(move || {
                let mut buf = [0; 4096];
                while let Ok(n @ 1..) = r.read(&mut buf) {
                    if tx.send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                    wake();
                }
                wake(); // para que la interfaz vea que ha terminado
            });
        }
        Ok(Proc {
            title: title.to_owned(),
            cwd: cwd.to_path_buf(),
            stdin: child.stdin.take(),
            child,
            rx,
            lines: Vec::new(),
            partial: Vec::new(),
            exit: None,
        })
    }

    pub fn running(&self) -> bool {
        self.exit.is_none()
    }

    /// Escribe en la entrada del proceso (una línea de la terminal, o `r` para hot reload).
    pub fn send(&mut self, s: &str) {
        if let Some(w) = &mut self.stdin {
            let _ = w.write_all(s.as_bytes()).and_then(|_| w.flush());
        }
    }

    pub fn poll(&mut self) {
        while let Ok(chunk) = self.rx.try_recv() {
            self.partial.extend_from_slice(&chunk);
            while let Some(i) = self.partial.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = self.partial.drain(..=i).collect();
                self.lines.push(clean(&line));
            }
        }
        if self.lines.len() > MAX_LINES {
            self.lines.drain(..self.lines.len() - MAX_LINES);
        }
        if self.exit.is_none() {
            if let Ok(Some(status)) = self.child.try_wait() {
                self.exit = Some(status.code().unwrap_or(-1));
            }
        }
    }

    /// La línea a medio escribir, si hay.
    pub fn partial(&self) -> Option<String> {
        (!self.partial.is_empty()).then(|| clean(&self.partial))
    }

    /// Mata el proceso y todos sus hijos (flutter y gradle lanzan varios).
    pub fn kill(&mut self) {
        if self.running() {
            kill_tree(&mut self.child);
        }
    }
}

/// Mata un proceso y todos sus descendientes: `child.kill()` solo mata al primero (cmd.exe, python…)
/// y deja vivos a los de verdad (java, dart).
pub fn kill_tree(child: &mut Child) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("taskkill")
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(0x0800_0000)
            .status();
    }
    let _ = child.kill();
}

impl Drop for Proc {
    fn drop(&mut self) {
        self.kill();
    }
}

/// Texto legible: UTF-8 con pérdida, sin códigos de color ANSI y quedándose con lo último tras un `\r`
/// (las barras de progreso se reescriben así).
pub fn clean(raw: &[u8]) -> String {
    let s = String::from_utf8_lossy(raw);
    let s = s.trim_end_matches(['\n', '\r']);
    let s = s.rsplit('\r').next().unwrap_or_default();
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            // ESC [ … letra
            if chars.next() == Some('[') {
                for c in chars.by_ref() {
                    if c.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        } else {
            out.push(c);
        }
    }
    out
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
    let Ok(mut p) = Proc::spawn("", "flutter devices --machine", root, Arc::new(|| {})) else { return Vec::new() };
    while p.running() {
        std::thread::sleep(std::time::Duration::from_millis(100));
        p.poll();
    }
    p.poll();
    parse_devices(&p.lines.join("\n"))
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
    fn cleans_output() {
        assert_eq!(clean(b"\x1b[1;31merror\x1b[0m: mal\r\n"), "error: mal");
        assert_eq!(clean(b"10%\r50%\r100%\n"), "100%");
        assert_eq!(clean("año".as_bytes()), "año");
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
        assert_eq!(p.lines, ["hola"]);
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
                if p.lines.iter().any(|l| l.contains(what)) {
                    return;
                }
                assert!(p.running(), "flutter terminó:\n{}", p.lines.join("\n"));
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            panic!("no apareció {what:?}:\n{}", p.lines.join("\n"));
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
