//! Ajustes de Forja en `%APPDATA%\forja\ajustes.json`: apariencia, diseños guardados y proveedores de IA.
//! Las API keys NO van aquí: están en el Administrador de credenciales de Windows (ver `forja-agent`).

use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fs, io, path::PathBuf};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Default, Debug)]
pub enum Mode {
    Light,
    Dark,
    #[default]
    System,
}

/// Colores de un modo (claro u oscuro), en RGB.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Colors {
    pub editor: [u8; 3],
    pub panel: [u8; 3],
    pub bars: [u8; 3],
    pub text: [u8; 3],
    pub dim: [u8; 3],
    pub accent: [u8; 3],
    pub line: [u8; 3],
    pub selection: [u8; 3],
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub enum Side {
    Left,
    Right,
    Hidden,
}

/// Un diseño completo: todo lo que se puede cambiar en Ajustes › Apariencia.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Look {
    pub name: String,
    pub light: Colors,
    pub dark: Colors,
    /// Nombre de un tema de two-face para el código.
    pub syntax_light: String,
    pub syntax_dark: String,
    /// "Archivo", "Martian Mono", "egui" o el nombre de un archivo de C:\Windows\Fonts.
    pub ui_font: String,
    pub editor_font: String,
    pub ui_size: f32,
    pub editor_size: f32,
    pub terminal_size: f32,
    /// Alto de línea del editor, en veces el tamaño de letra.
    pub line_height: f32,
    pub zoom: f32,
    pub explorer: Side,
    pub chat: Side,
    pub status_bar: bool,
    pub line_numbers: bool,
    /// 0 compacta, 1 normal, 2 espaciosa.
    pub density: u8,
    /// Radio de las esquinas en puntos.
    pub corners: u8,
    /// Grosor de los bordes en puntos (0 = sin bordes).
    pub borders: f32,
    /// Animaciones: 0 sin animación, 1 rápidas, 2 normales, 3 suaves.
    pub motion: u8,
    /// Paneles como tarjetas redondeadas y separadas. `None` (ajustes de antes de existir): solo en el diseño 7.
    #[serde(default)]
    pub cards: Option<bool>,
    /// Barra de iconos vertical en lugar de pestañas arriba del lateral. `None`: como `cards`.
    #[serde(default)]
    pub rail: Option<bool>,
}

impl Look {
    pub fn cards(&self) -> bool {
        self.cards.unwrap_or(self.name.starts_with("7."))
    }

    pub fn rail(&self) -> bool {
        self.rail.unwrap_or(self.name.starts_with("7."))
    }
}

impl Default for Look {
    fn default() -> Self {
        builtin().remove(0)
    }
}

fn hex(s: &str) -> [u8; 3] {
    let v = u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(0);
    [(v >> 16) as u8, (v >> 8) as u8, v as u8]
}

/// editor, panel, barras, texto, atenuado, acento, línea, selección
fn colors(c: [&str; 8]) -> Colors {
    let [editor, panel, bars, text, dim, accent, line, selection] = c.map(hex);
    Colors { editor, panel, bars, text, dim, accent, line, selection }
}

#[allow(clippy::too_many_arguments)]
fn look(name: &str, light: Colors, dark: Colors, syntax: (&str, &str), fonts: (&str, &str), explorer: Side, status_bar: bool, density: u8, corners: u8) -> Look {
    Look {
        name: name.into(),
        light,
        dark,
        syntax_light: syntax.0.into(),
        syntax_dark: syntax.1.into(),
        ui_font: fonts.0.into(),
        editor_font: fonts.1.into(),
        ui_size: 14.0,
        editor_size: 13.0,
        terminal_size: 12.0,
        line_height: 1.5,
        zoom: 1.0,
        explorer,
        chat: Side::Right,
        status_bar,
        line_numbers: true,
        density,
        corners,
        borders: 1.0,
        motion: 2,
        cards: Some(name.starts_with("7.")),
        rail: Some(name.starts_with("7.")),
    }
}

/// Los diseños que trae Forja. El primero (7. Mezcla) es el predeterminado.
pub fn builtin() -> Vec<Look> {
    vec![
        look(
            "7. Mezcla",
            colors(["#F3F0EA", "#E9E5DE", "#DDD8D0", "#34383C", "#6B6F73", "#A85F28", "#D3CDC3", "#EADCC8"]),
            colors(["#2A2E33", "#25292D", "#202327", "#D3CFC7", "#9A9890", "#D9A15A", "#383D43", "#3A362F"]),
            ("gruvbox-light", "gruvbox-dark"),
            ("Archivo", "Martian Mono"),
            Side::Left,
            true,
            1,
            0,
        ),
        look(
            "1. Clásico",
            colors(["#FFFFFF", "#F3F3F3", "#DDDDDD", "#1F1F1F", "#5F5F5F", "#005FB8", "#D4D4D4", "#CCE4F7"]),
            colors(["#1E1E1E", "#252526", "#2D2D2D", "#D4D4D4", "#A0A0A0", "#2F7FD6", "#3A3A3A", "#04395E"]),
            ("OneHalfLight", "OneHalfDark"),
            ("segoeui.ttf", "consola.ttf"),
            Side::Left,
            true,
            0,
            2,
        ),
        look(
            "2. Minimal",
            colors(["#FFFFFF", "#F1F1F4", "#EEEEF1", "#18181B", "#5E5E66", "#4F46E5", "#E4E4E7", "#E0E7FF"]),
            colors(["#1B1B1F", "#26262B", "#121214", "#E4E4E7", "#A1A1AA", "#6E6AF0", "#2E2E33", "#312E81"]),
            ("InspiredGitHub", "TwoDark"),
            ("segoeui.ttf", "consola.ttf"),
            Side::Hidden,
            false,
            2,
            8,
        ),
        look(
            "3. Foco",
            colors(["#FFFFFF", "#F4F7F8", "#E1F0EE", "#1B2B34", "#56707E", "#0F766E", "#DCE4E8", "#CCEDE8"]),
            colors(["#14212B", "#0F1A22", "#0B151C", "#DCE7EE", "#93A8B6", "#2DD4BF", "#24394A", "#1D3340"]),
            ("Solarized (light)", "Nord"),
            ("bahnschrift.ttf", "consola.ttf"),
            Side::Left,
            true,
            1,
            4,
        ),
    ]
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Anthropic,
    /// Cualquier API que imite la de OpenAI: OpenAI, Gemini, Mistral, Ollama, OpenRouter…
    OpenAi,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Provider {
    pub name: String,
    pub kind: Kind,
    /// Vacía para Anthropic (usa la del SDK).
    pub base_url: String,
    /// Modelos que dio el proveedor la última vez que se cargaron.
    pub models: Vec<String>,
    /// Tamaño de contexto (tokens) de los modelos de los que el proveedor lo dice.
    #[serde(default)]
    pub context: HashMap<String, u64>,
}

/// Cuánto puede hacer el agente sin preguntar.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Default, Debug)]
pub enum Permission {
    /// Leer y buscar libre; escribir y ejecutar, con permiso cada vez.
    #[default]
    Ask,
    /// Escribe archivos sin preguntar; los comandos siguen pidiendo permiso.
    AcceptEdits,
    /// Todo sin preguntar.
    Auto,
    /// Solo lectura: estudia y propone un plan.
    Plan,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Default, Debug)]
pub enum Effort {
    Low,
    #[default]
    Medium,
    High,
    Max,
}

/// Tamaño de contexto cuando ni el proveedor ni el usuario lo dicen.
pub const DEFAULT_CONTEXT: u64 = 128_000;

/// Proveedores conocidos: nombre, tipo, URL base, si necesita clave y cómo empiezan sus claves ("" = no se sabe).
pub const PRESETS: &[(&str, Kind, &str, bool, &str)] = &[
    ("Anthropic", Kind::Anthropic, "", true, "sk-ant-"),
    ("OpenAI", Kind::OpenAi, "https://api.openai.com/v1", true, "sk-"),
    ("Google Gemini", Kind::OpenAi, "https://generativelanguage.googleapis.com/v1beta/openai", true, "AIza"),
    ("Mistral", Kind::OpenAi, "https://api.mistral.ai/v1", true, ""),
    ("OpenRouter", Kind::OpenAi, "https://openrouter.ai/api/v1", true, "sk-or-"),
    ("NVIDIA NIM", Kind::OpenAi, "https://integrate.api.nvidia.com/v1", true, "nvapi-"),
    ("Groq", Kind::OpenAi, "https://api.groq.com/openai/v1", true, "gsk_"),
    ("DeepSeek", Kind::OpenAi, "https://api.deepseek.com/v1", true, "sk-"),
    ("xAI (Grok)", Kind::OpenAi, "https://api.x.ai/v1", true, "xai-"),
    ("Together AI", Kind::OpenAi, "https://api.together.xyz/v1", true, ""),
    ("Fireworks AI", Kind::OpenAi, "https://api.fireworks.ai/inference/v1", true, "fw_"),
    ("Ollama (local)", Kind::OpenAi, "http://localhost:11434/v1", false, ""),
    ("Compatible con OpenAI", Kind::OpenAi, "https://", true, ""),
];

#[derive(Serialize, Deserialize, Clone, PartialEq, Default, Debug)]
#[serde(default)]
pub struct Settings {
    pub mode: Mode,
    pub look: Look,
    /// Diseños guardados por el usuario.
    pub mine: Vec<Look>,
    pub providers: Vec<Provider>,
    /// "proveedor/modelo"; `None` = preguntar al abrir el chat.
    pub default_model: Option<String>,
    pub permission: Permission,
    pub effort: Effort,
    /// Tamaño de contexto puesto a mano, por "proveedor/modelo".
    pub context: HashMap<String, u64>,
    /// Dónde estaba la ventana al cerrar, como la da Windows: `[maximizada, izquierda, arriba, derecha, abajo]`
    /// (el rectángulo es el de la ventana sin maximizar, en píxeles del escritorio).
    pub window: Option<[i32; 5]>,
    /// Avisos que se pidió no volver a mostrar ("binario", "editar-binario"); se reactivan en Ajustes › General.
    pub muted: Vec<String>,
    /// Lo último abierto, lo más reciente primero (para la bienvenida).
    pub recent_folders: Vec<PathBuf>,
    pub recent_files: Vec<PathBuf>,
    /// Carpeta y pestañas al cerrar, para reabrirlas.
    pub session: Session,
    /// Carpetas de confianza (y todo lo que hay dentro). En las demás, modo restringido.
    pub trusted: Vec<PathBuf>,
    /// Extensiones instaladas pero desactivadas, por nombre.
    pub ext_off: Vec<String>,
}

impl Settings {
    /// ¿Está `dir` dentro de una carpeta de confianza? Sin distinguir mayúsculas, como Windows.
    pub fn trusts(&self, dir: &std::path::Path) -> bool {
        let low = |p: &std::path::Path| PathBuf::from(p.to_string_lossy().to_lowercase());
        self.trusted.iter().any(|t| low(dir).starts_with(low(t)))
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Default, Debug)]
#[serde(default)]
pub struct Session {
    pub root: Option<PathBuf>,
    pub files: Vec<PathBuf>,
    pub active: usize,
}

/// Pone `p` el primero de la lista de recientes (sin repetirlo) y deja como mucho 10.
pub fn remember(list: &mut Vec<PathBuf>, p: &std::path::Path) {
    list.retain(|q| q != p);
    list.insert(0, p.to_path_buf());
    list.truncate(10);
}

impl Settings {
    /// Tamaño de contexto de un modelo: el que se puso a mano, el que dijo el proveedor o 128 000.
    pub fn context_of(&self, provider: &str, model: &str) -> u64 {
        let known = self.providers.iter().find(|p| p.name == provider).and_then(|p| p.context.get(model).copied());
        self.context.get(&format!("{provider}/{model}")).copied().or(known).unwrap_or(DEFAULT_CONTEXT)
    }
}

/// Conversaciones del chat guardadas, una por archivo en `%APPDATA%\forja\chats\<carpeta>\`. El nombre del archivo
/// lleva la fecha y el título, así la lista se hace sin abrir ninguna: solo se lee la que se abre.
pub mod chats {
    use serde::{Deserialize, Serialize};
    use std::{fs, io, path::{Path, PathBuf}};

    #[derive(Serialize, Deserialize, Default, Debug, PartialEq)]
    pub struct Chat {
        pub provider: String,
        pub model: String,
        /// (quién: "user", "model" o "note"; texto)
        pub msgs: Vec<(String, String)>,
    }

    /// FNV-1a: el mismo número en cualquier versión de Rust (el hash de la biblioteca estándar puede cambiar).
    fn fnv(s: &str) -> u64 {
        s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
    }

    /// Carpeta de las conversaciones de un proyecto: su nombre y un número sacado de su ruta.
    pub fn dir(project: &Path) -> PathBuf {
        let name: String = project.file_name().unwrap_or_default().to_string_lossy().to_lowercase().chars().filter(|c| c.is_alphanumeric() || "-_".contains(*c)).take(40).collect();
        super::dir().join("chats").join(format!("{name}-{:016x}", fnv(&project.to_string_lossy().to_lowercase())))
    }

    /// Nombre de archivo para una conversación nueva: segundos desde 1970 y su título sin caracteres prohibidos.
    pub fn file_name(secs: u64, title: &str) -> String {
        let t: String = title.chars().map(|c| if "\\/:*?\"<>|\r\n\t".contains(c) { ' ' } else { c }).take(60).collect();
        format!("{secs} {}.json", t.split_whitespace().collect::<Vec<_>>().join(" "))
    }

    /// Las conversaciones guardadas del proyecto, la más reciente primero: (archivo, título, segundos).
    pub fn list(project: &Path) -> Vec<(PathBuf, String, u64)> {
        let mut v: Vec<_> = fs::read_dir(dir(project))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().strip_suffix(".json")?.to_owned();
                let (secs, title) = name.split_once(' ').unwrap_or((&name, ""));
                Some((e.path(), title.to_owned(), secs.parse().ok()?))
            })
            .collect();
        v.sort_by_key(|c| std::cmp::Reverse(c.2));
        v
    }

    pub fn load(file: &Path) -> io::Result<Chat> {
        Ok(serde_json::from_str(&fs::read_to_string(file)?)?)
    }

    pub fn save(file: &Path, chat: &Chat) -> io::Result<()> {
        fs::create_dir_all(file.parent().unwrap_or(Path::new(".")))?;
        let tmp = file.with_extension("tmp");
        fs::write(&tmp, serde_json::to_string(chat)?)?;
        fs::rename(tmp, file)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn names_and_listing() {
            assert_eq!(file_name(5, "¿Qué hace\n main.rs: <esto>?"), "5 ¿Qué hace main.rs esto.json");
            assert_eq!(dir(Path::new("C:\\A\\Mi Proyecto")), dir(Path::new("c:\\a\\mi proyecto")), "Windows no distingue mayúsculas");
            let tmp = std::env::temp_dir().join("forja_test_chats");
            let _ = fs::remove_dir_all(&tmp);
            let c = Chat { provider: "P".into(), model: "m".into(), msgs: vec![("user".into(), "hola".into())] };
            save(&tmp.join(file_name(10, "viejo")), &c).unwrap();
            save(&tmp.join(file_name(20, "nuevo")), &c).unwrap();
            assert_eq!(load(&tmp.join("20 nuevo.json")).unwrap(), c);
            fs::remove_dir_all(&tmp).unwrap();
        }
    }
}

/// Extensiones instaladas: cada una es una carpeta en `%APPDATA%\forja\extensiones\`, copiada de donde la eligió
/// el usuario (así sigue funcionando aunque borre o mueva el original).
pub mod ext {
    use std::{fs, io, path::{Path, PathBuf}};

    pub fn dir() -> PathBuf {
        super::dir().join("extensiones")
    }

    /// Nombres de las extensiones instaladas, en orden alfabético.
    pub fn list(base: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(base).into_iter().flatten().flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        v.sort_by_key(|n| n.to_lowercase());
        v
    }

    fn copy_dir(from: &Path, to: &Path) -> io::Result<()> {
        fs::create_dir_all(to)?;
        for e in fs::read_dir(from)? {
            let e = e?;
            let dest = to.join(e.file_name());
            if e.file_type()?.is_dir() { copy_dir(&e.path(), &dest)? } else { fs::copy(e.path(), dest).map(|_| ())? }
        }
        Ok(())
    }

    /// Copia un archivo (.wasm, .zip, .vsix…) o una carpeta a `base`. Devuelve el nombre con que queda instalada.
    // shortcut: los .zip y .vsix se guardan sin descomprimir; abrirlos llega con la parte de temas de VS Code.
    pub fn install(base: &Path, src: &Path) -> io::Result<String> {
        let stem = if src.is_dir() { src.file_name() } else { src.file_stem() };
        let name = stem.map(|s| s.to_string_lossy().into_owned()).filter(|n| !n.is_empty()).ok_or_else(|| io::Error::other("ruta sin nombre"))?;
        let dest = base.join(&name);
        if dest.exists() {
            fs::remove_dir_all(&dest)?; // reinstalar sustituye la versión anterior
        }
        if src.is_dir() {
            copy_dir(src, &dest)?;
        } else {
            fs::create_dir_all(&dest)?;
            fs::copy(src, dest.join(src.file_name().unwrap_or_default()))?;
        }
        Ok(name)
    }

    pub fn remove(base: &Path, name: &str) -> io::Result<()> {
        fs::remove_dir_all(base.join(name))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn install_list_remove() {
            let tmp = std::env::temp_dir().join("forja_test_ext");
            let _ = fs::remove_dir_all(&tmp);
            let (base, src) = (tmp.join("extensiones"), tmp.join("descargas"));
            fs::create_dir_all(src.join("tema/themes")).unwrap();
            fs::write(src.join("tema/themes/a.json"), "{}").unwrap();
            fs::write(src.join("hola.wasm"), "x").unwrap();
            assert_eq!(install(&base, &src.join("tema")).unwrap(), "tema");
            assert_eq!(install(&base, &src.join("hola.wasm")).unwrap(), "hola");
            assert_eq!(install(&base, &src.join("hola.wasm")).unwrap(), "hola", "reinstalar no falla");
            assert!(base.join("tema/themes/a.json").is_file() && base.join("hola/hola.wasm").is_file());
            assert_eq!(list(&base), ["hola", "tema"]);
            remove(&base, "hola").unwrap();
            assert_eq!(list(&base), ["tema"]);
            fs::remove_dir_all(&tmp).unwrap();
        }
    }
}

pub fn dir() -> PathBuf {
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("forja")
}

fn file() -> PathBuf {
    dir().join("ajustes.json")
}

impl Settings {
    /// Si el archivo falta o está roto, ajustes de fábrica (no se pierde nada: no se sobrescribe hasta guardar).
    pub fn load() -> Settings {
        fs::read_to_string(file()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    pub fn save(&self) -> io::Result<()> {
        fs::create_dir_all(dir())?;
        // Se escribe aparte y se renombra: un corte a mitad no deja el archivo a medias.
        let tmp = file().with_extension("tmp");
        fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        fs::rename(tmp, file())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mezcla_is_default_and_roundtrips() {
        let s = Settings::default();
        assert_eq!(s.look.name, "7. Mezcla");
        assert_eq!(s.mode, Mode::System);
        assert_eq!(s.look.light.accent, [0xA8, 0x5F, 0x28]);
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
        // Un archivo de una versión anterior, con campos de menos, sigue cargando.
        let old: Settings = serde_json::from_str(r#"{"mode":"Dark","look":{"name":"x"}}"#).unwrap();
        assert_eq!((old.mode, old.look.zoom, old.look.motion), (Mode::Dark, 1.0, 2));
        // Tarjetas y barra de iconos: de serie solo en el 7, también en ajustes guardados antes de que existieran.
        let b = builtin();
        assert!(b[0].cards() && b[0].rail() && !b[1].cards() && !b[3].rail());
        let old: Settings = serde_json::from_str(r#"{"look":{"name":"1. Clásico"}}"#).unwrap();
        assert!(!old.look.cards() && !old.look.rail());
        let mut s = Settings::default();
        s.providers.push(Provider { name: "P".into(), kind: Kind::OpenAi, base_url: String::new(), models: vec![], context: [("m".into(), 32_000)].into() });
        assert_eq!((s.context_of("P", "m"), s.context_of("P", "otro")), (32_000, DEFAULT_CONTEXT));
        s.context.insert("P/m".into(), 1_000_000);
        assert_eq!(s.context_of("P", "m"), 1_000_000);
        let mut r = Vec::new();
        for p in ["a", "b", "a"].iter().chain(["c"; 12].iter()) {
            remember(&mut r, std::path::Path::new(p));
        }
        assert_eq!(r.len(), 3, "sin repetidos");
        assert_eq!(r[..2], [PathBuf::from("c"), PathBuf::from("a")]);
        let mut s = Settings::default();
        s.trusted.push("C:\\Dev\\proyecto".into());
        assert!(s.trusts(std::path::Path::new("c:\\dev\\proyecto\\app")) && !s.trusts(std::path::Path::new("C:\\dev\\proyecto2")));
        assert!(PRESETS.iter().any(|p| p.0 == "NVIDIA NIM" && p.2.starts_with("https://")));
    }
}
