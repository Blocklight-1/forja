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

/// Cada cuántas líneas se guarda el estado del parser: menos memoria cuanto más grande, más trabajo al editar.
const STEP: usize = 128;
/// Líneas que se pueden colorear por frame; si hace falta más (saltar al final de un archivo enorme), el resto
/// sigue en los frames siguientes y mientras tanto se ve sin colores.
const BUDGET: usize = 4000;
/// Líneas más largas que esto (minificados) van sin colores: syntect tarda mucho en ellas.
const MAX_LINE: usize = 10_000;

pub struct Highlighter {
    syntaxes: SyntaxSet,
    themes: EmbeddedLazyThemeSet,
}

impl Default for Highlighter {
    fn default() -> Self {
        Self { syntaxes: two_face::syntax::extra_newlines(), themes: two_face::theme::extra() }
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
        let by = |s: Option<&std::ffi::OsStr>| s.and_then(|s| self.syntaxes.find_syntax_by_extension(&s.to_string_lossy()));
        by(path.extension())
            .or_else(|| by(path.file_name()))
            .or_else(|| self.syntaxes.find_syntax_by_first_line(text))
            .unwrap_or_else(|| self.syntaxes.find_syntax_plain_text())
    }

    /// Temas de colores disponibles para el código, por nombre.
    pub fn themes() -> Vec<&'static str> {
        EmbeddedLazyThemeSet::theme_names().iter().map(|t| t.as_name()).collect()
    }

    fn theme(&self, name: &str) -> &Theme {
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
        let syntax = self.syntax_for(path, &rope.line(0).to_string());
        let key = (syntax.name.clone(), theme.to_owned());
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
        let k = (first / STEP).min(c.checkpoints.len() - 1);
        let (mut ps, mut hs) = c.checkpoints[k].clone();
        let fallback = self.foreground(&c.key.1);
        let mut budget = BUDGET;
        for l in k * STEP..=last {
            if l % STEP == 0 && l / STEP == c.checkpoints.len() {
                c.checkpoints.push((ps.clone(), hs.clone()));
            }
            if budget == 0 {
                return false;
            }
            budget -= 1;
            let text = rope.line(l).to_string();
            let mut spans = Vec::new();
            let ops = if text.len() > MAX_LINE { None } else { ps.parse_line(&text, &self.syntaxes).ok() };
            match ops {
                Some(ops) => {
                    for (style, s) in HighlightIterator::new(&mut hs, &ops, &text, &painter) {
                        let f = style.font_style;
                        let color = Color32::from_rgb(style.foreground.r, style.foreground.g, style.foreground.b);
                        spans.push(Span { len: s.len() as u32, color, italic: f.contains(FontStyle::ITALIC), underline: f.contains(FontStyle::UNDERLINE) });
                    }
                }
                // Si la gramática falla, la línea se ve sin colores pero nunca desaparece texto.
                None => spans.push(Span { len: text.len() as u32, color: fallback, italic: false, underline: false }),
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
        assert!(hl.prepare(&mut c, &rope, Path::new("a.rs"), "Nord", 500, 510));
        assert!(c.line(499).is_none() && c.line(505).is_some());
        let total: u32 = c.line(505).unwrap().iter().map(|s| s.len).sum();
        assert_eq!(total as usize, rope.line(505).len_bytes(), "cubre todos los bytes de la línea");
        let before = c.line(505).unwrap().to_vec();
        rope.insert(0, "/*");
        c.invalidate(0);
        assert!(hl.prepare(&mut c, &rope, Path::new("a.rs"), "Nord", 505, 505));
        assert_ne!(c.line(505).unwrap(), &before[..], "tras abrir un comentario arriba, la línea cambia de color");
        // Saltar lejos en un archivo grande: se colorea en varios frames.
        let big = Rope::from_str(&text.repeat(10));
        let mut c = Colors::default();
        assert!(!hl.prepare(&mut c, &big, Path::new("a.rs"), "Nord", 9000, 9010));
        while !hl.prepare(&mut c, &big, Path::new("a.rs"), "Nord", 9000, 9010) {}
        assert!(c.line(9005).is_some());
        for t in ["gruvbox-light", "gruvbox-dark", "OneHalfLight", "InspiredGitHub", "TwoDark", "Solarized (light)", "Nord"] {
            assert!(Highlighter::themes().contains(&t), "{t}");
        }
    }
}
