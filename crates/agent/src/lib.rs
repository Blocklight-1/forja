//! Chat de programación con el proveedor y el modelo que elija el usuario, con sus propias API keys.
//! Anthropic va con su SDK oficial; el resto (OpenAI, Gemini, Mistral, Ollama, NVIDIA, OpenRouter…) por su
//! API compatible con la de OpenAI. Un hilo con su propio runtime de tokio hace las peticiones en streaming
//! y el bucle de herramientas; la interfaz solo lee eventos.
//! Lo que puede hacer sin preguntar depende del modo de permisos, que se cambia en cualquier momento.

use anthropic::{Client, types::beta::messages::*};
pub use forja_config::{Effort, Kind, Permission, Provider};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    path::{Component, Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
};

const MAX_TURNS: usize = 40;
/// Lo que se devuelve como mucho de un archivo o un comando, para no gastar tokens de más.
const MAX_CHARS: usize = 60_000;

pub type Wake = Arc<dyn Fn() + Send + Sync>;

pub enum Event {
    /// Trozo de respuesta según llega.
    Text(String),
    /// Qué está haciendo (leer, buscar…), para que se vea.
    Note(String),
    /// Pide permiso; `diff` son los cambios de un archivo en formato unificado. Contestar por `reply`.
    Ask { what: String, diff: Option<String>, reply: Sender<bool> },
    /// Va a escribir este archivo; esto es lo que tenía antes (`None` = no existía). Para «Deshacer».
    Before(PathBuf, Option<String>),
    /// Ha escrito este archivo: recargarlo si está abierto.
    Wrote(PathBuf),
    /// Ejecutar un comando en el terminal de Forja y devolver su salida por `reply` al acabar.
    Run { command: String, reply: Sender<String> },
    /// Tokens que ocupa ya la conversación (lo último que se envió más la respuesta).
    Context(u64),
    /// El modelo está razonando antes de responder (caracteres de razonamiento hasta ahora).
    Thinking(usize),
    /// Turno terminado, con el gasto de tokens.
    Done(String),
    Error(String),
}

struct Msg {
    text: String,
    model: String,
    effort: Effort,
    /// Resumir la conversación y seguir solo con el resumen, para liberar contexto.
    compact: bool,
}

pub struct Agent {
    tx: Sender<Msg>,
    pub rx: Receiver<Event>,
    pub stop: Arc<AtomicBool>,
    /// Modo de permisos; se puede cambiar mientras trabaja.
    mode: Arc<AtomicU8>,
    /// Proveedor con el que se empezó la conversación: cambiar de proveedor empieza otra.
    pub provider: String,
}

/// Bit del modo restringido dentro de `mode`: la carpeta aún no es de confianza.
const LOCKED: u8 = 0x80;

fn mode_of(m: &AtomicU8) -> Permission {
    match m.load(Ordering::Relaxed) & !LOCKED {
        1 => Permission::AcceptEdits,
        2 => Permission::Auto,
        3 => Permission::Plan,
        _ => Permission::Ask,
    }
}

/// Conexión con un proveedor. La conversación se guarda en el formato de cada API.
enum Backend {
    Anthropic(Client, Vec<BetaMessageParam>),
    OpenAi {
        http: reqwest::Client,
        base: String,
        key: Option<String>,
        history: Vec<Value>,
        /// Modelos que han rechazado el parámetro de esfuerzo: ya no se les manda.
        no_effort: HashSet<String>,
    },
}

fn backend(p: &Provider, key: Option<String>) -> Result<Backend, String> {
    Ok(match p.kind {
        Kind::Anthropic => Backend::Anthropic(Client::new(key.ok_or("falta la API key")?).map_err(|e| e.to_string())?, Vec::new()),
        Kind::OpenAi => Backend::OpenAi {
            http: reqwest::Client::new(),
            base: p.base_url.trim_end_matches('/').to_owned(),
            key,
            history: Vec::new(),
            no_effort: HashSet::new(),
        },
    })
}

fn system(root: &Path, mode: Permission) -> String {
    let base = format!(
        "Eres un asistente de programación dentro del editor Forja, en Windows. Carpeta del proyecto: {}. \
         Responde en el idioma del usuario, breve y al grano. Lee el código con las herramientas antes de opinar \
         sobre él. Para cambiar un archivo que ya existe usa edit_file con un fragmento exacto y único; \
         write_file solo para archivos nuevos o reescrituras completas. Los comandos se ejecutan en cmd de Windows \
         en el terminal de Forja, a la vista del usuario.",
        root.display()
    );
    if mode == Permission::Plan {
        base + " MODO PLANIFICACIÓN: no puedes cambiar archivos ni ejecutar comandos. Investiga lo necesario y \
                termina con un plan numerado, concreto (archivos y cambios), para que el usuario lo apruebe."
    } else {
        base
    }
}

impl Agent {
    /// `past`: conversación guardada que se retoma, como (es del usuario, texto).
    // shortcut: de una conversación guardada se retoma solo el texto, no las llamadas a herramientas ni sus resultados.
    pub fn start(provider: &Provider, key: Option<String>, root: PathBuf, permission: Permission, past: Vec<(bool, String)>, wake: Wake) -> Result<Agent, String> {
        let mut backend = backend(provider, key)?;
        for (user, text) in past.into_iter().filter(|p| !p.1.trim().is_empty()) {
            match &mut backend {
                Backend::Anthropic(_, h) => h.push(if user { BetaMessageParam::user(text) } else { BetaMessageParam::assistant(text) }),
                Backend::OpenAi { history, .. } => history.push(json!({"role": if user { "user" } else { "assistant" }, "content": text})),
            }
        }
        let (tx, cmds) = channel::<Msg>();
        let (events, rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let st = stop.clone();
        let mode = Arc::new(AtomicU8::new(0));
        let md = mode.clone();
        std::thread::spawn(move || {
            let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
            let emit = |e: Event| {
                let _ = events.send(e);
                wake();
            };
            while let Ok(m) = cmds.recv() {
                st.store(false, Ordering::Relaxed);
                let ctx = Ctx { root: &root, stop: &st, mode: &md, emit: &emit };
                let out = match &mut backend {
                    Backend::Anthropic(client, history) => rt.block_on(run_anthropic(client, &m, history, &ctx)),
                    Backend::OpenAi { http, base, key, history, no_effort } => {
                        let api = OpenAi { http, base, key: key.as_deref() };
                        rt.block_on(run_openai(&api, &m, history, no_effort, &ctx))
                    }
                };
                match out {
                    Ok(usage) => emit(Event::Done(usage)),
                    Err(e) => emit(Event::Error(e)),
                }
            }
        });
        let agent = Agent { tx, rx, stop, mode, provider: provider.name.clone() };
        agent.set_permission(permission);
        Ok(agent)
    }

    pub fn set_permission(&self, p: Permission) {
        let v = match p {
            Permission::Ask => 0,
            Permission::AcceptEdits => 1,
            Permission::Auto => 2,
            Permission::Plan => 3,
        };
        let locked = self.mode.load(Ordering::Relaxed) & LOCKED;
        self.mode.store(v | locked, Ordering::Relaxed);
    }

    /// Modo restringido: sin escribir archivos ni ejecutar comandos, sea cual sea el modo de permisos.
    pub fn set_locked(&self, locked: bool) {
        if locked { self.mode.fetch_or(LOCKED, Ordering::Relaxed) } else { self.mode.fetch_and(!LOCKED, Ordering::Relaxed) };
    }

    pub fn send(&self, text: String, model: &str, effort: Effort) {
        let _ = self.tx.send(Msg { text, model: model.to_owned(), effort, compact: false });
    }

    /// Pide al modelo un resumen de la conversación y sigue solo con él.
    pub fn compact(&self, model: &str) {
        let _ = self.tx.send(Msg { text: String::new(), model: model.to_owned(), effort: Effort::Low, compact: true });
    }
}

/// Modelos que ofrece el proveedor con esa clave. Bloquea: llamar desde un hilo aparte.
pub fn list_models(p: &Provider, key: Option<String>) -> Result<Vec<(String, Option<u64>)>, String> {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    let mut ids = rt.block_on(async {
        match backend(p, key)? {
            Backend::Anthropic(client, _) => {
                let page = client.models().list(anthropic::types::models::ModelListParams::new().limit(100)).await.map_err(|e| e.to_string())?;
                Ok::<_, String>(page.data.into_iter().map(|m| (m.id, m.max_input_tokens.map(|t| t as u64))).collect::<Vec<_>>())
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

/// `data[].id` de la respuesta de /models (Gemini los da como "models/…" y así no se aceptan de vuelta) y el
/// tamaño de contexto si lo dice (cada proveedor lo llama de una forma).
fn model_ids(v: &Value) -> Vec<(String, Option<u64>)> {
    let data = v["data"].as_array().map_or(&[][..], |a| a);
    let ctx = |m: &Value| ["context_length", "context_window", "max_context_length", "max_model_len", "max_input_tokens"].iter().find_map(|k| m[*k].as_u64());
    data.iter()
        .filter_map(|m| Some((m["id"].as_str()?.trim_start_matches("models/").to_owned(), ctx(m))))
        .filter(|(id, _)| is_chat_model(id))
        .collect()
}

/// Fuera los modelos que no sirven para chatear (embeddings, clasificadores, voz, imagen…).
// shortcut: por el nombre, porque /models no dice para qué es cada uno; si se cuela uno raro, falla al usarlo.
pub fn is_chat_model(id: &str) -> bool {
    const NOT_CHAT: &[&str] = &[
        "embed", "rerank", "retriev", "clip", "detector", "guard", "safety", "gliner", "moderation", "whisper", "tts", "dall-e",
        "image", "video", "calibration", "decider", "decision", "translate", "starcoder", "parse", "ocr",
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


/// Lo que necesitan el bucle y las herramientas.
struct Ctx<'a, E: Fn(Event)> {
    root: &'a Path,
    stop: &'a AtomicBool,
    mode: &'a AtomicU8,
    emit: &'a E,
}

struct OpenAi<'a> {
    http: &'a reqwest::Client,
    base: &'a str,
    key: Option<&'a str>,
}

const COMPACT: &str = "Resume esta conversación para poder seguirla sin el historial: objetivo, decisiones, \
    archivos tocados y qué falta. Solo el resumen, sin herramientas.";

fn summary_msg(s: &str) -> String {
    format!("Resumen de la conversación hasta ahora (el historial se ha recortado para liberar contexto):\n\n{s}")
}

/// Espera un futuro, pero devuelve `None` en cuanto se pulse «Parar» (se mira cada 200 ms).
async fn stoppable<F: std::future::IntoFuture>(f: F, stop: &AtomicBool) -> Option<F::Output> {
    let mut f = std::pin::pin!(f.into_future());
    loop {
        if let Ok(v) = tokio::time::timeout(std::time::Duration::from_millis(200), &mut f).await {
            return Some(v);
        }
        if stop.load(Ordering::Relaxed) {
            return None;
        }
    }
}

fn read_only(mode: Permission) -> bool {
    mode == Permission::Plan
}

async fn run_anthropic<E: Fn(Event)>(client: &Client, m: &Msg, history: &mut Vec<BetaMessageParam>, ctx: &Ctx<'_, E>) -> Result<String, String> {
    history.push(BetaMessageParam::user(if m.compact { COMPACT.to_owned() } else { m.text.clone() }));
    let effort = match m.effort {
        Effort::Low => BetaEffortLevel::Low,
        Effort::Medium => BetaEffortLevel::Medium,
        Effort::High => BetaEffortLevel::High,
        Effort::Max => BetaEffortLevel::Max,
    };
    let (mut input, mut output, mut cached) = (0, 0, 0);
    for _ in 0..MAX_TURNS {
        let mode = mode_of(ctx.mode);
        let mut params = MessageCreateParams::new(m.model.clone(), history.clone(), 64000)
            .system(system(ctx.root, mode))
            .cache_control(BetaCacheControlEphemeral::new())
            .output_config(BetaOutputConfig::new().effort(effort.clone()));
        if !m.compact {
            params = params
                .add_tool(BetaTool::for_type::<PathIn>("read_file").description(TOOLS[0].1))
                .add_tool(BetaTool::for_type::<PathIn>("list_dir").description(TOOLS[1].1))
                .add_tool(BetaTool::for_type::<SearchIn>("search").description(TOOLS[2].1));
            if !read_only(mode) {
                params = params
                    .add_tool(BetaTool::for_type::<EditIn>("edit_file").description(TOOLS[3].1))
                    .add_tool(BetaTool::for_type::<WriteIn>("write_file").description(TOOLS[4].1))
                    .add_tool(BetaTool::for_type::<RunIn>("run_command").description(TOOLS[5].1));
            }
        }
        // Si el modelo rechaza la petición, la API la repite con otro (no hay alternativa para Haiku).
        if !m.model.contains("haiku") {
            params = params.add_beta("server-side-fallback-2026-07-01").fallbacks(BetaFallbacksParam::Default);
        }
        let Some(stream) = stoppable(client.beta().messages().create_stream(&params).accumulate(), ctx.stop).await else {
            return Ok("parado".into());
        };
        let mut stream = stream.map_err(|e| e.to_string())?;
        loop {
            let Some(ev) = stoppable(stream.try_next(), ctx.stop).await else { return Ok("parado".into()) };
            let Some(ev) = ev.map_err(|e| e.to_string())? else { break };
            if let Some(t) = ev.text_delta().filter(|_| !m.compact) {
                (ctx.emit)(Event::Text(t.to_owned()));
            }
        }
        let mut reply = stream.final_message().await.map_err(|e| e.to_string())?;
        let u = &reply.usage;
        let (read, made) = (u.cache_read_input_tokens.unwrap_or(0), u.cache_creation_input_tokens.unwrap_or(0));
        input += u.input_tokens;
        output += u.output_tokens;
        cached += read;
        (ctx.emit)(Event::Context((u.input_tokens + read + made + u.output_tokens).max(0) as u64));
        // Lo anterior a un bloque `fallback` es del modelo que rechazó: fuera.
        if let Some(i) = reply.content.iter().position(|b| b.kind() == "fallback") {
            reply.content.drain(..i);
        }
        reply.content.retain(|b| !matches!(b, BetaContentBlock::Text(t) if t.text.is_empty()));
        if m.compact {
            let text: String = reply.content.iter().filter_map(|b| if let BetaContentBlock::Text(t) = b { Some(t.text.as_str()) } else { None }).collect();
            *history = vec![BetaMessageParam::user(summary_msg(&text))];
            (ctx.emit)(Event::Note("Conversación resumida: se sigue con el resumen.".into()));
            return Ok(format!("resumen: {output} tokens"));
        }
        let stop_reason = reply.stop_reason.clone();
        match stop_reason {
            Some(BetaStopReason::ToolUse) => {
                let results: Vec<_> = reply
                    .tool_uses()
                    .map(|c| match tool(&c.name, c.input.clone(), ctx) {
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

const TOOLS: [(&str, &str); 6] = [
    ("read_file", "Lee un archivo de texto del proyecto"),
    ("list_dir", "Lista una carpeta del proyecto (\".\" es la raíz)"),
    ("search", "Busca un texto en los archivos del proyecto"),
    ("edit_file", "Cambia un fragmento de un archivo: old_text tiene que aparecer exactamente una vez"),
    ("write_file", "Crea un archivo o lo reemplaza entero"),
    ("run_command", "Ejecuta un comando de cmd en la carpeta del proyecto, en el terminal de Forja"),
];

/// Las herramientas en el formato de OpenAI. Sin `$schema` ni `title`: Gemini los rechaza.
fn openai_tools(read_only: bool) -> Value {
    let schemas = [
        schemars::schema_for!(PathIn),
        schemars::schema_for!(PathIn),
        schemars::schema_for!(SearchIn),
        schemars::schema_for!(EditIn),
        schemars::schema_for!(WriteIn),
        schemars::schema_for!(RunIn),
    ];
    let n = if read_only { 3 } else { TOOLS.len() };
    let list: Vec<_> = TOOLS
        .iter()
        .zip(schemas)
        .take(n)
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
    /// Caracteres de razonamiento recibidos (no se guardan, solo para enseñar que piensa).
    thinking: usize,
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
        // Los modelos que razonan mandan antes `reasoning_content` (o `reasoning`).
        let r = delta["reasoning_content"].as_str().or(delta["reasoning"].as_str()).unwrap_or("");
        self.thinking += r.chars().count();
        let t = delta["content"].as_str().filter(|t| !t.is_empty())?;
        self.text.push_str(t);
        Some(t.to_owned())
    }
}


/// Una petición en streaming a /chat/completions; el texto se va mandando a la interfaz si `show`.
async fn call<E: Fn(Event)>(api: &OpenAi<'_>, body: &Value, show: bool, ctx: &Ctx<'_, E>) -> Result<Option<Turn>, String> {
    let mut req = api.http.post(format!("{}/chat/completions", api.base)).header("content-type", "application/json").body(body.to_string());
    if let Some(k) = api.key {
        req = req.bearer_auth(k);
    }
    let Some(resp) = stoppable(req.send(), ctx.stop).await else { return Ok(None) };
    let mut resp = resp.map_err(|e| format!("sin conexión: {e}"))?;
    if !resp.status().is_success() {
        return Err(checked(Ok(resp)).await.unwrap_err());
    }
    let mut turn = Turn::default();
    let mut buf = Vec::new();
    let mut thought = 0;
    loop {
        // «Parar» corta enseguida aunque el modelo tarde en mandar algo.
        let Some(chunk) = stoppable(resp.chunk(), ctx.stop).await else { return Ok(None) };
        let Some(chunk) = chunk.map_err(|e| e.to_string())? else { break };
        buf.extend_from_slice(&chunk);
        // Solo líneas completas: un carácter UTF-8 puede llegar partido entre dos trozos.
        while let Some(i) = buf.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = buf.drain(..=i).collect();
            let line = String::from_utf8_lossy(&line);
            let Some(data) = line.trim().strip_prefix("data:") else { continue };
            if let Ok(v) = serde_json::from_str::<Value>(data.trim()) {
                if let Some(t) = turn.merge(&v).filter(|_| show) {
                    (ctx.emit)(Event::Text(t));
                }
                if turn.thinking > thought + 200 && turn.text.is_empty() {
                    thought = turn.thinking;
                    (ctx.emit)(Event::Thinking(thought));
                }
            }
        }
    }
    Ok(Some(turn))
}

async fn run_openai<E: Fn(Event)>(api: &OpenAi<'_>, m: &Msg, history: &mut Vec<Value>, no_effort: &mut HashSet<String>, ctx: &Ctx<'_, E>) -> Result<String, String> {
    history.push(json!({"role": "user", "content": if m.compact { COMPACT } else { m.text.as_str() }}));
    let effort = match m.effort {
        Effort::Low => "low",
        Effort::Medium => "medium",
        Effort::High | Effort::Max => "high",
    };
    let (mut input, mut output) = (0, 0);
    for _ in 0..MAX_TURNS {
        let mode = mode_of(ctx.mode);
        let mut messages = vec![json!({"role": "system", "content": system(ctx.root, mode)})];
        messages.extend(history.iter().cloned());
        let mut body = json!({"model": m.model, "messages": messages, "stream": true, "stream_options": {"include_usage": true}});
        if !m.compact {
            body["tools"] = openai_tools(read_only(mode));
        }
        let with_effort = !no_effort.contains(&m.model);
        if with_effort {
            body["reasoning_effort"] = json!(effort);
        }
        let turn = match call(api, &body, !m.compact, ctx).await {
            // Muchos modelos no aceptan el esfuerzo: se repite sin él y no se les vuelve a mandar.
            Err(e) if with_effort && (e.starts_with("400") || e.starts_with("422")) => {
                no_effort.insert(m.model.clone());
                (ctx.emit)(Event::Note("Este modelo no admite ajustar el esfuerzo: sigue sin ese ajuste.".into()));
                body.as_object_mut().unwrap().remove("reasoning_effort");
                call(api, &body, !m.compact, ctx).await?
            }
            r => r?,
        };
        let Some(turn) = turn else { return Ok("parado".into()) };
        // Si el proveedor no dice el gasto, se estima (unos 4 caracteres por token).
        let (i, o) = turn.usage.unwrap_or(((body["messages"].to_string().len() / 4) as u64, (turn.text.len() / 4) as u64));
        (input, output) = (input + i, output + o);
        (ctx.emit)(Event::Context(i + o));
        if m.compact {
            *history = vec![json!({"role": "user", "content": summary_msg(&turn.text)})];
            (ctx.emit)(Event::Note("Conversación resumida: se sigue con el resumen.".into()));
            return Ok(format!("resumen: {o} tokens"));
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
            let content = tool(&name, input, ctx).unwrap_or_else(|e| format!("Error: {e}"));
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
struct EditIn {
    /// Ruta relativa a la carpeta del proyecto
    path: String,
    /// Fragmento exacto que hay ahora en el archivo (con su sangría); tiene que aparecer una sola vez
    old_text: String,
    /// Texto que lo sustituye
    new_text: String,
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

fn ask<E: Fn(Event)>(ctx: &Ctx<'_, E>, what: String, diff: Option<String>) -> bool {
    let (reply, answer) = channel();
    (ctx.emit)(Event::Ask { what, diff, reply });
    answer.recv().unwrap_or(false)
}

fn parse<T: serde::de::DeserializeOwned>(v: Value) -> Result<T, String> {
    serde_json::from_value(v).map_err(|e| format!("argumentos no válidos: {e}"))
}

/// Cambia `old` por `new` en `text` si aparece exactamente una vez.
fn replace_once(text: &str, old: &str, new: &str) -> Result<String, String> {
    match text.matches(old).count() {
        1 => Ok(text.replacen(old, new, 1)),
        0 => Err("old_text no está en el archivo: léelo y copia el fragmento exacto, con su sangría".into()),
        n => Err(format!("old_text aparece {n} veces: añade líneas de alrededor para que sea único")),
    }
}

/// Diferencias en formato unificado, recortadas para que quepan en la ventana de permiso.
pub fn diff(path: &str, old: &str, new: &str) -> String {
    let d = similar::TextDiff::from_lines(old, new);
    let text = d.unified_diff().context_radius(3).header(path, path).to_string();
    let mut lines: Vec<&str> = text.lines().take(400).collect();
    if text.lines().count() > 400 {
        lines.push("…");
    }
    lines.join("\n")
}

/// Escribe un cambio del agente: pide permiso si el modo lo exige y avisa a la interfaz antes y después.
fn write_change<E: Fn(Event)>(ctx: &Ctx<'_, E>, rel: &str, p: &Path, old: Option<String>, new: &str) -> Result<String, String> {
    let what = match &old {
        Some(_) => format!("Cambiar {rel}"),
        None => format!("Crear {rel} ({} líneas)", new.lines().count()),
    };
    let d = diff(rel, old.as_deref().unwrap_or(""), new);
    if mode_of(ctx.mode) == Permission::Ask && !ask(ctx, what, Some(d)) {
        return Err("el usuario lo ha rechazado".into());
    }
    (ctx.emit)(Event::Before(p.to_path_buf(), old));
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(p, new).map_err(|e| e.to_string())?;
    (ctx.emit)(Event::Wrote(p.to_path_buf()));
    Ok("hecho".into())
}

/// Ejecuta una herramienta pedida por el modelo, sea cual sea el proveedor.
fn tool<E: Fn(Event)>(name: &str, input: Value, ctx: &Ctx<'_, E>) -> Result<String, String> {
    let mode = mode_of(ctx.mode);
    let root = ctx.root;
    if ctx.mode.load(Ordering::Relaxed) & LOCKED != 0 && !matches!(name, "read_file" | "list_dir" | "search") {
        return Err("modo restringido: el usuario aún no confía en esta carpeta, así que no se puede escribir ni ejecutar nada. Díselo si lo necesitas".into());
    }
    if read_only(mode) && !matches!(name, "read_file" | "list_dir" | "search") {
        return Err("modo planificación: solo se puede leer. Propón el cambio en el plan".into());
    }
    match name {
        "read_file" | "list_dir" => {
            let i: PathIn = parse(input)?;
            let p = inside(root, &i.path).ok_or("ruta fuera del proyecto")?;
            (ctx.emit)(Event::Note(format!("Leyendo {}", i.path)));
            if name == "read_file" { read(&p) } else { list(&p) }
        }
        "search" => {
            let i: SearchIn = parse(input)?;
            (ctx.emit)(Event::Note(format!("Buscando «{}»", i.text)));
            let mut hits = Vec::new();
            search(root, root, &i.text.to_lowercase(), &mut hits);
            Ok(if hits.is_empty() { "sin resultados".into() } else { hits.join("\n") })
        }
        "edit_file" => {
            let i: EditIn = parse(input)?;
            let p = inside(root, &i.path).ok_or("ruta fuera del proyecto")?;
            let old = std::fs::read_to_string(&p).map_err(|e| format!("no se pudo leer {}: {e}", i.path))?;
            // Los archivos de Windows pueden venir con CRLF; el modelo escribe con LF.
            let crlf = old.contains("\r\n");
            let norm = |s: &str| if crlf { s.replace("\r\n", "\n").replace('\n', "\r\n") } else { s.to_owned() };
            let new = replace_once(&old, &norm(&i.old_text), &norm(&i.new_text))?;
            write_change(ctx, &i.path, &p, Some(old), &new)
        }
        "write_file" => {
            let i: WriteIn = parse(input)?;
            let p = inside(root, &i.path).ok_or("ruta fuera del proyecto")?;
            let old = std::fs::read_to_string(&p).ok();
            write_change(ctx, &i.path, &p, old, &i.content)
        }
        "run_command" => {
            let i: RunIn = parse(input)?;
            if mode != Permission::Auto && !ask(ctx, format!("Ejecutar en el terminal de Forja:\n\n{}", i.command), None) {
                return Err("el usuario lo ha rechazado".into());
            }
            let (reply, answer) = channel();
            (ctx.emit)(Event::Run { command: i.command, reply });
            // La interfaz contesta cuando el proceso acaba (o el usuario lo para desde el terminal).
            answer.recv().map(cut).map_err(|_| "el terminal se cerró antes de acabar".to_string())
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

/// Linux: cada clave en un archivo de `claves/` en la carpeta de datos, que solo puede leer el usuario (0600).
// shortcut: sin el llavero del escritorio (Secret Service); si hace falta, usarlo con un crate.
#[cfg(not(windows))]
pub mod key {
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

    fn file(provider: &str) -> std::path::PathBuf {
        forja_config::dir().join("claves").join(provider.replace(['/', '\\', '.'], "_"))
    }

    pub fn load(provider: &str) -> Option<String> {
        std::fs::read_to_string(file(provider)).ok().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
    }

    pub fn save(provider: &str, key: &str) -> bool {
        let f = file(provider);
        let dir = f.parent().unwrap();
        std::fs::create_dir_all(dir).is_ok()
            && std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).is_ok()
            && std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&f).and_then(|mut h| h.write_all(key.as_bytes())).is_ok()
    }

    pub fn delete(provider: &str) {
        let _ = std::fs::remove_file(file(provider));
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
        assert_eq!(inside(root, "/etc/passwd"), None);
        #[cfg(windows)]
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
        t.merge(&ev(r#"{"choices":[{"delta":{"reasoning_content":"pienso"}}]}"#));
        assert_eq!(t.thinking, 6);
    }

    #[test]
    fn stop_cuts_a_long_wait() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let stop = AtomicBool::new(true);
        let t = std::time::Instant::now();
        let r = rt.block_on(stoppable(async { tokio::time::sleep(std::time::Duration::from_secs(30)).await }, &stop));
        assert!(r.is_none() && t.elapsed() < std::time::Duration::from_millis(500));
        let go = AtomicBool::new(false);
        assert_eq!(rt.block_on(stoppable(async { 7 }, &go)), Some(7));
    }

    #[test]
    fn edits_once_and_diffs() {
        assert_eq!(replace_once("a b a", "b", "c").unwrap(), "a c a");
        assert!(replace_once("a b a", "a", "x").unwrap_err().contains("2 veces"));
        assert!(replace_once("abc", "z", "x").is_err());
        let d = diff("f.txt", "uno\ndos\n", "uno\nDOS\n");
        assert!(d.contains("-dos") && d.contains("+DOS"), "{d}");
    }

    #[test]
    fn tool_schemas_have_no_schema_keys() {
        assert_eq!(openai_tools(true).as_array().unwrap().len(), 3, "planificación: solo lectura");
        let t = openai_tools(false);
        assert_eq!(t.as_array().unwrap().len(), 6);
        assert!(t[3]["function"]["parameters"]["properties"]["old_text"].is_object());
        let p = &t[4]["function"]["parameters"];
        assert!(p.get("$schema").is_none() && p.get("title").is_none());
        assert!(p["properties"]["content"].is_object());
        let ids = model_ids(&serde_json::json!({"data": [{"id": "models/gemini-x"}, {"id": "gpt-y"}, {"id": "nvidia/nv-embedqa-mistral-7b-v2"}, {"id": "nvidia/nemotron-3.5-embed-1b"}, {"id": "qwen/qwen4-35b-a3b"}]}));
        assert_eq!(ids.iter().map(|i| i.0.as_str()).collect::<Vec<_>>(), ["gemini-x", "gpt-y", "qwen/qwen4-35b-a3b"]);
        let ids = model_ids(&serde_json::json!({"data": [{"id": "x", "context_length": 32768}]}));
        assert_eq!(ids, [("x".to_owned(), Some(32768))]);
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
        let agent = Agent::start(&p, key::load(&name), dir, Permission::Ask, Vec::new(), Arc::new(|| {})).unwrap();
        agent.send("Lee el archivo dato.txt con tus herramientas y dime solo la palabra que hay tras los dos puntos.".into(), &std::env::var("FORJA_MODEL").unwrap(), Effort::Low);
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
                Event::Run { reply, .. } => _ = reply.send(String::new()),
                Event::Wrote(_) | Event::Before(..) | Event::Context(_) | Event::Thinking(_) => {}
            }
        }
        assert!(used_tool, "no usó la herramienta");
        assert!(text.to_lowercase().contains("albaricoque"), "{text}");
    }

    /// Igual que `real_provider`, pero en modo automático: tiene que editar un archivo y ejecutar un comando.
    #[test]
    #[ignore]
    fn real_agent_edits_and_runs() {
        let s = forja_config::Settings::load();
        let name = std::env::var("FORJA_PROVIDER").unwrap();
        let p = s.providers.iter().find(|p| p.name == name).expect("proveedor en ajustes.json").clone();
        let dir = std::env::temp_dir().join("forja_test_agente");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("saludo.txt"), "linea 1\nHola mundo\nlinea 3\n").unwrap();
        let agent = Agent::start(&p, key::load(&name), dir.clone(), Permission::Auto, Vec::new(), Arc::new(|| {})).unwrap();
        agent.send("En saludo.txt cambia «mundo» por «Forja» con edit_file. Después ejecuta el comando `type saludo.txt` y dime qué muestra.".into(), &std::env::var("FORJA_MODEL").unwrap(), Effort::Low);
        let (mut before, mut ran) = (false, false);
        loop {
            match agent.rx.recv_timeout(std::time::Duration::from_secs(240)).expect("sin respuesta") {
                Event::Before(..) => before = true,
                Event::Run { command, reply } => {
                    ran = true;
                    println!("comando: {command}");
                    let out = std::process::Command::new("cmd").args(["/C", &command]).current_dir(&dir).output().unwrap();
                    let _ = reply.send(String::from_utf8_lossy(&out.stdout).into_owned());
                }
                Event::Note(n) => println!("nota: {n}"),
                Event::Context(n) => println!("contexto: {n}"),
                Event::Done(u) => {
                    println!("uso: {u}");
                    break;
                }
                Event::Error(e) => panic!("error: {e}"),
                Event::Ask { .. } => panic!("en modo automático no debe preguntar"),
                Event::Text(_) | Event::Wrote(_) | Event::Thinking(_) => {}
            }
        }
        assert!(before && ran, "editó: {before}, ejecutó: {ran}");
        assert_eq!(std::fs::read_to_string(dir.join("saludo.txt")).unwrap(), "linea 1\nHola Forja\nlinea 3\n");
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

