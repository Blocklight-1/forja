//! Cliente LSP genérico: arranca el servidor configurado para cada lenguaje (tabla extensión → comando)
//! y ofrece errores, autocompletado, ir a definición y formato. Sin async: un hilo lector por servidor.

use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::{self, BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, Sender, channel},
    },
};

/// Posición LSP: línea y columna en unidades UTF-16, como manda el protocolo.
pub type Pos = (u32, u32);

#[derive(Clone)]
pub struct Diagnostic {
    pub start: Pos,
    pub end: Pos,
    /// 1 error, 2 aviso, 3 info, 4 pista.
    pub severity: u8,
    pub message: String,
}

pub struct Completion {
    pub label: String,
    pub detail: String,
    pub insert: String,
    /// Huecos para recorrer con Tab (snippets): (número, desde, hasta) en caracteres de `insert`.
    pub stops: Vec<(u32, usize, usize)>,
}

pub struct Edit {
    pub start: Pos,
    pub end: Pos,
    pub text: String,
}

/// Un símbolo del esquema del archivo.
#[derive(Debug, PartialEq)]
pub struct Symbol {
    pub name: String,
    /// `SymbolKind` de LSP: 5 clase, 6 método, 12 función, 13 variable…
    pub kind: u8,
    pub depth: u8,
    pub pos: Pos,
}

pub enum Event {
    Completion(PathBuf, Vec<Completion>),
    Definition(PathBuf, Pos),
    Formatting(PathBuf, Vec<Edit>),
    /// Documentación del símbolo en esa posición, en Markdown.
    Hover(PathBuf, Pos, String),
    /// Cambios por archivo para renombrar un símbolo.
    Rename(Vec<(PathBuf, Vec<Edit>)>),
    References(Vec<(PathBuf, Pos)>),
    /// Funciones, clases… del archivo, en orden y con su profundidad, para el esquema.
    Symbols(PathBuf, Vec<Symbol>),
    /// El servidor no pudo hacer lo pedido (p. ej. «no se puede renombrar esto»).
    Failed(String),
}

#[derive(Clone, Copy)]
enum Kind {
    Init,
    Completion,
    Definition,
    Formatting,
    Hover(Pos),
    Rename,
    References,
    Symbols,
}

type Wake = Arc<dyn Fn() + Send + Sync>;

pub struct Server {
    child: Child,
    stdin: Arc<Mutex<ChildStdin>>,
    rx: Receiver<Value>,
    next_id: i64,
    pending: HashMap<i64, (Kind, PathBuf)>,
    /// Hasta que responde a `initialize` no se le puede mandar nada más: se encola.
    ready: bool,
    queue: Vec<Value>,
    versions: HashMap<PathBuf, i64>,
    diagnostics: HashMap<PathBuf, Vec<Diagnostic>>,
    /// Trabajos en curso que anuncia el servidor (`$/progress`): token → (título, texto).
    progress: HashMap<String, (String, String)>,
}

fn send(stdin: &Mutex<ChildStdin>, msg: &Value) {
    let body = msg.to_string();
    let mut w = stdin.lock().unwrap();
    let _ = write!(w, "Content-Length: {}\r\n\r\n{body}", body.len()).and_then(|_| w.flush());
}

fn read_loop(out: ChildStdout, stdin: Arc<Mutex<ChildStdin>>, tx: Sender<Value>, wake: Wake) -> Option<()> {
    let mut r = BufReader::new(out);
    loop {
        let mut len = None;
        loop {
            let mut line = String::new();
            if r.read_line(&mut line).ok()? == 0 {
                return None;
            }
            let line = line.trim_end();
            if line.is_empty() {
                break;
            }
            if let Some(v) = line.strip_prefix("Content-Length:") {
                len = v.trim().parse().ok();
            }
        }
        let mut buf = vec![0; len?];
        r.read_exact(&mut buf).ok()?;
        let Ok(msg) = serde_json::from_slice::<Value>(&buf) else { continue };
        // Peticiones del servidor (configuración, progreso, registros): hay que contestar o algunos se quedan esperando.
        if msg.get("method").is_some() && msg.get("id").is_some() {
            let result = match msg["method"].as_str() {
                Some("workspace/configuration") => {
                    json!(vec![Value::Null; msg["params"]["items"].as_array().map_or(0, |a| a.len())])
                }
                _ => Value::Null,
            };
            send(&stdin, &json!({"jsonrpc": "2.0", "id": msg["id"], "result": result}));
            continue;
        }
        tx.send(msg).ok()?;
        wake();
    }
}

/// Busca el programa en el PATH probando .exe, .cmd y .bat (los servidores de npm y Flutter son .cmd/.bat).
fn which(prog: &str) -> PathBuf {
    let paths = std::env::var_os("PATH").unwrap_or_default();
    for dir in std::env::split_paths(&paths) {
        for ext in ["exe", "cmd", "bat"] {
            let p = dir.join(prog).with_extension(ext);
            if p.is_file() {
                return p;
            }
        }
    }
    prog.into()
}

impl Server {
    pub fn start(cmd: &str, root: &Path, wake: Wake) -> io::Result<Server> {
        let args = split_args(cmd);
        let (prog, rest) = args.split_first().ok_or_else(|| io::Error::other("comando vacío"))?;
        let parts = rest.iter();
        let mut command = Command::new(which(prog));
        command.args(parts).current_dir(root).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000); // sin ventana de consola
        let mut child = command.spawn()?;
        let stdin = Arc::new(Mutex::new(child.stdin.take().unwrap()));
        let out = child.stdout.take().unwrap();
        let (tx, rx) = channel();
        let s = stdin.clone();
        std::thread::spawn(move || read_loop(out, s, tx, wake));

        let mut server = Server {
            child,
            stdin,
            rx,
            next_id: 0,
            pending: HashMap::new(),
            ready: false,
            queue: Vec::new(),
            versions: HashMap::new(),
            diagnostics: HashMap::new(),
            progress: HashMap::new(),
        };
        let name = root.file_name().unwrap_or_default().to_string_lossy();
        let params = json!({
            "processId": std::process::id(),
            "rootUri": uri(root),
            "workspaceFolders": [{"uri": uri(root), "name": name}],
            "capabilities": {
                "general": {"positionEncodings": ["utf-16"]},
                "window": {"workDoneProgress": true},
                "textDocument": {
                    "synchronization": {},
                    "completion": {"completionItem": {"snippetSupport": false}},
                    "definition": {},
                    "formatting": {},
                    "hover": {"contentFormat": ["markdown", "plaintext"]},
                    "rename": {},
                    "references": {},
                    "documentSymbol": {"hierarchicalDocumentSymbolSupport": true},
                    "publishDiagnostics": {}
                }
            }
        });
        let id = server.id(Kind::Init, PathBuf::new());
        send(&server.stdin, &json!({"jsonrpc": "2.0", "id": id, "method": "initialize", "params": params}));
        Ok(server)
    }

    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    fn id(&mut self, kind: Kind, path: PathBuf) -> i64 {
        self.next_id += 1;
        self.pending.insert(self.next_id, (kind, path));
        self.next_id
    }

    fn push(&mut self, msg: Value) {
        if self.ready { send(&self.stdin, &msg) } else { self.queue.push(msg) }
    }

    fn notify(&mut self, method: &str, params: Value) {
        self.push(json!({"jsonrpc": "2.0", "method": method, "params": params}));
    }

    fn request(&mut self, kind: Kind, path: &Path, method: &str, params: Value) {
        let id = self.id(kind, path.to_path_buf());
        self.push(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
    }

    pub fn is_open(&self, path: &Path) -> bool {
        self.versions.contains_key(path)
    }

    pub fn open(&mut self, path: &Path, lang: &str, text: &str) {
        self.versions.insert(path.to_path_buf(), 1);
        let doc = json!({"uri": uri(path), "languageId": lang, "version": 1, "text": text});
        self.notify("textDocument/didOpen", json!({"textDocument": doc}));
    }

    pub fn change(&mut self, path: &Path, text: &str) {
        let Some(v) = self.versions.get_mut(path) else { return };
        *v += 1;
        let doc = json!({"uri": uri(path), "version": *v});
        // Sin rango = documento entero; lo aceptan también los servidores incrementales.
        self.notify("textDocument/didChange", json!({"textDocument": doc, "contentChanges": [{"text": text}]}));
    }

    pub fn close(&mut self, path: &Path) {
        if self.versions.remove(path).is_some() {
            self.diagnostics.remove(path);
            self.notify("textDocument/didClose", json!({"textDocument": {"uri": uri(path)}}));
        }
    }

    fn at(path: &Path, pos: Pos) -> Value {
        json!({"textDocument": {"uri": uri(path)}, "position": {"line": pos.0, "character": pos.1}})
    }

    pub fn completion(&mut self, path: &Path, pos: Pos) {
        self.request(Kind::Completion, path, "textDocument/completion", Self::at(path, pos));
    }

    pub fn definition(&mut self, path: &Path, pos: Pos) {
        self.request(Kind::Definition, path, "textDocument/definition", Self::at(path, pos));
    }

    pub fn formatting(&mut self, path: &Path) {
        let params = json!({"textDocument": {"uri": uri(path)}, "options": {"tabSize": 4, "insertSpaces": true}});
        self.request(Kind::Formatting, path, "textDocument/formatting", params);
    }

    pub fn hover(&mut self, path: &Path, pos: Pos) {
        self.request(Kind::Hover(pos), path, "textDocument/hover", Self::at(path, pos));
    }

    pub fn rename(&mut self, path: &Path, pos: Pos, new_name: &str) {
        let mut params = Self::at(path, pos);
        params["newName"] = json!(new_name);
        self.request(Kind::Rename, path, "textDocument/rename", params);
    }

    pub fn references(&mut self, path: &Path, pos: Pos) {
        let mut params = Self::at(path, pos);
        params["context"] = json!({"includeDeclaration": true});
        self.request(Kind::References, path, "textDocument/references", params);
    }

    pub fn symbols(&mut self, path: &Path) {
        self.request(Kind::Symbols, path, "textDocument/documentSymbol", json!({"textDocument": {"uri": uri(path)}}));
    }

    /// Lo que está haciendo el servidor (importar Gradle, indexar…), si hace algo.
    pub fn busy(&self) -> Option<&str> {
        self.progress.values().map(|p| p.1.as_str()).find(|s| !s.is_empty())
    }

    pub fn diagnostics(&self, path: &Path) -> &[Diagnostic] {
        self.diagnostics.get(path).map_or(&[], |v| v)
    }

    pub fn poll(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        while let Ok(msg) = self.rx.try_recv() {
            if msg["method"] == "$/progress" {
                let token = msg["params"]["token"].to_string();
                let v = &msg["params"]["value"];
                if v["kind"] == "end" {
                    self.progress.remove(&token);
                } else {
                    let title = v["title"].as_str().map(str::to_owned).or_else(|| self.progress.get(&token).map(|p| p.0.clone()));
                    let title = title.unwrap_or_default();
                    let text = progress_text(&title, v["message"].as_str().unwrap_or_default(), v["percentage"].as_u64());
                    self.progress.insert(token, (title, text));
                }
                continue;
            }
            if msg["method"] == "textDocument/publishDiagnostics" {
                let Some(path) = msg["params"]["uri"].as_str().and_then(path_of) else { continue };
                let list = msg["params"]["diagnostics"].as_array().into_iter().flatten().map(|d| Diagnostic {
                    start: pos(&d["range"]["start"]),
                    end: pos(&d["range"]["end"]),
                    severity: d["severity"].as_u64().unwrap_or(1) as u8,
                    message: d["message"].as_str().unwrap_or_default().to_owned(),
                });
                self.diagnostics.insert(path, list.collect());
                continue;
            }
            let Some((kind, path)) = msg["id"].as_i64().and_then(|id| self.pending.remove(&id)) else { continue };
            let r = &msg["result"];
            if let Some(e) = msg["error"]["message"].as_str() {
                if matches!(kind, Kind::Rename | Kind::References) {
                    events.push(Event::Failed(e.to_owned()));
                }
                continue;
            }
            match kind {
                Kind::Init => {
                    self.ready = true;
                    send(&self.stdin, &json!({"jsonrpc": "2.0", "method": "initialized", "params": {}}));
                    for m in std::mem::take(&mut self.queue) {
                        send(&self.stdin, &m);
                    }
                }
                Kind::Completion => {
                    let items = r.get("items").unwrap_or(r).as_array().into_iter().flatten();
                    let list = items.map(|i| {
                        let label = i["label"].as_str().unwrap_or_default().to_owned();
                        let insert = i["textEdit"]["newText"].as_str().or(i["insertText"].as_str()).unwrap_or(&label).to_owned();
                        Completion { detail: i["detail"].as_str().unwrap_or_default().to_owned(), insert, label, stops: Vec::new() }
                    });
                    events.push(Event::Completion(path, list.collect()));
                }
                Kind::Definition => {
                    // Location | Location[] | LocationLink[]
                    let loc = r.as_array().and_then(|a| a.first()).unwrap_or(r);
                    let target = loc["uri"].as_str().or(loc["targetUri"].as_str()).and_then(path_of);
                    let range = if loc["targetSelectionRange"].is_object() { &loc["targetSelectionRange"] } else { &loc["range"] };
                    if let Some(target) = target {
                        events.push(Event::Definition(target, pos(&range["start"])));
                    }
                }
                Kind::Formatting => {
                    let edits = r.as_array().into_iter().flatten().map(|e| Edit {
                        start: pos(&e["range"]["start"]),
                        end: pos(&e["range"]["end"]),
                        text: e["newText"].as_str().unwrap_or_default().to_owned(),
                    });
                    events.push(Event::Formatting(path, edits.collect()));
                }
                Kind::Hover(at) => {
                    let text = hover_text(&r["contents"]);
                    if !text.trim().is_empty() {
                        events.push(Event::Hover(path, at, text));
                    }
                }
                Kind::Rename => events.push(Event::Rename(workspace_edit(r))),
                Kind::References => {
                    let list = r.as_array().into_iter().flatten();
                    let list = list.filter_map(|l| Some((path_of(l["uri"].as_str()?)?, pos(&l["range"]["start"]))));
                    events.push(Event::References(list.collect()));
                }
                Kind::Symbols => events.push(Event::Symbols(path, symbols(r))),
            }
        }
        events
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        forja_tasks::kill_tree(&mut self.child);
    }
}

/// Texto de una respuesta `hover`: MarkupContent, MarkedString o una lista de ellos.
fn hover_text(c: &Value) -> String {
    match c {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(hover_text).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n"),
        Value::Object(o) => match (o.get("language").and_then(Value::as_str), o.get("value").and_then(Value::as_str)) {
            (Some(lang), Some(v)) => format!("```{lang}\n{v}\n```"),
            (None, Some(v)) => v.to_owned(),
            _ => String::new(),
        },
        _ => String::new(),
    }
}

fn text_edits(v: &Value) -> Vec<Edit> {
    let list = v.as_array().into_iter().flatten();
    list.map(|e| Edit { start: pos(&e["range"]["start"]), end: pos(&e["range"]["end"]), text: e["newText"].as_str().unwrap_or_default().to_owned() })
        .collect()
}

/// Cambios de un WorkspaceEdit, en sus dos formas (`changes` y `documentChanges`).
fn workspace_edit(r: &Value) -> Vec<(PathBuf, Vec<Edit>)> {
    let mut out = Vec::new();
    if let Some(map) = r["changes"].as_object() {
        out.extend(map.iter().filter_map(|(u, e)| Some((path_of(u)?, text_edits(e)))));
    }
    for d in r["documentChanges"].as_array().into_iter().flatten() {
        if let Some(p) = d["textDocument"]["uri"].as_str().and_then(path_of) {
            out.push((p, text_edits(&d["edits"])));
        }
    }
    out
}

/// Respuesta de `documentSymbol` en sus dos formas: árbol de DocumentSymbol o lista plana de SymbolInformation
/// (en esa, la profundidad sale de `containerName`).
fn symbols(r: &Value) -> Vec<Symbol> {
    fn walk(list: &Value, depth: u8, out: &mut Vec<Symbol>) {
        for s in list.as_array().into_iter().flatten() {
            let range = if s["selectionRange"].is_object() { &s["selectionRange"] } else { &s["location"]["range"] };
            let depth = depth + u8::from(s["containerName"].as_str().is_some_and(|c| !c.is_empty()));
            let name = s["name"].as_str().unwrap_or_default().to_owned();
            out.push(Symbol { name, kind: s["kind"].as_u64().unwrap_or(0) as u8, depth, pos: pos(&range["start"]) });
            walk(&s["children"], depth + 1, out);
        }
    }
    let mut out = Vec::new();
    walk(r, 0, &mut out);
    if r.as_array().and_then(|a| a.first()).is_some_and(|s| s["location"].is_object()) {
        out.sort_by_key(|s| s.pos); // la lista plana no tiene por qué venir en orden
    }
    out
}

fn pos(v: &Value) -> Pos {
    (v["line"].as_u64().unwrap_or(0) as u32, v["character"].as_u64().unwrap_or(0) as u32)
}

pub fn uri(path: &Path) -> String {
    let s = path.to_string_lossy().replace('\\', "/");
    let mut out = String::from(if s.starts_with('/') { "file://" } else { "file:///" });
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/:".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn path_of(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?.as_bytes();
    let mut bytes = Vec::with_capacity(rest.len());
    let mut i = 0;
    while i < rest.len() {
        if rest[i] == b'%' && i + 2 < rest.len() {
            let hex = std::str::from_utf8(rest.get(i + 1..i + 3)?).ok()?;
            bytes.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            bytes.push(rest[i]);
            i += 1;
        }
    }
    let mut s = String::from_utf8(bytes).ok()?;
    if cfg!(windows) {
        // "/c:/x" → "C:\x": los servidores mandan la letra de unidad en minúscula o mayúscula.
        if s.as_bytes().get(2) == Some(&b':') {
            s.remove(0);
            s[..1].make_ascii_uppercase();
        }
        s = s.replace('/', "\\");
    }
    Some(s.into())
}

/// Posición LSP del carácter número `char_idx` (los índices de egui son de caracteres).
pub fn to_lsp(text: &str, char_idx: usize) -> Pos {
    let (mut line, mut col) = (0, 0);
    for c in text.chars().take(char_idx) {
        if c == '\n' {
            line += 1;
            col = 0;
        } else {
            col += c.len_utf16() as u32;
        }
    }
    (line, col)
}

/// Inicio de cada línea como (byte, carácter), para convertir muchas posiciones sin recorrer el texto cada vez.
pub fn line_index(text: &str) -> Vec<(usize, usize)> {
    let mut v = vec![(0, 0)];
    for (chars, (b, c)) in text.char_indices().enumerate() {
        if c == '\n' {
            v.push((b + 1, chars + 1));
        }
    }
    v
}

/// (byte, carácter) de una posición LSP. Si se sale del texto, se ajusta al final de la línea o del archivo.
pub fn locate(text: &str, index: &[(usize, usize)], (line, col): Pos) -> (usize, usize) {
    let Some(&(mut b, mut c)) = index.get(line as usize) else { return (text.len(), text.chars().count()) };
    let mut u = 0;
    for ch in text[b..].chars() {
        if ch == '\n' || u >= col {
            break;
        }
        u += ch.len_utf16() as u32;
        b += ch.len_utf8();
        c += 1;
    }
    (b, c)
}

/// Aplica las ediciones de formato de atrás hacia delante, para que las posiciones sigan valiendo.
pub fn apply_edits(text: &mut String, edits: &[Edit]) {
    let index = line_index(text);
    let mut spans: Vec<_> =
        edits.iter().map(|e| (locate(text, &index, e.start).0, locate(text, &index, e.end).0, &e.text)).collect();
    spans.sort_by_key(|s| std::cmp::Reverse(s.0));
    for (a, b, t) in spans {
        text.replace_range(a..b.max(a), t);
    }
}

/// "Título: mensaje 40%", sin repetir lo que algunos servidores (jdtls) ya meten en el mensaje.
fn progress_text(title: &str, message: &str, pct: Option<u64>) -> String {
    let mut t = if message.starts_with(title) || title.is_empty() {
        message.to_owned()
    } else if message.is_empty() {
        title.to_owned()
    } else {
        format!("{title}: {message}")
    };
    if let Some(p) = pct.filter(|_| !t.contains('%')) {
        t = format!("{t} {p}%");
    }
    t
}

/// Parte un comando en argumentos respetando comillas: `"C:\Mis cosas\jdtls.bat" -data x`.
fn split_args(cmd: &str) -> Vec<String> {
    let mut args = Vec::new();
    let (mut cur, mut quoted, mut any) = (String::new(), false, false);
    for c in cmd.chars() {
        match c {
            '"' => (quoted, any) = (!quoted, true),
            c if c.is_whitespace() && !quoted => {
                if any {
                    args.push(std::mem::take(&mut cur));
                }
                any = false;
            }
            c => (cur, any) = (cur + &c.to_string(), true),
        }
    }
    if any {
        args.push(cur);
    }
    args
}

/// Carpeta del proyecto de un archivo: la más cercana con un archivo de proyecto; si es de Gradle, la de
/// `settings.gradle` más alta (proyectos con módulos). Si no hay, `folder` (la carpeta abierta) o la del archivo.
pub fn project_root(path: &Path, folder: Option<&Path>) -> PathBuf {
    let has = |d: &Path, names: &[&str]| names.iter().any(|n| d.join(n).exists());
    let gradle = ["settings.gradle", "settings.gradle.kts", "build.gradle", "build.gradle.kts"];
    let others = ["pom.xml", "pubspec.yaml", "Cargo.toml", "package.json", "go.mod", "pyproject.toml", ".git"];
    let near = path.ancestors().skip(1).find(|d| has(d, &gradle) || has(d, &others));
    let root = match near {
        Some(n) if has(n, &gradle) => n.ancestors().filter(|d| has(d, &gradle[..2])).last().unwrap_or(n),
        Some(n) => n,
        None => folder.filter(|f| path.starts_with(f)).unwrap_or(path.parent().unwrap_or(path)),
    };
    root.to_path_buf()
}

/// Qué servidor usa cada extensión. Valores de serie; `%APPDATA%\forja\lsp.toml` añade o cambia
/// con líneas `extensión = "comando"`.
const DEFAULTS: &[(&str, &str, &str)] = &[
    ("dart", "dart", "dart language-server --protocol=lsp"),
    ("java", "java", "jdtls"),
    ("kt", "kotlin", "kotlin-lsp --stdio"),
    ("kts", "kotlin", "kotlin-lsp --stdio"),
    ("rs", "rust", "rust-analyzer"),
    ("py", "python", "pyright-langserver --stdio"),
    ("ts", "typescript", "typescript-language-server --stdio"),
    ("tsx", "typescriptreact", "typescript-language-server --stdio"),
    ("js", "javascript", "typescript-language-server --stdio"),
    ("jsx", "javascriptreact", "typescript-language-server --stdio"),
    ("c", "c", "clangd"),
    ("h", "c", "clangd"),
    ("cpp", "cpp", "clangd"),
    ("cc", "cpp", "clangd"),
    ("hpp", "cpp", "clangd"),
    ("go", "go", "gopls"),
    ("cs", "csharp", "csharp-ls"),
    ("php", "php", "intelephense --stdio"),
    ("lua", "lua", "lua-language-server"),
    ("zig", "zig", "zls"),
    ("html", "html", "vscode-html-language-server --stdio"),
    ("css", "css", "vscode-css-language-server --stdio"),
    ("json", "json", "vscode-json-language-server --stdio"),
    ("yaml", "yaml", "yaml-language-server --stdio"),
    ("yml", "yaml", "yaml-language-server --stdio"),
];

/// Líneas `ext = "comando"`; ignora comentarios y lo que no entiende.
fn parse_config(s: &str) -> Vec<(String, String)> {
    // El Bloc de notas y PowerShell suelen guardar con BOM; sin quitarlo la primera línea no se reconoce.
    s.trim_start_matches('\u{feff}')
        .lines()
        .filter_map(|l| {
            let (k, v) = l.split('#').next()?.split_once('=')?;
            let v = v.trim();
            // Cadena TOML: '…' literal (cómoda con rutas entre comillas) o "…" sin comillas dentro.
            let v = match (v.strip_prefix('\''), v.strip_prefix('"')) {
                (Some(r), _) => r.strip_suffix('\'').unwrap_or(v),
                (_, Some(r)) => r.strip_suffix('"').filter(|r| !r.contains('"')).unwrap_or(v),
                _ => v,
            };
            (!k.trim().is_empty() && !v.is_empty()).then(|| (k.trim().to_owned(), v.to_owned()))
        })
        .collect()
}

pub struct Lsp {
    table: HashMap<String, (String, String)>,
    /// Un servidor por (comando, proyecto); el error se guarda para no reintentar en cada frame.
    servers: HashMap<(String, PathBuf), Result<Server, String>>,
    pub wake: Wake,
    /// Carpeta abierta en el editor: raíz de reserva para archivos fuera de cualquier proyecto.
    pub folder: Option<PathBuf>,
}

impl Default for Lsp {
    fn default() -> Self {
        let mut table: HashMap<_, _> = DEFAULTS.iter().map(|(e, l, c)| (e.to_string(), (l.to_string(), c.to_string()))).collect();
        let file = std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("forja").join("lsp.toml"));
        for (ext, cmd) in file.and_then(|f| std::fs::read_to_string(f).ok()).map(|s| parse_config(&s)).unwrap_or_default() {
            let lang = table.get(&ext).map_or(ext.clone(), |(l, _)| l.clone());
            table.insert(ext, (lang, cmd));
        }
        Lsp { table, servers: HashMap::new(), wake: Arc::new(|| {}), folder: None }
    }
}

impl Lsp {
    /// (lenguaje, clave del servidor) de este archivo.
    fn key(&self, path: &Path) -> Option<(String, (String, PathBuf))> {
        let (lang, cmd) = self.table.get(&path.extension()?.to_string_lossy().to_lowercase())?.clone();
        Some((lang, (cmd, project_root(path, self.folder.as_deref()))))
    }

    /// El servidor de este archivo, arrancándolo la primera vez. `None` si no hay o no se pudo arrancar.
    pub fn server(&mut self, path: &Path) -> Option<(&mut Server, String)> {
        let (lang, key) = self.key(path)?;
        let wake = self.wake.clone();
        let s = self.servers.entry(key).or_insert_with_key(|(cmd, root)| Server::start(cmd, root, wake).map_err(|e| e.to_string()));
        s.as_mut().ok().map(|s| (s, lang))
    }

    /// Servidor ya arrancado para este archivo, sin arrancar ninguno.
    pub fn get(&mut self, path: &Path) -> Option<&mut Server> {
        let (_, key) = self.key(path)?;
        self.servers.get_mut(&key)?.as_mut().ok()
    }

    /// Texto para la barra de estado: qué servidor atiende a este archivo y cómo está.
    pub fn status(&mut self, path: &Path) -> Option<String> {
        let (_, key) = self.key(path)?;
        let prog = split_args(&key.0).into_iter().next().unwrap_or_default();
        let name = Path::new(&prog).file_stem().map_or(prog.clone(), |s| s.to_string_lossy().into_owned());
        let project = key.1.file_name().unwrap_or_default().to_string_lossy().into_owned();
        Some(match self.servers.get_mut(&key) {
            None => format!("{name}: sin arrancar"),
            Some(Err(e)) => format!("{name}: no se pudo arrancar ({e}). Añádelo al PATH o pon su ruta en %APPDATA%\\forja\\lsp.toml"),
            Some(Ok(s)) => match (s.alive(), s.ready, s.busy()) {
                (false, ..) => format!("{name}: se ha cerrado"),
                (true, false, _) => format!("{name} ({project}): arrancando…"),
                (true, true, Some(b)) => format!("{name} ({project}): {b}"),
                (true, true, None) => format!("{name} ({project}): listo"),
            },
        })
    }

    pub fn poll(&mut self) -> Vec<Event> {
        self.servers.values_mut().filter_map(|s| s.as_mut().ok()).flat_map(|s| s.poll()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_roundtrip_with_spaces_and_accents() {
        let p = if cfg!(windows) { r"C:\dev\Cosas en rust\año.dart" } else { "/dev/Cosas en rust/año.dart" };
        let u = uri(Path::new(p));
        assert!(u.contains("Cosas%20en%20rust") && u.contains("a%C3%B1o"), "{u}");
        assert_eq!(path_of(&u).unwrap(), PathBuf::from(p));
        if cfg!(windows) {
            assert_eq!(path_of("file:///c%3A/dev/x.dart").unwrap(), PathBuf::from(r"C:\dev\x.dart"));
        }
    }

    #[test]
    fn positions_count_utf16() {
        let text = "año\n😀x\n";
        // 😀 ocupa 2 unidades UTF-16 pero 1 carácter.
        assert_eq!(to_lsp(text, 5), (1, 2));
        let idx = line_index(text);
        assert_eq!(locate(text, &idx, (1, 2)), ("año\n😀".len(), 5));
        assert_eq!(locate(text, &idx, (0, 99)), ("año".len(), 3));
        assert_eq!(locate(text, &idx, (9, 0)), (text.len(), 7));
    }

    #[test]
    fn edits_apply_back_to_front() {
        let mut t = String::from("a=1\nb  =2\n");
        let e = |s, e, t: &str| Edit { start: s, end: e, text: t.to_owned() };
        apply_edits(&mut t, &[e((0, 1), (0, 1), " "), e((0, 2), (0, 2), " "), e((1, 1), (1, 3), " ")]);
        assert_eq!(t, "a = 1\nb =2\n");
    }

    /// Prueba de verdad contra `dart language-server`. Se salta si Dart no está instalado.
    #[test]
    fn dart_end_to_end() {
        if !which("dart").is_file() {
            eprintln!("dart no está en el PATH: prueba saltada");
            return;
        }
        let root = std::env::temp_dir().join("forja prueba lsp");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("bin")).unwrap();
        std::fs::write(root.join("pubspec.yaml"), "name: prueba\nenvironment:\n  sdk: ^3.0.0\n").unwrap();
        let file = root.join("bin").join("main.dart");
        let text = "int doble(int x) => x * 2;\nvoid main() {\n  String s = 42;\n  print(doble(1));\n  s.\n}\n";
        std::fs::write(&file, text).unwrap();

        let mut s = Server::start("dart language-server --protocol=lsp", &root, Arc::new(|| {})).unwrap();
        s.open(&file, "dart", text);
        s.definition(&file, (3, 9)); // `doble` en la llamada
        let (mut def, mut comp, mut asked) = (None, None, false);
        let (mut hover, mut refs, mut rename, mut syms) = (None, None, None, None);
        for _ in 0..300 {
            if !asked && !s.diagnostics(&file).is_empty() {
                s.completion(&file, (4, 4)); // tras `s.`, ya con el archivo analizado
                s.hover(&file, (3, 9));
                s.references(&file, (0, 5));
                s.rename(&file, (0, 5), "triple");
                s.symbols(&file);
                asked = true;
            }
            for ev in s.poll() {
                match ev {
                    Event::Definition(p, pos) => def = Some((p, pos)),
                    Event::Completion(_, items) => comp = Some(items),
                    Event::Hover(_, _, t) => hover = Some(t),
                    Event::References(r) => refs = Some(r),
                    Event::Rename(r) => rename = Some(r),
                    Event::Symbols(_, l) => syms = Some(l),
                    Event::Formatting(..) | Event::Failed(_) => {}
                }
            }
            if def.is_some() && comp.is_some() && hover.is_some() && refs.is_some() && rename.is_some() && syms.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(s.diagnostics(&file).iter().any(|d| d.severity == 1 && d.start.0 == 2), "sin error en la línea 3");
        assert_eq!(def.expect("sin respuesta a definición"), (file.clone(), (0, 4)));
        let comp = comp.expect("sin autocompletado");
        eprintln!("{} items: {:?}", comp.len(), comp.iter().take(15).map(|c| &c.label).collect::<Vec<_>>());
        assert!(comp.iter().any(|c| c.label == "length"), "falta String.length");
        let hover = hover.expect("sin documentación al pasar el ratón");
        assert!(hover.contains("doble"), "{hover}");
        assert_eq!(refs.expect("sin referencias").len(), 2, "declaración y uso");
        assert!(syms.expect("sin esquema").iter().any(|s| s.kind == 12), "falta la función en el esquema");
        let rename = rename.expect("sin renombrar");
        assert_eq!(rename.iter().map(|(_, e)| e.len()).sum::<usize>(), 2);
    }

    /// Prueba contra cualquier servidor real (lento; necesita el servidor instalado):
    /// FORJA_LSP=comando FORJA_FILE=archivo FORJA_LANG=java FORJA_DEF=línea:col FORJA_COMP=línea:col
    /// cargo test -p forja-lsp real_server -- --ignored --nocapture   (posiciones LSP, desde 0)
    #[test]
    #[ignore]
    fn real_server() {
        let var = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("falta {k}"));
        let pos = |k: &str| {
            let v = var(k);
            let (l, c) = v.split_once(':').unwrap();
            (l.parse().unwrap(), c.parse().unwrap())
        };
        let file = PathBuf::from(var("FORJA_FILE"));
        let text = std::fs::read_to_string(&file).unwrap();
        let root = project_root(&file, None);
        eprintln!("raíz: {}", root.display());
        let mut s = Server::start(&var("FORJA_LSP"), &root, Arc::new(|| {})).unwrap();
        s.open(&file, &var("FORJA_LANG"), &text);
        let t0 = std::time::Instant::now();
        let (mut def, mut comp, mut asked, mut last) = (None, None, false, String::new());
        while t0.elapsed().as_secs() < 300 && (def.is_none() || comp.is_none()) {
            for ev in s.poll() {
                match ev {
                    Event::Definition(p, at) => def = Some((p, at)),
                    Event::Completion(_, items) => comp = Some(items),
                    _ => {}
                }
            }
            let busy = s.busy().unwrap_or_default().to_owned();
            if busy != last {
                eprintln!("[{:>3}s] {busy}", t0.elapsed().as_secs());
                last = busy;
            }
            if !asked && s.diagnostics(&file).iter().any(|d| d.severity == 1) {
                eprintln!("[{:>3}s] errores recibidos; pido definición y autocompletado", t0.elapsed().as_secs());
                s.definition(&file, pos("FORJA_DEF"));
                s.completion(&file, pos("FORJA_COMP"));
                asked = true;
            }
            assert!(s.alive(), "el servidor se ha cerrado");
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        for d in s.diagnostics(&file) {
            eprintln!("diagnóstico {}:{} [{}] {}", d.start.0 + 1, d.start.1 + 1, d.severity, d.message);
        }
        eprintln!("definición: {def:?}");
        let comp = comp.expect("sin autocompletado");
        eprintln!("autocompletado: {} opciones, p. ej. {:?}", comp.len(), comp.iter().take(8).map(|c| &c.label).collect::<Vec<_>>());
        assert!(def.is_some(), "sin definición");
        assert!(!comp.is_empty(), "autocompletado vacío");
    }

    #[test]
    fn parses_hover_and_workspace_edits() {
        assert_eq!(hover_text(&json!({"kind": "markdown", "value": "**int** x"})), "**int** x");
        assert_eq!(hover_text(&json!([{"language": "dart", "value": "int x"}, "doc"])), "```dart\nint x\n```\n\ndoc");
        let file = if cfg!(windows) { "file:///C:/p/a.dart" } else { "file:///p/a.dart" };
        let e = workspace_edit(&json!({"documentChanges": [{"textDocument": {"uri": file, "version": 1},
            "edits": [{"range": {"start": {"line": 1, "character": 2}, "end": {"line": 1, "character": 5}}, "newText": "nuevo"}]}]}));
        assert_eq!(e.len(), 1);
        assert_eq!((e[0].1[0].start, e[0].1[0].end, e[0].1[0].text.as_str()), ((1, 2), (1, 5), "nuevo"));
        let e = workspace_edit(&json!({"changes": {file: [{"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}}, "newText": "y"}]}}));
        assert_eq!(e[0].1.len(), 1);
    }

    #[test]
    fn progress_without_repeats() {
        assert_eq!(progress_text("Initialize Workspace", "Initialize Workspace - 0%", Some(0)), "Initialize Workspace - 0%");
        assert_eq!(progress_text("Indexando", "crates/app", Some(40)), "Indexando: crates/app 40%");
        assert_eq!(progress_text("Analizando", "", None), "Analizando");
    }

    #[test]
    fn splits_quoted_commands() {
        assert_eq!(split_args(r#""C:\Cosas en rust\jdtls.bat" -data x"#), [r"C:\Cosas en rust\jdtls.bat", "-data", "x"]);
        assert_eq!(split_args("dart  language-server --protocol=lsp"), ["dart", "language-server", "--protocol=lsp"]);
        assert_eq!(split_args(r#"a "" b"#), ["a", "", "b"]);
    }

    #[test]
    fn finds_project_roots() {
        let t = std::env::temp_dir().join("forja_test_raiz");
        let _ = std::fs::remove_dir_all(&t);
        let java = t.join("app").join("src").join("main").join("java");
        std::fs::create_dir_all(&java).unwrap();
        std::fs::create_dir_all(t.join("otro").join("lib")).unwrap();
        for f in ["settings.gradle", "app/build.gradle", "otro/pubspec.yaml"] {
            std::fs::write(t.join(f), "").unwrap();
        }
        // Gradle con módulos: la raíz es la de settings.gradle, no la del módulo.
        assert_eq!(project_root(&java.join("Main.java"), None), t);
        assert_eq!(project_root(&t.join("otro").join("lib").join("main.dart"), None), t.join("otro"));
        let suelto = std::env::temp_dir().join("forja_suelto.txt");
        assert_eq!(project_root(&suelto, None), std::env::temp_dir());
        std::fs::remove_dir_all(&t).unwrap();
    }

    #[test]
    fn symbols_in_both_shapes() {
        let tree = json!([{"name": "A", "kind": 5, "range": {}, "selectionRange": {"start": {"line": 1, "character": 6}},
            "children": [{"name": "f", "kind": 6, "selectionRange": {"start": {"line": 2, "character": 4}}}]}]);
        let got: Vec<_> = symbols(&tree).into_iter().map(|s| (s.name, s.kind, s.depth, s.pos)).collect();
        assert_eq!(got, [("A".into(), 5, 0, (1, 6)), ("f".into(), 6, 1, (2, 4))]);
        let flat = json!([
            {"name": "g", "kind": 12, "containerName": "M", "location": {"range": {"start": {"line": 9, "character": 0}}}},
            {"name": "M", "kind": 2, "location": {"range": {"start": {"line": 0, "character": 0}}}}]);
        let got: Vec<_> = symbols(&flat).into_iter().map(|s| (s.name, s.depth)).collect();
        assert_eq!(got, [("M".into(), 0), ("g".into(), 1)]);
    }

    #[test]
    fn config_lines() {
        let c = parse_config("\u{feff}zig = \"zls\"\n# mis servidores\nrs = rust-analyzer  # comentario\nbasura\n");
        assert_eq!(c, [("zig".into(), "zls".into()), ("rs".into(), "rust-analyzer".into())]);
        let java = r#"python "C:\Cosas en rust\jdtls" --java-executable "C:\jbr\java.exe""#;
        for line in [format!("java = '{java}'"), format!("java = {java}")] {
            assert_eq!(parse_config(&line), [("java".into(), java.into())], "{line}");
        }
    }
}
