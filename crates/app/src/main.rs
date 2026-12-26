//! Ventana de Forja: árbol de carpetas, pestañas y editor.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod backup;
mod assist;
mod chat;
mod disk;
mod doc;
mod edit;
mod ext;
mod extensions;
mod files;
mod git;
mod git_panel;
mod csv_view;
mod http;
mod github;
mod hex_view;
mod image_view;
mod job;
mod keys;
mod lang;
mod look;
mod palette;
mod parts;
mod open_with;
mod pdf;
mod pdf_view;
mod search;
mod search_panel;
mod soak;
mod crash;
mod install;
mod update;
mod guide;
mod medir;
mod seti;
mod settings;
mod term_view;
mod terminal;
mod usage;
mod view;
#[cfg(windows)]
mod web;
/// Linux: sin visor web por ahora (wry necesitaría GTK y WebKit); al abrirlo, dice que no está.
#[cfg(not(windows))]
mod web {
    pub(crate) struct Web {
        pub(crate) edit: String,
    }

    impl Web {
        pub(crate) fn new(_: &eframe::Frame, _: &str) -> Result<Web, String> {
            Err("el visor web aún no está en la versión de Linux".into())
        }
        pub(crate) fn go(&mut self, url: &str) {
            self.edit = url.to_owned();
        }
        pub(crate) fn reload(&self) {}
        pub(crate) fn ui(&mut self, _: &mut eframe::egui::Ui, _: bool) -> bool {
            false
        }
    }
}
mod window;

use eframe::egui;
use forja_config::{Settings, Side, chats};
use parts::ph;
use rfd::{FileDialog, MessageButtons, MessageDialog, MessageDialogResult};
use egui::text::{CCursor, CCursorRange};
use disk::{Disk, Warn};
use forja_core::{Buffer, Rope, from_lsp, lsp_pos};
use forja_lsp::{Completion, Event};
use view::{Opts, editor};
use doc::*;
use files::*;
use keys::*;
use window::*;
use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

fn main() -> eframe::Result {
    medir::START.get_or_init(std::time::Instant::now);
    medir::ON.store(std::env::args().nth(1).is_some_and(|a| a == "--medir"), std::sync::atomic::Ordering::Relaxed);
    // Motor de PDF: el mismo exe, lanzado por Forja como proceso aparte (ver pdf.rs).
    let args: Vec<_> = std::env::args_os().collect();
    if args.len() == 4 && args[1] == "--motor-pdf" {
        std::process::exit(pdf::worker(Path::new(&args[2]), Path::new(&args[3])));
    }
    if args.len() == 4 && args[1] == "--pdf-clave" {
        std::process::exit(pdf::rekey_worker(Path::new(&args[2]), Path::new(&args[3])));
    }
    if args.len() == 2 && args[1] == "--mirar-version" {
        update::print_check();
        std::process::exit(0);
    }
    if args.len() == 2 && args[1] == "--desinstalar" {
        std::process::exit(install::uninstall());
    }
    crash::install_hook();
    #[cfg(windows)]
    kill_children_on_exit();
    let icon = egui::IconData { rgba: include_bytes!("../assets/forja-64.rgba").to_vec(), width: 64, height: 64 };
    let options = eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_icon(icon), ..Default::default() };
    eframe::run_native(
        "Forja",
        options,
        Box::new(|cc| {
            medir::mark("contexto gráfico");
            let first = !forja_config::dir().join("ajustes.json").exists();
            let mut app = App { settings: Settings::load(), safe: crash::begin(), crash_report: crash::pending(), ..Default::default() };
            medir::mark("ajustes y App");
            look::apply(&cc.egui_ctx, &app.settings);
            keys::refresh_labels(&app.settings.keys);
            medir::mark("apariencia y fuentes");
            if !app.safe {
                app.load_extensions();
            }
            medir::mark("extensiones");
            app.side_open = app.settings.look.explorer != Side::Hidden;
            app.chat.model = app.settings.default_model.as_deref().and_then(|m| m.split_once('/')).map(|(p, m)| (p.into(), m.into()));
            // El hilo de cada servidor LSP despierta la ventana cuando llega algo.
            let ctx = cc.egui_ctx.clone();
            app.lsp.wake = Arc::new(move || ctx.request_repaint());
            // Versión nueva: una vez al arrancar, salvo que se haya quitado en Ajustes › General.
            update::cleanup();
            if !app.settings.no_updates && std::env::args().nth(1).is_none_or(|a| !a.starts_with("--")) {
                let (slot, wake) = (app.update.clone(), app.lsp.wake.clone());
                std::thread::spawn(move || {
                    if let Some(v) = update::check_apart() {
                        *slot.lock().unwrap() = Some(v);
                        wake();
                    }
                });
            }
            // Con un archivo o carpeta en la orden, solo eso; si no, la bienvenida o (Ajustes › General) la carpeta
            // y las pestañas de la última vez. La recuperación de lo no guardado, siempre.
            // `--prueba-larga <segundos>`: la sesión de siempre y el ciclo de uso de soak.rs.
            // `--medir <segundos> <salida>`: igual, con la medición de medir.rs.
            let a: Vec<String> = std::env::args().collect();
            let secs = a.get(2).and_then(|s| s.parse::<f64>().ok());
            let soak = secs.filter(|_| a[1] == "--prueba-larga");
            app.soak = soak.map(soak::Soak::new);
            app.measure = secs.filter(|_| a[1] == "--medir").zip(a.get(3)).map(|(s, o)| medir::Measure::new(s, o.into()));
            let soak = soak.or(app.measure.as_ref().map(|_| 0.0));
            if let Some(arg) = std::env::args_os().nth(1).map(PathBuf::from).filter(|_| soak.is_none()) {
                if arg.is_dir() { app.set_root(arg) } else { app.open(arg) }
            } else {
                // En el arranque seguro la sesión ni se abre ni se toca: se guarda tal cual para la próxima vez.
                let s = if app.safe { Default::default() } else { std::mem::take(&mut app.settings.session) };
                if !app.safe && (app.settings.open_last || soak.is_some()) {
                    match s.root.clone().filter(|r| r.is_dir()) {
                        Some(root) => {
                            // Ajustes de antes del hito 14: la sesión aún no estaba en `projects`.
                            app.settings.projects.entry(root.clone()).or_insert(s);
                            app.set_root(root);
                        }
                        None => app.restore(&s),
                    }
                }
                // shortcut: solo al abrir sin archivo en la orden; con dos Forja abiertas a la vez, la segunda recuperaría lo de la primera.
                app.recover();
                (app.back, app.fwd) = Default::default();
            }
            // Recorte del historial local (30 días, 200 MB), sin que la ventana lo espere.
            std::thread::spawn(|| backup::prune(&backup::root(), backup::KEEP_DAYS, backup::KEEP_BYTES));
            let quiet = app.safe || app.soak.is_some() || app.measure.is_some() || app.settings.muted.iter().any(|m| m == "instalar");
            app.first_run = (first && app.soak.is_none() && app.measure.is_none()).then(guide::Guide::new);
            app.ask_install = (!quiet && app.first_run.is_none() && install::offer()).then_some(false);
            medir::mark("sesión abierta");
            Ok(Box::new(app))
        }),
    )
}

#[derive(Default)]
struct App {
    /// Ventana de Windows, para guardar y restaurar su posición.
    #[cfg(windows)]
    hwnd: Option<windows_sys::Win32::Foundation::HWND>,
    /// Maximizar en cuanto la ventana sea visible (estaba maximizada al cerrar).
    #[cfg_attr(not(windows), allow(dead_code))]
    pending_max: bool,
    root: Option<PathBuf>,
    /// Contenido de cada carpeta desplegada, para no leer el disco en cada frame.
    dirs: HashMap<PathBuf, Vec<(PathBuf, bool)>>,
    docs: Vec<Doc>,
    active: usize,
    hl: forja_syntax::Highlighter,
    md: egui_commonmark::CommonMarkCache,
    lsp: forja_lsp::Lsp,
    popup: Option<Popup>,
    problems: bool,
    procs: Vec<forja_tasks::Proc>,
    term: usize,
    term_open: bool,
    /// Zona donde está el teclado (por F6 o por el último clic); `None` = editor.
    zone: Option<Zone>,
    /// Zona a la que llevar el foco en este frame.
    zone_req: Option<Zone>,
    /// Alt pulsada sola desde que se apretó (`Some(false)` si se combinó con otra tecla o el ratón).
    alt_tap: Option<bool>,
    /// Dispositivos de Flutter de esta carpeta; `None` mientras se buscan.
    devices: Option<(PathBuf, Arc<Mutex<Option<Vec<(String, String)>>>>)>,
    chat: Chat,
    settings: Settings,
    settings_open: bool,
    page: Option<Page>,
    side_open: bool,
    side: Tab,
    search: SearchView,
    git: GitView,
    palette: Option<Palette>,
    /// Archivos del proyecto para Ctrl+P; se leen al abrir la lista.
    files: Vec<PathBuf>,
    /// Hay un `git pull` en marcha: al acabar se releen los archivos.
    pulling: bool,
    /// Carpetas desplegadas en el árbol.
    expanded: HashSet<PathBuf>,
    toasts: parts::Toasts,
    find: Option<Find>,
    /// Documento del panel derecho con el editor dividido.
    split: Option<usize>,
    hover: Hover,
    /// Para mirar los archivos del disco al volver a la ventana o cada poco mientras corre una tarea.
    focused: bool,
    last_check: f64,
    /// Última vez que se miraron los registros que se siguen.
    follow_at: f64,
    /// Cuenta de GitHub (apartado del panel Git).
    hub: github::Hub,
    /// Panel de la respuesta de una petición .http.
    http: Option<http::HttpPanel>,
    /// Aviso en el centro de la ventana (archivo binario) y su casilla «No volver a mostrar».
    modal: Option<Modal>,
    modal_mute: bool,
    /// Sitios (archivo, carácter) a los que volver con Alt+← y Alt+→.
    back: Vec<(PathBuf, usize)>,
    fwd: Vec<(PathBuf, usize)>,
    /// Devolver el teclado al editor en el próximo frame: al cerrarse, un menú se lo queda para su botón.
    editor_next: bool,
    /// Snippet recién insertado con huecos: Tab salta al siguiente.
    snip: Option<SnipRun>,
    /// Snippets de las extensiones, con las extensiones de archivo de su lenguaje.
    snippets: Vec<(Vec<String>, forja_syntax::vscode::Snippet)>,
    /// Extensiones con código (las que traen forja.json), por nombre.
    exts: Vec<(String, ext::Manifest)>,
    /// Órdenes de extensión en marcha: documento, versión y selección al lanzarla, y su resultado al acabar.
    ext_jobs: Vec<(Option<PathBuf>, u64, (usize, usize), Slot<ext::Out>)>,
    /// Extensión recién instalada que pide permisos, para preguntar si se le dan.
    ext_ask: Option<(String, Vec<String>)>,
    /// Carpeta donde se crea lo que se escriba en la paleta con «Nuevo archivo» o «Nueva carpeta».
    new_in: PathBuf,
    outline: Outline,
    /// Commits del archivo activo (Historial), y de qué archivo son.
    /// Visor web abierto y lo que se ha pedido abrir en él (se crea en `ui`, que tiene la ventana).
    web: Option<web::Web>,
    web_req: Option<String>,
    /// Trabajos en otro hilo: buscar y reemplazar en el proyecto, la lista de «Ir a archivo» y git.
    search_job: Option<job::Job<Vec<search::Hit>>>,
    /// Pendientes (TODO, FIXME…): filas de la lista y resultados; `None` hasta abrir el panel.
    todos: Option<(Vec<(bool, usize)>, Vec<search::Hit>)>,
    todo_job: Option<job::Job<Vec<search::Hit>>>,
    replace_job: Option<job::Job<io::Result<usize>>>,
    files_job: Option<job::Job<Vec<PathBuf>>>,
    git_jobs: Vec<job::Job<GitOut>>,
    /// Arreglos rápidos ofrecidos (Ctrl+.) y el elegido; ayuda de parámetros; apariciones del símbolo del cursor;
    /// símbolos del proyecto (Ctrl+T) de la última búsqueda.
    actions: Option<(PathBuf, Vec<forja_lsp::Action>, usize)>,
    /// Ayuda de parámetros: archivo, línea en la que se pidió, firma y parámetro activo.
    signature: Option<(PathBuf, u32, String, Option<(usize, usize)>)>,
    occ: assist::Occ,
    /// Versión del texto activo y desde cuándo, para pedir las pistas en línea al dejar de escribir.
    hint_wait: (u64, f64),
    ws_symbols: (String, Vec<forja_lsp::WorkspaceSymbol>),
    /// Marcas del margen frente al último commit y git blame, en otro hilo.
    marks_wait: (u64, f64),
    /// Conflictos de merge del archivo activo (archivo, versión del texto, conflictos).
    conflicts: (PathBuf, u64, Vec<(usize, usize, usize)>),
    marks_job: Option<job::Job<(PathBuf, u64, Option<String>, Vec<(usize, usize, git::Mark)>)>>,
    blame_job: Option<job::Job<(PathBuf, Option<std::time::SystemTime>, git::Blame)>>,
    /// Orden cuyo atajo se está apuntando en Ajustes › Atajos.
    capturing: Option<String>,
    /// Versión nueva encontrada al arrancar (si se pidió avisar).
    update: Slot<update::Release>,
    /// La versión nueva avisada, mientras no se actualice.
    release: Option<update::Release>,
    /// Bajando la versión nueva.
    updating: Option<job::Job<Result<PathBuf, String>>>,
    /// Ya bajada y cambiada: se pregunta si reiniciar.
    updated: Option<(String, PathBuf)>,
    /// Texto del buscador de Ajustes.
    settings_query: String,
    /// Panel de consumo (Ver › Consumo).
    usage: usage::Usage,
    /// Prueba de uso largo en marcha (`--prueba-larga`).
    soak: Option<soak::Soak>,
    measure: Option<medir::Measure>,
    /// Arranque seguro: los dos anteriores no llegaron a enseñar la ventana (crash.rs).
    safe: bool,
    /// Se pulsó «Seguir así» en el aviso del arranque seguro.
    safe_dismissed: bool,
    /// Informe del último cierre de golpe, hasta que se elige qué hacer con él.
    crash_report: Option<String>,
    /// Ya se ha dibujado el primer frame (el arranque ha terminado).
    started: bool,
    /// Preguntar si instalar Forja en el equipo: `Some(acceso en el escritorio)` mientras se pregunta.
    ask_install: Option<bool>,
    /// La guía de la primera vez, mientras se enseña.
    first_run: Option<guide::Guide>,
    /// Pestañas cerradas, la última al final (Ctrl+Mayús+T).
    closed: Vec<PathBuf>,
    history: Option<(PathBuf, Result<Vec<git::Commit>, String>)>,
    /// Versiones del historial local del archivo del panel Historial (se vuelven a leer al guardar).
    versions: Option<(PathBuf, Vec<(u64, PathBuf)>)>,
    /// Logo de la bienvenida; se suelta en cuanto hay pestañas.
    logo: Option<egui::TextureHandle>,
    bell_open: bool,
}

/// Esquema del archivo activo: (archivo, versión del texto) que se pidió al servidor, cuándo y lo que contestó.
#[derive(Default)]
struct Outline {
    key: (PathBuf, u64),
    asked: f64,
    list: Vec<forja_lsp::Symbol>,
}

enum Modal {
    /// Al pulsar «Editar» en el visor hexadecimal.
    EditHex(PathBuf),
    /// Al quitar en Ajustes la copia del original antes de editar en hexadecimal.
    NoHexBackup,
}

/// La guía de F1, comprimida por build.rs.
const HELP: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ayuda.md.z"));

/// Zonas de la ventana entre las que se salta con F6 / Mayús+F6.
#[derive(PartialEq, Clone, Copy)]
enum Zone {
    Side,
    Editor,
    Chat,
    Terminal,
    Menu,
}

#[derive(Default, PartialEq, Clone, Copy)]
enum Tab {
    #[default]
    Files,
    Search,
    Git,
    Outline,
    History,
    Todo,
}

enum Page {
    General,
    Extensions,
    Look(look::Page),
    Models(ModelsPage),
    Keys,
    About,
}

/// Avisos de copyright y licencias de todo lo que va dentro de forja.exe (generado con `py licencias.py`).
const LICENSES: &str = include_str!("../assets/licencias.txt");

#[derive(Default)]
struct SearchView {
    query: String,
    replace: String,
    case: bool,
    word: bool,
    regex: bool,
    hits: Vec<search::Hit>,
    msg: String,
    focus: bool,
}

#[derive(Default)]
struct GitView {
    status: Option<Result<git::Status, String>>,
    branches: Vec<String>,
    checked: HashSet<String>,
    msg: String,
    new_branch: String,
    note: String,
    /// (ruta, diferencias) mostradas en una ventana.
    diff: Option<(String, String)>,
}

type Slot<T> = Arc<Mutex<Option<T>>>;

/// Lo que devuelve una orden de git hecha en otro hilo, para aplicarlo en la ventana.
enum GitOut {
    Refresh(Result<git::Status, String>, Vec<String>),
    /// Aviso de una orden que cambia el repositorio (init, cambiar o crear rama, commit); `true` si fue un commit hecho.
    Note(String, bool),
    Diff(String, String),
    Log(PathBuf, Result<Vec<git::Commit>, String>),
    /// Mensaje de commit escrito por la IA; `true` si las diferencias se recortaron.
    Message(Result<String, String>, bool),
    Hub(github::HubOut),
}

#[derive(Default)]
struct ModelsPage {
    preset: usize,
    name: String,
    url: String,
    key: String,
    /// Proveedores cuyos modelos se están pidiendo.
    loading: Vec<(String, Slot<Result<Vec<(String, Option<u64>)>, String>>)>,
    notes: HashMap<String, String>,
}

struct Palette {
    query: String,
    mode: Mode,
    selected: usize,
    /// Seleccionar el texto al abrir (renombrar empieza con el nombre actual).
    select_all: bool,
}

impl Palette {
    fn new(mode: Mode, query: String) -> Palette {
        Palette { select_all: !query.is_empty(), query, mode, selected: 0 }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Commands,
    Files,
    /// Ir a línea (Ctrl+G).
    Line,
    /// Nombre del archivo (o carpeta, con `true`) que se crea en `App::new_in`.
    New(bool),
    /// Nombre nuevo para el símbolo del cursor (F2).
    Rename,
    /// Renombrar o mover el archivo o carpeta de `new_in`.
    Move,
    /// Símbolos de todo el proyecto (Ctrl+T).
    Symbols,
}

/// Barra de buscar y reemplazar dentro del archivo (Ctrl+F, Ctrl+H).
#[derive(Default)]
struct Find {
    query: String,
    with: String,
    case: bool,
    word: bool,
    regex: bool,
    replace: bool,
    focus: bool,
    current: usize,
    /// Coincidencias y la clave (texto + opciones) con que se calcularon, para no repetir la búsqueda.
    hits: Vec<(usize, usize)>,
    key: u64,
    error: Option<String>,
}

#[derive(Clone)]
enum Cmd {
    OpenFolder,
    OpenFile,
    Save,
    Close,
    Complete,
    Definition,
    Format,
    Chat,
    Terminal,
    NewTerminal,
    Sidebar,
    Show(Tab),
    GoToFile,
    Look,
    Models,
    Pull,
    Push,
    Task(String, String),
    Open(PathBuf),
    Line(usize, usize),
    Find(bool),
    Split,
    Wrap,
    Move(PathBuf, PathBuf),
    QuickFix,
    Symbols,
    /// Ir a un símbolo del proyecto: archivo y posición LSP.
    Symbol(PathBuf, u32, u32),
    Web,
    Blame,
    Usage,
    Rename(String),
    References,
    Back(bool),
    /// Pedir el nombre de un archivo (o carpeta, con `true`) nuevo.
    New(bool),
    /// Crear ese archivo (o carpeta) y abrirlo.
    Create(PathBuf, bool),
    /// Orden `id` de la extensión.
    Ext(String, String),
    Help(Option<&'static str>),
}

#[derive(PartialEq)]
enum Who {
    User,
    Model,
    Note,
}

#[derive(Default)]
struct Chat {
    open: bool,
    agent: Option<forja_agent::Agent>,
    msgs: Vec<(Who, String)>,
    input: String,
    /// (proveedor, modelo) elegidos; ninguno de serie.
    model: Option<(String, String)>,
    with_file: bool,
    busy: bool,
    usage: String,
    /// Permiso pendiente: qué, diferencias (si es un archivo) y por dónde contestar.
    ask: Option<(String, Option<String>, std::sync::mpsc::Sender<bool>)>,
    /// Tokens que ocupa la conversación según la última respuesta.
    context: u64,
    /// Archivos que el agente ha cambiado en la última respuesta y lo que tenían antes (`None` = no existía).
    undo: Vec<(PathBuf, Option<String>)>,
    /// Comandos del agente en el terminal: título del proceso y por dónde devolver su salida.
    runs: Vec<(String, std::sync::mpsc::Sender<String>)>,
    run_n: usize,
    /// La última respuesta fue un plan (modo planificación) y se puede aprobar.
    plan_ready: bool,
    /// Caracteres que lleva razonando el modelo antes de escribir.
    thinking: usize,
    /// Archivo donde se guarda esta conversación (se crea con el primer mensaje).
    saved: Option<PathBuf>,
    /// Conversación guardada que el agente retoma al arrancar.
    past: Vec<(bool, String)>,
    /// Archivos que van con el próximo mensaje.
    attached: Vec<PathBuf>,
}

/// Lo más que puede ocupar un archivo adjunto al chat.
const ATTACH_MAX: usize = 512 * 1024;

#[derive(Clone)]
enum Req {
    Completion,
    Definition,
    Format,
    Rename(String),
    References,
    Actions,
    Signature,
    Highlights,
}

/// Documentación al pasar el ratón: dónde está el ratón, desde cuándo y lo que ha contestado el servidor.
#[derive(Default)]
struct Hover {
    path: PathBuf,
    ch: usize,
    since: f64,
    asked: bool,
    doc: Option<(forja_lsp::Pos, String)>,
}

impl App {

    fn muted(&self, warning: &str) -> bool {
        self.settings.muted.iter().any(|m| m == warning)
    }

    /// F1: la guía en una pestaña de solo lectura, abierta en `section` (un título de la guía) si se da.
    fn help(&mut self, section: Option<&str>) {
        let i = match self.docs.iter().position(|d| d.help) {
            Some(i) => i,
            None => {
                let text = miniz_oxide::inflate::decompress_to_vec(HELP).map(String::from_utf8);
                let Ok(Ok(text)) = text else { return self.toasts.error("La ayuda está dañada dentro del programa.") };
                let mut d = Doc::new(PathBuf::from("Ayuda de Forja"), &text, Disk::default(), None);
                d.help = true;
                self.docs.push(d);
                self.docs.len() - 1
            }
        };
        self.settings_open = false;
        self.activate(i);
        let d = &mut self.docs[i];
        if let Some(p) = section.and_then(|s| forja_core::find_from(&d.text.rope, &format!("\n## {s}"), 0)) {
            d.reveal = Some((p + 1, p + 1));
        }
    }

}

impl eframe::App for App {
    /// Al cerrar se guardan la sesión (carpeta y pestañas) y dónde estaba la ventana, para abrirlo igual la próxima vez.
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        #[cfg(windows)]
        if let Some(p) = self.hwnd.and_then(placement::get) {
            self.settings.window = Some(p);
        }
        if !self.safe {
            self.settings.session = self.snapshot();
            if let Some(root) = self.root.clone() {
                self.settings.projects.insert(root, self.settings.session.clone());
            }
        }
        let recent = &self.settings.recent_folders;
        self.settings.projects.retain(|p, _| recent.contains(p));
        if let Err(e) = self.settings.save() {
            eprintln!("No se pudieron guardar la sesión y la ventana: {e}");
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let t = std::time::Instant::now();
        self.draw(ui, frame);
        let ctx = ui.ctx().clone();
        self.notices(&ctx);
        if !std::mem::replace(&mut self.started, true) {
            crash::started();
        }
        self.perf(&ctx, t);
    }
}

impl App {
    fn draw(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        // Primer frame (la ventana aún está oculta): se coloca donde estaba al cerrar.
        #[cfg(windows)]
        if self.hwnd.is_none() {
            self.hwnd = placement::hwnd(frame);
            if let Some(h) = self.hwnd {
                placement::no_alt_menu(h);
            }
            if let (Some(h), Some(p)) = (self.hwnd, self.settings.window) {
                // Dos veces: si el monitor tiene otra escala, al llegar Windows reescala la ventana; la segunda
                // vez ya está en él y el tamaño queda exacto.
                placement::set(h, p);
                placement::set(h, p);
                self.pending_max = p[0] != 0;
                ui.ctx().request_repaint();
            }
        }
        // Se maximiza cuando eframe ya la ha mostrado: mostrarla nosotros antes la dejaba a veces minimizada.
        #[cfg(windows)]
        if self.pending_max {
            match self.hwnd.filter(|&h| placement::visible(h)) {
                Some(h) => (self.pending_max, _) = (false, placement::maximize(h)),
                None => ui.ctx().request_repaint(),
            }
        }
        #[cfg(not(windows))]
        let _ = frame;
        let ctx = &ui.ctx().clone();
        // Al cerrar la ventana no se pregunta: lo no guardado queda en la copia y se recupera al abrir.
        if ctx.input(|i| i.viewport().close_requested()) && !self.hot_exit() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        self.soak(ctx);
        if let Some(r) = self.update.lock().unwrap().take() {
            self.toasts.add(format!("Hay una versión nueva de Forja: {}. Mira la campana para actualizar.", r.version));
            self.toasts.update = Some(r.version.clone());
            self.release = Some(r);
        }
        self.update_poll();
        self.backups(ctx);
        self.git_poll();
        // Archivos o carpetas soltados en la ventana: una carpeta pasa a ser la abierta; los archivos, pestañas.
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        for p in dropped {
            if p.is_dir() { self.set_root(p) } else { self.open(p) }
        }
        for p in &mut self.procs {
            p.poll();
        }
        if self.pulling && !self.procs.iter().any(|p| p.title == "git pull" && p.running()) {
            self.pulling = false;
            self.git_refresh();
            self.reload_clean();
        }
        self.follow_logs(ctx);
        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
        let now = ctx.input(|i| i.time);
        let running = self.procs.iter().any(|p| p.running());
        if focused && (!self.focused || running && now - self.last_check > 2.0) {
            self.check_disk();
            self.dirs.clear(); // el árbol también puede haber cambiado
            self.last_check = now;
        }
        self.focused = focused;
        if running {
            ctx.request_repaint_after(std::time::Duration::from_secs(2));
        }
        if std::mem::take(&mut self.editor_next) {
            self.zone_req = Some(Zone::Editor);
        }
        self.find_update();
        self.agent_runs();
        if let Some(a) = &self.chat.agent {
            a.set_locked(self.restricted());
        }
        self.chat_events();
        self.sync_lsp();
        self.handle_lsp();
        self.action_keys(ctx);
        self.popup_keys(ctx);
        self.snip_keys(ctx);
        // Atajos antes que la paleta: si la abren, se dibuja ya en este frame y no se pierde la primera tecla.
        if self.palette.is_none() && self.modal.is_none() && self.ext_ask.is_none() {
            self.shortcuts(ctx);
        }
        self.modal_ui(ctx);
        self.ext_ask_ui(ctx);
        self.ext_results();
        self.palette_ui(ctx);
        self.diff_window(ctx);
        self.usage_ui(ctx);

        let look = self.settings.look.clone();
        let bars = look::rgb(look::colors(&look, ui.visuals().dark_mode).bars);
        let bar_frame = egui::Frame::side_top_panel(ui.style()).fill(bars);
        // Tarjetas: cada panel redondeado y separado de los demás sobre el color de las barras.
        let cards = look.cards();
        let line = ui.visuals().widgets.noninteractive.bg_stroke.color;
        let card = |fill: egui::Color32| egui::Frame::new().fill(fill).corner_radius(8).inner_margin(8).outer_margin(4).stroke(egui::Stroke::new(look.borders.min(1.0), line));
        let panel_frame = if cards { card(ui.visuals().panel_fill) } else { egui::Frame::side_top_panel(ui.style()) };
        if cards {
            ui.painter().rect_filled(ui.max_rect(), 0.0, bars);
        }
        egui::Panel::top("menu").frame(bar_frame).show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                let archivo = ui.menu_button("Archivo", |ui| {
                    if item(ui, ph::FOLDER_OPEN, "Abrir carpeta…", "Ctrl+Mayús+O") { self.open_folder_dialog() }
                    if item(ui, ph::FILE_PLUS, "Nuevo archivo…", "Ctrl+N") { self.exec(Cmd::New(false)) }
                    if item(ui, ph::FOLDER_PLUS, "Nueva carpeta…", "") { self.exec(Cmd::New(true)) }
                    ui.separator();
                    if item(ui, ph::FILE_PLUS, "Abrir archivo…", "Ctrl+O") { self.open_file_dialog() }
                    if item(ui, ph::FILES, "Ir a archivo…", "Ctrl+P") { self.exec(Cmd::GoToFile) }
                    if item(ui, ph::FLOPPY_DISK, "Guardar", "Ctrl+S") { self.save_active() }
                    if item(ui, ph::X, "Cerrar pestaña", "Ctrl+W") { self.exec(Cmd::Close) }
                    if item(ui, ph::ARROW_U_UP_LEFT, "Reabrir la pestaña cerrada", "Ctrl+Mayús+T") { self.reopen() }
                    ui.separator();
                    let auto = if self.settings.autosave { "Guardar automáticamente: sí" } else { "Guardar automáticamente: no" };
                    if item(ui, ph::FLOPPY_DISK_BACK, auto, "") { self.settings.autosave = !self.settings.autosave }
                });
                self.take_focus(Zone::Menu, &archivo.response);
                // Las órdenes del editor llegan como si se hubieran pulsado sus teclas: hacen lo mismo y no hay
                // que repetir su código. Pegar pide el portapapeles a la ventana y llega en el próximo frame.
                let mut keys: Option<egui::Event> = None;
                let key = |k, m| Some(egui::Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: m });
                // Los del editor, con el atajo que tengan ahora (Ajustes › Atajos).
                let ed = |id: &str| keys::EDITOR_KEYS.lock().unwrap().iter().find(|e| e.0 == id).and_then(|(_, k)| key(k.logical_key, k.modifiers));
                use egui::{Key as Kk, Modifiers as Mm};
                let editar = ui.menu_button("Editar", |ui| {
                    if item(ui, ph::ARROW_COUNTER_CLOCKWISE, "Deshacer", "Ctrl+Z") { keys = key(Kk::Z, Mm::COMMAND) }
                    if item(ui, ph::ARROW_CLOCKWISE, "Rehacer", "Ctrl+Y") { keys = key(Kk::Y, Mm::COMMAND) }
                    ui.separator();
                    if item(ui, ph::SCISSORS, "Cortar", "Ctrl+X") { keys = Some(egui::Event::Cut) }
                    if item(ui, ph::COPY, "Copiar", "Ctrl+C") { keys = Some(egui::Event::Copy) }
                    if item(ui, ph::CLIPBOARD_TEXT, "Pegar", "Ctrl+V") {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                        self.editor_next = true;
                    }
                    ui.separator();
                    if item(ui, ph::MAGNIFYING_GLASS, "Buscar en el archivo", "Ctrl+F") { self.exec(Cmd::Find(false)) }
                    if item(ui, ph::SWAP, "Reemplazar en el archivo", "Ctrl+H") { self.exec(Cmd::Find(true)) }
                    if item(ui, ph::HASH, "Comentar o descomentar", "Ctrl+/") { keys = ed("comentar") }
                    if item(ui, ph::FOLDER_SIMPLE, "Buscar y reemplazar en el proyecto", "Ctrl+Mayús+F") { self.exec(Cmd::Show(Tab::Search)) }
                });
                let seleccion = ui.menu_button("Selección", |ui| {
                    if item(ui, ph::SELECTION_ALL, "Seleccionar todo", "Ctrl+A") { keys = key(Kk::A, Mm::COMMAND) }
                    if item(ui, ph::SELECTION_PLUS, "Añadir la siguiente coincidencia", "Ctrl+D") { keys = ed("sig-coincidencia") }
                    if item(ui, ph::LIST_CHECKS, "Todas las coincidencias", "Ctrl+Mayús+L") { keys = ed("todas-coincidencias") }
                    if item(ui, ph::ARROW_LINE_UP, "Añadir cursor arriba", "Ctrl+Alt+↑") { keys = ed("cursor-arriba") }
                    if item(ui, ph::ARROW_LINE_DOWN, "Añadir cursor abajo", "Ctrl+Alt+↓") { keys = ed("cursor-abajo") }
                    if item(ui, ph::CURSOR_TEXT, "Un solo cursor", "Esc") { keys = key(Kk::Escape, Mm::NONE) }
                    ui.separator();
                    if item(ui, ph::ARROW_UP, "Subir líneas", "Alt+↑") { keys = ed("subir-lineas") }
                    if item(ui, ph::ARROW_DOWN, "Bajar líneas", "Alt+↓") { keys = ed("bajar-lineas") }
                    if item(ui, ph::COPY_SIMPLE, "Duplicar líneas", "Mayús+Alt+↓") { keys = ed("duplicar-lineas") }
                });
                if let Some(e) = keys {
                    ui.input_mut(|i| i.events.push(e));
                    (self.zone_req, self.editor_next) = (Some(Zone::Editor), true);
                    ui.ctx().request_repaint();
                }
                let ver = ui.menu_button("Ver", |ui| {
                    if item(ui, ph::COMMAND, "Paleta de comandos", "Ctrl+Mayús+P") { self.palette = Some(Palette::new(Mode::Commands, String::new())) }
                    ui.separator();
                    if item(ui, ph::FILES, "Explorador", "Ctrl+Mayús+E") { self.exec(Cmd::Show(Tab::Files)) }
                    if item(ui, ph::MAGNIFYING_GLASS, "Buscar en el proyecto", "Ctrl+Mayús+F") { self.exec(Cmd::Show(Tab::Search)) }
                    if item(ui, ph::GIT_BRANCH, "Git", "Ctrl+Mayús+G") { self.exec(Cmd::Show(Tab::Git)) }
                    ui.separator();
                    if item(ui, ph::SIDEBAR_SIMPLE, "Mostrar/ocultar barra lateral", "Ctrl+B") { self.exec(Cmd::Sidebar) }
                    if item(ui, ph::CHAT_CIRCLE_DOTS, "Mostrar/ocultar chat", "Ctrl+L") { self.exec(Cmd::Chat) }
                    if item(ui, ph::TERMINAL_WINDOW, "Mostrar/ocultar terminal", "Ctrl+J") { self.exec(Cmd::Terminal) }
                    if item(ui, ph::WARNING, "Mostrar/ocultar problemas", "") { self.problems = !self.problems }
                    if item(ui, ph::COLUMNS, "Dividir el editor", "Ctrl+Mayús+D") { self.exec(Cmd::Split) }
                    if item(ui, ph::GLOBE, "Visor web", "") { self.exec(Cmd::Web) }
                    if item(ui, ph::GAUGE, "Consumo (memoria de cada parte)", "") { self.usage.open = true }
                    let blame = if self.settings.blame { "Autor de cada línea (git blame): sí" } else { "Autor de cada línea (git blame): no" };
                    if item(ui, ph::USER, blame, "") { self.exec(Cmd::Blame) }
                    if let Some(d) = self.docs.get_mut(self.active) {
                        let on = d.follow.as_ref().is_some_and(|f| f.on);
                        if item(ui, ph::ARROW_LINE_DOWN, if on { "Dejar de seguir el archivo" } else { "Seguir el archivo" }, "") { set_follow(d, !on, &mut self.toasts) }
                    }
                    if item(ui, ph::TEXT_ALIGN_LEFT, if self.settings.wrap { "Quitar el ajuste de línea" } else { "Ajustar las líneas largas" }, "Alt+Z") { self.exec(Cmd::Wrap) }
                    ui.separator();
                    if item(ui, ph::PALETTE, "Apariencia", "Ctrl+,") { self.exec(Cmd::Look) }
                });
                let ir = ui.menu_button("Ir", |ui| {
                    if item(ui, ph::ARROW_LEFT, "Atrás", "Alt+←") { self.go(true) }
                    if item(ui, ph::ARROW_RIGHT, "Adelante", "Alt+→") { self.go(false) }
                    ui.separator();
                    if item(ui, ph::FILES, "Ir a archivo…", "Ctrl+P") { self.exec(Cmd::GoToFile) }
                    if item(ui, ph::HASH, "Ir a línea…", "Ctrl+G") { self.palette = Some(Palette::new(Mode::Line, String::new())) }
                    if item(ui, ph::CROSSHAIR, "Ir a definición", "F12") { self.request(Req::Definition) }
                    if item(ui, ph::LIST_MAGNIFYING_GLASS, "Buscar referencias", "Mayús+F12") { self.exec(Cmd::References) }
                    ui.separator();
                    if item(ui, ph::CARET_RIGHT, "Pestaña siguiente", "Ctrl+Tab") && !self.docs.is_empty() { self.activate((self.active + 1) % self.docs.len()) }
                    if item(ui, ph::CARET_LEFT, "Pestaña anterior", "Ctrl+Mayús+Tab") && !self.docs.is_empty() { self.activate((self.active + self.docs.len() - 1) % self.docs.len()) }
                });
                let codigo = ui.menu_button("Código", |ui| {
                    if item(ui, ph::BRACKETS_CURLY, "Autocompletar", "Ctrl+Espacio") { self.request(Req::Completion) }
                    if item(ui, ph::PENCIL_SIMPLE, "Renombrar símbolo", "F2") { self.start_rename() }
                    if item(ui, ph::TEXT_ALIGN_LEFT, "Formatear documento", "Mayús+Alt+F") { self.request(Req::Format) }
                    if item(ui, ph::LIGHTBULB, "Arreglos rápidos…", "Ctrl+.") { self.exec(Cmd::QuickFix) }
                    if item(ui, ph::CODE, "Ir a un símbolo del proyecto…", "Ctrl+T") { self.exec(Cmd::Symbols) }
                });
                if ui.button("Chat").on_hover_text("Chat con el modelo que elijas (Ctrl+L)").clicked() {
                    self.chat.open = !self.chat.open;
                }
                let extensiones = ui.menu_button("Extensiones", |ui| {
                    let mut run = None;
                    for (name, m) in &self.exts {
                        for (id, title) in &m.commands {
                            if item(ui, ph::PUZZLE_PIECE, &format!("{}: {title}", m.title), "") { run = Some(Cmd::Ext(name.clone(), id.clone())) }
                        }
                    }
                    if !self.exts.is_empty() { ui.separator(); }
                    if item(ui, ph::GEAR, "Gestionar extensiones…", "") { (self.settings_open, self.page) = (true, Some(Page::Extensions)) }
                    if let Some(c) = run { self.exec(c) }
                });
                let tareas = ui.menu_button("Tareas", |ui| {
                    if ui.button(format!("{}  {}", ph::TERMINAL_WINDOW, "Nueva terminal")).clicked() { self.new_terminal() }
                    if ui.button(format!("{}  {}", ph::SWAP, "Mostrar/ocultar panel  Ctrl+J")).clicked() { self.term_open = !self.term_open }
                    ui.separator();
                    if let Some(root) = self.root.clone().filter(|r| r.join("pubspec.yaml").is_file()) {
                        self.flutter_run_menu(ui, &root);
                    }
                    let tasks = self.root.as_deref().map(forja_tasks::detect).unwrap_or_default();
                    if tasks.is_empty() && self.devices.is_none() {
                        ui.weak("Abre una carpeta con pubspec.yaml, gradlew, Cargo.toml o package.json");
                    }
                    for (name, cmd) in tasks {
                        if ui.button(&name).clicked() { self.task(&name, &cmd) }
                    }
                });
                let ajustes = ui.menu_button("Ajustes", |ui| {
                    if item(ui, ph::GEAR, "General", "") { (self.settings_open, self.page) = (true, Some(Page::General)) }
                    if item(ui, ph::PUZZLE_PIECE, "Extensiones", "") { (self.settings_open, self.page) = (true, Some(Page::Extensions)) }
                    if ui.button(format!("{}  {}", ph::PALETTE, "Apariencia  Ctrl+,")).clicked() { self.exec(Cmd::Look) }
                    if ui.button(format!("{}  {}", ph::KEY, "Modelos y API keys")).clicked() { self.exec(Cmd::Models) }
                    if ui.button(format!("{}  Acerca de y licencias", ph::INFO)).clicked() {
                        (self.settings_open, self.page) = (true, Some(Page::About));
                    }
                });
                let ayuda = ui.menu_button("Ayuda", |ui| {
                    if item(ui, ph::QUESTION, "Guía de Forja", "F1") { self.help(None) }
                    if item(ui, ph::KEYBOARD, "Atajos de teclado", "") { self.help(Some("Atajos de teclado")) }
                    ui.separator();
                    if item(ui, ph::INFO, "Acerca de y licencias", "") { (self.settings_open, self.page) = (true, Some(Page::About)) }
                });
                // Atrás y adelante, a la derecha de los menús.
                ui.add_space(8.0);
                let (b, f) = (!self.back.is_empty(), !self.fwd.is_empty());
                if ui.add_enabled_ui(b, |ui| parts::icon_button(ui, ph::ARROW_LEFT, "Atrás (Alt+←)")).inner.clicked() { self.go(true) }
                if ui.add_enabled_ui(f, |ui| parts::icon_button(ui, ph::ARROW_RIGHT, "Adelante (Alt+→)")).inner.clicked() { self.go(false) }
                // Caja de búsqueda en el centro de la barra (o justo tras los menús si no cabe) que abre la paleta.
                let w = 360.0_f32.min(ui.available_width() - 140.0);
                if w > 160.0 {
                    let h = ui.spacing().interact_size.y + 2.0;
                    let x0 = (ui.max_rect().center().x - w / 2.0).max(ui.cursor().min.x + 8.0);
                    let rect = egui::Rect::from_min_size(egui::pos2(x0, ui.max_rect().center().y - h / 2.0), egui::vec2(w, h));
                    if parts::search_box(ui, rect, "Buscar una orden", "Ctrl+Mayús+P").clicked() {
                        self.palette = Some(Palette::new(Mode::Commands, String::new()));
                    }
                }
                // Botones de disposición, a la derecha: lateral, panel de abajo y chat (con el acento si están a la vista).
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let toggle = |ui: &mut egui::Ui, icon: &str, tip: &str, on: bool| {
                        let color = if on { ui.visuals().hyperlink_color } else { ui.visuals().weak_text_color() };
                        ui.add(egui::Button::new(egui::RichText::new(icon).color(color)).frame(false)).on_hover_text(tip).clicked()
                    };
                    if toggle(ui, ph::CHAT_CIRCLE_DOTS, "Mostrar/ocultar el chat (Ctrl+L)", self.chat.open) { self.exec(Cmd::Chat) }
                    if toggle(ui, ph::SQUARE_HALF_BOTTOM, "Mostrar/ocultar el panel de abajo (Ctrl+J)", self.term_open) { self.exec(Cmd::Terminal) }
                    if toggle(ui, ph::SIDEBAR_SIMPLE, "Mostrar/ocultar la barra lateral (Ctrl+B)", self.side_open) { self.exec(Cmd::Sidebar) }
                });
                // Esc cierra el menú abierto y deja el foco en su botón, para seguir con ← → e Intro.
                let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
                for m in [&archivo, &editar, &seleccion, &ver, &ir, &codigo, &extensiones, &tareas, &ajustes, &ayuda] {
                    if esc && m.inner.is_some() {
                        m.response.request_focus();
                    }
                }
            });
        });

        if self.restricted() {
            let mut trust = false;
            egui::Panel::top("restringido").frame(bar_frame).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(ph::SHIELD_WARNING).color(ui.visuals().warn_fg_color));
                    ui.label("Modo restringido: en esta carpeta el agente no puede escribir ni ejecutar comandos y las tareas del proyecto están bloqueadas. Los servidores de lenguaje y la terminal funcionan.");
                    trust = ui.button(format!("{}  Confiar en esta carpeta", ph::SHIELD_CHECK)).on_hover_text("Solo si sabes de dónde viene: sus tareas y scripts podrán ejecutarse").clicked();
                });
            });
            if trust {
                self.settings.trusted.extend(self.root.clone());
                if let Err(e) = self.settings.save() {
                    self.toasts.fail("No se pudieron guardar los ajustes", e);
                }
                self.toasts.add("Carpeta de confianza: modo restringido desactivado");
            }
        }
        let path = self.docs.get(self.active).map(|d| d.path.clone());
        let diags = path.as_ref().and_then(|p| self.lsp.get(p).map(|s| s.diagnostics(p).to_vec())).unwrap_or_default();
        let all = self.lsp.all_diagnostics();
        let all_errors = all.iter().flat_map(|f| &f.1).filter(|d| d.severity == 1).count();
        let all_warnings = all.iter().map(|f| f.1.len()).sum::<usize>() - all_errors;
        if look.status_bar {
            let errors = diags.iter().filter(|d| d.severity == 1).count();
            let status = path.as_ref().and_then(|p| self.lsp.status(p));
            let mut goto = None;
            let mut bell = None;
            egui::Panel::bottom("estado").frame(bar_frame).show(ui, |ui| {
                ui.horizontal(|ui| {
                    if let Some(Ok(st)) = &self.git.status {
                        let b = egui::Button::new(format!("{} {}", ph::GIT_BRANCH, st.branch)).frame(false);
                        if ui.add(b).on_hover_text("Git (Ctrl+Mayús+G)").clicked() {
                            goto = Some(Err(()));
                        }
                    }
                    if path.is_some() || !all.is_empty() {
                        let label = format!("{} {errors}   {} {}", ph::X_CIRCLE, ph::WARNING, diags.len() - errors);
                        let tip = format!("Errores y avisos de este archivo. En todo el proyecto: {all_errors} errores y {all_warnings} avisos (un clic los muestra)");
                        ui.toggle_value(&mut self.problems, label).on_hover_text(tip);
                        // Sin servidor para este tipo de archivo, nada; si falta el programa, lo corto y el resto al pasar el ratón.
                        if let Some((short, long)) = status {
                            let r = ui.weak(short);
                            if let Some(l) = long {
                                r.on_hover_text(l);
                            }
                        }
                    }
                    // shortcut: sin barra de estado (diseño 2) no hay campana; los avisos salen igual en la esquina.
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        bell = Some(parts::bell(ui, &self.toasts, &mut self.bell_open).rect);
                        if let Some((p, m)) = &self.chat.model {
                            ui.weak(format!("{} {p} · {m}", ph::SPARKLE));
                        }
                    });
                });
                if self.problems {
                    // Todo el proyecto, por archivo; el activo primero.
                    let root = self.root.clone().unwrap_or_default();
                    let mut files: Vec<&(PathBuf, Vec<forja_lsp::Diagnostic>)> = all.iter().collect();
                    files.sort_by_key(|f| Some(&f.0) != path.as_ref());
                    egui::ScrollArea::vertical().max_height(200.0).show(ui, |ui| {
                        if files.is_empty() {
                            ui.weak("Sin problemas en lo que han revisado los servidores de lenguaje.");
                        }
                        for (file, list) in files {
                            let rel = file.strip_prefix(&root).unwrap_or(file).display().to_string();
                            ui.label(egui::RichText::new(format!("{rel}  ({})", list.len())).strong());
                            for d in list {
                                let text = format!("    {}:{}  {}", d.start.0 + 1, d.start.1 + 1, d.message);
                                if ui.selectable_label(false, egui::RichText::new(text).color(severity_color(d.severity))).clicked() {
                                    goto = Some(Ok((file.clone(), d.start)));
                                }
                            }
                        }
                    });
                }
            });
            match goto {
                Some(Ok((file, pos))) => self.exec(Cmd::Symbol(file, pos.0, pos.1)),
                Some(Err(())) => self.exec(Cmd::Show(Tab::Git)),
                None => {}
            }
            parts::bell_list(ctx, &mut self.toasts, &mut self.bell_open, bell);
        }

        let tabs = [
            (Tab::Files, ph::FILES, "Archivos (Ctrl+Mayús+E)"),
            (Tab::Search, ph::MAGNIFYING_GLASS, "Buscar (Ctrl+Mayús+F)"),
            (Tab::Git, ph::GIT_BRANCH, "Git (Ctrl+Mayús+G)"),
            (Tab::Outline, ph::TREE_STRUCTURE, "Esquema"),
            (Tab::History, ph::CLOCK_COUNTER_CLOCKWISE, "Historial"),
            (Tab::Todo, ph::CHECK_SQUARE, "Pendientes (TODO, FIXME…)"),
        ];
        // Barra de iconos vertical en el borde, por fuera del lateral; un clic en el icono abierto lo cierra.
        let rail = look.rail() && look.explorer != Side::Hidden;
        let rail_rect = rail.then(|| {
            let p = if look.explorer == Side::Right { egui::Panel::right("iconos") } else { egui::Panel::left("iconos") };
            let frame = egui::Frame::new().fill(bars).inner_margin(egui::Margin::symmetric(4, 6));
            p.resizable(false).exact_size(44.0).frame(frame).show(ui, |ui| {
                for (tab, icon, name) in tabs {
                    let r = parts::rail_button(ui, icon, name, self.side_open && self.side == tab);
                    if self.side == tab {
                        self.take_focus(Zone::Side, &r);
                    }
                    if r.clicked() {
                        self.exec(Cmd::Show(tab));
                    }
                }
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
                    if parts::rail_button(ui, ph::GEAR, "Ajustes (Ctrl+,)", self.settings_open).clicked() {
                        if self.settings_open { self.settings_open = false } else { self.exec(Cmd::Look) }
                    }
                });
            })
            .response
            .rect
        });

        // Los paneles entran y salen deslizándose (show_collapsible anima entre abierto y cerrado).
        let side = if look.explorer == Side::Right { egui::Panel::right("lateral") } else { egui::Panel::left("lateral") };
        let mut side_open = self.side_open;
        let side_rect = side.resizable(true).default_size(260.0).frame(panel_frame).show_collapsible(ui, &mut side_open, |ui| {
            if !rail {
                ui.horizontal(|ui| {
                for (tab, icon, name) in tabs {
                    // Cinco no caben con nombre: solo la elegida lo lleva; las demás, al pasar el ratón.
                    let label = if self.side == tab { name.split(" (").next().unwrap_or(name) } else { "" };
                    let r = parts::side_tab(ui, icon, label, self.side == tab).on_hover_text(name);
                    if self.side == tab {
                        self.take_focus(Zone::Side, &r);
                    }
                    if r.clicked() && self.side != tab {
                        self.exec(Cmd::Show(tab));
                        self.side_open = true;
                    }
                }
                });
                ui.add_space(4.0);
            }
            match self.side {
                Tab::Files => match self.root.clone() {
                    Some(root) => {
                        let mut reread = false;
                        let mut fold = false;
                        let mut new = None;
                        parts::header(ui, ph::FOLDER_SIMPLE, &root.file_name().unwrap_or_default().to_string_lossy(), |ui| {
                            fold = parts::icon_button(ui, ph::ARROWS_IN_SIMPLE, "Plegar todas las carpetas").clicked();
                            if parts::icon_button(ui, ph::FOLDER_PLUS, "Nueva carpeta").clicked() { new = Some(true) }
                            if parts::icon_button(ui, ph::FILE_PLUS, "Nuevo archivo (Ctrl+N)").clicked() { new = Some(false) }
                            // shortcut: no vigila el disco; el botón relee. Cuando moleste, `notify`.
                            reread = parts::icon_button(ui, ph::ARROWS_CLOCKWISE, "Volver a leer las carpetas del disco").clicked();
                        });
                        if reread { self.dirs.clear() }
                        if fold { self.expanded.clear() }
                        if let Some(folder) = new { self.new_item(folder) }
                        egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            self.tree(ui, &root, 0, None)
                        });
                    }
                    None => {
                        ui.add_space(6.0);
                        ui.weak("No hay ninguna carpeta abierta.");
                        ui.add_space(6.0);
                        let w = egui::vec2(ui.available_width(), 30.0);
                        if ui.add_sized(w, egui::Button::new(format!("{}  Abrir carpeta…", ph::FOLDER_OPEN)).shortcut_text("Ctrl+Mayús+O")).clicked() {
                            self.open_folder_dialog();
                        }
                        if ui.add_sized(w, egui::Button::new(format!("{}  Abrir archivo…", ph::FILE_PLUS)).shortcut_text("Ctrl+O")).clicked() {
                            self.open_file_dialog();
                        }
                    }
                },
                Tab::Search => {
                    parts::header(ui, ph::MAGNIFYING_GLASS, "Buscar en el proyecto", |_| {});
                    self.search_panel(ui)
                }
                Tab::Git => {
                    parts::header(ui, ph::GIT_BRANCH, "Control de versiones", |_| {});
                    self.git_panel(ui);
                    self.github_ui(ui)
                }
                Tab::Outline => {
                    parts::header(ui, ph::TREE_STRUCTURE, "Esquema del archivo", |_| {});
                    self.outline_panel(ui)
                }
                Tab::History => {
                    let mut again = false;
                    parts::header(ui, ph::CLOCK_COUNTER_CLOCKWISE, "Historial del archivo", |ui| {
                        again = parts::icon_button(ui, ph::ARROWS_CLOCKWISE, "Volver a leer el historial").clicked();
                    });
                    if again { (self.history, self.versions) = (None, None) }
                    self.history_panel(ui)
                }
                Tab::Todo => {
                    let mut again = false;
                    parts::header(ui, ph::CHECK_SQUARE, "Pendientes", |ui| {
                        again = parts::icon_button(ui, ph::ARROWS_CLOCKWISE, "Volver a buscar").clicked();
                    });
                    self.todo_panel(ui, again)
                }
            }
        });
        // Arrastrar el borde hasta cerrarlo también cuenta como cerrar.
        let side_rect = side_rect.map(|r| r.response.rect);
        if !side_open { self.side_open = false }

        let chat_side = if look.chat == Side::Left { egui::Panel::left("chat") } else { egui::Panel::right("chat") };
        let mut chat_open = self.chat.open;
        let chat_rect = chat_side.resizable(true).default_size(380.0).frame(panel_frame).show_collapsible(ui, &mut chat_open, |ui| self.chat_panel(ui)).map(|r| r.response.rect);
        if !chat_open { self.chat.open = false }

        if let Some(url) = self.web_req.take() {
            match web::Web::new(frame, &url) {
                Ok(w) => self.web = Some(w),
                Err(e) => self.toasts.fail("No se pudo abrir el visor web", e),
            }
        }
        if self.web.is_some() {
            // Lo que caería debajo de la página (es una ventana nativa encima de egui) la oculta mientras se ve.
            let covered = ctx.any_popup_open() || self.usage.open || self.palette.is_some() || self.modal.is_some() || self.git.diff.is_some() || self.ext_ask.is_some();
            let mut open = true;
            egui::Panel::right("visor-web").resizable(true).default_size(ui.available_width() * 0.45).frame(panel_frame).show(ui, |ui| {
                open = self.web.as_mut().unwrap().ui(ui, covered);
            });
            if !open {
                self.web = None;
            }
        }

        let mut term_open = self.term_open;
        let term = egui::Panel::bottom("terminal").resizable(true).default_size(220.0).frame(panel_frame).show_collapsible(ui, &mut term_open, |ui| {
            let mut close = None;
            parts::header(ui, ph::TERMINAL_WINDOW, "Terminal", |ui| {
                close = Some(parts::icon_button(ui, ph::X, "Ocultar el panel (Ctrl+J)"));
            });
            if close.as_ref().is_some_and(|c| c.clicked()) { self.term_open = false }
            self.terminal_panel(ui);
            // Sin terminal en marcha no hay campo de texto: el foco va al botón del panel.
            if let Some(c) = &close { self.take_focus(Zone::Terminal, c) }
        });
        // Un clic en un panel también dice dónde está el teclado, para que F6 siga desde ahí.
        let pressed_in = |r: Option<egui::Rect>| r.is_some_and(|r| ui.input(|i| i.pointer.primary_pressed() && i.pointer.interact_pos().is_some_and(|p| r.contains(p))));
        if pressed_in(term.as_ref().map(|t| t.response.rect)) { self.zone = Some(Zone::Terminal) }
        if pressed_in(side_rect) || pressed_in(rail_rect) { self.zone = Some(Zone::Side) }
        if pressed_in(chat_rect) { self.zone = Some(Zone::Chat) }
        if !term_open { self.term_open = false }

        let mut cursor_rect = None;
        let mut typed = false;
        let mut hovered = None;
        let editor_fill = ui.visuals().extreme_bg_color;
        let opts = Opts {
            theme: if ui.visuals().dark_mode { look.syntax_dark.clone() } else { look.syntax_light.clone() },
            line_height: look.editor_size * look.line_height,
            numbers: look.line_numbers,
            wrap: self.settings.wrap,
        };
        // .http: «▶ Enviar» de la pestaña activa (del frame anterior) y el panel de la respuesta.
        if let Some(d) = self.docs.get_mut(self.active) {
            if let Some(line) = d.send.take() {
                match http::request_at(&d.text.rope.to_string(), line) {
                    Some(r) => self.http = Some(http::HttpPanel::start(r, self.lsp.wake.clone())),
                    None => self.toasts.error("Debajo no hay ninguna petición («GET https://…»)"),
                }
            }
        }
        if let Some(h) = &mut self.http {
            let close = egui::Panel::right("http").resizable(true).default_size(420.0).frame(panel_frame).show(ui, |ui| h.ui(ui, &self.hl, &opts.theme)).inner;
            if close {
                self.http = None; // se suelta la respuesta
            }
        }
        let central = if cards { card(editor_fill) } else { egui::Frame::central_panel(ui.style()).fill(editor_fill) };
        egui::CentralPanel::default().frame(central).show(ui, |ui| {
            if self.settings_open {
                egui::ScrollArea::vertical().id_salt("ajustes").auto_shrink(false).show(ui, |ui| self.settings_ui(ui));
                return;
            }
            if self.docs.is_empty() {
                self.welcome(ui);
                return;
            }
            let (mut close, mut switch) = (None, None);
            egui::ScrollArea::horizontal().id_salt("pestanas").show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for (i, d) in self.docs.iter().enumerate() {
                        let (r, x) = ui.push_id(&d.path, |ui| parts::file_tab(ui, &d.path, &d.name(), i == self.active, d.dirty)).inner;
                        if x {
                            close = Some(i);
                        } else if r.clicked() {
                            switch = Some(i);
                        }
                    }
                });
            });
            if let Some(i) = switch { self.activate(i) }
            if let Some(i) = close { self.close(i) }
            let line = ui.available_rect_before_wrap();
            ui.painter().hline(line.x_range(), line.top(), egui::Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color));
            ui.add_space(2.0);

            if self.docs.get(self.active).is_some_and(|d| d.conflict) {
                let mut choice = None;
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.colored_label(ui.visuals().warn_fg_color, format!("{} Este archivo ha cambiado en disco y aquí tienes cambios sin guardar.", ph::WARNING));
                        if ui.button("Recargar del disco").on_hover_text("Pierdes los cambios de aquí").clicked() { choice = Some(true) }
                        if ui.button("Mantener los míos").on_hover_text("Al guardar, sobrescribes el disco").clicked() { choice = Some(false) }
                    });
                });
                if let (Some(reload), Some(d)) = (choice, self.docs.get_mut(self.active)) {
                    if reload {
                        if let Ok((text, disk, _)) = disk::read(&d.path) {
                            d.reload(&text, disk);
                            d.dirty = false;
                        }
                    }
                    (d.conflict, d.mtime) = (false, mtime(&d.path));
                }
            }
            if let Some(d) = self.docs.get_mut(self.active).filter(|d| d.readonly.is_some()) {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        // Los binarios van al visor hexadecimal: aquí solo llega UTF-8 con bytes rotos.
                        ui.colored_label(ui.visuals().warn_fg_color, format!("{} Tiene bytes que no son UTF-8 (se ven como �). Está en solo lectura: al guardar se perderían.", ph::WARNING));
                        if ui.button("Editar igualmente").on_hover_text("Quita la solo lectura de este archivo").clicked() {
                            d.readonly = None;
                        }
                    });
                });
            }
            if self.find.is_some() {
                self.find_bar(ui);
            }
            // F6 o Ctrl+1 hacia el editor: lo recoge `view::editor` de la vista izquierda.
            if self.zone_req == Some(Zone::Editor) {
                ui.data_mut(|m| m.insert_temp(egui::Id::NULL.with(view::FOCUS), true));
                (self.zone_req, self.zone) = (None, Some(Zone::Editor));
            }
            self.breadcrumb(ui);
            self.conflict_bar(ui);
            let occ = self.docs.get(self.active).filter(|d| d.path == self.occ_path()).map_or(vec![], |_| self.occ.list.clone());
            let (marks, current) = self.find.as_ref().map_or((&[][..], None), |f| (&f.hits[..], f.hits.get(f.current).copied()));
            let marks = marks.to_vec();
            if let Some(d) = self.docs.get_mut(self.active).filter(|d| d.help) {
                help_view(ui, d, &mut self.md);
            } else if let Some(d) = self.docs.get_mut(self.active).filter(|d| d.pdf.is_some()) {
                d.pdf.as_mut().unwrap().ui(ui);
            } else if let Some(d) = self.docs.get_mut(self.active).filter(|d| d.image.is_some()) {
                let name = d.path.display().to_string();
                d.image.as_mut().unwrap().ui(ui, &name);
            } else if let Some(d) = self.docs.get_mut(self.active).filter(|d| d.hex.is_some()) {
                let h = d.hex.as_mut().unwrap();
                h.backup = !self.settings.hex_no_backup;
                if h.ui(ui) {
                    if self.settings.muted.iter().any(|m| m == "editar-hex") {
                        h.editing = true;
                    } else {
                        (self.modal, self.modal_mute) = (Some(Modal::EditHex(d.path.clone())), false);
                    }
                }
                d.dirty = !d.hex.as_ref().unwrap().edits.is_empty();
            } else if let Some(d) = self.docs.get_mut(self.active).filter(|d| d.csv.is_some()) {
                if ui.button(format!("{} Ver como texto", ph::TEXT_ALIGN_LEFT)).clicked() {
                    d.csv = None; // se suelta todo lo de la tabla
                } else if d.csv.as_mut().unwrap().ui(ui, &mut d.text, &d.path, d.readonly.is_some()) {
                    (d.dirty, d.changed) = (true, true);
                }
            } else if let Some(j) = self.split.filter(|&j| j < self.docs.len()) {
                // Editor dividido: el activo a la izquierda y otro (o el mismo) a la derecha.
                let names: Vec<String> = self.docs.iter().map(|d| d.name()).collect();
                let mut pick = j;
                let mut close = false;
                let active = self.active;
                let out = ui.columns(2, |c| {
                    c[1].horizontal(|ui| {
                        egui::ComboBox::from_id_salt("dividido").selected_text(&names[j]).show_index(ui, &mut pick, names.len(), |i| names[i].clone());
                        close = parts::icon_button(ui, ph::X, "Cerrar la división (Ctrl+\\)").clicked();
                    });
                    if j == active {
                        let d = &mut self.docs[active];
                        let out = editor(&mut c[0], d, &self.hl, &diags, &opts, &marks, current, &occ, 0);
                        editor(&mut c[1], d, &self.hl, &[], &opts, &[], None, &[], 1);
                        out
                    } else {
                        let (a, b) = if active < j { let (x, y) = self.docs.split_at_mut(j); (&mut x[active], &mut y[0]) } else { let (x, y) = self.docs.split_at_mut(active); (&mut y[0], &mut x[j]) };
                        let out = editor(&mut c[0], a, &self.hl, &diags, &opts, &marks, current, &occ, 0);
                        let diags_b = self.lsp.get(&b.path).map(|s| s.diagnostics(&b.path).to_vec()).unwrap_or_default();
                        editor(&mut c[1], b, &self.hl, &diags_b, &opts, &[], None, &[], 1);
                        out
                    }
                });
                self.split = if close { None } else { Some(pick) };
                cursor_rect = Some(out.0);
                typed = out.1;
                hovered = out.2;
            } else if let Some(d) = self.docs.get_mut(self.active) {
                let is_md = d.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown"));
                ui.horizontal(|ui| {
                    if is_md {
                        ui.toggle_value(&mut d.preview, "Vista previa");
                    }
                    if csv_view::is_csv(&d.path) && ui.button(format!("{} Ver como tabla", ph::TABLE)).clicked() {
                        d.csv = Some(Default::default());
                    }
                    let mut on = d.follow.as_ref().is_some_and(|f| f.on);
                    // De serie solo en registros y textos; en los demás, desde Ver › Seguir el archivo.
                    let loggy = d.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("log") || e.eq_ignore_ascii_case("txt"));
                    let tip = "Seguir el archivo: va leyendo lo que se añade al final (un registro, por ejemplo) y baja hasta ahí. Mientras, en solo lectura";
                    if (loggy || on) && ui.toggle_value(&mut on, format!("{} Seguir", ph::ARROW_LINE_DOWN)).on_hover_text(tip).changed() {
                        set_follow(d, on, &mut self.toasts);
                    }
                    if d.follow.as_ref().is_some_and(|f| f.partial) {
                        ui.weak("Archivo enorme: solo el final, en solo lectura");
                    }
                });
                let out = if is_md && d.preview {
                    ui.columns(2, |c| {
                        let out = editor(&mut c[0], d, &self.hl, &diags, &opts, &marks, current, &occ, 0);
                        let len = d.text.rope.len_bytes();
                        // El texto se copia solo cuando cambia, no en cada frame.
                        if len <= PREVIEW_MAX && d.preview_text.as_ref().is_none_or(|(v, _, _)| *v != d.text.version) {
                            let text = d.text.rope.to_string();
                            d.preview_text = Some((d.text.version, longest_block(&text), text));
                        }
                        if len > PREVIEW_MAX {
                            c[1].weak(format!("Sin vista previa: el archivo ocupa {:.1} MB y el máximo es {} MB.", len as f64 / 1048576.0, PREVIEW_MAX / 1048576));
                        } else if let Some((_, block, _)) = d.preview_text.as_ref().filter(|p| p.1 > PREVIEW_BLOCK) {
                            c[1].weak(format!("Sin vista previa: tiene una tabla o lista de {block} líneas seguidas y el máximo es {PREVIEW_BLOCK}; se pinta entera y llenaría la memoria."));
                        } else {
                            let text = &d.preview_text.as_ref().unwrap().2;
                            let opts = egui_commonmark::CommonMarkScrollOptions::default();
                            egui_commonmark::CommonMarkViewer::new().show_scrollable(c[1].make_persistent_id(("md", &d.path)), &mut c[1], &mut self.md, &opts, text);
                        }
                        out
                    })
                } else {
                    editor(ui, d, &self.hl, &diags, &opts, &marks, current, &occ, 0)
                };
                cursor_rect = Some(out.0);
                typed = out.1;
                hovered = out.2;
            }
        });

        self.hover_ui(ctx, hovered);
        self.assist(ctx, cursor_rect, typed);
        self.git_lines(ctx);
        if !self.docs.is_empty() {
            self.logo = None; // la textura del logo solo hace falta en la bienvenida
        }

        // Autocompletar al escribir: tras un punto, o al empezar una palabra.
        if typed && self.popup.is_none() {
            if let Some(d) = self.docs.get(self.active) {
                let c = d.cursor();
                let before: Vec<char> = (c.saturating_sub(2)..c).rev().map(|i| d.text.rope.char(i)).collect();
                let trigger = match before[..] {
                    ['.', ..] => true,
                    [c] => is_word(c),
                    [c, p] => is_word(c) && !is_word(p),
                    _ => false,
                };
                if trigger {
                    self.request(Req::Completion);
                }
            }
        }

        if let (Some(prefix), Some(rect)) = (self.popup_prefix(), cursor_rect) {
            let visible = self.visible_items(&prefix);
            let mut clicked = None;
            if let Some(p) = &self.popup {
                egui::Area::new(egui::Id::unique("autocompletar")).fixed_pos(rect.left_bottom()).order(egui::Order::Foreground).show(ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                            for (n, &i) in visible.iter().enumerate() {
                                let c = &p.items[i];
                                let r = ui.selectable_label(n == p.selected, format!("{}   {}", c.label, c.detail));
                                if n == p.selected { r.scroll_to_me(None) }
                                if r.clicked() { clicked = Some(i) }
                            }
                        });
                    });
                });
            }
            if let Some(i) = clicked {
                self.accept(i);
            }
        }
        self.toasts.show(ctx);
        // La petición de foco dura un frame: si su zona no se dibujó (sin archivos, panel cerrado), se olvida.
        self.zone_req = None;
    }
}

/// Entrada de menú con su icono y, a la derecha y atenuado, su atajo.
impl App {
    /// El arranque seguro y el informe del último cierre de golpe, cada uno en su ventanita hasta que se elige.
    fn notices(&mut self, ctx: &egui::Context) {
        self.guide(ctx);
        if self.safe && !self.safe_dismissed {
            let mut normal = false;
            egui::Window::new(format!("{} Arranque seguro", ph::SHIELD_CHECK)).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_TOP, [0.0, 60.0]).show(ctx, |ui| {
                ui.set_max_width(420.0);
                ui.label("Las dos últimas veces Forja no llegó a abrirse. Esta vez ha arrancado sin extensiones y sin las pestañas de la sesión, que siguen guardadas.");
                ui.horizontal(|ui| {
                    normal = ui.button("Volver a lo normal").on_hover_text("Cierra Forja y la abre otra vez como siempre").clicked();
                    if ui.button("Seguir así").clicked() {
                        self.safe_dismissed = true;
                    }
                });
            });
            if normal {
                // Al cerrar no se guarda la sesión (sigue la de antes), y el arranque nuevo ya no es seguro.
                if let Ok(exe) = std::env::current_exe() {
                    let _ = spawn_free(&exe);
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        // Después del informe de cierre, si lo hay: las dos ventanitas van en el centro.
        if let Some(mut desktop) = self.ask_install.filter(|_| self.crash_report.is_none()) {
            let mut pick = None;
            egui::Window::new(format!("{} ¿Instalar Forja en este equipo?", ph::DOWNLOAD_SIMPLE)).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                ui.set_max_width(440.0);
                let dir = install::target().and_then(|t| t.parent().map(|p| p.display().to_string())).unwrap_or_default();
                ui.label(format!("Forja se copia en {dir}, con acceso en el menú Inicio y en «Abrir con». Se desinstala desde Configuración › Aplicaciones. No hace falta ser administrador."));
                ui.checkbox(&mut desktop, "Acceso también en el escritorio");
                ui.horizontal(|ui| {
                    if ui.button("Instalar").clicked() {
                        pick = Some(1);
                    }
                    if ui.button("Ahora no").clicked() {
                        pick = Some(2);
                    }
                    if ui.button("No volver a preguntar").on_hover_text("Se puede instalar más tarde desde Ajustes › General").clicked() {
                        pick = Some(3);
                    }
                });
            });
            self.ask_install = Some(desktop);
            match pick {
                Some(1) => {
                    self.ask_install = None;
                    self.install(ctx, desktop);
                }
                Some(2) => self.ask_install = None,
                Some(3) => {
                    self.ask_install = None;
                    self.settings.muted.push("instalar".into());
                    if let Err(e) = self.settings.save() {
                        self.toasts.fail("No se pudieron guardar los ajustes", e);
                    }
                }
                _ => {}
            }
        }
        if let Some((v, exe)) = self.updated.clone() {
            let mut pick = None;
            egui::Window::new(format!("{} Forja {v} está lista", ph::ARROW_CLOCKWISE)).collapsible(false).resizable(false).anchor(egui::Align2::RIGHT_BOTTOM, [-16.0, -40.0]).show(ctx, |ui| {
                ui.set_max_width(360.0);
                ui.label("¿Reiniciar ahora? Vuelven las pestañas y lo que no estaba guardado. Si no, la versión nueva se usa la próxima vez que abras Forja.");
                ui.horizontal(|ui| {
                    if ui.button("Reiniciar ahora").clicked() {
                        pick = Some(true);
                    }
                    if ui.button("Más tarde").clicked() {
                        pick = Some(false);
                    }
                });
            });
            match pick {
                Some(true) => {
                    self.settings.session = self.snapshot();
                    let _ = self.settings.save();
                    match spawn_free(&exe) {
                        Ok(_) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                        Err(e) => self.toasts.fail("No se pudo abrir la versión nueva", e),
                    }
                    self.updated = None;
                }
                Some(false) => self.updated = None,
                None => {}
            }
        }
        let Some(text) = self.crash_report.clone() else { return };
        let mut done = None;
        egui::Window::new(format!("{} Forja se cerró de golpe", ph::WARNING)).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.set_max_width(460.0);
            ui.label("La última vez Forja falló y se cerró. Si mandas este informe, ayudas a arreglarlo. Solo lleva lo de abajo: ningún archivo tuyo ni clave.");
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.add(egui::Label::new(egui::RichText::new(&text).monospace().small()).selectable(true));
            });
            let (mail, issue) = crash::links(&text, settings::UPDATES_REPO);
            ui.horizontal(|ui| {
                if ui.button(format!("{} Mandar por correo", ph::ENVELOPE)).clicked() {
                    done = Some(Some(mail));
                }
                if ui.button(format!("{} Abrir aviso en GitHub", ph::GITHUB_LOGO)).clicked() {
                    done = Some(Some(issue));
                }
                if ui.button("No mandar").clicked() {
                    done = Some(None);
                }
            });
        });
        if let Some(url) = done {
            if let Some(u) = url {
                ctx.open_url(egui::OpenUrl::new_tab(u));
            }
            crash::forget();
            self.crash_report = None;
        }
    }
}

impl App {
    /// «Actualizar» en la campana, la descarga en marcha y, al acabar, «¿Reiniciar ahora?».
    fn update_poll(&mut self) {
        if std::mem::take(&mut self.toasts.update_clicked) && self.updating.is_none() {
            match self.release.as_ref().and_then(|r| r.asset.clone()) {
                Some((url, sha)) => {
                    self.toasts.add("Bajando la versión nueva de Forja…");
                    self.updating = Some(job::Job::spawn("Bajando la versión nueva", self.lsp.wake.clone(), move |_| update::download(&url, &sha)));
                }
                None => self.toasts.error(format!("Esa versión no trae Forja para este sistema: mírala en github.com/{}/releases", settings::UPDATES_REPO)),
            }
        }
        if let Some(r) = self.updating.as_ref().and_then(|j| j.take()) {
            self.updating = None;
            match r {
                Ok(exe) => {
                    let v = self.release.take().map(|r| r.version).unwrap_or_default();
                    self.toasts.update = None;
                    self.bell_open = false; // si no, su lista tapa «¿Reiniciar ahora?»
                    self.updated = Some((v, exe));
                }
                Err(e) => self.toasts.fail("No se pudo actualizar Forja", e),
            }
        }
    }

    /// Instala Forja y se cambia a la instalada: guarda antes la sesión para que la nueva abra lo mismo.
    pub(crate) fn install(&mut self, ctx: &egui::Context, desktop: bool) {
        match install::install(desktop) {
            Ok(exe) => {
                self.settings.session = self.snapshot();
                let _ = self.settings.save();
                match spawn_free(&exe) {
                    Ok(_) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                    Err(e) => self.toasts.fail(format!("Instalada en {}, pero no se pudo abrir", exe.display()), e),
                }
            }
            Err(e) => self.toasts.fail("No se pudo instalar Forja", e),
        }
    }
}

/// Empieza o deja de seguir el archivo de la pestaña (botón «Seguir» y Ver › Seguir el archivo).
fn set_follow(d: &mut Doc, on: bool, toasts: &mut parts::Toasts) {
    let partial = d.follow.as_ref().is_some_and(|f| f.partial);
    if on && d.dirty {
        toasts.error("Guarda antes los cambios: al seguir el archivo se lee del disco");
    } else if on {
        // Desde lo que hay en disco ahora: lo de antes ya está en la pestaña.
        d.follow = Some(doc::Follow { on, len: doc::file_len(&d.path), partial });
        d.reveal = Some((d.text.len(), d.text.len()));
    } else {
        d.follow = partial.then_some(doc::Follow { on, len: 0, partial });
        d.mtime = doc::mtime(&d.path);
    }
}

fn item(ui: &mut egui::Ui, icon: &str, text: &str, keys: &str) -> bool {
    let b = egui::Button::new(format!("{icon}  {text}")).shortcut_text(keys::label(keys));
    ui.add(b).clicked()
}

/// La guía de F1: índice de sus apartados (`## `) a la izquierda y el texto formateado a la derecha. Ctrl+F busca
/// en el texto de la pestaña y cada coincidencia lleva a su apartado.
fn help_view(ui: &mut egui::Ui, d: &mut Doc, md: &mut egui_commonmark::CommonMarkCache) {
    if d.preview_text.is_none() {
        d.preview_text = Some((d.text.version, 0, d.text.rope.to_string()));
    }
    let text = &d.preview_text.as_ref().unwrap().2;
    // Apartados: (byte donde empieza, título).
    let mut parts = vec![(0, text.lines().next().unwrap_or("").trim_start_matches("# ").to_owned())];
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        if let Some(t) = line.strip_prefix("## ") {
            parts.push((at, t.trim().to_owned()));
        }
        at += line.len();
    }
    let section = |byte: usize| parts.iter().rposition(|p| p.0 <= byte).unwrap_or(0);
    let mut target = d.reveal.take().map(|(a, b)| {
        d.text.select(0, a, b);
        section(d.text.rope.char_to_byte(a))
    });
    let current = section(d.text.rope.char_to_byte(d.cursor()));
    egui::Panel::left("ayuda-indice").resizable(false).default_size(230.0).show(ui, |ui| {
        egui::ScrollArea::vertical().id_salt("ayuda-indice").show(ui, |ui| {
            for (i, (start, title)) in parts.iter().enumerate() {
                if ui.selectable_label(i == current, title).clicked() {
                    target = Some(i);
                    let c = d.text.rope.byte_to_char(*start);
                    d.text.select(0, c, c);
                }
            }
        });
    });
    egui::ScrollArea::vertical().id_salt("ayuda").auto_shrink(false).show(ui, |ui| {
        ui.set_max_width(780.0); // líneas cortas, que se leen mejor
        for (i, (start, _)) in parts.iter().enumerate() {
            let end = parts.get(i + 1).map_or(text.len(), |p| p.0);
            let r = ui.scope(|ui| egui_commonmark::CommonMarkViewer::new().show(ui, md, &text[*start..end])).response;
            if target == Some(i) {
                ui.scroll_to_rect(r.rect, Some(egui::Align::TOP));
            }
        }
    });
}

fn severity_color(s: u8) -> egui::Color32 {
    match s {
        1 => egui::Color32::from_rgb(230, 70, 70),
        2 => egui::Color32::from_rgb(220, 160, 40),
        _ => egui::Color32::from_rgb(90, 140, 230),
    }
}

/// Carácter de una línea y columna (desde 0), ajustadas a lo que hay.
fn line_col(r: &Rope, line: usize, col: usize) -> usize {
    let line = line.min(r.len_lines() - 1);
    r.line_to_char(line) + col.min(forja_core::line_len(r, line))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_longest_markdown_block() {
        assert_eq!(longest_block("# Título\n\n| a |\n| b |\n| c |\n\ntexto\n"), 3);
        assert_eq!(longest_block(""), 0);
    }

    #[test]
    fn snippet_stops_in_tab_order() {
        // «for (i = 0; i < n; i++)» con el hueco 1 tres veces, el 2 y el final ($0) en 9.
        let stops = [(1, 5, 6), (1, 12, 13), (2, 16, 17), (1, 19, 20), (0, 27, 27)];
        let mut g = stop_groups(&stops, |i| 100 + i, 130);
        assert_eq!(g, [vec![(105, 106), (112, 113), (119, 120)], vec![(116, 117)], vec![(127, 127)]]);
        // Se escribe «idx» en el hueco 1: 3 sitios × 2 caracteres más. El 2 tiene dos sitios del 1 delante.
        assert!(shift_groups(&mut g, 0, 6));
        assert_eq!(g[1], [(120, 121)]);
        assert_eq!(g[2], [(133, 133)], "el final tiene los tres delante");
        assert!(!shift_groups(&mut g, 0, 1), "un carácter suelto no se reparte entre tres: se escribió fuera");
        assert_eq!(stop_groups(&[(3, 0, 1)], |i| i, 9), [vec![(0, 1)], vec![(9, 9)]], "sin $0, se acaba al final");
    }

    #[test]
    fn new_names_stay_inside() {
        let tmp = std::env::temp_dir();
        assert_eq!(new_path(&tmp, " src/nuevo.rs "), Ok(tmp.join("src/nuevo.rs")));
        assert!(new_path(&tmp, "../fuera.txt").is_err() && new_path(&tmp, "C:\\x.txt").is_err() && new_path(&tmp, "a?.txt").is_err());
        assert_eq!(new_path(&tmp, "  "), Err("Escribe el nombre"));
        assert_eq!(new_path(tmp.parent().unwrap(), tmp.file_name().unwrap().to_str().unwrap()), Err("Ya existe uno con ese nombre"));
    }

    #[test]
    fn dirs_first_then_name() {
        let tmp = std::env::temp_dir().join("forja_test_tree");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("zeta")).unwrap();
        fs::create_dir_all(tmp.join(".git")).unwrap();
        fs::write(tmp.join("Alfa.txt"), "").unwrap();
        fs::write(tmp.join("beta.txt"), "").unwrap();
        let names: Vec<_> = read_dir_sorted(&tmp)
            .into_iter()
            .map(|(p, _)| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["zeta", "Alfa.txt", "beta.txt"]);
        fs::remove_dir_all(&tmp).unwrap();
    }
}
