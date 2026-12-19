//! Ayudas al escribir código y búsqueda dentro del archivo. Todo trabaja con índices de carácter, como el
//! cursor del editor; las funciones que cambian el texto devuelven dónde tiene que quedar el cursor.

use regex::Regex;

fn byte_of(text: &str, ch: usize) -> usize {
    text.char_indices().nth(ch).map_or(text.len(), |(b, _)| b)
}

fn char_at(text: &str, ch: usize) -> Option<char> {
    text.chars().nth(ch)
}

fn closer(c: char) -> Option<char> {
    Some(match c {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        '"' | '\'' | '`' => c,
        _ => return None,
    })
}

/// Sangría que usa el archivo: tabulador, o el menor número de espacios con que empieza alguna línea
/// (2 en Dart, 4 en Java o Rust). Si no hay pistas, 4 espacios.
pub fn indent_unit(text: &str) -> String {
    let mut tabs = 0;
    let mut min = usize::MAX;
    for line in text.lines().take(2000).filter(|l| !l.trim().is_empty()) {
        if line.starts_with('\t') {
            tabs += 1;
        } else {
            let n = line.len() - line.trim_start_matches(' ').len();
            if n > 0 {
                min = min.min(n);
            }
        }
    }
    if tabs > 0 && min == usize::MAX {
        "\t".into()
    } else {
        " ".repeat(if (2..=8).contains(&min) { min } else { 4 })
    }
}

/// Después de escribir `typed` (el cursor queda justo detrás): cierra paréntesis y comillas, o «pisa» el
/// cierre que ya estaba. `None` si no hay que tocar nada.
pub fn after_typed(text: &mut String, cursor: usize, typed: char) -> Option<usize> {
    let next = char_at(text, cursor);
    let prev = cursor.checked_sub(2).and_then(|i| char_at(text, i));
    // Escribir el cierre que ya está delante: se lo salta en vez de duplicarlo.
    if matches!(typed, ')' | ']' | '}' | '"' | '\'' | '`') && next == Some(typed) {
        let b = byte_of(text, cursor);
        text.replace_range(b..b + typed.len_utf8(), "");
        return Some(cursor);
    }
    let close = closer(typed)?;
    // Solo si detrás no hay texto pegado (así `f(x` o `don't` no reciben un cierre que sobra).
    let free = next.is_none_or(|c| c.is_whitespace() || ")]},;:".contains(c));
    let quote = close == typed;
    if !free || quote && prev.is_some_and(|c| c.is_alphanumeric() || c == typed || c == '\\') {
        return None;
    }
    text.insert(byte_of(text, cursor), close);
    Some(cursor)
}

/// Después de Intro (el cursor queda al principio de la línea nueva): copia la sangría de la línea
/// anterior, añade un nivel tras `{ ( [`, y si el cierre quedó detrás del cursor lo baja a su línea.
pub fn after_enter(text: &mut String, cursor: usize, unit: &str) -> Option<usize> {
    let b = byte_of(text, cursor);
    let before = text[..b].strip_suffix('\n')?;
    let line = &before[before.rfind('\n').map_or(0, |i| i + 1)..];
    let indent: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
    let opener = line.trim_end().chars().last().filter(|c| "{([".contains(*c));
    let next = text[b..].chars().next();
    let mut insert = indent.clone();
    let mut caret = cursor + indent.chars().count();
    if let Some(o) = opener {
        insert.push_str(unit);
        caret += unit.chars().count();
        if next == closer(o) {
            insert.push('\n');
            insert.push_str(&indent);
        }
    }
    if insert.is_empty() {
        return None;
    }
    text.insert_str(b, &insert);
    Some(caret)
}

/// Tabulador con sangría de espacios: cambia el `\t` que acaba de entrar por la sangría del archivo.
pub fn after_tab(text: &mut String, cursor: usize, unit: &str) -> Option<usize> {
    if unit == "\t" || cursor == 0 || char_at(text, cursor - 1) != Some('\t') {
        return None;
    }
    let b = byte_of(text, cursor - 1);
    text.replace_range(b..b + 1, unit);
    Some(cursor - 1 + unit.chars().count())
}

/// Coincidencias de la búsqueda en el archivo, en índices de carácter (como mucho 10 000).
pub fn matches(text: &str, re: &Regex) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let (mut byte, mut ch) = (0, 0);
    for m in re.find_iter(text).filter(|m| !m.is_empty()).take(10_000) {
        ch += text[byte..m.start()].chars().count();
        let len = m.as_str().chars().count();
        out.push((ch, ch + len));
        (byte, ch) = (m.end(), ch + len);
    }
    out
}

/// Paréntesis, corchete o llave junto al cursor (delante o detrás) y su pareja. Ignora los que van dentro
/// de comillas solo de forma aproximada: cuenta todos.
// shortcut: no sabe de cadenas ni comentarios; un `)` dentro de un texto despista la pareja. Lo arreglará el editor propio con el árbol de sintaxis.
pub fn bracket_pair(text: &str, cursor: usize) -> Option<(usize, usize)> {
    let chars: Vec<char> = text.chars().collect();
    let pick = |i: usize| chars.get(i).filter(|c| "()[]{}".contains(**c)).map(|_| i);
    let at = cursor.checked_sub(1).and_then(pick).or_else(|| pick(cursor))?;
    let c = chars[at];
    let (open, close, forward) = match c {
        '(' => ('(', ')', true),
        '[' => ('[', ']', true),
        '{' => ('{', '}', true),
        ')' => ('(', ')', false),
        ']' => ('[', ']', false),
        _ => ('{', '}', false),
    };
    let mut depth = 0i32;
    let range: Box<dyn Iterator<Item = usize>> = if forward { Box::new(at..chars.len()) } else { Box::new((0..=at).rev()) };
    for i in range.take(200_000) {
        if chars[i] == open {
            depth += if forward { 1 } else { -1 };
        } else if chars[i] == close {
            depth += if forward { -1 } else { 1 };
        }
        if depth == 0 {
            return Some((at.min(i), at.max(i)));
        }
    }
    None
}

/// Primera y última línea (desde 0) que toca la selección `a..b` (en caracteres).
fn line_span(text: &str, a: usize, b: usize) -> (usize, usize) {
    let line_of = |c: usize| text.chars().take(c).filter(|&ch| ch == '\n').count();
    let end = if b > a && text.chars().nth(b - 1) == Some('\n') { b - 1 } else { b };
    (line_of(a), line_of(end.max(a)))
}

/// Mueve las líneas de la selección una arriba o abajo (Alt+↑/↓). Devuelve la selección desplazada.
pub fn move_lines(text: &mut String, a: usize, b: usize, up: bool) -> Option<(usize, usize)> {
    let mut lines: Vec<String> = text.split('\n').map(String::from).collect();
    let (first, last) = line_span(text, a, b);
    if up && first == 0 || !up && last + 1 >= lines.len() {
        return None;
    }
    let shift;
    if up {
        let l = lines.remove(first - 1);
        shift = -(l.chars().count() as isize + 1);
        lines.insert(last, l);
    } else {
        let l = lines.remove(last + 1);
        shift = l.chars().count() as isize + 1;
        lines.insert(first, l);
    }
    *text = lines.join("\n");
    Some(((a as isize + shift) as usize, (b as isize + shift) as usize))
}

/// Duplica las líneas de la selección debajo (Mayús+Alt+↓) y deja la selección en la copia.
pub fn duplicate_lines(text: &mut String, a: usize, b: usize) -> (usize, usize) {
    let (first, last) = line_span(text, a, b);
    let lines: Vec<&str> = text.split('\n').collect();
    let block = lines[first..=last].join("\n");
    let shift = block.chars().count() + 1;
    let end_line: usize = lines[..=last].iter().map(|l| l.chars().count() + 1).sum::<usize>() - 1;
    let at = byte_of(text, end_line);
    text.insert_str(at, &format!("\n{block}"));
    (a + shift, b + shift)
}

/// Ctrl+D: lo seleccionado (o la palabra del cursor) y su siguiente aparición, dando la vuelta al final.
pub fn next_occurrence(text: &str, a: usize, b: usize) -> Option<(usize, usize)> {
    let chars: Vec<char> = text.chars().collect();
    let word = |c: &char| c.is_alphanumeric() || *c == '_';
    let (a, b) = if a == b {
        let s = (0..a).rev().take_while(|&i| word(&chars[i])).last().unwrap_or(a);
        let e = (a..chars.len()).take_while(|&i| word(&chars[i])).last().map_or(a, |i| i + 1);
        if s == e {
            return None;
        }
        // Sin selección, Ctrl+D primero selecciona la palabra del cursor.
        return Some((s, e));
    } else {
        (a.min(b), a.max(b))
    };
    let needle: String = chars[a..b].iter().collect();
    let from = byte_of(text, b);
    let hit = text[from..].find(&needle).map(|i| from + i).or_else(|| text.find(&needle))?;
    let start = text[..hit].chars().count();
    Some((start, start + (b - a)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Escribe `typed` en la posición `at` de `text` como lo haría el editor y aplica `after_typed`.
    fn typing(text: &str, at: usize, typed: char) -> (String, usize) {
        let mut t = text.to_owned();
        t.insert(byte_of(&t, at), typed);
        let caret = after_typed(&mut t, at + 1, typed).unwrap_or(at + 1);
        (t, caret)
    }

    #[test]
    fn closes_and_overtypes_pairs() {
        assert_eq!(typing("f", 1, '('), ("f()".into(), 2));
        assert_eq!(typing("f()", 2, ')'), ("f()".into(), 3));
        assert_eq!(typing("x = ", 4, '"'), ("x = \"\"".into(), 5));
        assert_eq!(typing("don", 3, '\''), ("don'".into(), 4), "apóstrofo dentro de una palabra");
        assert_eq!(typing("fx", 1, '('), ("f(x".into(), 2), "texto pegado detrás: no cierra");
        assert_eq!(typing("ñ ", 2, '['), ("ñ []".into(), 3));
    }

    #[test]
    fn indents_after_enter() {
        // Intro entre llaves: la llave de cierre baja a su línea y el cursor queda sangrado.
        let mut t = "  void f() {\n}".to_owned();
        let at = "  void f() {\n".chars().count();
        let caret = after_enter(&mut t, at, "  ").unwrap();
        assert_eq!(t, "  void f() {\n    \n  }");
        assert_eq!(caret, at + 4);
        // Línea normal: copia la sangría.
        let mut t = "    x = 1;\n".to_owned();
        assert_eq!(after_enter(&mut t, 11, "    "), Some(15));
        assert_eq!(t, "    x = 1;\n    ");
        let mut t = "x\n".to_owned();
        assert_eq!(after_enter(&mut t, 2, "    "), None);
    }

    #[test]
    fn detects_indent_and_replaces_tabs() {
        assert_eq!(indent_unit("class A {\n  int x;\n    int y;\n}"), "  ");
        assert_eq!(indent_unit("fn a() {\n\tlet x;\n}"), "\t");
        assert_eq!(indent_unit("sin sangría"), "    ");
        let mut t = "a\tb".to_owned();
        assert_eq!(after_tab(&mut t, 2, "  "), Some(3));
        assert_eq!(t, "a  b");
    }

    #[test]
    fn finds_matches_in_chars() {
        let re = regex::Regex::new("ñu").unwrap();
        assert_eq!(matches("ñu, año ñu", &re), [(0, 2), (8, 10)]);
        assert!(matches("abc", &regex::Regex::new("x*").unwrap()).is_empty());
    }

    #[test]
    fn finds_bracket_pairs() {
        let t = "f(a[1], {b})";
        assert_eq!(bracket_pair(t, 2), Some((1, 11)), "cursor tras el (");
        assert_eq!(bracket_pair(t, 12), Some((1, 11)), "cursor tras el )");
        assert_eq!(bracket_pair(t, 4), Some((3, 5)));
        assert_eq!(bracket_pair("abc", 1), None);
        assert_eq!(bracket_pair("(()", 1), None, "sin pareja");
    }

    #[test]
    fn moves_and_duplicates_lines() {
        let mut t = "uno\ndos\ntres".to_owned();
        assert_eq!(move_lines(&mut t, 5, 5, true), Some((1, 1)));
        assert_eq!(t, "dos\nuno\ntres");
        assert_eq!(move_lines(&mut t, 1, 1, true), None, "ya está arriba");
        assert_eq!(move_lines(&mut t, 5, 5, false), Some((10, 10)));
        assert_eq!(t, "dos\ntres\nuno");
        let mut t = "a\nbb\nc".to_owned();
        assert_eq!(duplicate_lines(&mut t, 2, 3), (5, 6));
        assert_eq!(t, "a\nbb\nbb\nc");
    }

    #[test]
    fn ctrl_d_selects_word_then_next() {
        let t = "uno dos uno";
        assert_eq!(next_occurrence(t, 1, 1), Some((0, 3)));
        assert_eq!(next_occurrence(t, 0, 3), Some((8, 11)));
        assert_eq!(next_occurrence(t, 8, 11), Some((0, 3)), "vuelve al principio");
        assert_eq!(next_occurrence("  ", 1, 1), None);
    }
}
