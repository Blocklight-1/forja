//! Temas de color de las extensiones de VS Code (solo datos: no se ejecuta nada de la extensión). Su `package.json`
//! declara los temas en `contributes.themes`; cada tema es un JSON con comentarios (`tokenColors` y `colors`).

use serde_json::Value;
use std::{fs, path::Path, str::FromStr};
use syntect::highlighting::{Color, FontStyle, ScopeSelectors, StyleModifier, Theme, ThemeItem};

/// Quita comentarios `//` y `/* */` y comas antes de `]` o `}`: los temas de VS Code son «JSON con comentarios».
fn strip_jsonc(s: &str) -> String {
    let (mut out, mut chars) = (String::with_capacity(s.len()), s.chars().peekable());
    let mut in_str = false;
    while let Some(c) = chars.next() {
        if in_str {
            out.push(c);
            match c {
                '\\' => out.extend(chars.next()),
                '"' => in_str = false,
                _ => {}
            }
        } else if c == '"' {
            in_str = true;
            out.push(c);
        } else if c == '/' && chars.peek() == Some(&'/') {
            while chars.next().is_some_and(|c| c != '\n') {}
            out.push('\n');
        } else if c == '/' && chars.peek() == Some(&'*') {
            chars.next();
            let mut prev = ' ';
            for c in chars.by_ref() {
                if prev == '*' && c == '/' {
                    break;
                }
                prev = c;
            }
        } else if c == ']' || c == '}' {
            // Coma colgando: se quita la última coma si solo hay espacio entre ella y el cierre.
            let trimmed = out.trim_end().len();
            if out[..trimmed].ends_with(',') {
                out.truncate(trimmed - 1);
            }
            out.push(c);
        } else {
            out.push(c);
        }
    }
    out
}

/// «#rgb», «#rrggbb» o «#rrggbbaa».
fn color(s: &str) -> Option<Color> {
    let h = s.strip_prefix('#')?;
    let n = |i: usize, w: usize| u8::from_str_radix(&h.get(i..i + w)?.repeat(3 - w), 16).ok();
    match h.len() {
        3 => Some(Color { r: n(0, 1)?, g: n(1, 1)?, b: n(2, 1)?, a: 255 }),
        6 | 8 => Some(Color { r: n(0, 2)?, g: n(2, 2)?, b: n(4, 2)?, a: if h.len() == 8 { n(6, 2)? } else { 255 } }),
        _ => None,
    }
}

/// Lee un tema y los que incluya (`include`, rutas relativas a él), de más general a más concreto.
fn read(file: &Path, depth: u8, theme: &mut Theme) -> Result<(), String> {
    let text = fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let v: Value = serde_json::from_str(&strip_jsonc(&text)).map_err(|e| format!("{}: {e}", file.display()))?;
    if let (Some(inc), true) = (v["include"].as_str(), depth < 8) {
        read(&file.parent().unwrap_or(Path::new(".")).join(inc), depth + 1, theme)?;
    }
    let c = |k: &str| v["colors"][k].as_str().and_then(color);
    theme.settings.foreground = c("editor.foreground").or(theme.settings.foreground);
    theme.settings.background = c("editor.background").or(theme.settings.background);
    theme.settings.selection = c("editor.selectionBackground").or(theme.settings.selection);
    // shortcut: `tokenColors` como ruta a un .tmTheme no se lee; casi todos los temas lo traen dentro.
    for t in v["tokenColors"].as_array().into_iter().flatten() {
        let s = &t["settings"];
        let font_style = s["fontStyle"].as_str().map(|f| {
            let mut st = FontStyle::empty();
            for w in f.split_whitespace() {
                st |= match w {
                    "bold" => FontStyle::BOLD,
                    "italic" => FontStyle::ITALIC,
                    "underline" => FontStyle::UNDERLINE,
                    _ => FontStyle::empty(),
                };
            }
            st
        });
        let style = StyleModifier { foreground: s["foreground"].as_str().and_then(color), background: s["background"].as_str().and_then(color), font_style };
        let scope = match &t["scope"] {
            Value::String(s) => s.clone(),
            Value::Array(a) => a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "),
            _ => {
                // Sin «scope»: colores generales del editor (temas antiguos).
                theme.settings.foreground = style.foreground.or(theme.settings.foreground);
                theme.settings.background = style.background.or(theme.settings.background);
                continue;
            }
        };
        if let Ok(scope) = ScopeSelectors::from_str(&scope) {
            theme.scopes.push(ThemeItem { scope, style });
        }
    }
    Ok(())
}

/// Un snippet de VS Code ya en texto plano: el lenguaje (su id de VS Code), lo que se escribe para sacarlo,
/// su nombre y el texto que inserta.
#[derive(Debug, PartialEq)]
pub struct Snippet {
    pub lang: String,
    pub prefix: String,
    pub name: String,
    pub body: String,
}

/// El cuerpo de un snippet sin marcas: `${1:texto}` deja «texto», `${1|a,b|}` deja «a», `$1`, `${1}` y las variables
/// (`$TM_FILENAME`…) desaparecen, y `\$` es un «$».
// shortcut: sin saltos entre huecos con Tab; el cursor queda al final. Cuando se eche de menos, guardar los huecos.
fn plain(body: &str) -> String {
    let (mut out, mut cs) = (String::new(), body.chars().peekable());
    while let Some(c) = cs.next() {
        match c {
            '\\' if matches!(cs.peek(), Some('$' | '}' | '\\')) => out.extend(cs.next()),
            '$' if cs.peek() == Some(&'{') => {
                cs.next();
                while cs.peek().is_some_and(|c| c.is_alphanumeric() || *c == '_') {
                    cs.next();
                }
                match cs.next() {
                    // ${1:por defecto}: lo de dentro, que a su vez puede llevar marcas.
                    Some(':') => {
                        let (mut inner, mut depth) = (String::new(), 0);
                        for c in cs.by_ref() {
                            match c {
                                '{' => depth += 1,
                                '}' if depth == 0 => break,
                                '}' => depth -= 1,
                                _ => {}
                            }
                            inner.push(c);
                        }
                        out += &plain(&inner);
                    }
                    Some('|') => {
                        let choices: String = cs.by_ref().take_while(|&c| c != '|').collect();
                        out += choices.split(',').next().unwrap_or("");
                        cs.next(); // la «}»
                    }
                    _ => {}
                }
            }
            '$' if cs.peek().is_some_and(|c| c.is_alphanumeric() || *c == '_') => {
                while cs.peek().is_some_and(|c| c.is_alphanumeric() || *c == '_') {
                    cs.next();
                }
            }
            _ => out.push(c),
        }
    }
    out
}

fn package(dir: &Path) -> Option<(std::path::PathBuf, Value)> {
    let root = [dir.to_path_buf(), dir.join("extension")].into_iter().find(|d| d.join("package.json").is_file())?;
    let pkg = serde_json::from_str(&strip_jsonc(&fs::read_to_string(root.join("package.json")).ok()?)).ok()?;
    Some((root, pkg))
}

/// Lenguajes que declara la extensión: (id de VS Code, extensiones de archivo sin punto y en minúsculas).
pub fn languages(dir: &Path) -> Vec<(String, Vec<String>)> {
    let Some((_, pkg)) = package(dir) else { return Vec::new() };
    let list = pkg["contributes"]["languages"].as_array().cloned().unwrap_or_default();
    list.iter()
        .filter_map(|l| {
            let exts = l["extensions"].as_array()?.iter().filter_map(|e| Some(e.as_str()?.trim_start_matches('.').to_lowercase())).collect();
            Some((l["id"].as_str()?.to_owned(), exts))
        })
        .collect()
}

/// Snippets de la extensión (`contributes.snippets`), o el error de cada archivo que no se pudo leer.
pub fn snippets(dir: &Path) -> Vec<Result<Snippet, String>> {
    let Some((root, pkg)) = package(dir) else { return Vec::new() };
    let mut out = Vec::new();
    for s in pkg["contributes"]["snippets"].as_array().into_iter().flatten() {
        let (Some(lang), Some(path)) = (s["language"].as_str(), s["path"].as_str()) else { continue };
        let file = root.join(path);
        let v = fs::read_to_string(&file).map_err(|e| e.to_string()).and_then(|t| serde_json::from_str::<Value>(&strip_jsonc(&t)).map_err(|e| e.to_string()));
        let v = match v {
            Ok(v) => v,
            Err(e) => {
                out.push(Err(format!("{}: {e}", file.display())));
                continue;
            }
        };
        let lines = |v: &Value| match v {
            Value::Array(a) => a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n"),
            v => v.as_str().unwrap_or_default().to_owned(),
        };
        for (name, sn) in v.as_object().into_iter().flatten() {
            let body = plain(&lines(&sn["body"]));
            let prefixes = match &sn["prefix"] {
                Value::Array(a) => a.iter().filter_map(Value::as_str).map(str::to_owned).collect(),
                Value::String(p) => vec![p.clone()],
                _ => Vec::new(),
            };
            for prefix in prefixes {
                out.push(Ok(Snippet { lang: lang.to_owned(), prefix, name: name.clone(), body: body.clone() }));
            }
        }
    }
    out
}

/// Temas de una extensión instalada en `dir` (el `package.json` en ella o en `extension/`, como en un .vsix):
/// (nombre, tema) o el error de cada uno. Sin `package.json` o sin temas, nada.
pub fn themes(dir: &Path) -> Vec<Result<(String, Theme), String>> {
    let Some((root, pkg)) = package(dir) else { return Vec::new() };
    let list = pkg["contributes"]["themes"].as_array().cloned().unwrap_or_default();
    list.iter()
        .filter_map(|t| {
            let file = root.join(t["path"].as_str()?);
            // «%clave%» es un texto traducible: se usa el nombre del archivo.
            let label = t["label"].as_str().filter(|l| !l.starts_with('%')).map(str::to_owned);
            let name = label.unwrap_or_else(|| file.file_stem().unwrap_or_default().to_string_lossy().into_owned());
            let mut theme = Theme { name: Some(name.clone()), ..Theme::default() };
            Some(read(&file, 0, &mut theme).map(|()| (name, theme)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jsonc_and_colors() {
        let s = "{ // comentario\n \"a\": \"http://x\", /* otro */ \"b\": [1, 2,], }";
        let v: Value = serde_json::from_str(&strip_jsonc(s)).unwrap();
        assert_eq!((v["a"].as_str(), v["b"].as_array().map(Vec::len)), (Some("http://x"), Some(2)), "las // de una URL no son comentario");
        assert_eq!(color("#fa0"), Some(Color { r: 0xff, g: 0xaa, b: 0, a: 255 }));
        assert_eq!(color("#11223380"), Some(Color { r: 0x11, g: 0x22, b: 0x33, a: 0x80 }));
        assert_eq!(color("rojo"), None);
    }

    #[test]
    fn snippet_bodies_and_files() {
        assert_eq!(plain("for (${1:i} = 0; $1 < ${2:n}; $1++) {\n\t$0\n}"), "for (i = 0;  < n; ++) {\n\t\n}");
        assert_eq!(plain("${1|uno,dos|} \\$x ${TM_FILENAME} ${2:a ${3:b}}"), "uno $x  a b");
        let tmp = std::env::temp_dir().join("forja_test_snip");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("snippets")).unwrap();
        fs::write(tmp.join("package.json"), r##"{"contributes":{"languages":[{"id":"dart","extensions":[".dart"]}],"snippets":[{"language":"dart","path":"./snippets/d.json"}]}}"##).unwrap();
        fs::write(tmp.join("snippets/d.json"), "{ // comentario\n \"Clase\": {\"prefix\": [\"cls\", \"clase\"], \"body\": [\"class ${1:Nombre} {\", \"\\t$0\", \"}\"]},}").unwrap();
        let s: Vec<Snippet> = snippets(&tmp).into_iter().map(Result::unwrap).collect();
        assert_eq!(s.len(), 2, "un snippet por prefijo");
        assert_eq!((s[0].lang.as_str(), s[0].prefix.as_str(), s[0].body.as_str()), ("dart", "cls", "class Nombre {\n\t\n}"));
        assert_eq!(languages(&tmp), [("dart".to_owned(), vec!["dart".to_owned()])]);
        fs::remove_dir_all(&tmp).unwrap();
    }

    #[test]
    fn reads_an_extension_theme_with_include() {
        let tmp = std::env::temp_dir().join("forja_test_vstema");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("extension/themes")).unwrap();
        fs::write(tmp.join("extension/package.json"), r##"{"contributes":{"themes":[{"label":"Fragua","uiTheme":"vs-dark","path":"./themes/fragua.json"},{"label":"%rota%","path":"./themes/rota.json"}]}}"##).unwrap();
        fs::write(tmp.join("extension/themes/base.json"), r##"{"tokenColors":[{"scope":"comment","settings":{"foreground":"#888888","fontStyle":"italic"}}]}"##).unwrap();
        fs::write(tmp.join("extension/themes/fragua.json"), "{\"include\": \"./base.json\", // hereda\n \"colors\": {\"editor.background\": \"#202020\", \"editor.foreground\": \"#eeeeee\"},\n \"tokenColors\": [{\"scope\": [\"keyword\", \"storage\"], \"settings\": {\"foreground\": \"#d9a15a\"}},]}").unwrap();
        let got = themes(&tmp);
        assert_eq!(got.len(), 2);
        let (name, t) = got[0].as_ref().unwrap();
        assert_eq!(name, "Fragua");
        assert_eq!(t.settings.background, color("#202020"));
        assert_eq!(t.scopes.len(), 2, "el del include y el propio");
        assert_eq!(t.scopes[0].style.font_style, Some(FontStyle::ITALIC));
        assert!(got[1].as_ref().is_err_and(|e| e.contains("rota.json")), "un tema que falta da error, no rompe los demás");
        fs::remove_dir_all(&tmp).unwrap();
    }
}
