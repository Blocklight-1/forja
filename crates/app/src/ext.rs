//! Extensiones con código: un `.wasm` (WebAssembly) que corre aislado con wasmi. Solo puede usar las funciones que
//! Forja le da en el módulo `forja`; las de disco, red y procesos, solo con el permiso aprobado por el usuario.
//!
//! La extensión trae `forja.json` (`{"title", "wasm", "commands": [{"id", "title"}], "permissions": [...]}`) y su
//! `.wasm` exporta `memory` y `run()`, que Forja llama con cada orden. Dentro, `command(ptr, cap)` dice cuál es.
//! Las funciones que devuelven texto lo copian en `ptr` (como mucho `cap` bytes) y dan su largo entero: si no
//! cabía, se vuelve a llamar con más sitio. -1 es «sin permiso» y -2 «falló».

use serde_json::Value;
use std::{
    fs,
    path::{Component, Path, PathBuf},
};
use wasmi::{Caller, Config, Engine, Extern, Linker, Module, Store};

/// Permisos que puede pedir una extensión y qué dejan hacer.
pub const PERMS: [(&str, &str); 3] = [
    ("disco", "leer y escribir archivos de la carpeta abierta"),
    ("red", "descargar de internet"),
    ("procesos", "ejecutar programas en la terminal de Forja"),
];

/// Instrucciones que puede ejecutar una orden antes de pararla (un bucle sin fin no cuelga nada).
const FUEL: u64 = 2_000_000_000;

pub struct Manifest {
    pub title: String,
    pub wasm: PathBuf,
    /// (id, título)
    pub commands: Vec<(String, String)>,
    pub perms: Vec<String>,
}

/// El `forja.json` de una extensión instalada en `dir`; `None` si no lo tiene (p. ej. un tema de VS Code).
pub fn manifest(dir: &Path) -> Option<Result<Manifest, String>> {
    let text = fs::read_to_string(dir.join("forja.json")).ok()?;
    let parse = || -> Result<Manifest, String> {
        let v: Value = serde_json::from_str(&text).map_err(|e| format!("forja.json: {e}"))?;
        let wasm = dir.join(v["wasm"].as_str().ok_or("forja.json: falta «wasm»")?);
        let commands = v["commands"].as_array().into_iter().flatten().filter_map(|c| Some((c["id"].as_str()?.to_owned(), c["title"].as_str()?.to_owned()))).collect();
        let perms = v["permissions"].as_array().into_iter().flatten().filter_map(|p| p.as_str()).filter(|p| PERMS.iter().any(|k| k.0 == *p)).map(str::to_owned).collect();
        Ok(Manifest { title: v["title"].as_str().unwrap_or_default().to_owned(), wasm, commands, perms })
    };
    Some(parse())
}

/// Lo que la orden puede ver: el texto abierto, la selección, la carpeta y los permisos aprobados.
pub struct Job {
    pub command: String,
    pub text: String,
    pub selection: String,
    pub root: Option<PathBuf>,
    pub perms: Vec<String>,
    /// Modo restringido: la carpeta aún no es de confianza y no se escribe en ella.
    pub restricted: bool,
}

/// Lo que pide la orden al acabar, para que Forja lo aplique.
#[derive(Default, Debug)]
pub struct Out {
    pub text: Option<String>,
    pub selection: Option<String>,
    pub notes: Vec<String>,
    pub runs: Vec<String>,
    pub error: Option<String>,
}

struct Host {
    job: Job,
    out: Out,
}

impl Host {
    fn can(&self, perm: &str) -> bool {
        self.job.perms.iter().any(|p| p == perm)
    }

    /// Ruta relativa a la carpeta abierta, sin salirse de ella.
    fn inside(&self, rel: &str) -> Option<PathBuf> {
        let rel = Path::new(rel);
        rel.components().all(|c| matches!(c, Component::Normal(_))).then(|| self.job.root.as_ref().map(|r| r.join(rel))).flatten()
    }
}

fn read_str(c: &Caller<'_, Host>, ptr: i32, len: i32) -> Option<String> {
    let mem = c.get_export("memory").and_then(Extern::into_memory)?;
    let mut buf = vec![0; usize::try_from(len).ok()?];
    mem.read(c, usize::try_from(ptr).ok()?, &mut buf).ok()?;
    String::from_utf8(buf).ok()
}

/// Copia `data` en la memoria de la extensión (como mucho `cap` bytes) y da su largo entero.
fn give(c: &mut Caller<'_, Host>, ptr: i32, cap: i32, data: &[u8]) -> i32 {
    let Some(mem) = c.get_export("memory").and_then(Extern::into_memory) else { return -2 };
    let n = data.len().min(usize::try_from(cap).unwrap_or(0));
    match mem.write(c, usize::try_from(ptr).unwrap_or(usize::MAX), &data[..n]) {
        Ok(()) => i32::try_from(data.len()).unwrap_or(i32::MAX),
        Err(_) => -2,
    }
}

fn linker(engine: &Engine) -> Result<Linker<Host>, wasmi::Error> {
    let mut l = Linker::<Host>::new(engine);
    l.func_wrap("forja", "command", |mut c: Caller<'_, Host>, ptr: i32, cap: i32| {
        let s = c.data().job.command.clone();
        give(&mut c, ptr, cap, s.as_bytes())
    })?;
    l.func_wrap("forja", "text", |mut c: Caller<'_, Host>, ptr: i32, cap: i32| {
        let s = c.data().job.text.clone();
        give(&mut c, ptr, cap, s.as_bytes())
    })?;
    l.func_wrap("forja", "selection", |mut c: Caller<'_, Host>, ptr: i32, cap: i32| {
        let s = c.data().job.selection.clone();
        give(&mut c, ptr, cap, s.as_bytes())
    })?;
    l.func_wrap("forja", "set_text", |mut c: Caller<'_, Host>, ptr: i32, len: i32| {
        let s = read_str(&c, ptr, len);
        c.data_mut().out.text = s;
    })?;
    l.func_wrap("forja", "set_selection", |mut c: Caller<'_, Host>, ptr: i32, len: i32| {
        let s = read_str(&c, ptr, len);
        c.data_mut().out.selection = s;
    })?;
    l.func_wrap("forja", "notify", |mut c: Caller<'_, Host>, ptr: i32, len: i32| {
        if let Some(s) = read_str(&c, ptr, len) {
            c.data_mut().out.notes.push(s);
        }
    })?;
    l.func_wrap("forja", "read_file", |mut c: Caller<'_, Host>, p: i32, plen: i32, ptr: i32, cap: i32| {
        if !c.data().can("disco") {
            return -1;
        }
        match read_str(&c, p, plen).and_then(|rel| c.data().inside(&rel)).and_then(|f| fs::read(f).ok()) {
            Some(data) => give(&mut c, ptr, cap, &data),
            None => -2,
        }
    })?;
    l.func_wrap("forja", "write_file", |c: Caller<'_, Host>, p: i32, plen: i32, d: i32, dlen: i32| {
        if !c.data().can("disco") || c.data().job.restricted {
            return -1;
        }
        let (Some(file), Some(data)) = (read_str(&c, p, plen).and_then(|rel| c.data().inside(&rel)), read_str(&c, d, dlen)) else { return -2 };
        if fs::create_dir_all(file.parent().unwrap_or(&file)).and_then(|()| fs::write(file, data)).is_ok() { 0 } else { -2 }
    })?;
    l.func_wrap("forja", "run", |mut c: Caller<'_, Host>, ptr: i32, len: i32| {
        if !c.data().can("procesos") {
            return -1;
        }
        let Some(cmd) = read_str(&c, ptr, len) else { return -2 };
        c.data_mut().out.runs.push(cmd);
        0
    })?;
    l.func_wrap("forja", "http_get", |mut c: Caller<'_, Host>, u: i32, ulen: i32, ptr: i32, cap: i32| {
        if !c.data().can("red") {
            return -1;
        }
        let Some(url) = read_str(&c, u, ulen).filter(|u| u.starts_with("https://") || u.starts_with("http://")) else { return -2 };
        let client = reqwest::blocking::Client::builder().timeout(std::time::Duration::from_secs(20)).build();
        match client.and_then(|cl| cl.get(url).send()).and_then(|r| r.error_for_status()).and_then(|r| r.bytes()) {
            Ok(b) => give(&mut c, ptr, cap, &b),
            Err(_) => -2,
        }
    })?;
    Ok(l)
}

/// Ejecuta una orden de la extensión. Llamar desde un hilo aparte: tarda lo que tarde la extensión.
pub fn run(wasm: &[u8], job: Job) -> Out {
    run_with(wasm, job, FUEL)
}

fn run_with(wasm: &[u8], job: Job, fuel: u64) -> Out {
    let mut config = Config::default();
    config.consume_fuel(true);
    let engine = Engine::new(&config);
    let mut store = Store::new(&engine, Host { job, out: Out::default() });
    let result = (|| -> Result<(), String> {
        store.set_fuel(fuel).map_err(|e| e.to_string())?;
        let module = Module::new(&engine, wasm).map_err(|e| format!("el .wasm no es válido: {e}"))?;
        let instance = linker(&engine).and_then(|l| l.instantiate_and_start(&mut store, &module)).map_err(|e| e.to_string())?;
        let run = instance.get_typed_func::<(), ()>(&store, "run").map_err(|_| "el .wasm no exporta «run()»".to_owned())?;
        run.call(&mut store, ()).map_err(|e| if matches!(store.get_fuel(), Ok(0)) { "tardaba demasiado y se ha parado".to_owned() } else { e.to_string() })
    })();
    let mut out = store.into_data().out;
    out.error = result.err();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(perms: &[&str]) -> Job {
        Job { command: "mayus".into(), text: "hola".into(), selection: "abc ñ".into(), root: Some(std::env::temp_dir()), perms: perms.iter().map(|p| p.to_string()).collect(), restricted: false }
    }

    /// La extensión de ejemplo del repositorio: pasa la selección a mayúsculas y avisa.
    #[test]
    fn example_extension() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ejemplos/mayusculas");
        let wasm = wat::parse_file(dir.join("mayusculas.wat")).unwrap();
        // El .wasm del ejemplo, listo para instalar, siempre al día con el .wat.
        if fs::read(dir.join("mayusculas.wasm")).ok().as_ref() != Some(&wasm) {
            fs::write(dir.join("mayusculas.wasm"), &wasm).unwrap();
        }
        let m = manifest(&dir).unwrap().unwrap();
        assert_eq!((m.title.as_str(), m.commands.len(), m.perms.len()), ("Mayúsculas", 1, 0));
        let out = run(&wasm, job(&[]));
        assert_eq!(out.error, None);
        assert_eq!(out.selection.as_deref(), Some("ABC ñ"), "solo cambia las letras ASCII");
        assert_eq!(out.notes, ["Selección en mayúsculas"]);
    }

    /// La extensión de ejemplo en Rust (ejemplos/contar), ya compilada a .wasm: lo que hará quien siga la guía.
    #[test]
    fn rust_example_extension() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ejemplos/contar");
        let m = manifest(&dir).unwrap().unwrap();
        let mut j = job(&[]);
        j.text = "uno dos\ntres ñ\n".into();
        let out = run(&fs::read(&m.wasm).unwrap(), j);
        assert_eq!((out.error, out.notes), (None, vec!["2 líneas, 4 palabras, 15 caracteres".to_owned()]));
    }

    #[test]
    fn permissions_and_limits() {
        // Intenta leer un archivo y lanzar un programa: sin permisos, -1; avisa con lo que le han devuelto.
        let wat = r#"(module
            (import "forja" "read_file" (func $read (param i32 i32 i32 i32) (result i32)))
            (import "forja" "run" (func $run (param i32 i32) (result i32)))
            (import "forja" "notify" (func $notify (param i32 i32)))
            (memory (export "memory") 1)
            (data (i32.const 0) "a.txt")
            (data (i32.const 16) "calc")
            (data (i32.const 32) "sin permiso")
            (data (i32.const 48) "con permiso")
            (func (export "run")
              (if (i32.eq (call $read (i32.const 0) (i32.const 5) (i32.const 100) (i32.const 10)) (i32.const -1))
                (then (call $notify (i32.const 32) (i32.const 11))))
              (if (i32.eq (call $run (i32.const 16) (i32.const 4)) (i32.const 0))
                (then (call $notify (i32.const 48) (i32.const 11))))))"#;
        let wasm = wat::parse_str(wat).unwrap();
        let out = run(&wasm, job(&[]));
        assert_eq!((out.notes.as_slice(), out.runs.len()), (&["sin permiso".to_owned()][..], 0));
        let out = run(&wasm, job(&["procesos"]));
        assert_eq!((out.notes.last().map(String::as_str), out.runs.as_slice()), (Some("con permiso"), &["calc".to_owned()][..]));
    }

    #[test]
    fn no_write_when_restricted() {
        // Con permiso de disco escribe; en modo restringido, -1 y el archivo no se toca.
        let dir = std::env::temp_dir().join("forja-ext-restringido");
        let _ = fs::remove_dir_all(&dir);
        let wat = r#"(module
            (import "forja" "write_file" (func $w (param i32 i32 i32 i32) (result i32)))
            (import "forja" "notify" (func $notify (param i32 i32)))
            (memory (export "memory") 1)
            (data (i32.const 0) "a.txt")
            (data (i32.const 16) "hola")
            (data (i32.const 32) "negado")
            (func (export "run")
              (if (i32.eq (call $w (i32.const 0) (i32.const 5) (i32.const 16) (i32.const 4)) (i32.const -1))
                (then (call $notify (i32.const 32) (i32.const 6))))))"#;
        let wasm = wat::parse_str(wat).unwrap();
        let mut j = job(&["disco"]);
        (j.root, j.restricted) = (Some(dir.clone()), true);
        assert_eq!(run(&wasm, j).notes, ["negado"]);
        assert!(!dir.join("a.txt").exists());
        let mut j = job(&["disco"]);
        j.root = Some(dir.clone());
        assert!(run(&wasm, j).notes.is_empty());
        assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap(), "hola");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn endless_loop_stops() {
        // Un bucle sin fin se para solo.
        let lazo = wat::parse_str(r#"(module (memory (export "memory") 1) (func (export "run") (loop $l (br $l))))"#).unwrap();
        assert_eq!(run_with(&lazo, job(&[]), 1_000_000).error.as_deref(), Some("tardaba demasiado y se ha parado"));
    }

    #[test]
    fn bad_wasm_and_paths() {
        assert!(run(b"no es wasm", job(&[])).error.unwrap().contains("no es válido"));
        // Rutas que se salen de la carpeta: nunca.
        let h = Host { job: job(&["disco"]), out: Out::default() };
        assert!(h.inside("../fuera").is_none() && h.inside("sub/a.txt").is_some());
        #[cfg(windows)]
        assert!(h.inside("C:\\x").is_none(), "en Linux «C:\\x» es un nombre de archivo normal, dentro de la carpeta");
    }
}
