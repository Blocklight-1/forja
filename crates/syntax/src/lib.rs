//! Resaltado de sintaxis con syntect y las gramáticas de two-face (~200 lenguajes), línea a línea: solo se
//! colorea lo que se ve, partiendo del estado del parser guardado cada [`STEP`] líneas.

use egui::Color32;
use forja_core::Rope;
use std::{collections::HashMap, path::Path};
use syntect::{
    highlighting::{FontStyle, HighlightIterator, HighlightState, Highlighter as Painter, Theme},
    parsing::{ParseState, ScopeStack, SyntaxReference, SyntaxSet},
};
use two_face::theme::{EmbeddedLazyThemeSet, EmbeddedThemeName};

pub mod vscode;

/// Cada cuántas líneas se guarda el estado del parser: menos memoria cuanto más grande, más trabajo al editar.
const STEP: usize = 128;
/// Tiempo de colorear por frame; si hace falta más (saltar al final de un archivo enorme), el resto sigue en los
/// frames siguientes y mientras tanto se ve sin colores. Por tiempo y no por líneas: 4000 líneas de Rust son
/// ~270 ms y el editor iba a tirones mientras coloreaba.
const BUDGET: std::time::Duration = std::time::Duration::from_millis(8);
/// Líneas más largas que esto (minificados) van sin colores: syntect tarda mucho en ellas.
const MAX_LINE: usize = 10_000;

pub struct Highlighter {
    syntaxes: SyntaxSet,
    themes: EmbeddedLazyThemeSet,
    /// Temas sacados de extensiones de VS Code instaladas, por nombre.
    extra: Vec<(String, Theme)>,
    /// Gramáticas de las extensiones, aparte: unirlas a las de serie obligaría a cargarlas todas en memoria.
    ext_syntaxes: SyntaxSet,
}

impl Default for Highlighter {
    fn default() -> Self {
        Self { syntaxes: two_face::syntax::extra_newlines(), themes: two_face::theme::extra(), extra: Vec::new(), ext_syntaxes: SyntaxSet::new() }
    }
}

/// Un tramo de color de una línea; `len` en bytes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub len: u32,
    pub color: Color32,
    pub italic: bool,
    pub underline: bool,
}

/// Colores de un documento: estados guardados del parser y tramos de las líneas ya vistas.
#[derive(Default)]
pub struct Colors {
    key: (String, String),
    /// Estado al empezar la línea `k * STEP`.
    checkpoints: Vec<(ParseState, HighlightState)>,
    lines: HashMap<usize, Vec<Span>>,
}

impl Colors {
    /// El texto cambió desde la línea `line`: lo de después hay que recolorearlo.
    pub fn invalidate(&mut self, line: usize) {
        self.checkpoints.truncate(line / STEP + 1);
        self.lines.retain(|&l, _| l < line);
    }

    /// Tramos de color de una línea, si ya están (tras [`Highlighter::prepare`]).
    pub fn line(&self, line: usize) -> Option<&[Span]> {
        self.lines.get(&line).map(|v| &v[..])
    }
}

impl Highlighter {
    /// Gramática por extensión o nombre de archivo (Dockerfile, Makefile…), y si no, por la primera línea (#!).
    pub fn syntax_for(&self, path: &Path, text: &str) -> &SyntaxReference {
        self.syntax_and_set(path, text).0
    }

    /// Las de las extensiones antes que las de serie, y el conjunto en que está cada una (para analizar con él).
    fn syntax_and_set(&self, path: &Path, text: &str) -> (&SyntaxReference, &SyntaxSet) {
        let ext = path.extension().map(|e| e.to_string_lossy());
        if let Some(s) = ext.and_then(|e| self.ext_syntaxes.find_syntax_by_extension(&e)) {
            return (s, &self.ext_syntaxes);
        }
        let by = |s: Option<&std::ffi::OsStr>| s.and_then(|s| self.syntaxes.find_syntax_by_extension(&s.to_string_lossy()));
        let by_name = by(path.extension())
            .or_else(|| by(path.file_name()))
            .or_else(|| self.syntaxes.find_syntax_by_first_line(text))
            .unwrap_or_else(|| self.syntaxes.find_syntax_plain_text());
        (by_name, &self.syntaxes)
    }

    /// Gramáticas de las extensiones (sustituye las que hubiera). Las que incluyen otra que no está la ven vacía.
    pub fn set_grammars(&mut self, defs: Vec<syntect::parsing::SyntaxDefinition>) {
        let mut b = syntect::parsing::SyntaxSetBuilder::new();
        for d in defs {
            b.add(d);
        }
        self.ext_syntaxes = b.build();
    }

    /// Temas de colores disponibles para el código, por nombre.
    pub fn themes() -> Vec<&'static str> {
        EmbeddedLazyThemeSet::theme_names().iter().map(|t| t.as_name()).collect()
    }

    /// Los temas de las extensiones, que se añaden a la lista de [`Self::themes`]; sustituye los que hubiera.
    pub fn set_extra(&mut self, themes: Vec<(String, Theme)>) {
        self.extra = themes;
    }

    pub fn extra_names(&self) -> Vec<String> {
        self.extra.iter().map(|t| t.0.clone()).collect()
    }

    fn theme(&self, name: &str) -> &Theme {
        if let Some((_, t)) = self.extra.iter().find(|t| t.0 == name) {
            return t;
        }
        let t = EmbeddedLazyThemeSet::theme_names().iter().copied().find(|t| t.as_name() == name);
        self.themes.get(t.unwrap_or(EmbeddedThemeName::OneHalfDark))
    }

    /// Color del texto sin resaltar en ese tema.
    pub fn foreground(&self, theme: &str) -> Color32 {
        self.theme(theme).settings.foreground.map_or(Color32::GRAY, |c| Color32::from_rgb(c.r, c.g, c.b))
    }

    /// Colorea las líneas `first..=last` que falten. `false` si se acabó el presupuesto del frame antes de
    /// llegar: hay que volver a llamar en el siguiente.
    pub fn prepare(&self, c: &mut Colors, rope: &Rope, path: &Path, theme: &str, first: usize, last: usize) -> bool {
        let last = last.min(rope.len_lines().saturating_sub(1));
        // Para reconocer `#!/bin/bash` y similares basta el principio de la primera línea.
        let head: String = rope.line(0).chars().take(512).collect();
        let (syntax, set) = self.syntax_and_set(path, &head);
        let key = (format!("{}{}", if std::ptr::eq(set, &self.ext_syntaxes) { "ext:" } else { "" }, syntax.name), theme.to_owned());
        if c.key != key {
            *c = Colors { key, ..Colors::default() };
        }
        if (first..=last).all(|l| c.lines.contains_key(&l)) {
            return true;
        }
        if c.lines.len() > 20_000 {
            c.lines.clear(); // shortcut: se olvida todo de golpe; un LRU si se nota al volver atrás.
        }
        let theme = self.theme(theme);
        let painter = Painter::new(theme);
        if c.checkpoints.is_empty() {
            c.checkpoints.push((ParseState::new(syntax), HighlightState::new(&painter, ScopeStack::new())));
        }
        // Se sigue desde el último estado guardado cuyas líneas visibles anteriores ya tienen color.
        let mut k = (first / STEP).min(c.checkpoints.len() - 1);
        while k + 1 < c.checkpoints.len()
            && (k + 1) * STEP <= last
            && (first.max(k * STEP)..(k + 1) * STEP).all(|l| c.lines.contains_key(&l))
        {
            k += 1;
        }
        let (mut ps, mut hs) = c.checkpoints[k].clone();
        let fallback = self.foreground(&c.key.1);
        let deadline = std::time::Instant::now() + BUDGET;
        for l in k * STEP..=last {
            if l % STEP == 0 && l / STEP == c.checkpoints.len() {
                c.checkpoints.push((ps.clone(), hs.clone()));
            }
            // Solo se para justo después de guardar un estado: así cada llamada avanza al menos `STEP` líneas y
            // la siguiente sigue desde ahí (parar antes haría empezar siempre desde el mismo punto, sin fin).
            if l % STEP == 0 && l > k * STEP && std::time::Instant::now() > deadline {
                return false;
            }
            // Las líneas larguísimas ni se copian: van sin colores.
            let len = rope.line(l).len_bytes();
            let text = if len > MAX_LINE { String::new() } else { rope.line(l).to_string() };
            let mut spans = Vec::new();
            let ops = if len > MAX_LINE { None } else { ps.parse_line(&text, set).ok() };
            match ops {
                Some(ops) => {
                    for (style, s) in HighlightIterator::new(&mut hs, &ops, &text, &painter) {
                        let f = style.font_style;
                        let color = Color32::from_rgb(style.foreground.r, style.foreground.g, style.foreground.b);
                        spans.push(Span { len: s.len() as u32, color, italic: f.contains(FontStyle::ITALIC), underline: f.contains(FontStyle::UNDERLINE) });
                    }
                }
                // Si la gramática falla, la línea se ve sin colores pero nunca desaparece texto.
                None => spans.push(Span { len: len as u32, color: fallback, italic: false, underline: false }),
            }
            if l >= first {
                c.lines.insert(l, spans);
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_many_languages() {
        let hl = Highlighter::default();
        assert!(hl.syntaxes.syntaxes().len() > 150, "solo {} gramáticas", hl.syntaxes.syntaxes().len());
        for (file, lang) in [
            ("main.dart", "Dart"),
            ("App.java", "Java"),
            ("build.gradle", "Groovy"),
            ("Main.kt", "Kotlin"),
            ("Cargo.toml", "TOML"),
            ("README.md", "Markdown"),
            ("app.ts", "TypeScript"),
            ("main.py", "Python"),
            ("Dockerfile", "Dockerfile"),
            ("pubspec.yaml", "YAML"),
        ] {
            assert_eq!(hl.syntax_for(Path::new(file), "").name, lang, "{file}");
        }
        assert_eq!(hl.syntax_for(Path::new("script"), "#!/bin/bash\n").name, "Bourne Again Shell (bash)");
    }

    /// Regenera los avisos de licencia de las gramáticas y temas (van en Ajustes › Acerca de):
    /// cargo test -p forja-syntax write_acknowledgements -- --ignored
    #[test]
    #[ignore]
    fn write_acknowledgements() {
        let md = two_face::acknowledgement::listing().to_md();
        std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/../app/assets/sintaxis-licencias.md"), md).unwrap();
    }

    #[test]
    fn colors_only_what_is_asked_and_after_edits() {
        let hl = Highlighter::default();
        let text: String = (0..1000).map(|i| format!("let x{i} = \"ñ\";\n")).collect();
        let mut rope = Rope::from_str(&text);
        let mut c = Colors::default();
        // Como el editor: un poco cada frame. Con un tope, para que un bucle sin fin falle en vez de colgar.
        let ready = |c: &mut Colors, rope: &Rope, first, last| (0..10_000).any(|_| hl.prepare(c, rope, Path::new("a.rs"), "Nord", first, last));
        assert!(ready(&mut c, &rope, 500, 510));
        assert!(c.line(499).is_none() && c.line(505).is_some());
        let total: u32 = c.line(505).unwrap().iter().map(|s| s.len).sum();
        assert_eq!(total as usize, rope.line(505).len_bytes(), "cubre todos los bytes de la línea");
        let before = c.line(505).unwrap().to_vec();
        rope.insert(0, "/*");
        c.invalidate(0);
        assert!(ready(&mut c, &rope, 505, 505));
        assert_ne!(c.line(505).unwrap(), &before[..], "tras abrir un comentario arriba, la línea cambia de color");
        // Saltar lejos en un archivo grande: se colorea en varios frames.
        let big = Rope::from_str(&text.repeat(10));
        let mut c = Colors::default();
        assert!(!hl.prepare(&mut c, &big, Path::new("a.rs"), "Nord", 9000, 9010));
        assert!(ready(&mut c, &big, 9000, 9010));
        assert!(c.line(9005).is_some());
        for t in ["gruvbox-light", "gruvbox-dark", "OneHalfLight", "InspiredGitHub", "TwoDark", "Solarized (light)", "Nord"] {
            assert!(Highlighter::themes().contains(&t), "{t}");
        }
    }
}
