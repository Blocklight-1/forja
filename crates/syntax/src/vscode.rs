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
    pub stops: Vec<Stop>,
}

/// Hueco de un snippet: su número (0 = donde acaba) y dónde queda en el texto, en caracteres.
pub type Stop = (u32, usize, usize);

/// El cuerpo de un snippet sin marcas y sus huecos: `${1:texto}` deja «texto» como hueco 1, `${1|a,b|}` deja «a»,
/// `$1` y `${1}` repiten lo del hueco 1 (o nada), las variables (`$TM_FILENAME`…) desaparecen y `\$` es un «$».
fn parse(body: &str) -> (String, Vec<Stop>) {
    // Primero lo que vale cada hueco con texto, para repetirlo donde solo pone `$1`.
    let mut defaults = std::collections::HashMap::new();
    parse_with(body, &mut defaults, true);
    parse_with(body, &mut defaults, false)
}

fn parse_with(body: &str, defaults: &mut std::collections::HashMap<u32, String>, learn: bool) -> (String, Vec<Stop>) {
    let (mut out, mut stops, mut n) = (String::new(), Vec::new(), 0);
    let mut cs = body.chars().peekable();
    let push = |out: &mut String, n: &mut usize, t: &str| {
        out.push_str(t);
        *n += t.chars().count();
    };
    while let Some(c) = cs.next() {
        match c {
            '\\' if matches!(cs.peek(), Some('$' | '}' | '\\')) => push(&mut out, &mut n, &cs.next().unwrap().to_string()),
            '$' if cs.peek().is_some_and(|c| *c == '{' || c.is_alphanumeric() || *c == '_') => {
                let braces = cs.next_if_eq(&'{').is_some();
                let mut name = String::new();
                while let Some(c) = cs.next_if(|c| c.is_alphanumeric() || *c == '_') {
                    name.push(c);
                }
                let (idx, start) = (name.parse::<u32>().ok(), n);
                match braces.then(|| cs.next()).flatten() {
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
                        let (t, inner_stops) = parse_with(&inner, defaults, learn);
                        stops.extend(inner_stops.into_iter().map(|(i, a, b)| (i, a + start, b + start)));
                        if let (Some(i), true) = (idx, learn) {
                            defaults.entry(i).or_insert_with(|| t.clone());
                        }
                        push(&mut out, &mut n, &t);
                    }
                    Some('|') => {
                        let choices: String = cs.by_ref().take_while(|&c| c != '|').collect();
                        push(&mut out, &mut n, choices.split(',').next().unwrap_or(""));
                        cs.next(); // la «}»
                    }
                    // ${1} o $1: lo mismo que el hueco con ese número.
                    _ => {
                        if let Some(t) = idx.and_then(|i| defaults.get(&i)).filter(|_| !learn).cloned() {
                            push(&mut out, &mut n, &t);
                        }
                    }
                }
                if let Some(i) = idx {
                    stops.push((i, start, n));
                }
            }
            c => push(&mut out, &mut n, &c.to_string()),
        }
    }
    (out, stops)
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
            let (body, stops) = parse(&lines(&sn["body"]));
            let prefixes = match &sn["prefix"] {
                Value::Array(a) => a.iter().filter_map(Value::as_str).map(str::to_owned).collect(),
                Value::String(p) => vec![p.clone()],
                _ => Vec::new(),
            };
            for prefix in prefixes {
                out.push(Ok(Snippet { lang: lang.to_owned(), prefix, name: name.clone(), body: body.clone(), stops: stops.clone() }));
            }
        }
    }
    out
}

/// ¿Compila esta expresión? Las de cierre pueden citar grupos de la de apertura (`\1`): para probarlas se cambian
/// por una letra.
fn compiles(re: &str) -> bool {
    let mut probe = String::with_capacity(re.len());
    let mut cs = re.chars().peekable();
    while let Some(c) = cs.next() {
        if c == '\\' && cs.peek().is_some_and(char::is_ascii_digit) {
            while cs.peek().is_some_and(char::is_ascii_digit) {
                cs.next();
            }
            probe.push('x');
        } else {
            probe.push(c);
            if c == '\\' {
                probe.extend(cs.next());
            }
        }
    }
    syntect::parsing::Regex::try_compile(&probe).is_none()
}

/// syntect admite como mucho 8 partes por ámbito («a.b.c…»); las gramáticas de C/C++ pasan de ahí. Se recortan:
/// los temas casi nunca miran más allá de las primeras.
fn fit(scopes: &str) -> String {
    scopes.split_whitespace().map(|s| s.split('.').take(8).collect::<Vec<_>>().join(".")).collect::<Vec<_>>().join(" ")
}

/// Capturas de TextMate (`{"1": {"name": "x"}}`) a las de sublime-syntax (`{1: "x"}`, con números: ver `to_yaml`).
fn captures(v: &Value) -> Option<Value> {
    let m: serde_json::Map<String, Value> = v.as_object()?.iter().filter_map(|(k, c)| Some((k.clone(), fit(c["name"].as_str()?).into()))).collect();
    (!m.is_empty()).then_some(Value::Object(m))
}

/// Una regla de TextMate como reglas de sublime-syntax; las que no compilan se saltan (no rompen la gramática).
fn rule(p: &Value) -> Vec<Value> {
    use serde_json::json;
    if let Some(inc) = p["include"].as_str() {
        let to = match inc {
            "$self" | "$base" => "main".to_owned(),
            i if i.starts_with('#') => i[1..].to_owned(),
            i => format!("scope:{i}"),
        };
        return vec![json!({"include": to})];
    }
    let name = p["name"].as_str().map(fit);
    let name = name.as_deref();
    if let Some(m) = p["match"].as_str() {
        if !compiles(m) {
            return Vec::new();
        }
        let mut r = json!({"match": m});
        if let Some(n) = name { r["scope"] = n.into() }
        if let Some(c) = captures(&p["captures"]) { r["captures"] = c }
        return vec![r];
    }
    if let Some(begin) = p["begin"].as_str() {
        // `while` (sigue mientras cada línea empiece así) se acerca con un cierre en la primera línea que no lo haga.
        // shortcut: aproximación de begin/while; las listas y citas de Markdown pueden colorearse algo distinto.
        let end = p["end"].as_str().map(str::to_owned).or_else(|| p["while"].as_str().map(|w| format!("^(?!{w})")));
        let Some(end) = end.filter(|e| compiles(begin) && compiles(e)) else { return Vec::new() };
        let mut close = json!({"match": end, "pop": true});
        if let Some(c) = captures(&p["endCaptures"]).or_else(|| captures(&p["captures"])) { close["captures"] = c }
        let mut ctx = Vec::new();
        if let Some(n) = name { ctx.push(json!({"meta_scope": n})) }
        if let Some(n) = p["contentName"].as_str() { ctx.push(json!({"meta_content_scope": fit(n)})) }
        let inner = rules(&p["patterns"]);
        if p["applyEndPatternLast"].as_i64() == Some(1) || p["applyEndPatternLast"] == true {
            ctx.extend(inner);
            ctx.push(close);
        } else {
            ctx.push(close);
            ctx.extend(inner);
        }
        let mut r = json!({"match": begin, "push": ctx});
        if let Some(n) = name { r["scope"] = n.into() }
        if let Some(c) = captures(&p["beginCaptures"]).or_else(|| captures(&p["captures"])) { r["captures"] = c }
        return vec![r];
    }
    // Solo `patterns`: un grupo; sus reglas van seguidas.
    rules(&p["patterns"])
}

fn rules(list: &Value) -> Vec<Value> {
    list.as_array().into_iter().flatten().flat_map(rule).collect()
}

/// JSON es YAML, pero syntect quiere los números de las capturas como números: `"1":` pasa a `1:`. Dentro de un
/// texto JSON las comillas van escapadas, así que `"<cifras>":` solo puede ser una clave.
fn to_yaml(v: &Value) -> String {
    let s = v.to_string();
    let (b, mut out, mut i) = (s.as_bytes(), String::with_capacity(s.len()), 0);
    while i < b.len() {
        if b[i] == b'"' && (i == 0 || b[i - 1] != b'\\') {
            let digits = b[i + 1..].iter().take_while(|c| c.is_ascii_digit()).count();
            if digits > 0 && b.get(i + 1 + digits) == Some(&b'"') && b.get(i + 2 + digits) == Some(&b':') {
                out.push_str(&s[i + 1..i + 1 + digits]);
                out.push_str(": "); // sin espacio, en YAML «1:"a"» sería un texto y no una clave
                i += 3 + digits;
                continue;
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Una gramática TextMate (.tmLanguage.json) convertida para syntect, con estas extensiones de archivo.
pub fn grammar(json: &str, exts: Vec<String>) -> Result<syntect::parsing::SyntaxDefinition, String> {
    let g: Value = serde_json::from_str(&strip_jsonc(json)).map_err(|e| e.to_string())?;
    let scope = g["scopeName"].as_str().ok_or("falta scopeName")?;
    let mut contexts = serde_json::Map::new();
    contexts.insert("main".into(), rules(&g["patterns"]).into());
    for (k, v) in g["repository"].as_object().into_iter().flatten() {
        // Una entrada del repositorio es una regla o un grupo de reglas.
        contexts.entry(k.clone()).or_insert_with(|| rule(v).into());
    }
    let mut file_extensions: Vec<String> = g["fileTypes"].as_array().into_iter().flatten().filter_map(|e| e.as_str().map(|e| e.trim_start_matches('.').to_owned())).collect();
    file_extensions.extend(exts);
    let name = g["name"].as_str().unwrap_or(scope);
    let yaml = to_yaml(&serde_json::json!({"name": name, "scope": scope, "file_extensions": file_extensions, "contexts": contexts}));
    syntect::parsing::SyntaxDefinition::load_from_str(&yaml, true, None).map_err(|e| e.to_string())
}

/// Gramáticas de la extensión (`contributes.grammars` con lenguaje), con las extensiones de archivo que declara
/// su lenguaje; `exts_of` da las de los lenguajes de VS Code que la extensión no declara.
pub fn grammars(dir: &Path, exts_of: impl Fn(&str) -> Vec<String>) -> Vec<Result<syntect::parsing::SyntaxDefinition, String>> {
    let Some((root, pkg)) = package(dir) else { return Vec::new() };
    let langs = languages(dir);
    pkg["contributes"]["grammars"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|g| {
            // Sin `language` es una gramática para incrustar en otras (p. ej. bloques de código en Markdown).
            let (lang, path) = (g["language"].as_str()?, g["path"].as_str()?);
            let mut exts: Vec<String> = langs.iter().filter(|l| l.0 == lang).flat_map(|l| l.1.clone()).collect();
            exts.extend(exts_of(lang));
            let file = root.join(path);
            Some(fs::read_to_string(&file).map_err(|e| e.to_string()).and_then(|t| grammar(&t, exts)).map_err(|e| format!("{}: {e}", file.display())))
        })
        .collect()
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
    fn converts_a_textmate_grammar() {
        let g = r##"{
          "name": "Forjalang", "scopeName": "source.forja", "fileTypes": ["fj"],
          "patterns": [{"include": "#comentario"}, {"include": "#texto"}, {"include": "source.otra"},
                       {"match": "\\b(si|no)\\b", "name": "keyword.control.forja"},
                       {"match": "(?<=rota", "name": "invalid.no.compila"}],
          "repository": {
            "comentario": {"match": "//.*$", "name": "comment.line.forja"},
            "texto": {"begin": "(\")", "end": "\\1", "name": "string.quoted.forja",
                      "beginCaptures": {"1": {"name": "punctuation.definition.string.begin"}},
                      "patterns": [{"match": "\\\\.", "name": "constant.character.escape"}]}
          }
        }"##;
        let def = grammar(g, vec!["forja".into()]).unwrap();
        assert_eq!(def.file_extensions, ["fj", "forja"]);
        let mut b = syntect::parsing::SyntaxSetBuilder::new();
        b.add(def);
        let set = b.build(); // `source.otra` no está: no debe romper
        let syntax = set.find_syntax_by_extension("fj").unwrap();
        let mut ps = syntect::parsing::ParseState::new(syntax);
        let ops = ps.parse_line("si \"a\\\"b\" // fin\n", &set).unwrap();
        let scopes: Vec<String> = ops.iter().filter_map(|(_, op)| match op {
            syntect::parsing::ScopeStackOp::Push(s) => Some(s.build_string()),
            _ => None,
        }).collect();
        for want in ["keyword.control.forja", "string.quoted.forja", "punctuation.definition.string.begin", "constant.character.escape", "comment.line.forja"] {
            assert!(scopes.iter().any(|s| s == want), "falta {want} en {scopes:?}");
        }
        assert_eq!(to_yaml(&serde_json::json!({"1": "a", "x": "\"2\":"})), r#"{1: "a","x":"\"2\":"}"#);
    }

    /// Todas las gramáticas de una carpeta de extensiones de VS Code, analizando su propio archivo de ejemplo si
    /// no hay otro: `FORJA_VSCODE_EXT=<...\resources\app\extensions> cargo test -p forja-syntax -- --ignored`.
    #[test]
    #[ignore]
    fn real_vscode_grammars() {
        let base = std::path::PathBuf::from(std::env::var("FORJA_VSCODE_EXT").expect("falta FORJA_VSCODE_EXT"));
        let (mut ok, mut bad) = (Vec::new(), Vec::new());
        for e in fs::read_dir(&base).unwrap().flatten() {
            for g in grammars(&e.path(), |_| Vec::new()) {
                match g {
                    Ok(d) => ok.push(d),
                    Err(err) => bad.push(err),
                }
            }
        }
        let n = ok.len();
        let mut b = syntect::parsing::SyntaxSetBuilder::new();
        ok.into_iter().for_each(|d| b.add(d));
        let set = b.build();
        // Cada gramática analiza un texto con un poco de todo sin fallar.
        let sample = "// c\n/* c */ # c\nlet x = \"a\\\"b\" + 'c' + 42; if (x) { return f(x); }\n<a href=\"x\">t</a>\n";
        for syn in set.syntaxes() {
            let mut ps = syntect::parsing::ParseState::new(syn);
            for line in sample.split_inclusive('\n') {
                ps.parse_line(line, &set).unwrap_or_else(|e| panic!("{}: {e}", syn.name));
            }
        }
        eprintln!("{n} gramáticas convertidas, {} fallan:\n{}", bad.len(), bad.join("\n"));
        assert!(n > 40);
    }

    #[test]
    fn snippet_bodies_and_files() {
        // `$1` repite lo del hueco 1; cada hueco sabe dónde queda.
        let (t, stops) = parse("for (${1:i} = 0; $1 < ${2:n}; $1++) {\n\t$0\n}");
        assert_eq!(t, "for (i = 0; i < n; i++) {\n\t\n}");
        assert_eq!(stops, [(1, 5, 6), (1, 12, 13), (2, 16, 17), (1, 19, 20), (0, 27, 27)]);
        let (t, stops) = parse("${1|uno,dos|} \\$x ${TM_FILENAME} ${2:a ${3:b}} ñ$0");
        assert_eq!(t, "uno $x  a b ñ");
        assert_eq!(stops, [(1, 0, 3), (3, 10, 11), (2, 8, 11), (0, 13, 13)], "en caracteres, no en bytes");
        let tmp = std::env::temp_dir().join("forja_test_snip");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("snippets")).unwrap();
        fs::write(tmp.join("package.json"), r##"{"contributes":{"languages":[{"id":"dart","extensions":[".dart"]}],"snippets":[{"language":"dart","path":"./snippets/d.json"}]}}"##).unwrap();
        fs::write(tmp.join("snippets/d.json"), "{ // comentario\n \"Clase\": {\"prefix\": [\"cls\", \"clase\"], \"body\": [\"class ${1:Nombre} {\", \"\\t$0\", \"}\"]},}").unwrap();
        let s: Vec<Snippet> = snippets(&tmp).into_iter().map(Result::unwrap).collect();
        assert_eq!(s.len(), 2, "un snippet por prefijo");
        assert_eq!((s[0].lang.as_str(), s[0].prefix.as_str(), s[0].body.as_str()), ("dart", "cls", "class Nombre {\n\t\n}"));
        assert_eq!(s[0].stops, [(1, 6, 12), (0, 16, 16)]);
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
