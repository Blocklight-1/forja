//! Chat de programación con el proveedor y el modelo que elija el usuario, con sus propias API keys.
//! Anthropic va con su SDK oficial; el resto (OpenAI, Gemini, Mistral, Ollama, OpenRouter…) por su API
//! compatible con la de OpenAI. Un hilo con su propio runtime de tokio hace las peticiones en streaming y
//! el bucle de herramientas; la interfaz solo lee eventos.
//! Leer y buscar se hace sin preguntar; escribir archivos y ejecutar comandos siempre se confirma.

use anthropic::{Client, types::beta::messages::*};
pub use forja_config::{Kind, Provider};
use serde_json::{Value, json};
use std::{
    path::{Component, Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
};

const MAX_TURNS: usize = 25;
/// Lo que se devuelve como mucho de un archivo o un comando, para no gastar tokens de más.
const MAX_CHARS: usize = 60_000;

pub type Wake = Arc<dyn Fn() + Send + Sync>;

pub enum Event {
    /// Trozo de respuesta según llega.
    Text(String),
    /// Qué está haciendo (leer, buscar…), para que se vea.
    Note(String),
    /// Pide permiso para escribir o ejecutar; contestar por `reply`.
    Ask { what: String, reply: Sender<bool> },
    /// Ha escrito este archivo: recargarlo si está abierto.
    Wrote(PathBuf),
    /// Turno terminado, con el gasto de tokens.
    Done(String),
    Error(String),
}

struct Msg {
    text: String,
    model: String,
}

pub struct Agent {
    tx: Sender<Msg>,
    pub rx: Receiver<Event>,
    pub stop: Arc<AtomicBool>,
    /// Proveedor con el que se empezó la conversación: cambiar de proveedor empieza otra.
    pub provider: String,
}

/// Conexión con un proveedor. La conversación se guarda en el formato de cada API.
enum Backend {
    Anthropic(Client, Vec<BetaMessageParam>),
    OpenAi { http: reqwest::Client, base: String, key: Option<String>, history: Vec<Value> },
}

fn backend(p: &Provider, key: Option<String>) -> Result<Backend, String> {
    Ok(match p.kind {
        Kind::Anthropic => Backend::Anthropic(Client::new(key.ok_or("falta la API key")?).map_err(|e| e.to_string())?, Vec::new()),
        Kind::OpenAi => Backend::OpenAi {
            http: reqwest::Client::new(),
            base: p.base_url.trim_end_matches('/').to_owned(),
            key,
            history: Vec::new(),
        },
    })
}

fn system(root: &Path) -> String {
    format!(
        "Eres un asistente de programación dentro del editor Forja, en Windows. Carpeta del proyecto: {}. \
         Responde en el idioma del usuario, breve y al grano. Usa las herramientas para leer el código antes de \
         opinar sobre él. Para cambiar un archivo usa write_file con el contenido completo; el usuario lo aprueba.",
        root.display()
    )
}

impl Agent {
    pub fn start(provider: &Provider, key: Option<String>, root: PathBuf, wake: Wake) -> Result<Agent, String> {
        let mut backend = backend(provider, key)?;
        let (tx, cmds) = channel::<Msg>();
        let (events, rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let st = stop.clone();
        std::thread::spawn(move || {
            let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
            let emit = |e: Event| {
                let _ = events.send(e);
                wake();
            };
            while let Ok(m) = cmds.recv() {
                st.store(false, Ordering::Relaxed);
                let out = match &mut backend {
                    Backend::Anthropic(client, history) => {
                        history.push(BetaMessageParam::user(m.text));
                        rt.block_on(run_anthropic(client, &m.model, &root, history, &st, &emit))
                    }
                    Backend::OpenAi { http, base, key, history } => {
                        history.push(json!({"role": "user", "content": m.text}));
                        rt.block_on(run_openai(http, base, key.as_deref(), &m.model, &root, history, &st, &emit))
                    }
                };
                match out {
                    Ok(usage) => emit(Event::Done(usage)),
                    Err(e) => emit(Event::Error(e)),
                }
            }
        });
        Ok(Agent { tx, rx, stop, provider: provider.name.clone() })
    }

    pub fn send(&self, text: String, model: &str) {
        let _ = self.tx.send(Msg { text, model: model.to_owned() });
    }
}

/// Modelos que ofrece el proveedor con esa clave. Bloquea: llamar desde un hilo aparte.
pub fn list_models(p: &Provider, key: Option<String>) -> Result<Vec<String>, String> {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    let mut ids = rt.block_on(async {
        match backend(p, key)? {
            Backend::Anthropic(client, _) => {
                let page = client.models().list(anthropic::types::models::ModelListParams::new().limit(100)).await.map_err(|e| e.to_string())?;
                Ok::<_, String>(page.data.into_iter().map(|m| m.id).collect::<Vec<_>>())
            }
            Backend::OpenAi { http, base, key, .. } => {
                let mut req = http.get(format!("{base}/models"));
                if let Some(k) = key {
                    req = req.bearer_auth(k);
                }
                let v: Value = serde_json::from_str(&checked(req.send().await).await?).map_err(|e| e.to_string())?;
                Ok(model_ids(&v))
            }
        }
    })?;
    ids.sort();
    Ok(ids)
}

/// `data[].id` de la respuesta de /models; Gemini los da como "models/…" y así no se aceptan de vuelta.
fn model_ids(v: &Value) -> Vec<String> {
    let data = v["data"].as_array().map_or(&[][..], |a| a);
    data.iter()
        .filter_map(|m| m["id"].as_str())
        .map(|id| id.trim_start_matches("models/").to_owned())
        .filter(|id| is_chat_model(id))
        .collect()
}

/// Fuera los modelos que no sirven para chatear (embeddings, clasificadores, voz, imagen…).
// shortcut: por el nombre, porque /models no dice para qué es cada uno; si se cuela uno raro, falla al usarlo.
fn is_chat_model(id: &str) -> bool {
    const NOT_CHAT: &[&str] = &[
        "embed", "rerank", "retriev", "clip", "detector", "guard", "safety", "gliner", "moderation", "whisper", "tts", "dall-e",
        "image", "video", "calibration", "decider", "translate", "starcoder", "parse", "ocr",
    ];
    let id = id.to_lowercase();
    !NOT_CHAT.iter().any(|w| id.contains(w))
}

/// Cuerpo de la respuesta, o un error con el código y lo que diga el servidor (p. ej. «clave no válida»).
async fn checked(r: reqwest::Result<reqwest::Response>) -> Result<String, String> {
    let r = r.map_err(|e| format!("sin conexión: {e}"))?;
    let status = r.status();
    let body = r.text().await.map_err(|e| e.to_string())?;
    match status.as_u16() {
        _ if status.is_success() => Ok(body),
        401 | 403 => Err(format!("la API key no es válida o no tiene permiso ({status}). Revísala en Ajustes › Modelos y API keys.")),
        _ => Err(format!("{status}: {}", body.chars().take(300).collect::<String>())),
    }
}

async fn run_anthropic(
    client: &Client,
    model: &str,
    root: &Path,
    history: &mut Vec<BetaMessageParam>,
    stop: &AtomicBool,
    emit: &impl Fn(Event),
) -> Result<String, String> {
    let (mut input, mut output, mut cached) = (0, 0, 0);
    for _ in 0..MAX_TURNS {
        let mut params = MessageCreateParams::new(model.to_owned(), history.clone(), 64000)
            .system(system(root))
            .cache_control(BetaCacheControlEphemeral::new())
            .output_config(BetaOutputConfig::new().effort(BetaEffortLevel::Medium))
            .add_tool(BetaTool::for_type::<PathIn>("read_file").description(TOOLS[0].1))
            .add_tool(BetaTool::for_type::<PathIn>("list_dir").description(TOOLS[1].1))
            .add_tool(BetaTool::for_type::<SearchIn>("search").description(TOOLS[2].1))
            .add_tool(BetaTool::for_type::<WriteIn>("write_file").description(TOOLS[3].1))
            .add_tool(BetaTool::for_type::<RunIn>("run_command").description(TOOLS[4].1));
        // Si el modelo rechaza la petición, la API la repite con otro (no hay alternativa para Haiku).
        if !model.contains("haiku") {
            params = params.add_beta("server-side-fallback-2026-07-01").fallbacks(BetaFallbacksParam::Default);
        }
        let mut stream = client.beta().messages().create_stream(&params).accumulate().await.map_err(|e| e.to_string())?;
        while let Some(ev) = stream.try_next().await.map_err(|e| e.to_string())? {
            if stop.load(Ordering::Relaxed) {
                return Ok("parado".into());
            }
            if let Some(t) = ev.text_delta() {
                emit(Event::Text(t.to_owned()));
            }
        }
        let mut reply = stream.final_message().await.map_err(|e| e.to_string())?;
        input += reply.usage.input_tokens;
        output += reply.usage.output_tokens;
        cached += reply.usage.cache_read_input_tokens.unwrap_or(0);
        // Lo anterior a un bloque `fallback` es del modelo que rechazó: fuera.
        if let Some(i) = reply.content.iter().position(|b| b.kind() == "fallback") {
            reply.content.drain(..i);
        }
        reply.content.retain(|b| !matches!(b, BetaContentBlock::Text(t) if t.text.is_empty()));
        let stop_reason = reply.stop_reason.clone();
        match stop_reason {
            Some(BetaStopReason::ToolUse) => {
                let results: Vec<_> = reply
                    .tool_uses()
                    .map(|c| match tool(&c.name, c.input.clone(), root, emit) {
                        Ok(text) => c.result(text),
                        Err(e) => c.error_result(e),
                    })
                    .collect();
                history.push(reply.into());
                history.push(BetaMessageParam::user(results));
            }
            Some(BetaStopReason::PauseTurn) => history.push(reply.into()),
            Some(BetaStopReason::EndTurn) | Some(BetaStopReason::StopSequence) => {
                history.push(reply.into());
                return Ok(format!("{input} tokens de entrada ({cached} de caché), {output} de salida"));
            }
            Some(BetaStopReason::MaxTokens) => return Err("respuesta cortada por longitud".into()),
            Some(BetaStopReason::Refusal) => return Err(format!("el modelo no ha querido responder: {:?}", reply.stop_details)),
            other => return Err(format!("parada inesperada: {other:?}")),
        }
    }
    Err(format!("sin respuesta final tras {MAX_TURNS} pasos"))
}

const TOOLS: [(&str, &str); 5] = [
    ("read_file", "Lee un archivo de texto del proyecto"),
    ("list_dir", "Lista una carpeta del proyecto (\".\" es la raíz)"),
    ("search", "Busca un texto en los archivos del proyecto"),
    ("write_file", "Crea o reemplaza un archivo con el contenido completo"),
    ("run_command", "Ejecuta un comando de cmd en la carpeta del proyecto"),
];

/// Las herramientas en el formato de OpenAI. Sin `$schema` ni `title`: Gemini los rechaza.
fn openai_tools() -> Value {
    let schemas = [
        schemars::schema_for!(PathIn),
        schemars::schema_for!(PathIn),
        schemars::schema_for!(SearchIn),
        schemars::schema_for!(WriteIn),
        schemars::schema_for!(RunIn),
    ];
    let list: Vec<_> = TOOLS
        .iter()
        .zip(schemas)
        .map(|((name, desc), s)| {
            let mut p = serde_json::to_value(s).unwrap_or_default();
            if let Some(o) = p.as_object_mut() {
                o.remove("$schema");
                o.remove("title");
            }
            json!({"type": "function", "function": {"name": name, "description": desc, "parameters": p}})
        })
        .collect();
    Value::Array(list)
}

/// Respuesta que se va montando con los trozos del streaming.
#[derive(Default)]
struct Turn {
    text: String,
    /// (id, nombre, argumentos en JSON)
    calls: Vec<(String, String, String)>,
    usage: Option<(u64, u64)>,
}

impl Turn {
    /// Suma un evento `data:` del streaming y devuelve el texto nuevo, si lo hay.
    fn merge(&mut self, v: &Value) -> Option<String> {
        if let Some(u) = v.get("usage").filter(|u| u.is_object()) {
            self.usage = Some((u["prompt_tokens"].as_u64().unwrap_or(0), u["completion_tokens"].as_u64().unwrap_or(0)));
        }
        let delta = &v["choices"][0]["delta"];
        for c in delta["tool_calls"].as_array().into_iter().flatten() {
            let i = c["index"].as_u64().map_or(self.calls.len(), |i| i as usize);
            if self.calls.len() <= i {
                self.calls.resize(i + 1, Default::default());
            }
            let call = &mut self.calls[i];
            if let Some(id) = c["id"].as_str() {
                call.0 = id.to_owned();
            }
            if let Some(n) = c["function"]["name"].as_str() {
                call.1.push_str(n);
            }
            if let Some(a) = c["function"]["arguments"].as_str() {
                call.2.push_str(a);
            }
        }
        let t = delta["content"].as_str().filter(|t| !t.is_empty())?;
        self.text.push_str(t);
        Some(t.to_owned())
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_openai(
    http: &reqwest::Client,
    base: &str,
    key: Option<&str>,
    model: &str,
    root: &Path,
    history: &mut Vec<Value>,
    stop: &AtomicBool,
    emit: &impl Fn(Event),
) -> Result<String, String> {
    let (mut input, mut output) = (0, 0);
    let tools = openai_tools();
    for _ in 0..MAX_TURNS {
        let mut messages = vec![json!({"role": "system", "content": system(root)})];
        messages.extend(history.iter().cloned());
        let body = json!({"model": model, "messages": messages, "tools": tools, "stream": true, "stream_options": {"include_usage": true}});
        let mut req = http.post(format!("{base}/chat/completions")).header("content-type", "application/json").body(body.to_string());
        if let Some(k) = key {
            req = req.bearer_auth(k);
        }
        let mut resp = req.send().await.map_err(|e| format!("sin conexión: {e}"))?;
        if !resp.status().is_success() {
            return Err(checked(Ok(resp)).await.unwrap_err());
        }
        let mut turn = Turn::default();
        let mut buf = Vec::new();
        while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
            if stop.load(Ordering::Relaxed) {
                return Ok("parado".into());
            }
            buf.extend_from_slice(&chunk);
            // Solo líneas completas: un carácter UTF-8 puede llegar partido entre dos trozos.
            while let Some(i) = buf.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = buf.drain(..=i).collect();
                let line = String::from_utf8_lossy(&line);
                let Some(data) = line.trim().strip_prefix("data:") else { continue };
                if let Ok(v) = serde_json::from_str::<Value>(data.trim()) {
                    if let Some(t) = turn.merge(&v) {
                        emit(Event::Text(t));
                    }
                }
            }
        }
        if let Some((i, o)) = turn.usage {
            (input, output) = (input + i, output + o);
        }
        let mut msg = json!({"role": "assistant", "content": turn.text});
        if turn.calls.is_empty() {
            history.push(msg);
            return Ok(format!("{input} tokens de entrada, {output} de salida"));
        }
        let calls: Vec<_> = turn
            .calls
            .iter()
            .map(|(id, name, args)| json!({"id": id, "type": "function", "function": {"name": name, "arguments": args}}))
            .collect();
        msg["tool_calls"] = Value::Array(calls);
        history.push(msg);
        for (id, name, args) in turn.calls {
            let input = serde_json::from_str(if args.trim().is_empty() { "{}" } else { &args }).unwrap_or(Value::Null);
            let content = tool(&name, input, root, emit).unwrap_or_else(|e| format!("Error: {e}"));
            history.push(json!({"role": "tool", "tool_call_id": id, "content": content}));
        }
    }
    Err(format!("sin respuesta final tras {MAX_TURNS} pasos"))
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
struct PathIn {
    /// Ruta relativa a la carpeta del proyecto
    path: String,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
struct SearchIn {
    /// Texto a buscar, sin distinguir mayúsculas
    text: String,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
struct WriteIn {
    /// Ruta relativa a la carpeta del proyecto
    path: String,
    /// Contenido completo nuevo del archivo
    content: String,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
struct RunIn {
    /// Comando de cmd de Windows
    command: String,
}

fn ask(emit: &impl Fn(Event), what: String) -> bool {
    let (reply, answer) = channel();
    emit(Event::Ask { what, reply });
    answer.recv().unwrap_or(false)
}

fn parse<T: serde::de::DeserializeOwned>(v: Value) -> Result<T, String> {
    serde_json::from_value(v).map_err(|e| format!("argumentos no válidos: {e}"))
}

/// Ejecuta una herramienta pedida por el modelo, sea cual sea el proveedor.
fn tool(name: &str, input: Value, root: &Path, emit: &impl Fn(Event)) -> Result<String, String> {
    match name {
        "read_file" | "list_dir" => {
            let i: PathIn = parse(input)?;
            let p = inside(root, &i.path).ok_or("ruta fuera del proyecto")?;
            emit(Event::Note(format!("Leyendo {}", i.path)));
            if name == "read_file" { read(&p) } else { list(&p) }
        }
        "search" => {
            let i: SearchIn = parse(input)?;
            emit(Event::Note(format!("Buscando «{}»", i.text)));
            let mut hits = Vec::new();
            search(root, root, &i.text.to_lowercase(), &mut hits);
            Ok(if hits.is_empty() { "sin resultados".into() } else { hits.join("\n") })
        }
        "write_file" => {
            let i: WriteIn = parse(input)?;
            let p = inside(root, &i.path).ok_or("ruta fuera del proyecto")?;
            let old = std::fs::read_to_string(&p).ok();
            let what = match &old {
                Some(o) => format!("Reemplazar {} ({} → {} líneas)", i.path, o.lines().count(), i.content.lines().count()),
                None => format!("Crear {} ({} líneas)", i.path, i.content.lines().count()),
            };
            if !ask(emit, format!("{what}\n\n{}", preview(&i.content))) {
                return Err("el usuario lo ha rechazado".into());
            }
            if let Some(dir) = p.parent() {
                std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            }
            std::fs::write(&p, &i.content).map_err(|e| e.to_string())?;
            emit(Event::Wrote(p));
            Ok("escrito".into())
        }
        "run_command" => {
            let i: RunIn = parse(input)?;
            if !ask(emit, format!("Ejecutar en la carpeta del proyecto:\n\n{}", i.command)) {
                return Err("el usuario lo ha rechazado".into());
            }
            emit(Event::Note(format!("Ejecutando {}", i.command)));
            run_command(root, &i.command)
        }
        name => Err(format!("herramienta desconocida: {name}")),
    }
}

/// Ruta dentro del proyecto; `None` si intenta salir de él (`..` o absoluta de otro sitio).
fn inside(root: &Path, rel: &str) -> Option<PathBuf> {
    let rel = Path::new(rel);
    if rel.components().any(|c| matches!(c, Component::ParentDir)) {
        return None;
    }
    let p = root.join(rel);
    p.starts_with(root).then_some(p)
}

fn cut(mut s: String) -> String {
    if s.len() > MAX_CHARS {
        let end = (0..=MAX_CHARS).rev().find(|&i| s.is_char_boundary(i)).unwrap_or(0);
        s.truncate(end);
        s.push_str("\n[…recortado]");
    }
    s
}

fn read(p: &Path) -> Result<String, String> {
    std::fs::read_to_string(p).map(cut).map_err(|e| e.to_string())
}

fn list(p: &Path) -> Result<String, String> {
    let mut v: Vec<_> = std::fs::read_dir(p)
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            if e.path().is_dir() { format!("{n}/") } else { n }
        })
        .collect();
    v.sort();
    Ok(v.join("\n"))
}

const SKIP: &[&str] = &[".git", "target", "build", "node_modules", ".dart_tool", ".gradle", ".idea"];

fn search(root: &Path, dir: &Path, needle: &str, hits: &mut Vec<String>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if hits.len() >= 100 {
            return;
        }
        let p = e.path();
        if p.is_dir() {
            if !SKIP.iter().any(|s| e.file_name() == *s) {
                search(root, &p, needle, hits);
            }
        } else if e.metadata().is_ok_and(|m| m.len() < 1_000_000) {
            let Ok(text) = std::fs::read_to_string(&p) else { continue };
            let rel = p.strip_prefix(root).unwrap_or(&p).display().to_string();
            for (n, line) in text.lines().enumerate().filter(|(_, l)| l.to_lowercase().contains(needle)).take(10) {
                hits.push(format!("{rel}:{}: {}", n + 1, line.trim()));
            }
        }
    }
}

fn preview(content: &str) -> String {
    let mut p: String = content.lines().take(40).collect::<Vec<_>>().join("\n");
    if content.lines().count() > 40 {
        p.push_str("\n…");
    }
    p
}

// shortcut: sin límite de tiempo; un comando que no acaba deja al agente esperando (el botón Parar no lo mata).
fn run_command(root: &Path, cmd: &str) -> Result<String, String> {
    let mut c = Command::new("cmd");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.args(["/D", "/C"]).raw_arg(format!("chcp 65001 >nul & {cmd}")).creation_flags(0x0800_0000);
    }
    let out = c.current_dir(root).stdin(std::process::Stdio::null()).output().map_err(|e| e.to_string())?;
    let text = format!(
        "código {}\n{}{}",
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(cut(text))
}

/// API keys en el Administrador de credenciales de Windows, una por proveedor: nunca en un archivo ni en los logs.
#[cfg(windows)]
pub mod key {
    use windows_sys::Win32::Security::Credentials::*;

    fn target(provider: &str) -> Vec<u16> {
        format!("forja/key/{provider}").encode_utf16().chain([0]).collect()
    }

    pub fn load(provider: &str) -> Option<String> {
        let mut cred: *mut CREDENTIALW = std::ptr::null_mut();
        // SAFETY: CredReadW rellena `cred`, que se libera con CredFree tras copiar el contenido.
        unsafe {
            if CredReadW(target(provider).as_ptr(), CRED_TYPE_GENERIC, 0, &mut cred) == 0 {
                return None;
            }
            let c = &*cred;
            let bytes = std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize).to_vec();
            CredFree(cred.cast());
            String::from_utf8(bytes).ok()
        }
    }

    pub fn save(provider: &str, key: &str) -> bool {
        let mut target = target(provider);
        let mut user: Vec<u16> = "forja".encode_utf16().chain([0]).collect();
        let mut blob = key.as_bytes().to_vec();
        // SAFETY: todos los punteros apuntan a buffers locales vivos durante la llamada.
        unsafe {
            let mut c: CREDENTIALW = std::mem::zeroed();
            c.Type = CRED_TYPE_GENERIC;
            c.TargetName = target.as_mut_ptr();
            c.UserName = user.as_mut_ptr();
            c.CredentialBlobSize = blob.len() as u32;
            c.CredentialBlob = blob.as_mut_ptr();
            c.Persist = CRED_PERSIST_LOCAL_MACHINE;
            CredWriteW(&c, 0) != 0
        }
    }

    pub fn delete(provider: &str) {
        // SAFETY: cadena terminada en cero válida durante la llamada.
        unsafe {
            CredDeleteW(target(provider).as_ptr(), CRED_TYPE_GENERIC, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_stay_inside_the_project() {
        let root = Path::new(r"C:\proyecto");
        assert_eq!(inside(root, "lib/main.dart"), Some(root.join("lib/main.dart")));
        assert_eq!(inside(root, "../secreto.txt"), None);
        assert_eq!(inside(root, r"C:\Windows\system.ini"), None);
    }

    #[test]
    fn cuts_long_text_on_char_boundary() {
        let s = cut("ñ".repeat(MAX_CHARS));
        assert!(s.ends_with("[…recortado]") && s.len() < MAX_CHARS + 20);
    }

    #[test]
    fn merges_streamed_tool_calls_and_text() {
        let mut t = Turn::default();
        let ev = |s: &str| serde_json::from_str::<Value>(s).unwrap();
        assert_eq!(t.merge(&ev(r#"{"choices":[{"delta":{"content":"Ho"}}]}"#)).as_deref(), Some("Ho"));
        t.merge(&ev(r#"{"choices":[{"delta":{"content":"la"}}]}"#));
        t.merge(&ev(r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c1","function":{"name":"read_file","arguments":"{\"pa"}}]}}]}"#));
        t.merge(&ev(r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"th\":\"a.rs\"}"}}]}}]}"#));
        t.merge(&ev(r#"{"choices":[],"usage":{"prompt_tokens":10,"completion_tokens":3}}"#));
        assert_eq!(t.text, "Hola");
        assert_eq!(t.calls, [("c1".into(), "read_file".into(), r#"{"path":"a.rs"}"#.into())]);
        assert_eq!(t.usage, Some((10, 3)));
    }

    #[test]
    fn tool_schemas_have_no_schema_keys() {
        let t = openai_tools();
        assert_eq!(t.as_array().unwrap().len(), 5);
        let p = &t[3]["function"]["parameters"];
        assert!(p.get("$schema").is_none() && p.get("title").is_none());
        assert!(p["properties"]["content"].is_object());
        let ids = model_ids(&serde_json::json!({"data": [{"id": "models/gemini-x"}, {"id": "gpt-y"}, {"id": "nvidia/nv-embedqa-mistral-7b-v2"}, {"id": "nvidia/nemotron-3.5-embed-1b"}, {"id": "qwen/qwen4-35b-a3b"}]}));
        assert_eq!(ids, ["gemini-x", "gpt-y", "qwen/qwen4-35b-a3b"]);
    }

    /// Prueba de verdad con un proveedor de los ajustes y su clave guardada (gasta tokens):
    /// FORJA_PROVIDER="NVIDIA NIM" FORJA_MODEL=… cargo test -p forja-agent real_provider -- --ignored --nocapture
    #[test]
    #[ignore]
    fn real_provider() {
        let s = forja_config::Settings::load();
        let name = std::env::var("FORJA_PROVIDER").unwrap();
        let p = s.providers.iter().find(|p| p.name == name).expect("proveedor en ajustes.json").clone();
        let dir = std::env::temp_dir().join("forja_test_real");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("dato.txt"), "La clave secreta del test es: albaricoque\n").unwrap();
        let agent = Agent::start(&p, key::load(&name), dir, Arc::new(|| {})).unwrap();
        agent.send("Lee el archivo dato.txt con tus herramientas y dime solo la palabra que hay tras los dos puntos.".into(), &std::env::var("FORJA_MODEL").unwrap());
        let (mut text, mut used_tool) = (String::new(), false);
        loop {
            match agent.rx.recv_timeout(std::time::Duration::from_secs(180)).expect("sin respuesta en 3 minutos") {
                Event::Text(t) => text.push_str(&t),
                Event::Note(n) => {
                    println!("nota: {n}");
                    used_tool = true;
                }
                Event::Done(u) => {
                    println!("respuesta: {text}\nuso: {u}");
                    break;
                }
                Event::Error(e) => panic!("error: {e}"),
                Event::Ask { reply, .. } => _ = reply.send(false),
                Event::Wrote(_) => {}
            }
        }
        assert!(used_tool, "no usó la herramienta");
        assert!(text.to_lowercase().contains("albaricoque"), "{text}");
    }

    #[cfg(windows)]
    #[test]
    fn key_roundtrip() {
        let p = "prueba-forja-tests";
        assert!(key::save(p, "sk-prueba-ñ"));
        assert_eq!(key::load(p).as_deref(), Some("sk-prueba-ñ"));
        key::delete(p);
        assert_eq!(key::load(p), None);
    }
}

