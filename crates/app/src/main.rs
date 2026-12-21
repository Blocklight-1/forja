//! Ventana de Forja: árbol de carpetas, pestañas y editor.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod disk;
mod edit;
mod ext;
mod git;
mod look;
mod parts;
mod search;
mod seti;
mod view;

use eframe::egui;
use forja_config::{Settings, Side, chats};
use parts::ph;
use rfd::{FileDialog, MessageButtons, MessageDialog, MessageDialogResult};
use egui::text::{CCursor, CCursorRange};
use disk::{Disk, Warn};
use forja_core::{Buffer, Rope, from_lsp, lsp_pos};
use forja_lsp::{Completion, Event};
use view::{Opts, editor};
use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

/// Mete a Forja en un Job Object que mata a todos sus descendientes cuando Forja muere, aunque sea
/// de golpe (cuelgue, Administrador de tareas). Sin esto, flutter run y los servidores LSP quedarían vivos.
#[cfg(windows)]
fn kill_children_on_exit() {
    use windows_sys::Win32::System::{JobObjects::*, Threading::GetCurrentProcess};
    // SAFETY: llamadas Win32 con punteros a una estructura local del tamaño que se indica.
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let size = size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
        SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const info).cast(), size);
        AssignProcessToJobObject(job, GetCurrentProcess());
        // El handle no se cierra: lo cierra Windows al morir Forja, y entonces mata a los hijos.
    }
}

/// Posición de la ventana con las funciones de Windows: conservan el monitor, el tamaño sin maximizar y si estaba
/// maximizada aunque se movió así a otro monitor (Win+Mayús+→), y si ese monitor ya no está, la traen a uno que sí.
#[cfg(windows)]
mod placement {
    use windows_sys::Win32::{
        Foundation::{HWND, POINT, RECT},
        UI::WindowsAndMessaging::*,
    };

    pub fn visible(hwnd: HWND) -> bool {
        unsafe { IsWindowVisible(hwnd) != 0 }
    }

    pub fn maximize(hwnd: HWND) {
        unsafe { ShowWindow(hwnd, SW_MAXIMIZE) };
    }

    pub fn hwnd(frame: &eframe::Frame) -> Option<HWND> {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        match frame.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(h) => Some(h.hwnd.get() as HWND),
            _ => None,
        }
    }

    /// `[maximizada, izquierda, arriba, derecha, abajo]`.
    pub fn get(hwnd: HWND) -> Option<[i32; 5]> {
        let mut wp: WINDOWPLACEMENT = unsafe { std::mem::zeroed() };
        wp.length = size_of::<WINDOWPLACEMENT>() as u32;
        if unsafe { GetWindowPlacement(hwnd, &mut wp) } == 0 {
            return None;
        }
        // Si se cerró minimizada, vuelve como estaba antes de minimizarla.
        let max = wp.showCmd == SW_SHOWMAXIMIZED as u32 || wp.showCmd == SW_SHOWMINIMIZED as u32 && wp.flags & WPF_RESTORETOMAXIMIZED != 0;
        let r = wp.rcNormalPosition;
        Some([max as i32, r.left, r.top, r.right, r.bottom])
    }

    /// Soltar Alt sola no mete la ventana en el modo menú del sistema (Windows se quedaba la tecla siguiente);
    /// Forja usa ese Alt para su propia barra de menús. Alt+Espacio sigue abriendo el menú de la ventana.
    pub fn no_alt_menu(hwnd: HWND) {
        use windows_sys::Win32::{
            Foundation::{LPARAM, LRESULT, WPARAM},
            UI::Shell::{DefSubclassProc, SetWindowSubclass},
        };
        unsafe extern "system" fn proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
            if msg == WM_SYSCOMMAND && (w & 0xFFF0) == SC_KEYMENU as usize && l == 0 {
                return 0;
            }
            unsafe { DefSubclassProc(h, msg, w, l) }
        }
        unsafe { SetWindowSubclass(hwnd, Some(proc), 1, 0) };
    }

    /// Pone la posición y el tamaño sin mostrar la ventana (eframe la muestra tras el primer frame).
    pub fn set(hwnd: HWND, [_, left, top, right, bottom]: [i32; 5]) {
        let wp = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            flags: 0,
            showCmd: SW_HIDE as u32,
            ptMinPosition: POINT { x: -1, y: -1 },
            ptMaxPosition: POINT { x: -1, y: -1 },
            rcNormalPosition: RECT { left, top, right, bottom },
        };
        unsafe { SetWindowPlacement(hwnd, &wp) };
    }
}

fn main() -> eframe::Result {
    #[cfg(windows)]
    kill_children_on_exit();
    let icon = egui::IconData { rgba: include_bytes!("../assets/forja-64.rgba").to_vec(), width: 64, height: 64 };
    let options = eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_icon(icon), ..Default::default() };
    eframe::run_native(
        "Forja",
        options,
        Box::new(|cc| {
            let mut app = App { settings: Settings::load(), ..Default::default() };
            look::apply(&cc.egui_ctx, &app.settings);
            app.load_extensions();
            app.side_open = app.settings.look.explorer != Side::Hidden;
            app.chat.model = app.settings.default_model.as_deref().and_then(|m| m.split_once('/')).map(|(p, m)| (p.into(), m.into()));
            // El hilo de cada servidor LSP despierta la ventana cuando llega algo.
            let ctx = cc.egui_ctx.clone();
            app.lsp.wake = Arc::new(move || ctx.request_repaint());
            // Con un archivo o carpeta en la orden, solo eso; si no, la carpeta y las pestañas de la última vez.
            if let Some(arg) = std::env::args_os().nth(1).map(PathBuf::from) {
                if arg.is_dir() { app.set_root(arg) } else { app.open(arg) }
            } else {
                let s = std::mem::take(&mut app.settings.session);
                if let Some(root) = s.root.filter(|r| r.is_dir()) {
                    app.set_root(root);
                }
                for f in s.files.into_iter().filter(|f| f.is_file()) {
                    app.show(f);
                }
                app.active = s.active.min(app.docs.len().saturating_sub(1));
                (app.back, app.fwd) = Default::default();
            }
            Ok(Box::new(app))
        }),
    )
}

struct Doc {
    path: PathBuf,
    /// Texto, cursores de cada vista, pliegues y deshacer.
    text: Buffer,
    /// Solo lectura hasta que se pulse «Editar igualmente»: UTF-8 roto o binario.
    readonly: Option<Warn>,
    colors: forja_syntax::Colors,
    /// Caracteres de la línea más larga vista, para el ancho de la barra de desplazamiento.
    wide: usize,
    disk: Disk,
    dirty: bool,
    preview: bool,
    /// Mover el cursor aquí y hacerlo visible en el próximo frame.
    goto: Option<usize>,
    /// Seleccionar este rango y hacerlo visible sin quitar el foco a quien lo tenga (buscar).
    reveal: Option<(usize, usize)>,
    /// Texto de la vista previa de Markdown y la versión de la que salió.
    preview_text: Option<(u64, usize, String)>,
    /// Hay cambios que el servidor LSP aún no conoce.
    changed: bool,
    /// Fecha del archivo en disco cuando se leyó o guardó, para notar cambios de fuera.
    mtime: Option<std::time::SystemTime>,
    /// Cambió en disco mientras tenía cambios sin guardar aquí.
    conflict: bool,
    /// Es la guía de F1: se lee, no se edita ni se guarda.
    help: bool,
}

fn mtime(path: &Path) -> Option<std::time::SystemTime> {
    fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Huecos de un snippet que se recorren con Tab: grupos (un hueco repetido son varios sitios que se editan a la
/// vez con varios cursores) en el orden de recorrido, el grupo en que se está y el largo del texto al llegar a él.
struct SnipRun {
    path: PathBuf,
    groups: Vec<Vec<(usize, usize)>>,
    at: usize,
    len0: usize,
}

/// Grupos de huecos en el orden de Tab: 1, 2, 3… y el 0 el último (si no hay 0, el final del snippet). `at` dice
/// dónde acaba en el documento cada carácter del snippet (tras ajustar la sangría).
fn stop_groups(stops: &[(u32, usize, usize)], at: impl Fn(usize) -> usize, end: usize) -> Vec<Vec<(usize, usize)>> {
    let mut ids: Vec<u32> = stops.iter().map(|s| s.0).filter(|&i| i > 0).collect();
    ids.sort_unstable();
    ids.dedup();
    ids.push(0);
    ids.iter()
        .map(|&i| {
            let mut g: Vec<(usize, usize)> = stops.iter().filter(|s| s.0 == i).map(|s| (at(s.1), at(s.2))).collect();
            g.sort_unstable();
            if g.is_empty() { vec![(end, end)] } else { g }
        })
        .collect()
}

/// Tras escribir `delta` caracteres en total en el grupo `cur` (repartidos por igual entre sus sitios), mueve los
/// grupos de después. `false` si no cuadra (se escribió fuera de los huecos): entonces se deja de recorrer.
fn shift_groups(groups: &mut [Vec<(usize, usize)>], cur: usize, delta: isize) -> bool {
    let k = groups[cur].len() as isize;
    if delta % k != 0 {
        return false;
    }
    let (done, rest) = groups.split_at_mut(cur + 1);
    let mine = &done[cur];
    for (a, b) in rest.iter_mut().flatten() {
        let before = mine.iter().filter(|r| r.1 <= *a).count() as isize * (delta / k);
        (*a, *b) = ((*a as isize + before) as usize, (*b as isize + before) as usize);
    }
    true
}

/// Lista de autocompletado abierta. `start` es dónde empieza la palabra que se completa.
struct Popup {
    path: PathBuf,
    start: usize,
    items: Vec<Completion>,
    selected: usize,
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Extensiones de archivo de los lenguajes de VS Code más habituales, para los snippets de extensiones que no
/// declaran su lenguaje (el lenguaje lo pone VS Code).
const LANG_EXTS: &[(&str, &str)] = &[
    ("rust", "rs"), ("dart", "dart"), ("python", "py pyw"), ("javascript", "js mjs cjs"), ("typescript", "ts mts cts"),
    ("javascriptreact", "jsx"), ("typescriptreact", "tsx"), ("java", "java"), ("kotlin", "kt kts"), ("c", "c h"),
    ("cpp", "cpp cc cxx hpp hh"), ("csharp", "cs"), ("go", "go"), ("php", "php"), ("ruby", "rb"), ("swift", "swift"),
    ("html", "html htm"), ("css", "css"), ("scss", "scss"), ("json", "json"), ("yaml", "yaml yml"), ("markdown", "md"),
    ("shellscript", "sh bash"), ("powershell", "ps1 psm1"), ("sql", "sql"), ("lua", "lua"), ("xml", "xml"),
];

/// Topes de la vista previa de Markdown. Solo se pintan los bloques visibles, pero una tabla o lista es un solo
/// bloque y se pinta entera (una tabla de 150 000 filas llenaba más de 1,5 GB; una de 11 000, 160 MB).
const PREVIEW_MAX: usize = 1024 * 1024;
const PREVIEW_BLOCK: usize = 2000;

/// Líneas seguidas sin una en blanco del bloque más largo (tabla, lista…).
fn longest_block(text: &str) -> usize {
    let (mut run, mut max) = (0, 0);
    for line in text.lines() {
        run = if line.trim().is_empty() { 0 } else { run + 1 };
        max = max.max(run);
    }
    max
}

/// Inicio (en caracteres) de la palabra que acaba en `cursor`.
fn word_start(r: &Rope, cursor: usize) -> usize {
    let mut i = cursor.min(r.len_chars());
    while i > 0 && is_word(r.char(i - 1)) {
        i -= 1;
    }
    i
}

/// Aplica ediciones LSP (formato, renombrar) a un documento abierto como un paso que se puede deshacer.
fn apply_lsp(d: &mut Doc, edits: &[forja_lsp::Edit]) {
    let r = &d.text.rope;
    let changes = edits.iter().map(|e| (from_lsp(r, e.start), from_lsp(r, e.end), e.text.clone())).collect();
    d.text.replace(0, changes);
    (d.dirty, d.changed) = (true, true);
}

impl Doc {
    fn new(path: PathBuf, text: &str, disk: Disk, readonly: Option<Warn>) -> Doc {
        let mtime = mtime(&path);
        let text = Buffer::new(text);
        Doc { path, text, readonly, colors: Default::default(), wide: 0, disk, dirty: false, preview: false, goto: None, reveal: None, preview_text: None, changed: false, mtime, conflict: false, help: false }
    }

    /// Cursor principal de la vista de la izquierda.
    fn cursor(&self) -> usize {
        self.text.primary(0).head
    }

    /// Recarga el texto del disco si es distinto (como un paso que se puede deshacer). `true` si cambió.
    fn reload(&mut self, text: &str, disk: Disk) -> bool {
        self.disk = disk;
        if self.text.rope == text {
            return false;
        }
        self.text.set_text(0, text);
        self.changed = true;
        true
    }

    fn name(&self) -> String {
        self.path.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }

    fn save(&mut self) -> io::Result<()> {
        if self.readonly.is_some() {
            return Err(io::Error::other("está en solo lectura; pulsa «Editar igualmente» arriba del editor si quieres guardarlo"));
        }
        disk::write(&self.path, &self.text.rope.to_string(), self.disk)?;
        self.dirty = false;
        self.conflict = false;
        self.mtime = mtime(&self.path);
        Ok(())
    }
}

#[derive(Default)]
struct App {
    /// Ventana de Windows, para guardar y restaurar su posición.
    #[cfg(windows)]
    hwnd: Option<windows_sys::Win32::Foundation::HWND>,
    /// Maximizar en cuanto la ventana sea visible (estaba maximizada al cerrar).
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
    term_input: String,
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
    history: Option<(PathBuf, Result<Vec<git::Commit>, String>)>,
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
    /// Al abrir: el archivo aún no está en una pestaña.
    Binary(PathBuf, String, Disk),
    /// Al pulsar «Editar igualmente».
    EditBinary(PathBuf),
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
}

enum Page {
    General,
    Extensions,
    Look(look::Page),
    Models(ModelsPage),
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

fn read_dir_sorted(dir: &Path) -> Vec<(PathBuf, bool)> {
    let mut v: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name() != ".git")
        .map(|e| (e.path(), e.file_type().is_ok_and(|t| t.is_dir())))
        .collect();
    v.sort_by_key(|(p, is_dir)| (!is_dir, p.file_name().unwrap_or_default().to_string_lossy().to_lowercase()));
    v
}

impl App {
    fn open(&mut self, path: PathBuf) {
        if self.docs.get(self.active).is_none_or(|d| d.path != path) {
            self.mark();
        }
        self.show(path);
    }

    /// Lleva a la pestaña del archivo (abriéndolo si hace falta) sin apuntarlo en el historial de Alt+←.
    fn show(&mut self, path: PathBuf) {
        self.settings_open = false; // abrir un archivo vuelve al editor
        if let Some(i) = self.docs.iter().position(|d| d.path == path) {
            self.active = i;
            return;
        }
        match disk::read(&path) {
            Ok((text, disk, Some(Warn::Binary))) if !self.muted("binario") => {
                (self.modal, self.modal_mute) = (Some(Modal::Binary(path, text, disk)), false);
            }
            Ok((text, disk, warn)) => {
                forja_config::remember(&mut self.settings.recent_files, &path);
                self.docs.push(Doc::new(path, &text, disk, warn));
                self.active = self.docs.len() - 1;
            }
            Err(e) => self.toasts.error(&format!("No se pudo abrir {}: {e}", path.display())),
        }
    }

    /// Pide el nombre de un archivo o carpeta nuevos. Se crea junto al archivo activo si está en la carpeta abierta;
    /// si no, en la carpeta abierta.
    fn new_item(&mut self, folder: bool) {
        let Some(root) = self.root.clone() else {
            return self.toasts.error("Abre antes una carpeta (Ctrl+Mayús+O) para crear archivos en ella.");
        };
        let here = self.docs.get(self.active).and_then(|d| d.path.parent()).filter(|p| p.starts_with(&root));
        self.new_in = here.map_or(root, Path::to_path_buf);
        self.palette = Some(Palette::new(Mode::New(folder), String::new()));
    }

    fn create(&mut self, path: PathBuf, folder: bool) {
        let made = if folder {
            fs::create_dir_all(&path)
        } else {
            fs::create_dir_all(path.parent().unwrap_or(&path)).and_then(|()| fs::File::create_new(&path).map(drop))
        };
        if let Err(e) = made {
            return self.toasts.error(format!("No se pudo crear {}: {e}", path.display()));
        }
        // Que se vea en el árbol: se releen las carpetas y se despliegan las que lo contienen.
        self.dirs.clear();
        let root = self.root.clone().unwrap_or_default();
        for a in path.ancestors().skip(1).take_while(|a| a.starts_with(&root) && *a != root) {
            self.expanded.insert(a.to_path_buf());
        }
        if folder {
            self.expanded.insert(path);
        } else {
            self.open(path);
        }
    }

    /// Cambia de pestaña apuntando de dónde se viene.
    fn activate(&mut self, i: usize) {
        if i != self.active {
            self.mark();
            self.active = i;
        }
    }

    /// Apunta dónde está el cursor antes de un salto, para volver con Alt+←.
    fn mark(&mut self) {
        let Some(d) = self.docs.get(self.active) else { return };
        let here = (d.path.clone(), d.cursor());
        if self.back.last() != Some(&here) {
            self.back.push(here);
        }
        // shortcut: las posiciones son caracteres y no siguen a las ediciones posteriores; si molesta, guardar línea y columna.
        if self.back.len() > 100 {
            self.back.remove(0);
        }
        self.fwd.clear();
    }

    /// Alt+← (`back`) o Alt+→: al sitio anterior o siguiente del historial.
    fn go(&mut self, back: bool) {
        let (from, to) = if back { (&mut self.back, &mut self.fwd) } else { (&mut self.fwd, &mut self.back) };
        let Some((path, pos)) = from.pop() else { return };
        if let Some(d) = self.docs.get(self.active) {
            to.push((d.path.clone(), d.cursor()));
        }
        self.show(path.clone());
        if let Some(d) = self.docs.get_mut(self.active).filter(|d| d.path == path) {
            d.goto = Some(pos.min(d.text.len()));
        }
    }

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

    fn save_active(&mut self) {
        if let Some(d) = self.docs.get_mut(self.active).filter(|d| !d.help) {
            match d.save() {
                Ok(()) => self.toasts.add(format!("Guardado {}", d.name())),
                Err(e) => self.toasts.error(&format!("No se pudo guardar {}: {e}", d.path.display())),
            }
        }
        self.git_refresh();
    }

    /// Pregunta qué hacer con cambios sin guardar. `true` = se puede cerrar.
    fn confirm_discard(&mut self, i: usize) -> bool {
        let d = &mut self.docs[i];
        if !d.dirty {
            return true;
        }
        let answer = MessageDialog::new()
            .set_title("Forja")
            .set_description(format!("¿Guardar los cambios de {}?", d.name()))
            .set_buttons(MessageButtons::YesNoCancel)
            .show();
        match answer {
            MessageDialogResult::Yes => match d.save() {
                Ok(()) => true,
                Err(e) => {
                    self.toasts.error(&format!("No se pudo guardar {}: {e}", d.path.display()));
                    false
                }
            },
            MessageDialogResult::No => true,
            _ => false,
        }
    }

    fn close(&mut self, i: usize) {
        if self.confirm_discard(i) {
            let d = self.docs.remove(i);
            self.split = self.split.and_then(|j| if j == i { None } else { Some(if j > i { j - 1 } else { j }) });
            if let Some(s) = self.lsp.get(&d.path) {
                s.close(&d.path);
            }
            if self.active >= i && self.active > 0 {
                self.active -= 1;
            }
        }
    }

    fn set_root(&mut self, dir: PathBuf) {
        forja_config::remember(&mut self.settings.recent_folders, &dir);
        self.dirs.clear();
        self.root = Some(dir);
        self.search.hits.clear();
        self.git_refresh();
    }

    fn open_folder_dialog(&mut self) {
        if let Some(dir) = FileDialog::new().pick_folder() {
            self.set_root(dir);
        }
    }

    /// Abre un archivo y pone el cursor en esa línea y columna (desde 0, columna en caracteres).
    fn open_at(&mut self, path: PathBuf, line: usize, col: usize) {
        self.mark();
        self.open(path.clone());
        if let Some(d) = self.docs.get_mut(self.active).filter(|d| d.path == path) {
            d.goto = Some(line_col(&d.text.rope, line, col));
        }
    }

    /// Vuelve a leer del disco los archivos abiertos sin cambios (tras un reemplazo, un pull o un cambio de rama).
    fn reload_clean(&mut self) {
        for d in self.docs.iter_mut().filter(|d| !d.dirty) {
            if let Ok((text, disk, _)) = disk::read(&d.path) {
                d.reload(&text, disk);
                d.mtime = mtime(&d.path);
            }
        }
        self.dirs.clear();
    }

    fn open_file_dialog(&mut self) {
        if let Some(f) = FileDialog::new().pick_file() {
            self.open(f);
        }
    }

    fn tree(&mut self, ui: &mut egui::Ui, dir: &Path, depth: usize, parent: Option<egui::Id>) {
        let entries = self.dirs.entry(dir.to_path_buf()).or_insert_with(|| read_dir_sorted(dir)).clone();
        let active = self.docs.get(self.active).map(|d| d.path.clone());
        for (path, is_dir) in entries {
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let open = is_dir && self.expanded.contains(&path);
            let r = ui.push_id(&path, |ui| parts::tree_row(ui, depth, &path, &name, active.as_ref() == Some(&path), is_dir.then_some(open))).inner;
            // Con teclado: ↑↓ (las mueve egui), → abre la carpeta, ← la cierra o sube a la carpeta de arriba.
            if r.has_focus() {
                let (left, right) = ui.input_mut(|i| (i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft), i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight)));
                if right && is_dir && !open {
                    self.expanded.insert(path.clone());
                } else if left && open {
                    self.expanded.remove(&path);
                } else if let (true, Some(p)) = (left, parent) {
                    ui.memory_mut(|m| m.request_focus(p));
                }
            }
            if r.clicked() {
                if !is_dir {
                    self.open(path.clone());
                } else if open {
                    self.expanded.remove(&path);
                } else {
                    self.expanded.insert(path.clone());
                }
            }
            if open {
                self.tree(ui, &path, depth + 1, Some(r.id));
            }
        }
    }

    /// Abre en el servidor LSP los documentos nuevos y le manda los cambios pendientes.
    fn sync_lsp(&mut self) {
        self.lsp.folder = self.root.clone();
        for d in &mut self.docs {
            if let Some((s, lang)) = self.lsp.server(&d.path) {
                if !s.is_open(&d.path) {
                    s.open(&d.path, &lang, &d.text.rope.to_string());
                } else if d.changed {
                    s.change(&d.path, &d.text.rope.to_string());
                }
            }
            d.changed = false;
        }
    }

    fn request(&mut self, req: Req) {
        self.sync_lsp(); // el servidor tiene que ver el texto actual antes de contestar
        let Some(d) = self.docs.get(self.active) else { return };
        let pos = lsp_pos(&d.text.rope, d.cursor());
        let Some(s) = self.lsp.get(&d.path) else {
            // Sin servidor de lenguaje, la lista lleva solo los snippets de las extensiones.
            if matches!(req, Req::Completion) {
                let (path, start) = (d.path.clone(), word_start(&d.text.rope, d.cursor()));
                let items = self.snippet_items(&path);
                if !items.is_empty() {
                    self.popup = Some(Popup { path, start, items, selected: 0 });
                }
            }
            return;
        };
        match req {
            Req::Completion => s.completion(&d.path, pos),
            Req::Definition => s.definition(&d.path, pos),
            Req::Format => s.formatting(&d.path),
            Req::Rename(name) => s.rename(&d.path, pos, &name),
            Req::References => s.references(&d.path, pos),
        }
    }

    /// Aplica a cada archivo los cambios de un renombrado: en memoria si está abierto, en disco si no.
    fn apply_rename(&mut self, changes: Vec<(PathBuf, Vec<forja_lsp::Edit>)>) {
        let (mut files, mut edits) = (0, 0);
        for (path, list) in changes.into_iter().filter(|c| !c.1.is_empty()) {
            edits += list.len();
            files += 1;
            if let Some(d) = self.docs.iter_mut().find(|d| d.path == path) {
                apply_lsp(d, &list);
            } else if let Ok((mut text, disk, None)) = disk::read(&path) {
                forja_lsp::apply_edits(&mut text, &list);
                if let Err(e) = disk::write(&path, &text, disk) {
                    self.toasts.error(&format!("No se pudo escribir {}: {e}", path.display()));
                }
            }
        }
        self.toasts.add(format!("Renombrado: {edits} cambios en {files} archivos"));
    }

    /// Las referencias van a la lista de resultados de la barra lateral.
    fn show_references(&mut self, refs: Vec<(PathBuf, forja_lsp::Pos)>) {
        let hits: Vec<search::Hit> = refs
            .into_iter()
            .map(|(path, (l, c))| {
                let text = match self.docs.iter().find(|d| d.path == path) {
                    Some(d) => d.text.rope.to_string(),
                    None => fs::read_to_string(&path).unwrap_or_default(),
                };
                let line = text.lines().nth(l as usize).unwrap_or("").to_owned();
                let col = forja_lsp::locate(&line, &[(0, 0)], (0, c)).1;
                search::Hit { path, line: l as usize, col, text: line.trim().chars().take(200).collect() }
            })
            .collect();
        self.search.msg = format!("{} referencias", hits.len());
        self.search.hits = hits;
        (self.side, self.side_open) = (Tab::Search, true);
    }

    fn handle_lsp(&mut self) {
        for ev in self.lsp.poll() {
            match ev {
                Event::Completion(path, mut items) => {
                    items.extend(self.snippet_items(&path));
                    let Some(d) = self.docs.get(self.active).filter(|d| d.path == path) else { continue };
                    if !items.is_empty() {
                        self.popup = Some(Popup { path, start: word_start(&d.text.rope, d.cursor()), items, selected: 0 });
                    }
                }
                Event::Definition(path, pos) => {
                    self.mark();
                    self.open(path.clone());
                    if let Some(d) = self.docs.get_mut(self.active).filter(|d| d.path == path) {
                        d.goto = Some(from_lsp(&d.text.rope, pos));
                    }
                }
                Event::Formatting(path, edits) => {
                    if let Some(d) = self.docs.iter_mut().find(|d| d.path == path).filter(|_| !edits.is_empty()) {
                        apply_lsp(d, &edits);
                    }
                }
                Event::Hover(path, pos, text) => {
                    if self.hover.path == path {
                        self.hover.doc = Some((pos, text));
                    }
                }
                Event::Rename(changes) => self.apply_rename(changes),
                Event::References(refs) => self.show_references(refs),
                Event::Symbols(path, list) => {
                    if self.outline.key.0 == path {
                        self.outline.list = list;
                    }
                }
                Event::Failed(e) => self.toasts.add(format!("El servidor de lenguaje dice: {e}")),
            }
        }
    }

    /// Lo que se ha escrito desde que se abrió la lista; `None` si el cursor ya salió de esa palabra.
    fn popup_prefix(&self) -> Option<String> {
        let p = self.popup.as_ref()?;
        let d = self.docs.get(self.active).filter(|d| d.path == p.path)?;
        let c = d.cursor();
        if c < p.start || p.start > d.text.len() {
            return None;
        }
        let pre = d.text.rope.slice(p.start..c).to_string();
        pre.chars().all(is_word).then_some(pre)
    }

    fn visible_items(&self, prefix: &str) -> Vec<usize> {
        let pre = prefix.to_lowercase();
        let items = self.popup.as_ref().map_or(&[][..], |p| &p.items);
        items.iter().enumerate().filter(|(_, c)| c.label.to_lowercase().starts_with(&pre)).map(|(i, _)| i).take(50).collect()
    }

    fn accept(&mut self, item: usize) {
        let Some(p) = self.popup.take() else { return };
        let Some(d) = self.docs.get_mut(self.active) else { return };
        let item = &p.items[item];
        // Varias líneas (snippets): las siguientes con la sangría de la línea y los tabuladores como la del archivo.
        // `map` dice dónde queda cada carácter del original, para los huecos.
        let r = &d.text.rope;
        let indent: String = r.line(r.char_to_line(p.start)).chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let unit = forja_core::indent_unit(r);
        let (mut insert, mut map) = (String::new(), Vec::new());
        for ch in item.insert.chars() {
            map.push(insert.chars().count());
            match ch {
                '\t' if item.insert.contains('\n') => insert.push_str(&unit),
                '\n' => {
                    insert.push('\n');
                    insert.push_str(&indent);
                }
                c => insert.push(c),
            }
        }
        let n = insert.chars().count();
        map.push(n);
        let c = d.cursor().max(p.start);
        d.text.replace(0, vec![(p.start, c, insert)]);
        let end = p.start + n;
        d.text.select(0, end, end);
        (d.dirty, d.changed) = (true, true);
        if !item.stops.is_empty() {
            let groups = stop_groups(&item.stops, |i| p.start + map[i.min(n)], end);
            self.snip = Some(SnipRun { path: d.path.clone(), groups, at: 0, len0: d.text.len() });
            self.snip_select();
        }
    }

    /// Selecciona los sitios del hueco actual (varios cursores si se repite). Si es el último, se acaba el recorrido.
    fn snip_select(&mut self) {
        let Some(s) = &mut self.snip else { return };
        let Some(d) = self.docs.get_mut(self.active).filter(|d| d.path == s.path) else { return };
        let sels = s.groups[s.at].iter().map(|&(a, b)| forja_core::Sel::new(a, b)).collect();
        d.text.set_sels(0, sels);
        s.len0 = d.text.len();
        if s.at + 1 == s.groups.len() {
            self.snip = None;
        }
    }

    /// Con huecos pendientes, Tab salta al siguiente y Esc deja de recorrerlos.
    // shortcut: sin Mayús+Tab para volver atrás; si se echa de menos, guardar también los grupos anteriores.
    fn snip_keys(&mut self, ctx: &egui::Context) {
        let Some(s) = &mut self.snip else { return };
        let doc = self.docs.get(self.active).filter(|d| d.path == s.path);
        if doc.is_none() || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.snip = None;
            return;
        }
        if !ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Tab)) {
            return;
        }
        let delta = doc.unwrap().text.len() as isize - s.len0 as isize;
        if shift_groups(&mut s.groups, s.at, delta) {
            s.at += 1;
            self.snip_select();
        } else {
            // Se escribió fuera de los huecos: el Tab hace lo de siempre.
            self.snip = None;
            if let Some(d) = self.docs.get_mut(self.active) {
                d.text.tab(0);
                (d.dirty, d.changed) = (true, true);
            }
        }
    }

    /// Con la lista abierta, flechas/Intro/Tab/Esc son para ella y no llegan al editor.
    fn popup_keys(&mut self, ctx: &egui::Context) {
        let Some(prefix) = self.popup_prefix() else {
            self.popup = None;
            return;
        };
        let visible = self.visible_items(&prefix);
        if visible.is_empty() {
            self.popup = None;
            return;
        }
        let key = |k| ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, k));
        let p = self.popup.as_mut().unwrap();
        p.selected = p.selected.min(visible.len() - 1);
        if key(egui::Key::ArrowDown) { p.selected = (p.selected + 1) % visible.len() }
        if key(egui::Key::ArrowUp) { p.selected = (p.selected + visible.len() - 1) % visible.len() }
        if key(egui::Key::Escape) {
            self.popup = None;
        } else if key(egui::Key::Enter) || key(egui::Key::Tab) {
            let i = visible[p.selected];
            self.accept(i);
        }
    }

    /// Lanza un comando en la carpeta del proyecto (o la del archivo activo) y lo muestra en el panel.
    fn run(&mut self, title: &str, cmd: &str) {
        let active_dir = self.docs.get(self.active).and_then(|d| d.path.parent()).map(Path::to_path_buf);
        let cwd = self.root.clone().or(active_dir).unwrap_or_else(|| ".".into());
        match forja_tasks::Proc::spawn(title, cmd, &cwd, self.lsp.wake.clone()) {
            Ok(p) => {
                self.procs.push(p);
                self.term = self.procs.len() - 1;
                self.term_open = true;
            }
            Err(e) => self.toasts.error(&format!("No se pudo lanzar {cmd}: {e}")),
        }
    }

    /// Una entrada `flutter run` por dispositivo; la lista se busca en segundo plano la primera vez.
    fn flutter_run_menu(&mut self, ui: &mut egui::Ui, root: &Path) {
        if self.devices.as_ref().is_none_or(|(r, _)| r != root) {
            let slot = Arc::new(Mutex::new(None));
            let (s, r, wake) = (slot.clone(), root.to_path_buf(), self.lsp.wake.clone());
            std::thread::spawn(move || {
                *s.lock().unwrap() = Some(forja_tasks::flutter_devices(&r));
                wake();
            });
            self.devices = Some((root.to_path_buf(), slot));
        }
        let list = self.devices.as_ref().unwrap().1.lock().unwrap().clone();
        match list {
            None => {
                ui.weak("flutter run: buscando dispositivos…");
            }
            Some(v) if v.is_empty() => {
                ui.weak("flutter run: no hay dispositivos (conecta un móvil o abre un emulador)");
            }
            Some(v) => {
                for (name, id) in v {
                    if ui.button(format!("{}  flutter run en {name}", ph::PLAY)).clicked() {
                        self.task(&format!("flutter run ({name})"), &format!("flutter run -d {id}"));
                    }
                }
            }
        }
        if ui.button("Volver a buscar dispositivos").clicked() {
            self.devices = None;
        }
        ui.separator();
    }

    /// Modo restringido: hay una carpeta abierta en la que aún no se ha dicho que se confía.
    // shortcut: un archivo suelto (sin carpeta abierta) no tiene modo restringido; si hace falta, mirar su proyecto.
    fn restricted(&self) -> bool {
        self.root.as_ref().is_some_and(|r| !self.settings.trusts(r))
    }

    /// Una tarea del proyecto (npm, gradlew, cargo, flutter…): ejecuta código de la carpeta, así que no en modo restringido.
    fn task(&mut self, title: &str, cmd: &str) {
        if self.restricted() {
            return self.toasts.error("Modo restringido: las tareas del proyecto están bloqueadas hasta que confíes en esta carpeta (aviso de arriba).");
        }
        self.run(title, cmd);
    }

    fn new_terminal(&mut self) {
        self.run("Terminal", "powershell -NoLogo -NoProfile -Command -");
        // PowerShell 5.1 no hace caso a chcp para su salida: hay que decírselo.
        if let Some(p) = self.procs.last_mut() {
            p.send("[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)\n");
        }
    }

    fn terminal_panel(&mut self, ui: &mut egui::Ui) {
        let mut close = None;
        let mut new_term = false;
        let mut open_ref = None;
        ui.horizontal(|ui| {
            for (i, p) in self.procs.iter().enumerate() {
                let title = if p.running() { format!("* {}", p.title) } else { p.title.clone() };
                if ui.selectable_label(i == self.term, title).clicked() { self.term = i }
                if parts::icon_button(ui, ph::X, "Cerrar (para el proceso)").clicked() { close = Some(i) }
                ui.separator();
            }
            if parts::icon_button(ui, ph::PLUS, "Nueva terminal").clicked() { new_term = true }
        });
        if let Some(p) = self.procs.get_mut(self.term) {
            ui.horizontal(|ui| {
                if p.running() {
                    if p.title.starts_with("flutter run") {
                        if ui.button(format!("{} Hot reload (r)", ph::LIGHTNING)).clicked() { p.send("r\n") }
                        if ui.button(format!("{} Hot restart (R)", ph::ARROWS_CLOCKWISE)).clicked() { p.send("R\n") }
                    }
                    if ui.button(format!("{} Parar", ph::STOP)).clicked() { p.kill() }
                } else {
                    ui.weak(format!("Terminado (código {})", p.exit.unwrap_or(-1)));
                }
            });
            let partial = p.partial();
            let total = p.lines.len() + partial.is_some() as usize;
            let row = ui.text_style_height(&egui::TextStyle::Name(look::TERMINAL.into())) + ui.spacing().item_spacing.y;
            egui::ScrollArea::both()
                .id_salt(("salida", self.term))
                .stick_to_bottom(true)
                .auto_shrink(false)
                .max_height((ui.available_height() - 30.0).max(40.0))
                .show_rows(ui, row, total, |ui, rows| {
                    for i in rows {
                        let line = p.lines.get(i).or(partial.as_ref()).map_or("", |s| s.as_str());
                        let text = egui::RichText::new(line).text_style(egui::TextStyle::Name(look::TERMINAL.into()));
                        match forja_tasks::file_ref(line) {
                            Some((f, l, c)) => {
                                // Sin ajuste de línea: `show_rows` cuenta una fila por línea.
                                let link = egui::Label::new(text.underline().color(ui.visuals().hyperlink_color))
                                    .wrap_mode(egui::TextWrapMode::Extend)
                                    .sense(egui::Sense::click());
                                if ui.add(link).on_hover_text("Abrir en el editor").clicked() {
                                    open_ref = Some((p.cwd.join(f), l, c));
                                }
                            }
                            None => {
                                ui.add(egui::Label::new(text).wrap_mode(egui::TextWrapMode::Extend));
                            }
                        }
                    }
                });
            let input = egui::TextEdit::singleline(&mut self.term_input)
                .font(egui::TextStyle::Name(look::TERMINAL.into()))
                .desired_width(f32::INFINITY)
                .hint_text("Escribe un comando o una respuesta y pulsa Intro");
            let r = ui.add_enabled(p.running(), input);
            take_focus(&mut self.zone_req, &mut self.zone, Zone::Terminal, &r);
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                let line = std::mem::take(&mut self.term_input);
                p.send(&format!("{line}\n"));
                p.lines.push(format!("> {line}"));
                r.request_focus();
            }
        }
        if let Some(i) = close {
            self.procs.remove(i); // al soltarlo se mata el proceso
            self.term = self.term.min(self.procs.len().saturating_sub(1));
        }
        if new_term {
            self.new_terminal();
        }
        if let Some((path, l, c)) = open_ref {
            self.open_at(path, l.saturating_sub(1) as usize, c.saturating_sub(1) as usize);
        }
    }

    fn chat_send(&mut self) {
        let text = std::mem::take(&mut self.chat.input);
        if text.trim().is_empty() || self.chat.busy {
            return;
        }
        let Some((prov, model)) = self.chat.model.clone() else { return };
        let Some(provider) = self.settings.providers.iter().find(|p| p.name == prov).cloned() else { return };
        // La conversación vive en el formato de cada API: otro proveedor empieza otra.
        if self.chat.agent.as_ref().is_some_and(|a| a.provider != prov) {
            self.chat.agent = None;
            self.chat.msgs.push((Who::Note, format!("Nueva conversación con {prov}")));
        }
        if self.chat.agent.is_none() {
            let root = self.root.clone().or_else(|| self.docs.get(self.active).map(|d| forja_lsp::project_root(&d.path, None)));
            let key = forja_agent::key::load(&prov);
            let past = std::mem::take(&mut self.chat.past);
            match forja_agent::Agent::start(&provider, key, root.unwrap_or_else(|| ".".into()), self.settings.permission, past, self.lsp.wake.clone()) {
                Ok(a) => {
                    a.set_locked(self.restricted());
                    self.chat.agent = Some(a);
                }
                Err(e) => return self.chat.msgs.push((Who::Note, format!("Error: {e}"))),
            }
        }
        // El archivo abierto va como contexto solo si se pide: cuesta tokens. Los adjuntos, siempre.
        let mut prompt = String::new();
        if let Some(d) = self.docs.get(self.active).filter(|d| self.chat.with_file && !d.help) {
            prompt += &format!("Archivo abierto: {}\n```\n{}\n```\n\n", d.path.display(), d.text.rope);
        }
        let mut shown = text.clone();
        let files = std::mem::take(&mut self.chat.attached);
        if !files.is_empty() {
            let names: Vec<String> = files.iter().map(|f| f.file_name().unwrap_or_default().to_string_lossy().into_owned()).collect();
            shown += &format!("\n\n{} {}", ph::PAPERCLIP, names.join(", "));
        }
        for f in files {
            match disk::read(&f) {
                Ok((t, _, None)) if t.len() <= ATTACH_MAX => prompt += &format!("Archivo adjunto: {}\n```\n{t}\n```\n\n", f.display()),
                Ok((t, _, None)) => self.toasts.error(format!("{} no se adjunta: ocupa {} KB y el máximo son {} KB", f.display(), t.len() / 1024, ATTACH_MAX / 1024)),
                Ok(_) => self.toasts.error(format!("{} no se adjunta: no es texto", f.display())),
                Err(e) => self.toasts.error(format!("{} no se adjunta: {e}", f.display())),
            }
        }
        prompt += &text;
        self.chat.msgs.push((Who::User, shown));
        (self.chat.busy, self.chat.plan_ready, self.chat.thinking) = (true, false, 0);
        self.chat.undo.clear();
        self.chat.agent.as_ref().unwrap().send(prompt, &model, self.settings.effort);
        if self.chat.saved.is_none() {
            let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            let dir = chats::dir(&self.project_dir().unwrap_or_default());
            self.chat.saved = Some(dir.join(chats::file_name(secs, &text)));
        }
        self.chat_save();
    }

    /// Guarda la conversación en su archivo (se crea al enviar el primer mensaje).
    fn chat_save(&mut self) {
        let (Some(file), Some((provider, model))) = (&self.chat.saved, &self.chat.model) else { return };
        let who = |w: &Who| match w {
            Who::User => "user",
            Who::Model => "model",
            Who::Note => "note",
        };
        let msgs = self.chat.msgs.iter().map(|(w, t)| (who(w).to_owned(), t.clone())).collect();
        let chat = chats::Chat { provider: provider.clone(), model: model.clone(), msgs };
        if let Err(e) = chats::save(file, &chat) {
            self.toasts.error(format!("No se pudo guardar la conversación: {e}"));
        }
    }

    /// Abre una conversación guardada: se ve entera y el modelo la retoma al enviar el siguiente mensaje.
    fn chat_open(&mut self, file: PathBuf) {
        let chat = match chats::load(&file) {
            Ok(c) => c,
            Err(e) => return self.toasts.error(format!("No se pudo abrir la conversación: {e}")),
        };
        let msgs: Vec<(Who, String)> = chat
            .msgs
            .into_iter()
            .map(|(w, t)| (match w.as_str() { "user" => Who::User, "model" => Who::Model, _ => Who::Note }, t))
            .collect();
        let c = &mut self.chat;
        c.past = msgs.iter().filter(|m| m.0 != Who::Note).map(|(w, t)| (*w == Who::User, t.clone())).collect();
        (c.agent, c.msgs, c.saved, c.context, c.plan_ready) = (None, msgs, Some(file), 0, false);
        (c.usage, c.undo) = (String::new(), Vec::new());
        if self.settings.providers.iter().any(|p| p.name == chat.provider) {
            c.model = Some((chat.provider, chat.model));
        }
    }

    /// Devuelve al agente la salida de sus comandos cuando acaban en el terminal.
    fn agent_runs(&mut self) {
        let procs = &self.procs;
        self.chat.runs.retain(|(title, reply)| match procs.iter().find(|p| &p.title == title) {
            Some(p) if p.running() => true,
            Some(p) => {
                let out = format!("código de salida {}\n{}", p.exit.unwrap_or(-1), p.lines.join("\n"));
                let _ = reply.send(out);
                false
            }
            None => {
                let _ = reply.send("el usuario cerró el terminal antes de que acabara".into());
                false
            }
        });
    }

    /// Deja los archivos como estaban antes de la última respuesta del agente.
    fn agent_undo(&mut self) {
        let n = self.chat.undo.len();
        for (path, old) in std::mem::take(&mut self.chat.undo) {
            let r = match old {
                Some(text) => fs::write(&path, text),
                None => fs::remove_file(&path),
            };
            if let Err(e) = r {
                self.toasts.error(&format!("No se pudo deshacer {}: {e}", path.display()));
            }
        }
        self.reload_clean();
        self.toasts.add(format!("Deshechos los cambios del agente en {n} archivos"));
    }

    fn set_permission(&mut self, p: forja_config::Permission) {
        self.settings.permission = p;
        if let Some(a) = &self.chat.agent {
            a.set_permission(p);
        }
        let _ = self.settings.save();
    }

    fn chat_events(&mut self) {
        let Some(a) = &self.chat.agent else { return };
        let events: Vec<_> = a.rx.try_iter().collect();
        for ev in events {
            match ev {
                forja_agent::Event::Text(t) => match self.chat.msgs.last_mut() {
                    Some((Who::Model, m)) => m.push_str(&t),
                    _ => self.chat.msgs.push((Who::Model, t)),
                },
                forja_agent::Event::Note(n) => self.chat.msgs.push((Who::Note, n)),
                forja_agent::Event::Ask { what, diff, reply } => self.chat.ask = Some((what, diff, reply)),
                forja_agent::Event::Before(path, old) => {
                    if !self.chat.undo.iter().any(|(p, _)| *p == path) {
                        self.chat.undo.push((path, old));
                    }
                }
                forja_agent::Event::Run { command, reply } => {
                    self.chat.run_n += 1;
                    let title = format!("Agente {}: {command}", self.chat.run_n);
                    self.run(&title, &command);
                    self.chat.runs.push((title, reply));
                }
                forja_agent::Event::Context(n) => self.chat.context = n,
                forja_agent::Event::Thinking(n) => self.chat.thinking = n,
                forja_agent::Event::Wrote(path) => {
                    if let Some(d) = self.docs.iter_mut().find(|d| d.path == path) {
                        if d.dirty {
                            let msg = format!("{} tenía cambios sin guardar: no lo recargo", d.name());
                            self.chat.msgs.push((Who::Note, msg));
                        } else if let Ok((text, disk, _)) = disk::read(&path) {
                            d.reload(&text, disk);
                            d.mtime = mtime(&path);
                        }
                    }
                    self.dirs.clear();
                }
                forja_agent::Event::Done(u) => {
                    (self.chat.busy, self.chat.usage) = (false, u);
                    self.chat.plan_ready = self.settings.permission == forja_config::Permission::Plan;
                    self.chat_save();
                }
                forja_agent::Event::Error(e) => {
                    self.chat.busy = false;
                    self.chat.msgs.push((Who::Note, format!("Error: {e}")));
                    self.chat_save();
                }
            }
        }
    }

    fn chat_panel(&mut self, ui: &mut egui::Ui) {
        if self.settings.providers.is_empty() {
            ui.label("Añade un proveedor de IA con tu API key (Anthropic, OpenAI, Gemini, Mistral, Ollama…) para usar el chat.");
            if ui.button("Añadir proveedor").clicked() {
                self.exec(Cmd::Models);
            }
            return;
        }
        let project = self.project_dir().unwrap_or_default();
        let c = &mut self.chat;
        let mut open_models = false;
        let mut close = false;
        let (mut open_chat, mut delete_chat) = (None, None);
        parts::header(ui, ph::CHAT_CIRCLE_DOTS, "Chat", |ui| {
            close = parts::icon_button(ui, ph::X, "Cerrar el chat (Ctrl+L)").clicked();
            if parts::icon_button(ui, ph::KEY, "Modelos y API keys").clicked() {
                open_models = true;
            }
            if parts::icon_button(ui, ph::PLUS, "Nueva conversación").clicked() && !c.busy {
                (c.agent, c.msgs, c.usage, c.saved, c.past, c.context) = (None, Vec::new(), String::new(), None, Vec::new(), 0);
            }
            // La lista se lee del disco solo con el menú abierto; cada conversación se carga al elegirla.
            ui.menu_button(ph::CLOCK_COUNTER_CLOCKWISE, |ui| {
                let list = chats::list(&project);
                if list.is_empty() {
                    ui.weak("Aún no hay conversaciones guardadas en esta carpeta.");
                }
                egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                    for (file, title, _) in list {
                        ui.horizontal(|ui| {
                            if parts::icon_button(ui, ph::TRASH, "Borrar esta conversación").clicked() {
                                delete_chat = Some(file.clone());
                            }
                            let current = c.saved.as_ref() == Some(&file);
                            let title = if title.is_empty() { "(sin título)".to_owned() } else { title };
                            if ui.add_enabled(!c.busy, egui::Button::selectable(current, title)).clicked() {
                                open_chat = Some(file);
                                ui.close();
                            }
                        });
                    }
                });
            })
            .response
            .on_hover_text("Conversaciones guardadas de esta carpeta");
        });
        c.open &= !close;
        if open_models {
            self.exec(Cmd::Models);
        }
        if let Some(f) = open_chat {
            self.chat_open(f);
        }
        if let Some(f) = delete_chat {
            let ask = MessageDialog::new().set_title("Forja").set_description("¿Borrar esta conversación? No se puede deshacer.").set_buttons(MessageButtons::YesNo);
            if ask.show() == MessageDialogResult::Yes {
                match fs::remove_file(&f) {
                    Ok(()) if self.chat.saved.as_ref() == Some(&f) => self.chat.saved = None,
                    Ok(()) => {}
                    Err(e) => self.toasts.error(format!("No se pudo borrar la conversación: {e}")),
                }
            }
        }
        use forja_config::{Effort, Permission};
        let mut effort = self.settings.effort;
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(ph::GAUGE).weak()).on_hover_text("Esfuerzo: cuánto piensa el modelo antes de responder");
            for (e, name) in [(Effort::Low, "Bajo"), (Effort::Medium, "Medio"), (Effort::High, "Alto"), (Effort::Max, "Máx.")] {
                ui.selectable_value(&mut effort, e, name);
            }
        });
        if effort != self.settings.effort {
            self.settings.effort = effort;
            let _ = self.settings.save();
        }
        // Contexto ocupado frente al máximo del modelo.
        let max = self.chat.model.as_ref().map_or(forja_config::DEFAULT_CONTEXT, |(p, m)| self.settings.context_of(p, m));
        let used = self.chat.context;
        let frac = (used as f32 / max.max(1) as f32).min(1.0);
        let mut compact = false;
        let mut new_max = None;
        ui.horizontal(|ui| {
            let k = |n: u64| if n >= 1000 { format!("{:.1}k", n as f32 / 1000.0) } else { n.to_string() };
            let bar = egui::ProgressBar::new(frac).desired_width(ui.available_width() - 60.0).desired_height(14.0).text(format!("Contexto {} / {}", k(used), k(max)));
            let bar = if frac > 0.8 { bar.fill(ui.visuals().warn_fg_color) } else { bar };
            ui.add(bar).on_hover_text("Tokens que ocupa la conversación frente a lo que admite el modelo");
            ui.menu_button(ph::DOTS_THREE, |ui| {
                ui.label("Tamaño de contexto de este modelo");
                let mut m = max;
                if ui.add(egui::DragValue::new(&mut m).range(1000..=10_000_000).speed(1000)).changed() {
                    new_max = Some(m);
                }
                compact = ui.button(format!("{}  Resumir la conversación", ph::ARROWS_IN_SIMPLE)).on_hover_text("El modelo la resume y se sigue con el resumen: libera contexto").clicked();
            });
            if frac > 0.8 && parts::icon_button(ui, ph::ARROWS_IN_SIMPLE, "Casi lleno: resumir la conversación").clicked() {
                compact = true;
            }
        });
        if let (Some(m), Some((p, model))) = (new_max, &self.chat.model) {
            self.settings.context.insert(format!("{p}/{model}"), m);
            let _ = self.settings.save();
        }
        if compact && !self.chat.busy {
            if let (Some(a), Some((_, model))) = (&self.chat.agent, &self.chat.model) {
                a.compact(model);
                self.chat.busy = true;
            }
        }
        let c = &mut self.chat;
        ui.checkbox(&mut c.with_file, "Incluir el archivo abierto");
        let chips = if c.attached.is_empty() { 0.0 } else { 28.0 };
        let bottom = 120.0 + chips + if c.ask.is_some() { 300.0 } else { 0.0 } + if c.undo.is_empty() && !c.plan_ready { 0.0 } else { 30.0 };
        egui::ScrollArea::vertical().stick_to_bottom(true).auto_shrink(false).max_height(ui.available_height() - bottom).show(ui, |ui| {
            for (who, text) in &c.msgs {
                match who {
                    Who::User => {
                        egui::Frame::group(ui.style()).show(ui, |ui| ui.label(text));
                    }
                    Who::Model => {
                        egui_commonmark::CommonMarkViewer::new().show(ui, &mut self.md, text);
                    }
                    Who::Note => {
                        ui.weak(text);
                    }
                }
            }
            if c.busy {
                ui.horizontal(|ui| {
                    ui.spinner();
                    // Mientras razona no hay texto: que se vea que está trabajando y cuánto.
                    if c.thinking > 0 && !matches!(c.msgs.last(), Some((Who::Model, _))) {
                        ui.weak(format!("Pensando… ({} caracteres de razonamiento)", c.thinking));
                    }
                });
            }
        });
        if let Some((what, diff, _)) = &c.ask {
            let mut answer = None;
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.label(egui::RichText::new(what).strong());
                egui::ScrollArea::both().id_salt("permiso").max_height(240.0).show(ui, |ui| {
                    let (add, del) = (egui::Color32::from_rgb(70, 150, 80), egui::Color32::from_rgb(200, 80, 70));
                    for line in diff.as_deref().unwrap_or("").lines() {
                        let t = egui::RichText::new(line).monospace();
                        let t = match line.as_bytes().first() {
                            Some(b'+') if !line.starts_with("+++") => t.color(add),
                            Some(b'-') if !line.starts_with("---") => t.color(del),
                            Some(b'@') => t.weak(),
                            _ => t,
                        };
                        ui.add(egui::Label::new(t).wrap_mode(egui::TextWrapMode::Extend));
                    }
                });
                ui.horizontal(|ui| {
                    if ui.button("Permitir").clicked() { answer = Some(true) }
                    if ui.button("Rechazar").clicked() { answer = Some(false) }
                });
            });
            if let Some(ok) = answer {
                let (_, _, reply) = c.ask.take().unwrap();
                let _ = reply.send(ok);
            }
        }
        let mut undo = false;
        let mut approve = false;
        ui.horizontal(|ui| {
            if !c.busy && !c.undo.is_empty() {
                undo = ui.button(format!("{}  Deshacer lo del agente ({} archivos)", ph::ARROW_COUNTER_CLOCKWISE, c.undo.len())).clicked();
            }
            if !c.busy && c.plan_ready {
                approve = ui.button(format!("{}  Aprobar el plan y ejecutarlo", ph::CHECK)).on_hover_text("Pasa a «Aceptar ediciones» y le dice que lo ejecute").clicked();
            }
        });
        ui.weak(&c.usage);
        // Adjuntos: cada uno con su × para quitarlo antes de enviar.
        if !c.attached.is_empty() {
            let mut remove = None;
            ui.horizontal_wrapped(|ui| {
                for (i, f) in c.attached.iter().enumerate() {
                    let name = f.file_name().unwrap_or_default().to_string_lossy();
                    if ui.small_button(format!("{} {name}  {}", ph::PAPERCLIP, ph::X)).on_hover_text(format!("{}\nQuitar", f.display())).clicked() {
                        remove = Some(i);
                    }
                }
            });
            if let Some(i) = remove {
                c.attached.remove(i);
            }
        }
        let input = egui::TextEdit::multiline(&mut c.input).desired_rows(3).desired_width(f32::INFINITY).hint_text("Pregunta al modelo (Ctrl+Intro envía)");
        let r = ui.add(input);
        take_focus(&mut self.zone_req, &mut self.zone, Zone::Chat, &r);
        let ctrl_enter = r.has_focus() && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter));
        let mut send = ctrl_enter;
        // Debajo de la caja: adjuntar, modelo y modo de permisos, y enviar a la derecha.
        let modes = [
            (Permission::Ask, ph::SHIELD_CHECK, "Preguntar siempre", "Lee libre; pide permiso para escribir y ejecutar"),
            (Permission::AcceptEdits, ph::PENCIL_SIMPLE, "Aceptar ediciones", "Escribe sin preguntar; los comandos piden permiso"),
            (Permission::Auto, ph::LIGHTNING, "Automático", "Hace todo sin preguntar"),
            (Permission::Plan, ph::LIST_CHECKS, "Planificación", "Solo lee y propone un plan para aprobar"),
        ];
        let mut mode = self.settings.permission;
        let mut attach = false;
        ui.horizontal(|ui| {
            attach = parts::icon_button(ui, ph::PAPERCLIP, "Adjuntar archivos de texto").clicked();
            let shown = c.model.as_ref().map_or("Elige un modelo".to_owned(), |(_, m)| m.clone());
            egui::ComboBox::from_id_salt("modelo").width(150.0).truncate().selected_text(shown).show_ui(ui, |ui| {
                for p in &self.settings.providers {
                    ui.strong(&p.name);
                    if p.models.is_empty() {
                        ui.weak("  sin modelos: cárgalos en Ajustes");
                    }
                    for m in p.models.iter().filter(|m| forja_agent::is_chat_model(m)) {
                        ui.selectable_value(&mut c.model, Some((p.name.clone(), m.clone())), format!("  {m}"));
                    }
                }
            });
            let (_, icon, name, _) = modes.iter().find(|m| m.0 == mode).unwrap();
            egui::ComboBox::from_id_salt("permisos").selected_text(*icon).show_ui(ui, |ui| {
                for (m, icon, name, tip) in modes {
                    ui.selectable_value(&mut mode, m, format!("{icon}  {name}")).on_hover_text(tip);
                }
            })
            .response
            .on_hover_text(format!("Permisos: {name}"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if c.busy {
                    if ui.button(format!("{} Parar", ph::STOP)).clicked() {
                        if let Some(a) = &c.agent { a.stop.store(true, std::sync::atomic::Ordering::Relaxed) }
                    }
                } else if ui.add_enabled(c.model.is_some(), egui::Button::new(format!("{} Enviar", ph::PAPER_PLANE_RIGHT))).on_disabled_hover_text("Elige antes un modelo").clicked() {
                    send = true;
                }
            });
        });
        if attach {
            if let Some(files) = FileDialog::new().set_directory(&project).pick_files() {
                self.chat.attached.extend(files);
            }
        }
        if mode != self.settings.permission {
            self.set_permission(mode);
        }
        if undo {
            self.agent_undo();
        }
        if approve {
            self.set_permission(forja_config::Permission::AcceptEdits);
            self.chat.input = "Adelante: ejecuta el plan.".into();
            send = true;
        }
        if send {
            self.chat_send();
        }
    }

    /// Documentación al dejar el ratón medio segundo sobre una palabra; desaparece al moverlo fuera.
    fn hover_ui(&mut self, ctx: &egui::Context, hovered: Option<usize>) {
        let (Some(ch), Some(d)) = (hovered, self.docs.get(self.active)) else {
            self.hover = Hover::default();
            return;
        };
        let now = ctx.input(|i| i.time);
        let h = &mut self.hover;
        // Misma palabra que antes: se mantiene; otra: vuelve a empezar la espera.
        let same_word = h.path == d.path && {
            let (a, b) = (h.ch.min(ch), h.ch.max(ch));
            b < d.text.len() && d.text.rope.slice(a..=b).chars().all(is_word)
        };
        if !same_word {
            *h = Hover { path: d.path.clone(), ch, since: now, asked: false, doc: None };
        }
        if !h.asked {
            if now - h.since < 0.45 {
                ctx.request_repaint_after(std::time::Duration::from_millis(460));
                return;
            }
            h.asked = true;
            let (pos, path) = (lsp_pos(&d.text.rope, ch), d.path.clone());
            self.sync_lsp();
            if let Some(s) = self.lsp.get(&path) {
                s.hover(&path, pos);
            }
            return;
        }
        let Some((_, text)) = &self.hover.doc else { return };
        let Some(p) = ctx.pointer_hover_pos() else { return };
        egui::Area::new(egui::Id::unique("documentacion"))
            .fixed_pos(p + egui::vec2(12.0, 16.0))
            .order(egui::Order::Tooltip)
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(560.0);
                    egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                        egui_commonmark::CommonMarkViewer::new().show(ui, &mut self.md, text);
                    });
                });
            });
    }

    /// F2: abre el cuadro con el nombre actual del símbolo seleccionado para cambiarlo.
    fn start_rename(&mut self) {
        let Some(d) = self.docs.get(self.active) else { return };
        let start = word_start(&d.text.rope, d.cursor());
        let word: String = d.text.rope.chars_at(start).take_while(|&c| is_word(c)).collect();
        if !word.is_empty() {
            self.palette = Some(Palette::new(Mode::Rename, word));
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        use egui::{Key, KeyboardShortcut as K, Modifiers as M};
        // Al consumir un atajo se quita también su letra como texto: con Alt, Windows la manda igualmente y el
        // editor la escribiría (Mayús+Alt+F dejaba una «F»).
        // Antes de que los atajos se coman sus teclas: Mayús+Alt+F no es «Alt sola».
        self.alt_tap(ctx);
        let pressed = |k: K| {
            ctx.input_mut(|i| {
                let hit = i.consume_shortcut(&k);
                if hit {
                    i.events.retain(|e| !matches!(e, egui::Event::Text(t) if t.eq_ignore_ascii_case(k.logical_key.name())));
                }
                hit
            })
        };
        // Con Mayús antes que sin ella: Ctrl+O también acepta Ctrl+Mayús+O.
        let cs = M::COMMAND | M::SHIFT;
        if pressed(K::new(cs, Key::P)) { self.palette = Some(Palette::new(Mode::Commands, String::new())) }
        // Teclado para todo: pestañas, zonas (F6) y la barra de menús con Alt.
        let n = self.docs.len();
        if pressed(K::new(cs, Key::Tab)) || pressed(K::new(M::COMMAND, Key::PageUp)) {
            if n > 0 {
                self.activate((self.active + n - 1) % n);
                self.zone_req = Some(Zone::Editor);
            }
        }
        if pressed(K::new(M::COMMAND, Key::Tab)) || pressed(K::new(M::COMMAND, Key::PageDown)) {
            if n > 0 {
                self.activate((self.active + 1) % n);
                self.zone_req = Some(Zone::Editor);
            }
        }
        // Atrás y adelante también con los botones laterales del ratón.
        let (mouse_back, mouse_fwd) = ctx.input(|i| (i.pointer.button_pressed(egui::PointerButton::Extra1), i.pointer.button_pressed(egui::PointerButton::Extra2)));
        if pressed(K::new(M::ALT, Key::ArrowLeft)) || mouse_back { self.go(true) }
        if pressed(K::new(M::ALT, Key::ArrowRight)) || mouse_fwd { self.go(false) }
        if pressed(K::new(M::NONE, Key::F1)) { self.help(None) }
        if pressed(K::new(M::SHIFT, Key::F6)) { self.cycle_zone(false) }
        if pressed(K::new(M::NONE, Key::F6)) { self.cycle_zone(true) }
        if pressed(K::new(M::COMMAND, Key::Num1)) { self.zone_req = Some(Zone::Editor) }
        if pressed(K::new(M::COMMAND, Key::Num0)) { (self.side_open, self.zone_req) = (true, Some(Zone::Side)) }

        if pressed(K::new(M::COMMAND, Key::G)) { self.palette = Some(Palette::new(Mode::Line, String::new())) }
        if pressed(K::new(M::COMMAND, Key::F)) { self.exec(Cmd::Find(false)) }
        if pressed(K::new(M::COMMAND, Key::H)) { self.exec(Cmd::Find(true)) }
        // Ctrl+\ como VS Code, y Ctrl+Mayús+D porque en el teclado español la \ va con AltGr.
        if pressed(K::new(M::COMMAND, Key::Backslash)) || pressed(K::new(cs, Key::D)) { self.exec(Cmd::Split) }
        if pressed(K::new(M::SHIFT, Key::F12)) { self.exec(Cmd::References) }
        if pressed(K::new(M::NONE, Key::F2)) { self.start_rename() }
        if pressed(K::new(M::COMMAND, Key::P)) { self.exec(Cmd::GoToFile) }
        if pressed(K::new(cs, Key::F)) { self.exec(Cmd::Show(Tab::Search)) }
        if pressed(K::new(cs, Key::G)) { self.exec(Cmd::Show(Tab::Git)) }
        if pressed(K::new(cs, Key::E)) { self.exec(Cmd::Show(Tab::Files)) }
        if pressed(K::new(M::COMMAND, Key::B)) { self.exec(Cmd::Sidebar) }
        if pressed(K::new(M::COMMAND, Key::Comma)) { self.exec(Cmd::Look) }
        if pressed(K::new(cs, Key::O)) { self.open_folder_dialog() }
        if pressed(K::new(M::COMMAND, Key::O)) { self.open_file_dialog() }
        if pressed(K::new(M::COMMAND, Key::N)) { self.exec(Cmd::New(false)) }
        if pressed(K::new(M::COMMAND, Key::S)) { self.save_active() }
        if pressed(K::new(M::COMMAND, Key::W)) && !self.docs.is_empty() { self.close(self.active) }
        if pressed(K::new(M::COMMAND, Key::Space)) { self.request(Req::Completion) }
        if pressed(K::new(M::NONE, Key::F12)) { self.request(Req::Definition) }
        if pressed(K::new(M::SHIFT | M::ALT, Key::F)) { self.request(Req::Format) }
        if pressed(K::new(M::COMMAND, Key::L)) { self.chat.open = !self.chat.open }
        if pressed(K::new(M::COMMAND, Key::J)) {
            self.term_open = !self.term_open;
            if self.term_open && self.procs.is_empty() { self.new_terminal() }
        }
    }
}

/// Teclado: saltar entre zonas y abrir los menús con Alt.
impl App {
    /// F6 / Mayús+F6: lateral → editor → chat → terminal, saltando las cerradas.
    fn cycle_zone(&mut self, forward: bool) {
        let zones: Vec<Zone> = [(Zone::Side, self.side_open), (Zone::Editor, true), (Zone::Chat, self.chat.open), (Zone::Terminal, self.term_open)]
            .into_iter()
            .filter_map(|(z, open)| open.then_some(z))
            .collect();
        let at = zones.iter().position(|&z| Some(z) == self.zone.or(Some(Zone::Editor))).unwrap_or(0);
        let n = zones.len();
        self.zone_req = Some(zones[if forward { (at + 1) % n } else { (at + n - 1) % n }]);
    }

    /// Alt pulsada y soltada sola lleva el foco a la barra de menús, como en cualquier programa de Windows.
    /// Se mira la secuencia de eventos (una pulsación rápida cabe en un solo frame) y no cuenta si se combinó con
    /// otra tecla, con el ratón, con Ctrl (AltGr) o Mayús, o si la ventana perdió el foco (Alt+Tab).
    fn alt_tap(&mut self, ctx: &egui::Context) {
        let (focused, events) = ctx.input(|i| (i.focused, i.events.clone()));
        if !focused {
            self.alt_tap = None;
            return;
        }
        for e in &events {
            match e {
                // egui también manda la propia Alt como tecla: esa no cuenta como «otra tecla».
                egui::Event::Key { key: egui::Key::AltLeft | egui::Key::AltRight, .. } => {}
                egui::Event::ModifiersChanged(m) if m.alt && !m.ctrl && !m.shift => self.alt_tap = self.alt_tap.or(Some(true)),
                egui::Event::ModifiersChanged(m) if !m.alt && !m.ctrl && !m.shift => {
                    if self.alt_tap == Some(true) {
                        self.zone_req = Some(Zone::Menu);
                    }
                    self.alt_tap = None;
                }
                egui::Event::ModifiersChanged(_) | egui::Event::Key { .. } | egui::Event::Text(_) | egui::Event::PointerButton { .. } => {
                    self.alt_tap = self.alt_tap.map(|_| false)
                }
                _ => {}
            }
        }
    }

    /// Aviso en el centro que tapa la ventana hasta que se elige: archivo binario al abrirlo o al ir a editarlo.
    fn modal_ui(&mut self, ctx: &egui::Context) {
        let Some(m) = &self.modal else { return };
        let (path, title, body, safe, risky, key) = match m {
            Modal::Binary(p, ..) => (p, "Este archivo es binario", "No es texto: es un programa, una imagen, un archivo comprimido o algo parecido. Se puede mirar en solo lectura, pero lo que veas no tendrá mucho sentido.", "No abrir", "Abrir en solo lectura", "binario"),
            Modal::EditBinary(p) => (p, "¿Editar un archivo binario?", "Si lo cambias y lo guardas como texto, lo más probable es que se corrompa y deje de funcionar. Haz una copia antes si lo necesitas.", "Seguir en solo lectura", "Entiendo que puedo corromperlo", "editar-binario"),
        };
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let mut answer = None;
        let shown = egui::Modal::new(egui::Id::unique("aviso")).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(ph::WARNING_OCTAGON).size(30.0).color(ui.visuals().error_fg_color));
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new(title).size(18.0).strong());
                    ui.weak(&name);
                });
            });
            ui.add_space(10.0);
            ui.label(body);
            ui.add_space(14.0);
            ui.checkbox(&mut self.modal_mute, "No volver a mostrar este aviso");
            ui.add_space(10.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let risky_text = egui::RichText::new(risky).color(if key == "editar-binario" { ui.visuals().error_fg_color } else { ui.visuals().text_color() });
                if ui.button(risky_text).clicked() { answer = Some(true) }
                let s = ui.button(safe);
                // El teclado empieza en la opción segura: Intro la elige.
                if !ui.memory(|m| m.focused().is_some()) { s.request_focus() }
                if s.clicked() { answer = Some(false) }
            });
        });
        if shown.should_close() && answer.is_none() {
            answer = Some(false); // Esc o clic fuera: lo seguro
        }
        let Some(yes) = answer else { return };
        if self.modal_mute {
            self.settings.muted.push(key.into());
            if let Err(e) = self.settings.save() {
                self.toasts.error(&format!("No se pudieron guardar los ajustes: {e}"));
            }
        }
        match self.modal.take() {
            Some(Modal::Binary(path, text, disk)) if yes => {
                self.mark();
                forja_config::remember(&mut self.settings.recent_files, &path);
                self.docs.push(Doc::new(path, &text, disk, Some(Warn::Binary)));
                self.active = self.docs.len() - 1;
            }
            Some(Modal::EditBinary(path)) if yes => {
                if let Some(d) = self.docs.iter_mut().find(|d| d.path == path) {
                    d.readonly = None;
                }
            }
            _ => {}
        }
    }

    fn take_focus(&mut self, zone: Zone, r: &egui::Response) {
        take_focus(&mut self.zone_req, &mut self.zone, zone, r);
    }
}

/// Si se ha pedido llevar el foco a `zone`, se lo da a `r` (su primer control). Suelta, para usarla mientras otro
/// campo de la app está prestado.
fn take_focus(req: &mut Option<Zone>, at: &mut Option<Zone>, zone: Zone, r: &egui::Response) {
    if *req == Some(zone) {
        r.request_focus();
        (*req, *at) = (None, Some(zone));
    }
}

/// Hito 7: paleta de comandos, barra lateral (buscar, git), ajustes.
impl App {
    fn git_refresh(&mut self) {
        let Some(root) = &self.root else { return };
        let st = git::status(root);
        if let Ok(s) = &st {
            let present: HashSet<_> = s.files.iter().map(|(_, p)| p.clone()).collect();
            self.git.checked.retain(|p| present.contains(p));
            self.git.branches = git::branches(root);
        }
        self.git.status = Some(st);
    }

    fn project_dir(&self) -> Option<PathBuf> {
        self.root.clone().or_else(|| self.docs.get(self.active).map(|d| forja_lsp::project_root(&d.path, None)))
    }

    fn exec(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::OpenFolder => self.open_folder_dialog(),
            Cmd::OpenFile => self.open_file_dialog(),
            Cmd::Save => self.save_active(),
            Cmd::Close => {
                if !self.docs.is_empty() {
                    self.close(self.active)
                }
            }
            Cmd::Complete => self.request(Req::Completion),
            Cmd::Definition => self.request(Req::Definition),
            Cmd::Format => self.request(Req::Format),
            Cmd::Chat => self.chat.open = !self.chat.open,
            Cmd::Terminal => {
                self.term_open = !self.term_open;
                if self.term_open && self.procs.is_empty() {
                    self.new_terminal()
                }
            }
            Cmd::NewTerminal => self.new_terminal(),
            Cmd::Sidebar => self.side_open = !self.side_open,
            Cmd::Show(tab) => {
                // Pulsar otra vez el atajo de la pestaña abierta cierra la barra.
                self.side_open = !(self.side_open && self.side == tab);
                self.side = tab;
                if tab == Tab::Git && self.side_open {
                    self.git_refresh();
                }
                self.search.focus = tab == Tab::Search;
            }
            Cmd::GoToFile => {
                self.files = self.project_dir().map(|r| search::files(&r)).unwrap_or_default();
                self.palette = Some(Palette::new(Mode::Files, String::new()));
            }
            // La página de Apariencia se crea al dibujarse, con el modo (claro u oscuro) que se esté viendo.
            Cmd::Look => (self.settings_open, self.page) = (true, None),
            Cmd::Models => (self.settings_open, self.page) = (true, Some(Page::Models(ModelsPage::default()))),
            Cmd::Pull => {
                self.run("git pull", "git pull");
                self.pulling = true;
            }
            Cmd::Push => self.run("git push", "git push"),
            Cmd::Task(name, cmd) => self.task(&name, &cmd),
            Cmd::Open(path) => self.open(path),
            // Desde la paleta, «Ir a línea» abre el cuadro para escribir el número.
            Cmd::Line(usize::MAX, _) => self.palette = Some(Palette::new(Mode::Line, String::new())),
            Cmd::Line(l, c) => {
                self.mark();
                if let Some(d) = self.docs.get_mut(self.active) {
                    d.goto = Some(line_col(&d.text.rope, l, c));
                }
            }
            Cmd::Rename(name) => self.request(Req::Rename(name)),
            Cmd::Back(back) => self.go(back),
            Cmd::New(folder) => self.new_item(folder),
            Cmd::Create(path, folder) => self.create(path, folder),
            Cmd::Ext(name, id) => self.run_ext(&name, &id),
            Cmd::Help(section) => self.help(section),
            Cmd::References => self.request(Req::References),
            Cmd::Split => self.split = if self.split.is_some() { None } else { Some(self.active) },
            Cmd::Find(replace) => {
                let f = self.find.get_or_insert_with(Find::default);
                f.replace |= replace;
                f.focus = true;
            }
        }
    }

    /// Todas las órdenes de Forja con su atajo, para la paleta (Ctrl+Mayús+P).
    fn commands(&self) -> Vec<(String, &'static str, Cmd)> {
        let mut v: Vec<(String, &str, Cmd)> = [
            (ph::FOLDER_OPEN, "Abrir carpeta", "Ctrl+Mayús+O", Cmd::OpenFolder),
            (ph::FILE_PLUS, "Abrir archivo", "Ctrl+O", Cmd::OpenFile),
            (ph::FILE_PLUS, "Nuevo archivo", "Ctrl+N", Cmd::New(false)),
            (ph::FOLDER_PLUS, "Nueva carpeta", "", Cmd::New(true)),
            (ph::FILES, "Ir a archivo", "Ctrl+P", Cmd::GoToFile),
            (ph::FLOPPY_DISK, "Guardar", "Ctrl+S", Cmd::Save),
            (ph::X, "Cerrar pestaña", "Ctrl+W", Cmd::Close),
            (ph::BRACKETS_CURLY, "Autocompletar", "Ctrl+Espacio", Cmd::Complete),
            (ph::CROSSHAIR, "Ir a definición", "F12", Cmd::Definition),
            (ph::LIST_MAGNIFYING_GLASS, "Buscar referencias", "Mayús+F12", Cmd::References),
            (ph::TEXT_ALIGN_LEFT, "Formatear documento", "Mayús+Alt+F", Cmd::Format),
            (ph::MAGNIFYING_GLASS, "Buscar en el archivo", "Ctrl+F", Cmd::Find(false)),
            (ph::SWAP, "Reemplazar en el archivo", "Ctrl+H", Cmd::Find(true)),
            (ph::ARROW_RIGHT, "Ir a línea", "Ctrl+G", Cmd::Line(usize::MAX, 0)),
            (ph::COLUMNS, "Dividir el editor", "Ctrl+Mayús+D", Cmd::Split),
            (ph::CHAT_CIRCLE_DOTS, "Mostrar/ocultar chat", "Ctrl+L", Cmd::Chat),
            (ph::TERMINAL_WINDOW, "Mostrar/ocultar terminal", "Ctrl+J", Cmd::Terminal),
            (ph::PLUS, "Nueva terminal", "", Cmd::NewTerminal),
            (ph::SWAP, "Mostrar/ocultar barra lateral", "Ctrl+B", Cmd::Sidebar),
            (ph::FILES, "Explorador", "Ctrl+Mayús+E", Cmd::Show(Tab::Files)),
            (ph::MAGNIFYING_GLASS, "Buscar en el proyecto", "Ctrl+Mayús+F", Cmd::Show(Tab::Search)),
            (ph::GIT_BRANCH, "Git: cambios y commit", "Ctrl+Mayús+G", Cmd::Show(Tab::Git)),
            (ph::ARROW_DOWN, "Git: pull", "", Cmd::Pull),
            (ph::ARROW_UP, "Git: push", "", Cmd::Push),
            (ph::PALETTE, "Ajustes: apariencia", "Ctrl+,", Cmd::Look),
            (ph::KEY, "Ajustes: modelos y API keys", "", Cmd::Models),
            (ph::ARROW_LEFT, "Atrás", "Alt+←", Cmd::Back(true)),
            (ph::ARROW_RIGHT, "Adelante", "Alt+→", Cmd::Back(false)),
            (ph::QUESTION, "Ayuda: guía de Forja", "F1", Cmd::Help(None)),
            (ph::KEYBOARD, "Ayuda: atajos de teclado", "", Cmd::Help(Some("Atajos de teclado"))),
        ]
        .into_iter()
        .map(|(i, n, k, c)| (format!("{i}  {n}"), k, c))
        .collect();
        for (name, m) in &self.exts {
            for (id, title) in &m.commands {
                v.push((format!("{}  {}: {title}", ph::PUZZLE_PIECE, m.title), "", Cmd::Ext(name.clone(), id.clone())));
            }
        }
        for (name, cmd) in self.root.as_deref().map(forja_tasks::detect).unwrap_or_default() {
            v.push((format!("{}  Tarea: {name}", ph::PLAY), "", Cmd::Task(name, cmd)));
        }
        v
    }

    fn palette_ui(&mut self, ctx: &egui::Context) {
        if self.palette.is_none() {
            return;
        }
        let (root, commands) = (self.project_dir().unwrap_or_default(), self.commands());
        let p = self.palette.as_mut().unwrap();
        let key = |k| ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, k));
        let (down, up, enter, esc) = (key(egui::Key::ArrowDown), key(egui::Key::ArrowUp), key(egui::Key::Enter), key(egui::Key::Escape));
        let mut why = "Nada coincide";
        let items: Vec<(String, String, Cmd)> = if p.mode == Mode::Rename {
            let name = p.query.trim();
            if name.is_empty() { Vec::new() } else { vec![(format!("{}  Renombrar a «{name}» en todo el proyecto", ph::PENCIL_SIMPLE), "Intro".into(), Cmd::Rename(name.to_owned()))] }
        } else if let Mode::New(folder) = p.mode {
            match new_path(&self.new_in, &p.query) {
                Ok(path) => {
                    let rel = path.strip_prefix(&root).unwrap_or(&path).display().to_string();
                    let what = if folder { "la carpeta" } else { "el archivo" };
                    vec![(format!("{}  Crear {what} {rel}", if folder { ph::FOLDER_PLUS } else { ph::FILE_PLUS }), "Intro".into(), Cmd::Create(path, folder))]
                }
                Err(e) => {
                    why = e;
                    Vec::new()
                }
            }
        } else if p.mode == Mode::Line {
            // «120» o «120:8» (línea y columna, desde 1).
            let mut nums = p.query.split([':', ',']).map(|n| n.trim().parse::<usize>().ok());
            match (nums.next().flatten(), nums.next().flatten()) {
                (Some(l), c) if l > 0 => vec![(format!("{}  Ir a la línea {l}", ph::ARROW_RIGHT), String::new(), Cmd::Line(l - 1, c.unwrap_or(1).saturating_sub(1)))],
                _ => Vec::new(),
            }
        } else if p.mode == Mode::Files {
            let mut scored: Vec<_> = self
                .files
                .iter()
                .filter_map(|f| {
                    // Con / o con \ (como se escriba): en Windows las rutas van con \.
                    let rel = f.strip_prefix(&root).unwrap_or(f).display().to_string().replace('\\', "/");
                    search::fuzzy(&rel, &p.query).map(|s| (s, rel, f))
                })
                .collect();
            scored.sort_by_key(|(s, ..)| -s);
            scored.into_iter().take(60).map(|(_, rel, f)| (rel, String::new(), Cmd::Open(f.clone()))).collect()
        } else {
            let q = p.query.to_lowercase();
            commands
                .into_iter()
                .filter(|(n, ..)| q.split_whitespace().all(|w| n.to_lowercase().contains(w)))
                .map(|(n, k, c)| (n, k.to_owned(), c))
                .collect()
        };
        if items.is_empty() {
            p.selected = 0;
        } else {
            p.selected = p.selected.min(items.len() - 1);
            if down { p.selected = (p.selected + 1) % items.len() }
            if up { p.selected = (p.selected + items.len() - 1) % items.len() }
        }
        let mut run = enter.then(|| items.get(p.selected).map(|i| i.2.clone())).flatten();
        let mut close = esc || run.is_some();
        let width = (ctx.content_rect().width() * 0.5).clamp(360.0, 700.0);
        egui::Area::new(egui::Id::unique("paleta"))
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 40.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(width);
                    let hint = match p.mode {
                        Mode::Files => "Nombre del archivo",
                        Mode::Line => "Número de línea (y :columna)",
                        Mode::Rename => "Nombre nuevo",
                        Mode::New(false) => "Nombre del archivo nuevo (también con carpetas: src/nuevo.rs)",
                        Mode::New(true) => "Nombre de la carpeta nueva",
                        Mode::Commands => "Escribe una orden",
                    };
                    let out = egui::TextEdit::singleline(&mut p.query).hint_text(hint).desired_width(f32::INFINITY).show(ui);
                    if std::mem::take(&mut p.select_all) {
                        let mut st = out.state.clone();
                        st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(p.query.chars().count()))));
                        st.store(ui.ctx(), out.response.response.id);
                    }
                    let r = out.response.response;
                    r.request_focus();
                    if r.changed() {
                        p.selected = 0;
                    }
                    egui::ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
                        for (n, (name, keys, cmd)) in items.iter().enumerate() {
                            let r = ui.horizontal(|ui| {
                                let r = ui.selectable_label(n == p.selected, name);
                                if !keys.is_empty() {
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        ui.add_space(14.0); // sitio para la barra de desplazamiento
                                        ui.weak(keys)
                                    });
                                }
                                r
                            });
                            if n == p.selected && (up || down) {
                                r.inner.scroll_to_me(None);
                            }
                            if r.inner.clicked() {
                                run = Some(cmd.clone());
                                close = true;
                            }
                        }
                        if items.is_empty() {
                            ui.weak(match p.mode {
                                Mode::Files if self.files.is_empty() => "Abre una carpeta para buscar archivos",
                                Mode::Line => "Escribe un número de línea",
                                Mode::Rename => "Escribe el nombre nuevo",
                                _ => why,
                            });
                        }
                    });
                });
            });
        if close {
            self.palette = None;
        }
        if let Some(c) = run {
            self.exec(c);
        }
    }

    fn search_panel(&mut self, ui: &mut egui::Ui) {
        let Some(root) = self.project_dir() else {
            ui.weak("Abre una carpeta para buscar en ella.");
            return;
        };
        let s = &mut self.search;
        let r = ui.add(egui::TextEdit::singleline(&mut s.query).hint_text(format!("{} Buscar (Intro)", ph::MAGNIFYING_GLASS)).desired_width(f32::INFINITY));
        if std::mem::take(&mut s.focus) {
            r.request_focus();
        }
        let mut go = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        ui.horizontal(|ui| {
            ui.toggle_value(&mut s.case, "Aa").on_hover_text("Distinguir mayúsculas");
            ui.toggle_value(&mut s.word, "Palabra").on_hover_text("Solo palabras completas");
            ui.toggle_value(&mut s.regex, ".*").on_hover_text("Expresión regular");
            go |= parts::icon_button(ui, ph::MAGNIFYING_GLASS, "Buscar").clicked();
        });
        ui.add(egui::TextEdit::singleline(&mut s.replace).hint_text("Reemplazar por").desired_width(f32::INFINITY));
        let mut replace = false;
        ui.horizontal(|ui| {
            replace = ui.add_enabled(!s.hits.is_empty(), egui::Button::new("Reemplazar todo")).clicked();
            ui.weak(&s.msg);
        });
        let re = || search::pattern(&s.query, s.case, s.word, s.regex);
        if go && !s.query.is_empty() {
            match re() {
                Ok(re) => {
                    s.hits = search::find(&root, &re);
                    let files = s.hits.iter().map(|h| &h.path).collect::<HashSet<_>>().len();
                    s.msg = format!("{} resultados en {files} archivos", s.hits.len());
                }
                Err(e) => s.msg = format!("Expresión no válida: {e}"),
            }
        }
        if replace {
            self.replace_all(&root);
            return;
        }
        ui.separator();
        let s = &self.search;
        let row = ui.text_style_height(&egui::TextStyle::Body) + ui.spacing().item_spacing.y;
        let mut open = None;
        egui::ScrollArea::both().id_salt("resultados").auto_shrink(false).show_rows(ui, row, s.hits.len(), |ui, rows| {
            for h in &s.hits[rows] {
                let name = h.path.file_name().unwrap_or_default().to_string_lossy();
                let (icon, color) = parts::file_icon(&h.path, ui.visuals().dark_mode);
                let mut job = egui::text::LayoutJob::default();
                let fam = egui::FontId::new(ui.style().text_styles[&egui::TextStyle::Body].size, egui::FontFamily::Name(look::FILE_ICONS.into()));
                job.append(&format!("{icon} "), 0.0, egui::TextFormat::simple(fam, color));
                let body = egui::TextStyle::Body.resolve(ui.style());
                job.append(&format!("{name}:{}  ", h.line + 1), 0.0, egui::TextFormat::simple(body.clone(), ui.visuals().weak_text_color()));
                job.append(&h.text, 0.0, egui::TextFormat::simple(body, ui.visuals().text_color()));
                let text = job;
                let label = egui::Label::new(text).wrap_mode(egui::TextWrapMode::Extend).sense(egui::Sense::click());
                if ui.add(label).on_hover_text(h.path.display().to_string()).clicked() {
                    open = Some((h.path.clone(), h.line, h.col));
                }
            }
        });
        if let Some((p, l, c)) = open {
            self.open_at(p, l, c);
        }
    }

    fn replace_all(&mut self, root: &Path) {
        let s = &self.search;
        let Ok(re) = search::pattern(&s.query, s.case, s.word, s.regex) else { return };
        let mut files: Vec<PathBuf> = s.hits.iter().map(|h| h.path.clone()).collect();
        files.dedup();
        // Un archivo con cambios sin guardar se saltaría al reemplazar en disco: mejor avisar y no tocarlo.
        let dirty: Vec<_> = self.docs.iter().filter(|d| d.dirty && files.contains(&d.path)).map(|d| d.name()).collect();
        if !dirty.is_empty() {
            return self.toasts.error(&format!("Guarda antes estos archivos: {}", dirty.join(", ")));
        }
        let ask = format!("¿Reemplazar {} coincidencias en {} archivos por «{}»? No se puede deshacer.", s.hits.len(), files.len(), s.replace);
        if MessageDialog::new().set_title("Forja").set_description(ask).set_buttons(MessageButtons::YesNo).show() != MessageDialogResult::Yes {
            return;
        }
        let with = if s.regex { s.replace.clone() } else { s.replace.replace('$', "$$") };
        match search::replace(&files, &re, &with) {
            Ok(n) => {
                self.search.hits.clear();
                self.search.msg = format!("{n} reemplazos hechos");
                self.toasts.add(format!("{n} reemplazos hechos"));
            }
            Err(e) => self.toasts.error(&format!("No se pudo reemplazar: {e}")),
        }
        self.reload_clean();
        let _ = root;
    }

    fn git_panel(&mut self, ui: &mut egui::Ui) {
        let Some(root) = self.root.clone() else {
            ui.weak("Abre una carpeta para usar git.");
            return;
        };
        if self.git.status.is_none() {
            self.git_refresh();
        }
        let mut refresh = false;
        let mut run = None;
        let g = &mut self.git;
        match g.status.as_ref().unwrap() {
            Err(e) => {
                if e.contains("not a git repository") {
                    ui.label("Esta carpeta no es un repositorio git.");
                    if ui.button("Crear repositorio (git init)").clicked() {
                        g.note = git::git(&root, &["init"]).unwrap_or_else(|e| e);
                        refresh = true;
                    }
                } else {
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
            }
            Ok(st) => {
                ui.horizontal(|ui| {
                    ui.label("Rama");
                    let current = st.branch.split(' ').next().unwrap_or("").to_owned();
                    let mut pick = current.clone();
                    egui::ComboBox::from_id_salt("rama").selected_text(&st.branch).show_ui(ui, |ui| {
                        for b in &g.branches {
                            ui.selectable_value(&mut pick, b.clone(), b);
                        }
                    });
                    if pick != current {
                        g.note = git::git(&root, &["switch", &pick]).map(|_| format!("Ahora en {pick}")).unwrap_or_else(|e| e);
                        refresh = true;
                    }
                });
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut g.new_branch).hint_text("Nueva rama").desired_width(140.0));
                    let name = g.new_branch.trim().to_owned();
                    if ui.add_enabled(!name.is_empty(), egui::Button::new("Crear")).clicked() {
                        g.note = git::git(&root, &["switch", "-c", &name]).map(|_| format!("Rama {name} creada")).unwrap_or_else(|e| e);
                        g.new_branch.clear();
                        refresh = true;
                    }
                });
                ui.horizontal(|ui| {
                    if ui.button(format!("{} Pull", ph::ARROW_DOWN)).clicked() { run = Some(Cmd::Pull) }
                    if ui.button(format!("{} Push", ph::ARROW_UP)).clicked() { run = Some(Cmd::Push) }
                    if parts::icon_button(ui, ph::ARROWS_CLOCKWISE, "Volver a leer el estado").clicked() { refresh = true }
                });
                if !g.note.is_empty() {
                    ui.weak(&g.note);
                }
                ui.separator();
                if st.files.is_empty() {
                    ui.weak("Sin cambios.");
                } else {
                    ui.horizontal(|ui| {
                        ui.strong(format!("Cambios ({})", st.files.len()));
                        if ui.small_button("Marcar todos").clicked() {
                            g.checked = st.files.iter().map(|(_, p)| p.clone()).collect();
                        }
                    });
                    egui::ScrollArea::vertical().id_salt("cambios").max_height(ui.available_height() - 140.0).show(ui, |ui| {
                        for (xy, path) in &st.files {
                            ui.horizontal(|ui| {
                                let mut on = g.checked.contains(path);
                                if ui.checkbox(&mut on, "").changed() {
                                    if on { g.checked.insert(path.clone()) } else { g.checked.remove(path) };
                                }
                                let label = egui::Label::new(format!("{xy}  {path}  {}", ph::GIT_DIFF)).sense(egui::Sense::click());
                                if ui.add(label).on_hover_text("Ver los cambios").clicked() {
                                    g.diff = Some((path.clone(), git::diff(&root, xy, path)));
                                }
                            });
                        }
                    });
                    ui.add(egui::TextEdit::multiline(&mut g.msg).hint_text("Mensaje del commit").desired_rows(2).desired_width(f32::INFINITY));
                    let n = g.checked.len();
                    if ui.add_enabled(n > 0 && !g.msg.trim().is_empty(), egui::Button::new(format!("{} Commit ({n} archivos)", ph::GIT_COMMIT))).clicked() {
                        let files: Vec<_> = g.checked.iter().cloned().collect();
                        match git::commit(&root, &files, g.msg.trim()) {
                            Ok(out) => {
                                g.note = out.lines().next().unwrap_or("Commit hecho").to_owned();
                                self.toasts.add(format!("Commit hecho ({n} archivos)"));
                                g.msg.clear();
                                g.checked.clear();
                            }
                            Err(e) => g.note = e,
                        }
                        refresh = true;
                    }
                }
            }
        }
        if refresh {
            self.git_refresh();
            self.reload_clean();
        }
        if let Some(c) = run {
            self.exec(c);
        }
    }

    /// Funciones, clases… del archivo activo según su servidor de lenguaje. Se vuelve a pedir cuando cambia el texto,
    /// como mucho dos veces por segundo; la fila del símbolo donde está el cursor va marcada.
    fn outline_panel(&mut self, ui: &mut egui::Ui) {
        let Some(d) = self.docs.get(self.active).filter(|d| !d.help) else {
            ui.weak("Abre un archivo para ver su esquema.");
            return;
        };
        let (key, cursor) = ((d.path.clone(), d.text.version), lsp_pos(&d.text.rope, d.cursor()));
        if self.lsp.get(&key.0).is_none() {
            ui.weak("Este archivo no tiene servidor de lenguaje, y el esquema sale de él.");
            return;
        }
        if self.outline.key != key {
            let now = ui.input(|i| i.time);
            if now - self.outline.asked >= 0.5 {
                if self.outline.key.0 != key.0 {
                    self.outline.list.clear();
                }
                self.sync_lsp();
                if let Some(s) = self.lsp.get(&key.0) {
                    s.symbols(&key.0);
                }
                (self.outline.key, self.outline.asked) = (key, now);
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(0.5 - (now - self.outline.asked)));
            }
        }
        let list = &self.outline.list;
        if list.is_empty() {
            ui.weak("Sin símbolos (o el servidor aún no ha contestado).");
            return;
        }
        let here = list.iter().rposition(|s| s.pos <= cursor);
        let mut go = None;
        egui::ScrollArea::both().id_salt("esquema").auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (i, s) in list.iter().enumerate() {
                let icon = match s.kind {
                    5 | 10 | 11 | 23 => ph::CUBE,
                    6 | 9 | 12 => ph::FUNCTION,
                    2..=4 => ph::PACKAGE,
                    14 | 22 => ph::HASH_STRAIGHT,
                    _ => ph::DOT_OUTLINE,
                };
                ui.horizontal(|ui| {
                    ui.add_space(s.depth as f32 * 14.0);
                    let text = format!("{icon}  {}", s.name);
                    if ui.selectable_label(Some(i) == here, text).clicked() {
                        go = Some(s.pos);
                    }
                });
            }
        });
        if let Some(pos) = go {
            self.mark();
            if let Some(d) = self.docs.get_mut(self.active) {
                d.goto = Some(from_lsp(&d.text.rope, pos));
            }
        }
    }

    /// Commits de git que tocaron el archivo activo; uno con un clic muestra lo que cambió en él.
    fn history_panel(&mut self, ui: &mut egui::Ui) {
        let Some(path) = self.docs.get(self.active).filter(|d| !d.help).map(|d| d.path.clone()) else {
            ui.weak("Abre un archivo para ver su historial.");
            return;
        };
        let root = self.root.clone().unwrap_or_else(|| path.parent().map(Path::to_path_buf).unwrap_or_default());
        // shortcut: git log va en el hilo de la interfaz, como el resto de git; si tarda en repositorios enormes, a un hilo.
        if self.history.as_ref().is_none_or(|h| h.0 != path) {
            self.history = Some((path.clone(), git::log(&root, &path)));
        }
        let mut show = None;
        match &self.history.as_ref().unwrap().1 {
            Err(e) if e.contains("not a git repository") => {
                ui.weak("Este archivo no está en un repositorio git.");
            }
            Err(e) => {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            Ok(list) if list.is_empty() => {
                ui.weak("Ningún commit ha tocado este archivo todavía.");
            }
            Ok(list) => {
                egui::ScrollArea::vertical().id_salt("historial").auto_shrink(false).show(ui, |ui| {
                    for c in list {
                        let r = ui.add(egui::Button::selectable(false, egui::RichText::new(&c.subject).strong()).wrap()).on_hover_text("Ver lo que cambió en este commit");
                        ui.weak(format!("{}  {}  {}", c.date, c.author, c.hash));
                        ui.add_space(4.0);
                        if r.clicked() {
                            show = Some(c.hash.clone());
                        }
                    }
                });
            }
        }
        if let Some(hash) = show {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            self.git.diff = Some((format!("{name} en {hash}"), git::show(&root, &hash, &path)));
        }
    }

    /// Sin pestañas: logo de fondo, abrir carpeta o archivo, lo reciente y los atajos principales dibujados como teclas.
    fn welcome(&mut self, ui: &mut egui::Ui) {
        let full = ui.max_rect();
        let logo = self.logo.get_or_insert_with(|| {
            let mut r = png::Decoder::new(std::io::Cursor::new(&include_bytes!("../assets/forja.png")[..])).read_info().expect("logo");
            let mut buf = vec![0; r.output_buffer_size().unwrap_or(0)];
            let info = r.next_frame(&mut buf).expect("logo");
            let img = egui::ColorImage::from_rgba_unmultiplied([info.width as usize, info.height as usize], &buf[..info.buffer_size()]);
            ui.ctx().load_texture("logo", img, egui::TextureOptions::LINEAR)
        });
        // El logo, grande y casi transparente, asoma por la derecha.
        let side = (full.height() * 0.7).min(full.width() * 0.5);
        let at = egui::Rect::from_center_size(egui::pos2(full.right() - side * 0.38, full.center().y), egui::vec2(side, side));
        let tint = egui::Color32::from_white_alpha(if ui.visuals().dark_mode { 14 } else { 22 });
        ui.painter_at(full).image(logo.id(), at, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), tint);

        let left = full.left() + (full.width() * 0.08).max(24.0);
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(egui::Rect::from_min_max(egui::pos2(left, full.top() + full.height() * 0.12), full.max)));
        ui.set_max_width(720.0);
        ui.label(egui::RichText::new("Forja").size(40.0).strong());
        ui.weak("Abre una carpeta para trabajar en un proyecto, o sigue con algo reciente.");
        ui.add_space(22.0);
        let mut open: Option<(PathBuf, bool)> = None;
        ui.columns(2, |c| {
            let ui = &mut c[0];
            ui.strong("Empezar");
            ui.add_space(4.0);
            if ui.add(egui::Button::new(format!("{}  Abrir carpeta…", ph::FOLDER_OPEN)).frame(false)).clicked() {
                self.open_folder_dialog();
            }
            if ui.add(egui::Button::new(format!("{}  Abrir archivo…", ph::FILE_PLUS)).frame(false)).clicked() {
                self.open_file_dialog();
            }
            if ui.add(egui::Button::new(format!("{}  Guía de Forja", ph::QUESTION)).frame(false)).clicked() {
                self.help(None);
            }
            for (title, list, dir) in [("Carpetas recientes", &self.settings.recent_folders, true), ("Archivos recientes", &self.settings.recent_files, false)] {
                ui.add_space(16.0);
                ui.strong(title);
                ui.add_space(4.0);
                let mut any = false;
                for p in list.iter().filter(|p| if dir { p.is_dir() } else { p.is_file() }).take(6) {
                    any = true;
                    let name = p.file_name().unwrap_or_default().to_string_lossy();
                    let icon = if dir { ph::FOLDER_SIMPLE } else { ph::FILE };
                    ui.horizontal(|ui| {
                        if ui.add(egui::Button::new(format!("{icon}  {name}")).frame(false)).on_hover_text(p.display().to_string()).clicked() {
                            open = Some((p.clone(), dir));
                        }
                        let parent = p.parent().map(|q| q.display().to_string()).unwrap_or_default();
                        ui.add(egui::Label::new(egui::RichText::new(parent).weak().small()).truncate());
                    });
                }
                if !any {
                    ui.weak("Nada todavía.");
                }
            }

            let ui = &mut c[1];
            ui.strong("Atajos");
            ui.add_space(6.0);
            let keys = [
                ("Ctrl+Mayús+P", "Todas las órdenes"),
                ("Ctrl+P", "Ir a un archivo"),
                ("Ctrl+Mayús+F", "Buscar en el proyecto"),
                ("Ctrl+Mayús+O", "Abrir carpeta"),
                ("Ctrl+L", "Chat"),
                ("Ctrl+J", "Terminal"),
                ("Ctrl+,", "Apariencia"),
                ("F1", "Guía"),
            ];
            egui::Grid::new("atajos").num_columns(2).spacing([14.0, 10.0]).show(ui, |ui| {
                for (k, what) in keys {
                    ui.horizontal(|ui| parts::keycap(ui, k));
                    ui.label(what);
                    ui.end_row();
                }
            });
        });
        match open {
            Some((p, true)) => self.set_root(p),
            Some((p, false)) => self.open(p),
            None => {}
        }
    }

    fn diff_window(&mut self, ctx: &egui::Context) {
        let Some((path, text)) = &self.git.diff else { return };
        let mut open = true;
        let (add, del) = (egui::Color32::from_rgb(70, 150, 80), egui::Color32::from_rgb(200, 80, 70));
        egui::Window::new(format!("Cambios: {path}")).open(&mut open).default_size([720.0, 480.0]).pivot(egui::Align2::CENTER_CENTER).default_pos(ctx.content_rect().center()).show(ctx, |ui| {
            egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
                for line in text.lines() {
                    let t = egui::RichText::new(line).monospace();
                    let t = match line.as_bytes().first() {
                        Some(b'+') if !line.starts_with("+++") => t.color(add),
                        Some(b'-') if !line.starts_with("---") => t.color(del),
                        Some(b'@') => t.weak(),
                        _ => t,
                    };
                    ui.add(egui::Label::new(t).wrap_mode(egui::TextWrapMode::Extend));
                }
            });
        });
        if !open {
            self.git.diff = None;
        }
    }

    fn models_page(&mut self, ui: &mut egui::Ui, m: &mut ModelsPage) {
        let s = &mut self.settings;
        let mut save = false;
        // Resultados de las cargas de modelos que han terminado.
        m.loading.retain(|(name, slot)| {
            let Some(res) = slot.lock().unwrap().take() else { return true };
            match res {
                Ok(models) => {
                    m.notes.insert(name.clone(), format!("{} modelos cargados", models.len()));
                    self.toasts.add(format!("{name}: {} modelos cargados", models.len()));
                    if let Some(p) = s.providers.iter_mut().find(|p| &p.name == name) {
                        p.context = models.iter().filter_map(|(m, c)| Some((m.clone(), (*c)?))).collect();
                        p.models = models.into_iter().map(|(m, _)| m).collect();
                        save = true;
                    }
                }
                Err(e) => {
                    m.notes.insert(name.clone(), format!("No se pudieron cargar los modelos: {e}"));
                }
            }
            false
        });
        let wake = self.lsp.wake.clone();
        let load = |m: &mut ModelsPage, p: &forja_config::Provider| {
            let slot: Slot<_> = Arc::new(Mutex::new(None));
            let (sl, prov, wake) = (slot.clone(), p.clone(), wake.clone());
            std::thread::spawn(move || {
                *sl.lock().unwrap() = Some(forja_agent::list_models(&prov, forja_agent::key::load(&prov.name)));
                wake();
            });
            m.notes.insert(p.name.clone(), "Cargando modelos…".into());
            m.loading.push((p.name.clone(), slot));
        };

        ui.heading("Modelos y API keys");
        ui.weak("Usa el proveedor y el modelo que quieras: ninguno viene elegido de serie. Las claves se guardan en el Administrador de credenciales de Windows y solo salen de este equipo hacia su proveedor.");
        ui.add_space(8.0);
        ui.columns(2, |c| {
            let ui = &mut c[0];
            ui.strong("Tus proveedores");
            if s.providers.is_empty() {
                ui.weak("Todavía no hay ninguno: añádelo a la derecha.");
            }
            let mut remove = None;
            for (i, p) in s.providers.iter().enumerate() {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.strong(&p.name);
                        let prefix = forja_config::PRESETS.iter().find(|x| x.2 == p.base_url && !x.4.is_empty()).map(|x| x.4);
                        let key = match (forja_agent::key::load(&p.name), prefix) {
                            (None, _) => "sin clave",
                            (Some(k), Some(pre)) if !k.starts_with(pre) => "la clave guardada no parece de este proveedor",
                            _ => "clave guardada",
                        };
                        ui.weak(format!("· {} modelos · {key}", p.models.len()));
                    });
                    if !p.base_url.is_empty() {
                        ui.weak(&p.base_url);
                    }
                    if let Some(n) = m.notes.get(&p.name) {
                        ui.label(n);
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Cargar modelos").clicked() {
                            load(m, p);
                        }
                        if ui.button("Quitar").on_hover_text("Borra también su clave").clicked() {
                            remove = Some(i);
                        }
                    });
                });
            }
            if let Some(i) = remove {
                let p = s.providers.remove(i);
                forja_agent::key::delete(&p.name);
                if s.default_model.as_deref().is_some_and(|d| d.starts_with(&format!("{}/", p.name))) {
                    s.default_model = None;
                }
                save = true;
            }
            ui.add_space(8.0);
            ui.strong("Modelo por defecto del chat");
            let shown = s.default_model.clone().unwrap_or_else(|| "Ninguno: preguntar al abrir el chat".into());
            egui::ComboBox::from_id_salt("defecto").width(300.0).selected_text(shown).show_ui(ui, |ui| {
                save |= ui.selectable_value(&mut s.default_model, None, "Ninguno: preguntar al abrir el chat").changed();
                for p in &s.providers {
                    for model in &p.models {
                        let v = format!("{}/{model}", p.name);
                        save |= ui.selectable_value(&mut s.default_model, Some(v.clone()), v).changed();
                    }
                }
            });

            let ui = &mut c[1];
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.strong("Añadir proveedor");
                let presets = forja_config::PRESETS;
                let before = m.preset;
                egui::ComboBox::from_id_salt("tipo").width(260.0).selected_text(presets[m.preset].0).show_index(ui, &mut m.preset, presets.len(), |i| presets[i].0);
                let (pname, kind, url, needs_key, prefix) = presets[m.preset];
                if before != m.preset || m.name.is_empty() && m.url.is_empty() {
                    m.name = pname.to_owned();
                    m.url = url.to_owned();
                }
                ui.label("Nombre");
                ui.text_edit_singleline(&mut m.name);
                if kind == forja_config::Kind::OpenAi {
                    ui.label("URL base");
                    ui.text_edit_singleline(&mut m.url);
                }
                ui.label(if needs_key { "API key" } else { "API key (no hace falta)" });
                ui.add(egui::TextEdit::singleline(&mut m.key).password(true));
                let typed = m.key.trim();
                if !prefix.is_empty() && !typed.is_empty() && !typed.starts_with(prefix) {
                    ui.colored_label(ui.visuals().warn_fg_color, format!("{} Las claves de {pname} suelen empezar por «{prefix}». ¿Seguro que es la clave?", ph::WARNING));
                }
                ui.weak("Al guardar, Forja pide la lista de modelos al proveedor. Con el nombre de uno que ya tengas, cambias su clave.");
                let name = m.name.trim().to_owned();
                let ok = !name.is_empty() && !name.contains('/') && (kind == forja_config::Kind::Anthropic || m.url.starts_with("http"));
                if ui.add_enabled(ok, egui::Button::new("Guardar y cargar modelos")).clicked() {
                    let key = std::mem::take(&mut m.key);
                    if !key.trim().is_empty() && !forja_agent::key::save(&name, key.trim()) {
                        self.toasts.error("No se pudo guardar la clave en el Administrador de credenciales de Windows.");
                    } else {
                        let url = if kind == forja_config::Kind::Anthropic { String::new() } else { m.url.trim().trim_end_matches('/').to_owned() };
                        let p = forja_config::Provider { name: name.clone(), kind, base_url: url, models: Vec::new(), context: Default::default() };
                        match s.providers.iter_mut().find(|q| q.name == name) {
                            Some(q) => (q.kind, q.base_url) = (p.kind, p.base_url.clone()),
                            None => s.providers.push(p.clone()),
                        }
                        load(m, &p);
                        save = true;
                    }
                }
            });
        });
        if save {
            if let Err(e) = self.settings.save() {
                self.toasts.error(&format!("No se pudieron guardar los ajustes: {e}"));
            }
        }
    }

    /// Lo que se lee de las extensiones activas (de VS Code: solo datos): temas de color, snippets y gramáticas.
    fn load_extensions(&mut self) {
        let base = forja_config::ext::dir();
        let names: Vec<String> = forja_config::ext::list(&base).into_iter().filter(|n| !self.settings.ext_off.contains(n)).collect();
        // Primero los lenguajes de todas: una extensión puede traer la gramática y otra declarar el lenguaje.
        let langs: Vec<(String, Vec<String>)> = names.iter().flat_map(|n| forja_syntax::vscode::languages(&base.join(n))).collect();
        let exts_of = |lang: &str| -> Vec<String> {
            let mut v: Vec<String> = langs.iter().filter(|l| l.0 == lang).flat_map(|l| l.1.clone()).collect();
            v.extend(LANG_EXTS.iter().filter(|l| l.0 == lang).flat_map(|l| l.1.split(' ')).map(String::from));
            v
        };
        let (mut themes, mut snips, mut grammars) = (Vec::new(), Vec::new(), Vec::new());
        self.exts.clear();
        for name in &names {
            let dir = base.join(name);
            match ext::manifest(&dir) {
                Some(Ok(m)) => self.exts.push((name.clone(), m)),
                Some(Err(e)) => self.toasts.error(format!("Extensión {name}: {e}")),
                None => {}
            }
            for t in forja_syntax::vscode::themes(&dir) {
                match t {
                    Ok(t) => themes.push(t),
                    Err(e) => self.toasts.error(format!("Extensión {name}: no se pudo leer un tema: {e}")),
                }
            }
            for s in forja_syntax::vscode::snippets(&dir) {
                match s {
                    Ok(s) => snips.push(s),
                    Err(e) => self.toasts.error(format!("Extensión {name}: no se pudieron leer sus snippets: {e}")),
                }
            }
            for g in forja_syntax::vscode::grammars(&dir, &exts_of) {
                match g {
                    Ok(g) => grammars.push(g),
                    Err(e) => self.toasts.error(format!("Extensión {name}: no se pudo leer una gramática: {e}")),
                }
            }
        }
        self.hl.set_extra(themes);
        self.hl.set_grammars(grammars);
        // Los colores guardados de cada archivo son de las gramáticas de antes.
        for d in &mut self.docs {
            d.colors = Default::default();
        }
        // Cada snippet con las extensiones de archivo de su lenguaje: las que declaren las extensiones y las habituales.
        self.snippets = snips.into_iter().map(|s| (exts_of(&s.lang), s)).collect();
    }

    /// Snippets para el lenguaje de `path`, como entradas de la lista de autocompletado.
    fn snippet_items(&self, path: &Path) -> Vec<Completion> {
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        self.snippets
            .iter()
            .filter(|(exts, _)| exts.contains(&ext))
            .map(|(_, s)| Completion { label: s.prefix.clone(), detail: format!("{} {}", ph::PUZZLE_PIECE, s.name), insert: s.body.clone(), stops: s.stops.clone() })
            .collect()
    }

    /// Lanza una orden de extensión en otro hilo con el texto y la selección del archivo activo.
    fn run_ext(&mut self, name: &str, id: &str) {
        let Some((_, m)) = self.exts.iter().find(|e| e.0 == name) else { return };
        let wasm = match fs::read(&m.wasm) {
            Ok(w) => w,
            Err(e) => return self.toasts.error(format!("Extensión {}: no se pudo leer {}: {e}", m.title, m.wasm.display())),
        };
        // Solo los permisos que pide y que el usuario ha aprobado.
        let approved = self.settings.ext_perms.get(name).cloned().unwrap_or_default();
        let perms = m.perms.iter().filter(|p| approved.contains(p)).cloned().collect();
        let d = self.docs.get(self.active).filter(|d| !d.help);
        let sel = d.map_or((0, 0), |d| (d.text.primary(0).start(), d.text.primary(0).end()));
        let job = ext::Job {
            command: id.to_owned(),
            text: d.map(|d| d.text.rope.to_string()).unwrap_or_default(),
            selection: d.map(|d| d.text.rope.slice(sel.0..sel.1).to_string()).unwrap_or_default(),
            root: self.root.clone(),
            perms,
            restricted: self.restricted(),
        };
        let slot: Slot<ext::Out> = Arc::new(Mutex::new(None));
        let (s, wake) = (slot.clone(), self.lsp.wake.clone());
        std::thread::spawn(move || {
            *s.lock().unwrap() = Some(ext::run(&wasm, job));
            wake();
        });
        self.ext_jobs.push((d.map(|d| d.path.clone()), d.map_or(0, |d| d.text.version), sel, slot));
        self.editor_next = true; // desde un menú o la paleta, el teclado vuelve al editor (Ctrl+Z deshace lo de la extensión)
    }

    /// Aplica lo que pidieron las órdenes de extensión que han acabado.
    fn ext_results(&mut self) {
        let done: Vec<_> = self.ext_jobs.extract_if(.., |j| j.3.lock().unwrap().is_some()).collect();
        for (path, version, (a, b), slot) in done {
            let out = slot.lock().unwrap().take().unwrap();
            if let Some(e) = out.error {
                self.toasts.error(format!("La extensión falló: {e}"));
            }
            for n in out.notes {
                self.toasts.add(n);
            }
            if out.text.is_some() || out.selection.is_some() {
                match self.docs.iter_mut().find(|d| Some(&d.path) == path.as_ref()) {
                    Some(d) if d.text.version == version && d.readonly.is_none() => {
                        if let Some(t) = out.text {
                            d.text.set_text(0, &t);
                        } else if let Some(s) = out.selection {
                            let end = a + s.chars().count();
                            d.text.replace(0, vec![(a, b, s)]);
                            d.text.select(0, a, end);
                        }
                        (d.dirty, d.changed) = (true, true);
                    }
                    _ => self.toasts.error("La extensión no ha cambiado el texto: cambió mientras trabajaba, se cerró o es de solo lectura."),
                }
            }
            for cmd in out.runs {
                self.task(&format!("Extensión: {cmd}"), &cmd);
            }
        }
    }

    /// Pregunta si se dan a una extensión recién instalada los permisos que pide.
    fn ext_ask_ui(&mut self, ctx: &egui::Context) {
        let Some((name, perms)) = &self.ext_ask else { return };
        let mut answer = None;
        egui::Modal::new(egui::Id::unique("permisos-extension")).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.label(egui::RichText::new(format!("{}  La extensión {name} pide permiso para:", ph::SHIELD_WARNING)).size(16.0).strong());
            ui.add_space(6.0);
            for p in perms {
                let what = ext::PERMS.iter().find(|k| k.0 == p).map_or("", |k| k.1);
                ui.label(format!("•  {what}"));
            }
            ui.add_space(6.0);
            ui.weak("Dáselos solo si confías en quien la hizo. Se pueden cambiar luego en Ajustes › Extensiones.");
            ui.add_space(10.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Permitir").clicked() { answer = Some(true) }
                if ui.button("No permitir").clicked() { answer = Some(false) }
            });
        });
        if let Some(yes) = answer {
            let (name, perms) = self.ext_ask.take().unwrap();
            self.settings.ext_perms.insert(name, if yes { perms } else { Vec::new() });
            let _ = self.settings.save();
        }
    }

    /// Ajustes › Extensiones: instalar eligiendo un archivo o una carpeta (se copia a la carpeta de Forja), activar y quitar.
    fn extensions_page(&mut self, ui: &mut egui::Ui) {
        ui.heading("Extensiones");
        ui.weak("Elige la extensión donde la hayas descargado: Forja guarda una copia y desde entonces el original ya no hace falta.");
        ui.add_space(8.0);
        let base = forja_config::ext::dir();
        let mut src = None;
        ui.horizontal(|ui| {
            if ui.button(format!("{}  Instalar desde un archivo…", ph::FILE_PLUS)).on_hover_text(".wasm, .zip o .vsix").clicked() {
                src = FileDialog::new().add_filter("Extensión", &["wasm", "zip", "vsix"]).pick_file();
            }
            if ui.button(format!("{}  Instalar desde una carpeta…", ph::FOLDER_OPEN)).clicked() {
                src = FileDialog::new().pick_folder();
            }
        });
        if let Some(src) = src {
            match forja_config::ext::install(&base, &src) {
                Ok(name) => {
                    self.load_extensions();
                    // Si pide permisos, se pregunta ahora; hasta que se aprueben, no los tiene.
                    if let Some(Ok(m)) = ext::manifest(&base.join(&name)).filter(|m| m.as_ref().is_ok_and(|m| !m.perms.is_empty())) {
                        self.ext_ask = Some((name.clone(), m.perms));
                    }
                    let n = forja_syntax::vscode::themes(&base.join(&name)).len();
                    self.toasts.add(if n > 0 { format!("Extensión instalada: {name} ({n} temas de color, en Ajustes › Apariencia)") } else { format!("Extensión instalada: {name}") });
                }
                Err(e) => self.toasts.error(format!("No se pudo instalar {}: {e}", src.display())),
            }
        }
        ui.add_space(10.0);
        let list = forja_config::ext::list(&base);
        if list.is_empty() {
            ui.weak("No hay ninguna extensión instalada.");
        }
        let (mut toggle, mut remove) = (None, None);
        let mut perm_change = None;
        for name in &list {
            ui.horizontal(|ui| {
                let mut on = !self.settings.ext_off.contains(name);
                if ui.checkbox(&mut on, name).changed() {
                    toggle = Some(name.clone());
                }
                if parts::icon_button(ui, ph::TRASH, "Quitar esta extensión").clicked() {
                    remove = Some(name.clone());
                }
            });
            // Permisos que pide, cada uno con su casilla: marcada = aprobado.
            let Some((_, m)) = self.exts.iter().find(|e| &e.0 == name) else { continue };
            for p in &m.perms {
                let what = ext::PERMS.iter().find(|k| k.0 == p).map_or("", |k| k.1);
                let mut ok = self.settings.ext_perms.get(name).is_some_and(|v| v.contains(p));
                ui.horizontal(|ui| {
                    ui.add_space(24.0);
                    if ui.checkbox(&mut ok, format!("Permiso: {p} ({what})")).changed() {
                        perm_change = Some((name.clone(), p.clone(), ok));
                    }
                });
            }
        }
        if let Some((n, p, ok)) = perm_change {
            let v = self.settings.ext_perms.entry(n).or_default();
            if ok { v.push(p) } else { v.retain(|x| *x != p) }
            let _ = self.settings.save();
        }
        if let Some(n) = toggle {
            if let Some(i) = self.settings.ext_off.iter().position(|x| *x == n) { self.settings.ext_off.remove(i); } else { self.settings.ext_off.push(n) }
            let _ = self.settings.save();
            self.load_extensions();
        }
        if let Some(n) = remove {
            let ask = MessageDialog::new().set_title("Forja").set_description(format!("¿Quitar la extensión {n}? Se borra la copia de Forja; tu archivo original no se toca.")).set_buttons(MessageButtons::YesNo);
            if ask.show() == MessageDialogResult::Yes {
                match forja_config::ext::remove(&base, &n) {
                    Ok(()) => {
                        self.settings.ext_perms.remove(&n);
                        let _ = self.settings.save();
                        self.load_extensions();
                        self.toasts.add(format!("Extensión quitada: {n}"));
                    }
                    Err(e) => self.toasts.error(format!("No se pudo quitar {n}: {e}")),
                }
            }
        }
    }

    /// Ajustes en el centro de la ventana, en lugar del editor.
    fn settings_ui(&mut self, ui: &mut egui::Ui) {
        let mut page = self.page.take().unwrap_or_else(|| Page::Look(look::Page::new(&self.settings, ui.visuals().dark_mode, self.hl.extra_names())));
        ui.horizontal(|ui| {
            ui.heading("Ajustes");
            ui.add_space(16.0);
            if ui.selectable_label(matches!(page, Page::General), "General").clicked() {
                page = Page::General;
            }
            if ui.selectable_label(matches!(page, Page::Extensions), "Extensiones").clicked() {
                page = Page::Extensions;
            }
            if ui.selectable_label(matches!(page, Page::Look(_)), "Apariencia").clicked() && !matches!(page, Page::Look(_)) {
                page = Page::Look(look::Page::new(&self.settings, ui.visuals().dark_mode, self.hl.extra_names()));
            }
            if ui.selectable_label(matches!(page, Page::Models(_)), "Modelos y API keys").clicked() && !matches!(page, Page::Models(_)) {
                page = Page::Models(ModelsPage::default());
            }
            if ui.selectable_label(matches!(page, Page::About), "Acerca de y licencias").clicked() {
                page = Page::About;
            }
            if ui.button("Cerrar").clicked() {
                // Las fuentes de la vista previa dejan de hacer falta.
                look::set_fonts(ui.ctx(), &self.settings.look, &self.settings.look);
                self.settings_open = false;
            }
        });
        ui.separator();
        match &mut page {
            Page::General => {
                ui.strong("Avisos");
                let names = [("binario", "Aviso al abrir un archivo binario"), ("editar-binario", "Aviso antes de editar un archivo binario")];
                let mut unmute = None;
                for (key, name) in names {
                    ui.horizontal(|ui| {
                        if self.muted(key) {
                            ui.label(format!("{name}: no se muestra"));
                            if ui.button("Volver a mostrarlo").clicked() {
                                unmute = Some(key);
                            }
                        } else {
                            ui.weak(format!("{name}: se muestra"));
                        }
                    });
                }
                if let Some(k) = unmute {
                    self.settings.muted.retain(|m| m != k);
                    if let Err(e) = self.settings.save() {
                        self.toasts.error(&format!("No se pudieron guardar los ajustes: {e}"));
                    }
                }
            }
            Page::Extensions => self.extensions_page(ui),
            Page::Look(p) => {
                if look::page(ui, p, &mut self.settings) {
                    look::apply(ui.ctx(), &self.settings);
                    self.toasts.add(format!("Apariencia aplicada: {}", self.settings.look.name));
                    self.side_open = self.settings.look.explorer != Side::Hidden;
                    if let Err(e) = self.settings.save() {
                        self.toasts.error(&format!("No se pudieron guardar los ajustes: {e}"));
                    }
                }
            }
            Page::Models(m) => self.models_page(ui, m),
            Page::About => {
                ui.heading(format!("Forja {}", env!("CARGO_PKG_VERSION")));
                ui.label("Editor de código en Rust. Icono y diseño propios.");
                ui.weak("Incluye software, fuentes (Archivo, Martian Mono, las de egui) e iconos (Phosphor, Seti) de terceros, todos con licencias libres que permiten usarlos y redistribuirlos citando a sus autores. Estos son sus avisos:");
                ui.add_space(6.0);
                let total = LICENSES.lines().count();
                let row = ui.text_style_height(&egui::TextStyle::Monospace);
                // Dentro del desplazamiento de Ajustes: sin un alto máximo dibujaría las miles de líneas.
                let max = ui.ctx().content_rect().height() - 260.0;
                egui::ScrollArea::both().id_salt("licencias").auto_shrink(false).max_height(max.max(200.0)).show_rows(ui, row, total, |ui, rows| {
                    for line in LICENSES.lines().skip(rows.start).take(rows.len()) {
                        ui.add(egui::Label::new(egui::RichText::new(line).monospace()).wrap_mode(egui::TextWrapMode::Extend));
                    }
                });
            }
        }
        if self.settings_open {
            self.page = Some(page);
        }
    }
}

/// Editor: archivos que cambian en disco y buscar dentro del archivo.
impl App {
    /// Recarga los archivos abiertos que han cambiado fuera de Forja. Si además tienen cambios sin
    /// guardar aquí, no los toca y avisa encima del editor.
    fn check_disk(&mut self) {
        for d in &mut self.docs {
            let now = mtime(&d.path);
            if now.is_none() || now == d.mtime {
                continue;
            }
            if d.dirty {
                d.conflict = true;
                continue;
            }
            if let Ok((text, disk, _)) = disk::read(&d.path) {
                if d.reload(&text, disk) {
                    self.toasts.add(format!("{} cambió en disco: recargado", d.name()));
                }
            }
            d.mtime = now;
        }
    }

    /// Recalcula las coincidencias si cambió el texto o la búsqueda.
    fn find_update(&mut self) {
        let (Some(f), Some(d)) = (self.find.as_mut(), self.docs.get(self.active)) else { return };
        let mut h = std::hash::DefaultHasher::new();
        std::hash::Hash::hash(&(&d.path, d.text.version, &f.query, f.case, f.word, f.regex), &mut h);
        let key = std::hash::Hasher::finish(&h);
        if key == f.key {
            return;
        }
        f.key = key;
        f.error = None;
        f.hits = if f.query.is_empty() {
            Vec::new()
        } else {
            match search::pattern(&f.query, f.case, f.word, f.regex) {
                Ok(re) => edit::matches(&d.text.rope.to_string(), &re),
                Err(e) => {
                    f.error = Some(e.to_string().lines().last().unwrap_or("").to_owned());
                    Vec::new()
                }
            }
        };
        f.current = f.current.min(f.hits.len().saturating_sub(1));
    }

    /// Salta a la siguiente (o anterior) coincidencia desde el cursor.
    fn find_step(&mut self, forward: bool) {
        // Al historial solo el sitio de antes de empezar a saltar entre coincidencias, no cada una.
        let on_hit = self.docs.get(self.active).zip(self.find.as_ref()).is_some_and(|(d, f)| {
            let s = d.text.primary(0);
            f.hits.contains(&(s.start(), s.end())) || d.reveal.is_some()
        });
        if !on_hit {
            self.mark();
        }
        let (Some(f), Some(d)) = (self.find.as_mut(), self.docs.get_mut(self.active)) else { return };
        if f.hits.is_empty() {
            return;
        }
        let at = d.reveal.map_or(d.cursor(), |r| r.1);
        f.current = if forward {
            f.hits.iter().position(|h| h.0 >= at).unwrap_or(0)
        } else {
            let before = d.reveal.map_or(d.cursor(), |r| r.0);
            f.hits.iter().rposition(|h| h.1 < before.max(1) || h.0 < before).unwrap_or(f.hits.len() - 1)
        };
        let (a, b) = f.hits[f.current];
        d.reveal = Some((a, b));
    }

    fn find_bar(&mut self, ui: &mut egui::Ui) {
        let mut next = None;
        let mut close = false;
        let mut replace_one = false;
        let mut replace_all = false;
        let Some(f) = self.find.as_mut() else { return };
        egui::Frame::group(ui.style()).inner_margin(egui::Margin::symmetric(8, 4)).show(ui, |ui| {
            ui.horizontal(|ui| {
                let r = ui.add(egui::TextEdit::singleline(&mut f.query).hint_text(format!("{} Buscar en el archivo", ph::MAGNIFYING_GLASS)).desired_width(260.0));
                if std::mem::take(&mut f.focus) {
                    r.request_focus();
                }
                if r.has_focus() || r.lost_focus() {
                    let (enter, shift) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.modifiers.shift));
                    if enter {
                        next = Some(!shift);
                        r.request_focus();
                    }
                }
                // Esc cierra la barra esté el foco en ella o en el editor (el TextEdit suelta el foco con Esc).
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    close = true;
                }
                ui.toggle_value(&mut f.case, "Aa").on_hover_text("Distinguir mayúsculas");
                ui.toggle_value(&mut f.word, "Palabra").on_hover_text("Solo palabras completas");
                ui.toggle_value(&mut f.regex, ".*").on_hover_text("Expresión regular");
                let count = match (&f.error, f.hits.len()) {
                    (Some(e), _) => e.clone(),
                    (None, 0) if !f.query.is_empty() => "Sin resultados".into(),
                    (None, 0) => String::new(),
                    (None, n) => format!("{} de {n}", f.current + 1),
                };
                ui.weak(count);
                if parts::icon_button(ui, ph::ARROW_UP, "Anterior (Mayús+Intro)").clicked() { next = Some(false) }
                if parts::icon_button(ui, ph::ARROW_DOWN, "Siguiente (Intro)").clicked() { next = Some(true) }
                if parts::icon_button(ui, ph::SWAP, "Mostrar reemplazar (Ctrl+H)").clicked() { f.replace = !f.replace }
                if parts::icon_button(ui, ph::X, "Cerrar (Esc)").clicked() { close = true }
            });
            if f.replace {
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut f.with).hint_text("Reemplazar por").desired_width(260.0));
                    replace_one = ui.add_enabled(!f.hits.is_empty(), egui::Button::new("Reemplazar")).clicked();
                    replace_all = ui.add_enabled(!f.hits.is_empty(), egui::Button::new("Reemplazar todo")).clicked();
                });
            }
        });
        if ui.input(|i| i.key_pressed(egui::Key::F3)) {
            next = Some(!ui.input(|i| i.modifiers.shift));
        }
        if close {
            self.find = None;
            return;
        }
        if replace_one || replace_all {
            self.find_replace(replace_all);
        }
        if let Some(fwd) = next {
            self.find_update();
            self.find_step(fwd);
        }
    }

    fn find_replace(&mut self, all: bool) {
        let (Some(f), Some(d)) = (self.find.as_mut(), self.docs.get_mut(self.active)) else { return };
        let Ok(re) = search::pattern(&f.query, f.case, f.word, f.regex) else { return };
        if d.readonly.is_some() {
            return;
        }
        // Sin expresión regular, «$1» en el reemplazo es texto, no una referencia a un grupo.
        let with = if f.regex { f.with.clone() } else { f.with.replace('$', "$$") };
        if all {
            let n = f.hits.len();
            let new = re.replace_all(&d.text.rope.to_string(), with.as_str()).into_owned();
            d.text.set_text(0, &new);
            self.toasts.add(format!("{n} reemplazos en {}", d.name()));
        } else if let Some(&(a, b)) = f.hits.get(f.current) {
            let new = re.replace(&d.text.rope.slice(a..b).to_string(), with.as_str()).into_owned();
            d.text.replace(0, vec![(a, b, new.clone())]);
            let end = a + new.chars().count();
            d.text.select(0, end, end);
            d.reveal = None;
        }
        (d.dirty, d.changed) = (true, true);
        self.find_update();
        if !all {
            self.find_step(true);
        }
    }
}

impl eframe::App for App {
    /// Al cerrar se guarda dónde estaba la ventana, para abrirla igual la próxima vez.
    /// Al cerrar se guardan la sesión (carpeta y pestañas) y dónde estaba la ventana, para abrirlo igual la próxima vez.
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        #[cfg(windows)]
        if let Some(p) = self.hwnd.and_then(placement::get) {
            self.settings.window = Some(p);
        }
        let files: Vec<PathBuf> = self.docs.iter().filter(|d| !d.help).map(|d| d.path.clone()).collect();
        let active = self.docs.get(self.active).and_then(|a| files.iter().position(|f| *f == a.path)).unwrap_or(0);
        self.settings.session = forja_config::Session { root: self.root.clone(), files, active };
        if let Err(e) = self.settings.save() {
            eprintln!("No se pudieron guardar la sesión y la ventana: {e}");
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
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
        // Al cerrar la ventana, nada sin guardar se pierde sin preguntar.
        if ctx.input(|i| i.viewport().close_requested())
            && !(0..self.docs.len()).all(|i| self.confirm_discard(i))
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        for p in &mut self.procs {
            p.poll();
        }
        if self.pulling && !self.procs.iter().any(|p| p.title == "git pull" && p.running()) {
            self.pulling = false;
            self.git_refresh();
            self.reload_clean();
        }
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
                });
                self.take_focus(Zone::Menu, &archivo.response);
                // Las órdenes del editor llegan como si se hubieran pulsado sus teclas: hacen lo mismo y no hay
                // que repetir su código. Pegar pide el portapapeles a la ventana y llega en el próximo frame.
                let mut keys: Option<egui::Event> = None;
                let key = |k, m| Some(egui::Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: m });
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
                    if item(ui, ph::FOLDER_SIMPLE, "Buscar y reemplazar en el proyecto", "Ctrl+Mayús+F") { self.exec(Cmd::Show(Tab::Search)) }
                });
                let seleccion = ui.menu_button("Selección", |ui| {
                    if item(ui, ph::SELECTION_ALL, "Seleccionar todo", "Ctrl+A") { keys = key(Kk::A, Mm::COMMAND) }
                    if item(ui, ph::SELECTION_PLUS, "Añadir la siguiente coincidencia", "Ctrl+D") { keys = key(Kk::D, Mm::COMMAND) }
                    if item(ui, ph::ARROW_LINE_UP, "Añadir cursor arriba", "Ctrl+Alt+↑") { keys = key(Kk::ArrowUp, Mm::COMMAND | Mm::ALT) }
                    if item(ui, ph::ARROW_LINE_DOWN, "Añadir cursor abajo", "Ctrl+Alt+↓") { keys = key(Kk::ArrowDown, Mm::COMMAND | Mm::ALT) }
                    if item(ui, ph::CURSOR_TEXT, "Un solo cursor", "Esc") { keys = key(Kk::Escape, Mm::NONE) }
                    ui.separator();
                    if item(ui, ph::ARROW_UP, "Subir líneas", "Alt+↑") { keys = key(Kk::ArrowUp, Mm::ALT) }
                    if item(ui, ph::ARROW_DOWN, "Bajar líneas", "Alt+↓") { keys = key(Kk::ArrowDown, Mm::ALT) }
                    if item(ui, ph::COPY_SIMPLE, "Duplicar líneas", "Mayús+Alt+↓") { keys = key(Kk::ArrowDown, Mm::ALT | Mm::SHIFT) }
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
                    self.toasts.error(format!("No se pudieron guardar los ajustes: {e}"));
                }
                self.toasts.add("Carpeta de confianza: modo restringido desactivado");
            }
        }
        let path = self.docs.get(self.active).map(|d| d.path.clone());
        let diags = path.as_ref().and_then(|p| self.lsp.get(p).map(|s| s.diagnostics(p).to_vec())).unwrap_or_default();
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
                    if path.is_some() {
                        let label = format!("{} {errors}   {} {}", ph::X_CIRCLE, ph::WARNING, diags.len() - errors);
                        ui.toggle_value(&mut self.problems, label).on_hover_text("Errores y avisos de este archivo");
                        ui.weak(status.unwrap_or_else(|| "sin servidor de lenguaje para este archivo".into()));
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
                    egui::ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
                        for d in &diags {
                            let text = format!("{}:{}  {}", d.start.0 + 1, d.start.1 + 1, d.message);
                            if ui.selectable_label(false, egui::RichText::new(text).color(severity_color(d.severity))).clicked() {
                                goto = Some(Ok(d.start));
                            }
                        }
                    });
                }
            });
            match goto {
                Some(Ok(pos)) => {
                    if let Some(d) = self.docs.get_mut(self.active) {
                        d.goto = Some(from_lsp(&d.text.rope, pos));
                    }
                }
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
                    self.git_panel(ui)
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
                    if again { self.history = None }
                    self.history_panel(ui)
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
        };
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
                        let (color, msg) = match d.readonly {
                            Some(Warn::Binary) => (ui.visuals().error_fg_color, format!("{} ARCHIVO BINARIO, en solo lectura. Si lo editas y lo guardas, SE PUEDE CORROMPER EL ARCHIVO y dejar de funcionar.", ph::WARNING_OCTAGON)),
                            _ => (ui.visuals().warn_fg_color, format!("{} Tiene bytes que no son UTF-8 (se ven como �). Está en solo lectura: al guardar se perderían.", ph::WARNING)),
                        };
                        ui.colored_label(color, msg);
                        if ui.button("Editar igualmente").on_hover_text("Quita la solo lectura de este archivo").clicked() {
                            if d.readonly == Some(Warn::Binary) && !self.settings.muted.iter().any(|m| m == "editar-binario") {
                                (self.modal, self.modal_mute) = (Some(Modal::EditBinary(d.path.clone())), false);
                            } else {
                                d.readonly = None;
                            }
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
            let (marks, current) = self.find.as_ref().map_or((&[][..], None), |f| (&f.hits[..], f.hits.get(f.current).copied()));
            let marks = marks.to_vec();
            if let Some(d) = self.docs.get_mut(self.active).filter(|d| d.help) {
                help_view(ui, d, &mut self.md);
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
                        let out = editor(&mut c[0], d, &self.hl, &diags, &opts, &marks, current, 0);
                        editor(&mut c[1], d, &self.hl, &[], &opts, &[], None, 1);
                        out
                    } else {
                        let (a, b) = if active < j { let (x, y) = self.docs.split_at_mut(j); (&mut x[active], &mut y[0]) } else { let (x, y) = self.docs.split_at_mut(active); (&mut y[0], &mut x[j]) };
                        let out = editor(&mut c[0], a, &self.hl, &diags, &opts, &marks, current, 0);
                        let diags_b = self.lsp.get(&b.path).map(|s| s.diagnostics(&b.path).to_vec()).unwrap_or_default();
                        editor(&mut c[1], b, &self.hl, &diags_b, &opts, &[], None, 1);
                        out
                    }
                });
                self.split = if close { None } else { Some(pick) };
                cursor_rect = Some(out.0);
                typed = out.1;
                hovered = out.2;
            } else if let Some(d) = self.docs.get_mut(self.active) {
                let is_md = d.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown"));
                if is_md {
                    ui.toggle_value(&mut d.preview, "Vista previa");
                }
                let out = if is_md && d.preview {
                    ui.columns(2, |c| {
                        let out = editor(&mut c[0], d, &self.hl, &diags, &opts, &marks, current, 0);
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
                    editor(ui, d, &self.hl, &diags, &opts, &marks, current, 0)
                };
                cursor_rect = Some(out.0);
                typed = out.1;
                hovered = out.2;
            }
        });

        self.hover_ui(ctx, hovered);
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

/// Ruta de lo que se crea al escribir `name` en `dir`: relativa a ella, sin salirse («..», rutas absolutas) y que
/// no exista ya. Admite subcarpetas («src/nuevo.rs»).
fn new_path(dir: &Path, name: &str) -> Result<PathBuf, &'static str> {
    let rel = Path::new(name.trim());
    if name.trim().is_empty() {
        return Err("Escribe el nombre");
    }
    if !rel.components().all(|c| matches!(c, std::path::Component::Normal(_))) || name.contains([':', '*', '?', '"', '<', '>', '|']) {
        return Err("Ese nombre no vale: sin «..», sin unidad y sin : * ? \" < > |");
    }
    let p = dir.join(rel);
    if p.exists() { Err("Ya existe uno con ese nombre") } else { Ok(p) }
}

/// Entrada de menú con su icono y, a la derecha y atenuado, su atajo.
fn item(ui: &mut egui::Ui, icon: &str, text: &str, keys: &str) -> bool {
    let b = egui::Button::new(format!("{icon}  {text}")).shortcut_text(keys);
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
