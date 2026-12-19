//! Resaltado de sintaxis con syntect y las gramáticas de two-face (~200 lenguajes).

use egui::{Color32, FontId, TextFormat, text::LayoutJob};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    path::Path,
};
use syntect::{
    easy::HighlightLines,
    highlighting::FontStyle,
    parsing::{SyntaxReference, SyntaxSet},
    util::LinesWithEndings,
};
use two_face::theme::{EmbeddedLazyThemeSet, EmbeddedThemeName};

/// Por encima de este tamaño el archivo se muestra sin colores, para que escribir siga fluido.
const MAX_BYTES: usize = 2 * 1024 * 1024;

pub struct Highlighter {
    syntaxes: SyntaxSet,
    themes: EmbeddedLazyThemeSet,
    /// Último resultado: el layouter se llama cada frame aunque el texto no cambie.
    cache: Option<(u64, LayoutJob)>,
}

impl Default for Highlighter {
    fn default() -> Self {
        Self { syntaxes: two_face::syntax::extra_newlines(), themes: two_face::theme::extra(), cache: None }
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

    /// Texto coloreado y sin ajuste de línea, listo para el `layouter` de un `TextEdit`.
    /// `theme` es un nombre de [`Highlighter::themes`]; `line_height` va en puntos.
    pub fn layout(&mut self, path: &Path, text: &str, theme: &str, font: FontId, line_height: f32) -> LayoutJob {
        let mut h = DefaultHasher::new();
        (path, text, theme, &font, line_height.to_bits()).hash(&mut h);
        let key = h.finish();
        if let Some((k, job)) = &self.cache {
            if *k == key {
                return job.clone();
            }
        }
        let job = self.highlight(path, text, theme, font, line_height);
        self.cache = Some((key, job.clone()));
        job
    }

    // shortcut: recolorea el archivo entero en cada tecla; en archivos de miles de líneas se notará.
    // Cuando duela: guardar el estado del parser por línea y recolorear solo desde la línea editada.
    fn highlight(&self, path: &Path, text: &str, theme: &str, font: FontId, line_height: f32) -> LayoutJob {
        let mut job = LayoutJob::default();
        job.wrap.max_width = f32::INFINITY;
        let format = |color| TextFormat { line_height: Some(line_height), ..TextFormat::simple(font.clone(), color) };
        let plain = |job: &mut LayoutJob, s: &str, color| job.append(s, 0.0, format(color));

        let name = EmbeddedLazyThemeSet::theme_names().iter().copied().find(|t| t.as_name() == theme);
        let theme = self.themes.get(name.unwrap_or(EmbeddedThemeName::OneHalfDark));
        let fallback = theme.settings.foreground.map_or(Color32::GRAY, |c| Color32::from_rgb(c.r, c.g, c.b));
        if text.len() > MAX_BYTES {
            plain(&mut job, text, fallback);
            return job;
        }

        let mut lines = HighlightLines::new(self.syntax_for(path, text), theme);
        let mut done = 0;
        for line in LinesWithEndings::from(text) {
            let Ok(ranges) = lines.highlight_line(line, &self.syntaxes) else { break };
            for (style, s) in ranges {
                let c = style.foreground;
                let mut fmt = format(Color32::from_rgb(c.r, c.g, c.b));
                fmt.italics = style.font_style.contains(FontStyle::ITALIC);
                if style.font_style.contains(FontStyle::UNDERLINE) {
                    fmt.underline = egui::Stroke::new(1.0, fmt.color);
                }
                job.append(s, 0.0, fmt);
            }
            done += line.len();
        }
        // Si la gramática falla a mitad, el resto se ve sin colores pero nunca desaparece texto.
        if done < text.len() {
            plain(&mut job, &text[done..], fallback);
        }
        job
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
    fn keeps_every_character() {
        let mut hl = Highlighter::default();
        let text = "fn main() {\n    println!(\"hola\");\n}\n";
        let job = hl.layout(Path::new("a.rs"), text, "Nord", FontId::monospace(14.0), 20.0);
        assert_eq!(job.text, text);
        for t in ["gruvbox-light", "gruvbox-dark", "OneHalfLight", "InspiredGitHub", "TwoDark", "Solarized (light)", "Nord"] {
            assert!(Highlighter::themes().contains(&t), "{t}");
        }
        let big = "x".repeat(MAX_BYTES + 1);
        assert_eq!(hl.layout(Path::new("a.rs"), &big, "?", FontId::monospace(14.0), 20.0).text, big);
    }
}
