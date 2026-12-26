//! Núcleo del editor sobre ropey, sin interfaz: el texto, dos vistas con sus cursores y pliegues, deshacer y
//! las ediciones de código (cerrar paréntesis, sangrar, mover líneas…). Las posiciones son índices de carácter.

pub use ropey::Rope;

/// Selección: `anchor` es donde empezó y `head` donde está el cursor. Vacía si coinciden.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sel {
    pub anchor: usize,
    pub head: usize,
    /// Columna a la que vuelve al subir o bajar por líneas más cortas.
    pub goal: Option<usize>,
}

impl Sel {
    pub fn caret(p: usize) -> Sel {
        Sel { anchor: p, head: p, goal: None }
    }
    pub fn new(anchor: usize, head: usize) -> Sel {
        Sel { anchor, head, goal: None }
    }
    pub fn start(&self) -> usize {
        self.anchor.min(self.head)
    }
    pub fn end(&self) -> usize {
        self.anchor.max(self.head)
    }
    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }
}

/// Lo que cada vista del documento tiene suyo (el editor dividido muestra dos).
#[derive(Clone)]
pub struct View {
    /// Nunca vacía. La última es la principal: la que sigue la pantalla y la que usa Ctrl+D.
    pub sels: Vec<Sel>,
    /// Inicio (carácter) de cada línea plegada.
    folds: Vec<usize>,
    /// Líneas ocultas `(primera, última)` según los pliegues, para la versión del texto indicada.
    hidden: Option<(u64, Vec<(usize, usize)>)>,
}

impl Default for View {
    fn default() -> Self {
        View { sels: vec![Sel::caret(0)], folds: Vec::new(), hidden: None }
    }
}

struct Snap {
    rope: Rope,
    sels: Vec<Sel>,
    view: usize,
    /// Primera línea que tocó el cambio, para recolorear solo desde ahí.
    line: usize,
}

/// Qué ediciones seguidas se deshacen de una vez.
#[derive(Clone, Copy, PartialEq)]
enum Group {
    None,
    Type,
    Delete,
}

const UNDO_MAX: usize = 1000;

pub struct Buffer {
    pub rope: Rope,
    pub views: [View; 2],
    /// Sube con cada cambio del texto.
    pub version: u64,
    changed: usize,
    undo: Vec<Snap>,
    redo: Vec<Snap>,
    group: Group,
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

fn class(c: char) -> u8 {
    if c.is_alphanumeric() || c == '_' {
        2
    } else if c.is_whitespace() {
        0
    } else {
        1
    }
}

pub fn is_word(c: char) -> bool {
    class(c) == 2
}

/// Columnas que ocupa un carácter al dibujarlo (la vista lo mide con la fuente: un tabulador 4, uno ancho 2…).
pub type ColsOf<'a> = &'a dyn Fn(char) -> usize;

/// Ajuste de línea: dónde empieza (en caracteres) cada fila de la línea `l` partida en filas de `w` columnas.
/// La primera es siempre 0.
pub fn row_starts(r: &Rope, l: usize, w: usize, cols_of: ColsOf) -> Vec<usize> {
    let n = line_len(r, l);
    if n * 4 <= w {
        return vec![0];
    }
    let s = r.line(l);
    // Solo ASCII y sin tabuladores (lo normal): cada carácter, una columna.
    if s.len_bytes() == s.len_chars() && !s.chunks().any(|c| c.contains('\t')) {
        return (0..n.div_ceil(w)).map(|i| i * w).collect();
    }
    let (mut v, mut col) = (vec![0], 0);
    for (i, c) in s.chars().take(n).enumerate() {
        let k = cols_of(c);
        if col + k > w && col > 0 {
            v.push(i);
            col = 0;
        }
        col += k;
    }
    v
}

/// Caracteres de la línea `l` sin el salto final.
pub fn line_len(r: &Rope, l: usize) -> usize {
    let s = r.line(l);
    let n = s.len_chars();
    if n > 0 && s.char(n - 1) == '\n' { n - 1 } else { n }
}

/// Fin de la línea `l` (antes del salto), en caracteres.
pub fn line_end(r: &Rope, l: usize) -> usize {
    r.line_to_char(l) + line_len(r, l)
}

fn line_str(r: &Rope, l: usize) -> String {
    let a = r.line_to_char(l);
    r.slice(a..a + line_len(r, l)).to_string()
}

/// Ancho de la sangría de la línea `l` (tabulador = 4). `None` si está en blanco. Lee solo el principio de la
/// línea, sin copiarla: en líneas de decenas de miles de caracteres copiarla en cada frame llena la memoria.
fn indent_width(r: &Rope, l: usize) -> Option<usize> {
    let mut w = 0;
    for c in r.line(l).chars() {
        match c {
            ' ' => w += 1,
            '\t' => w += 4,
            c if c.is_whitespace() => {}
            _ => return Some(w),
        }
    }
    None
}

/// Sangría que usa el archivo: tabulador, o el menor número de espacios con que empieza alguna línea
/// (2 en Dart, 4 en Java o Rust). Si no hay pistas, 4 espacios.
pub fn indent_unit(r: &Rope) -> String {
    let (mut tabs, mut min) = (0, usize::MAX);
    for line in r.lines().take(2000) {
        match line.chars().next() {
            Some('\t') => tabs += 1,
            Some(' ') => {
                let n = line.chars().take_while(|&c| c == ' ').count();
                if line.chars().nth(n).is_some_and(|c| !c.is_whitespace()) {
                    min = min.min(n);
                }
            }
            _ => {}
        }
    }
    if tabs > 0 && min == usize::MAX {
        "\t".into()
    } else {
        " ".repeat(if (2..=8).contains(&min) { min } else { 4 })
    }
}

/// Palabra (o tramo de espacios o de signos) que contiene `p`, sin cruzar líneas.
/// Comentario de `(inicio, fin)` del lenguaje de una extensión (fin vacío: de línea).
pub fn comment_tokens(ext: &str) -> (&'static str, &'static str) {
    match ext.to_ascii_lowercase().as_str() {
        "py" | "sh" | "bash" | "zsh" | "toml" | "yaml" | "yml" | "rb" | "ps1" | "psm1" | "r" | "pl" | "conf" | "cmake" | "dockerfile" | "makefile" | "mk" | "gitignore" | "env" | "properties" | "nim" | "ex" | "exs" | "jl" | "tf" => ("#", ""),
        "sql" | "lua" | "hs" | "elm" | "ada" => ("--", ""),
        "ini" | "asm" | "s" | "clj" | "lisp" | "el" | "scm" => (";", ""),
        "tex" | "erl" | "m" => ("%", ""),
        "bat" | "cmd" => ("REM", ""),
        "vb" | "vbs" | "bas" => ("'", ""),
        "html" | "htm" | "xml" | "svg" | "md" | "markdown" | "vue" | "xaml" | "csproj" | "plist" => ("<!--", "-->"),
        "css" => ("/*", "*/"),
        _ => ("//", ""),
    }
}

pub fn run_at(r: &Rope, p: usize) -> (usize, usize) {
    let len = r.len_chars();
    let at = |i: usize| (i < len).then(|| r.char(i)).filter(|&c| c != '\n');
    // Al final de una palabra cuenta la palabra, no lo que viene detrás.
    let p = if at(p).is_none_or(|c| class(c) != 2) && p > 0 && at(p - 1).is_some_and(is_word) { p - 1 } else { p };
    let Some(c) = at(p) else { return (p, p) };
    let k = class(c);
    let (mut a, mut b) = (p, p + 1);
    while a > 0 && at(a - 1).is_some_and(|c| class(c) == k) {
        a -= 1;
    }
    while at(b).is_some_and(|c| class(c) == k) {
        b += 1;
    }
    (a, b)
}

/// Ctrl+←: salta los espacios y luego un tramo de palabra o de signos. Una línea vacía cuenta como parada.
pub fn word_left(r: &Rope, p: usize) -> usize {
    let mut i = p;
    while i > 0 && r.char(i - 1) != '\n' && r.char(i - 1).is_whitespace() {
        i -= 1;
    }
    if i == 0 || r.char(i - 1) == '\n' {
        return if i == p { i.saturating_sub(1) } else { i };
    }
    let k = class(r.char(i - 1));
    while i > 0 && r.char(i - 1) != '\n' && class(r.char(i - 1)) == k {
        i -= 1;
    }
    i
}

/// Ctrl+→: el simétrico de [`word_left`].
pub fn word_right(r: &Rope, p: usize) -> usize {
    let len = r.len_chars();
    let mut i = p;
    while i < len && r.char(i) != '\n' && r.char(i).is_whitespace() {
        i += 1;
    }
    if i == len || r.char(i) == '\n' {
        return if i == p { (i + 1).min(len) } else { i };
    }
    let k = class(r.char(i));
    while i < len && r.char(i) != '\n' && class(r.char(i)) == k {
        i += 1;
    }
    i
}

/// Pareja del paréntesis, corchete o llave que hay en `at`, mirando como mucho `limit` caracteres.
// shortcut: no sabe de cadenas ni comentarios; un `)` dentro de un texto despista la pareja. Usar el árbol de sintaxis si molesta.
fn pair_of(r: &Rope, at: usize, limit: usize) -> Option<usize> {
    let c = r.char(at);
    let (open, close, forward) = match c {
        '(' => ('(', ')', true),
        '[' => ('[', ']', true),
        '{' => ('{', '}', true),
        ')' => ('(', ')', false),
        ']' => ('[', ']', false),
        '}' => ('{', '}', false),
        _ => return None,
    };
    let mut depth = 0i32;
    if forward {
        for (i, ch) in r.chars_at(at).enumerate().take(limit) {
            depth += (ch == open) as i32 - (ch == close) as i32;
            if depth == 0 {
                return Some(at + i);
            }
        }
    } else {
        let mut it = r.chars_at(at + 1);
        let mut i = at + 1;
        while let Some(ch) = it.prev() {
            i -= 1;
            depth += (ch == close) as i32 - (ch == open) as i32;
            if depth == 0 {
                return Some(i);
            }
            if at - i > limit {
                break;
            }
        }
    }
    None
}

/// Paréntesis junto al cursor (detrás o delante) y su pareja, en orden.
pub fn bracket_pair(r: &Rope, p: usize) -> Option<(usize, usize)> {
    let len = r.len_chars();
    let is_br = |i: usize| i < len && "()[]{}".contains(r.char(i));
    let at = p.checked_sub(1).filter(|&i| is_br(i)).or(Some(p).filter(|&i| is_br(i)))?;
    let q = pair_of(r, at, 100_000)?;
    Some((at.min(q), at.max(q)))
}

/// Si la línea abre un bloque, su última línea plegable: hasta antes del cierre si acaba en `{ [ (`, o hasta
/// donde la sangría vuelve a su nivel (Python, YAML…).
pub fn fold_end(r: &Rope, line: usize) -> Option<usize> {
    if let Some(open) = opener_at_end(r, line) {
        // shortcut: como mucho 1 M de caracteres hasta el cierre; un bloque mayor no se pliega.
        let cl = r.char_to_line(pair_of(r, open, 1_000_000)?);
        return (cl > line + 1).then(|| cl - 1);
    }
    let ind = indent_width(r, line)?;
    let mut end = None;
    for l in line + 1..r.len_lines() {
        match indent_width(r, l) {
            None => {}
            Some(w) if w > ind => end = Some(l),
            Some(_) => break,
        }
    }
    end
}

/// Comprobación barata para dibujar la flecha: la línea acaba en `{ [ (` o la siguiente con texto va más sangrada.
pub fn can_fold(r: &Rope, line: usize) -> bool {
    if opener_at_end(r, line).is_some() {
        return line + 1 < r.len_lines();
    }
    let Some(ind) = indent_width(r, line) else { return false };
    (line + 1..r.len_lines().min(line + 6)).find_map(|l| indent_width(r, l)).is_some_and(|w| w > ind)
}

/// Posición del `{ [ (` con que acaba la línea (sin contar espacios del final), leyendo desde el final.
fn opener_at_end(r: &Rope, line: usize) -> Option<usize> {
    let (start, mut i) = (r.line_to_char(line), line_end(r, line));
    let mut it = r.chars_at(i);
    while let Some(c) = it.prev().filter(|_| i > start) {
        i -= 1;
        if !c.is_whitespace() {
            return "{[(".contains(c).then_some(i);
        }
    }
    None
}

/// Posición LSP (línea y columna en UTF-16) de un carácter.
pub fn lsp_pos(r: &Rope, c: usize) -> (u32, u32) {
    let c = c.min(r.len_chars());
    let l = r.char_to_line(c);
    (l as u32, (r.char_to_utf16_cu(c) - r.char_to_utf16_cu(r.line_to_char(l))) as u32)
}

/// Carácter de una posición LSP; si se sale, se ajusta al final de la línea o del archivo.
pub fn from_lsp(r: &Rope, (line, col): (u32, u32)) -> usize {
    let line = line as usize;
    if line >= r.len_lines() {
        return r.len_chars();
    }
    let a = r.line_to_char(line);
    let cu = r.char_to_utf16_cu(a) + col as usize;
    r.utf16_cu_to_char(cu.min(r.char_to_utf16_cu(line_end(r, line))))
}

impl Buffer {
    pub fn new(text: &str) -> Buffer {
        Buffer {
            rope: Rope::from_str(text),
            views: Default::default(),
            version: 0,
            changed: usize::MAX,
            undo: Vec::new(),
            redo: Vec::new(),
            group: Group::None,
        }
    }

    pub fn len(&self) -> usize {
        self.rope.len_chars()
    }

    pub fn is_empty(&self) -> bool {
        self.rope.len_chars() == 0
    }

    pub fn primary(&self, v: usize) -> Sel {
        *self.views[v].sels.last().unwrap()
    }

    /// Primera línea cambiada desde la última llamada (para recolorear desde ahí).
    pub fn take_changed(&mut self) -> Option<usize> {
        Some(std::mem::replace(&mut self.changed, usize::MAX)).filter(|&l| l != usize::MAX)
    }

    /// Cambia todo el texto (recarga, reemplazar todo) como un paso que se puede deshacer. Solo toca el tramo
    /// que difiere, para que los cursores de antes y después de él no se muevan.
    pub fn set_text(&mut self, v: usize, text: &str) {
        let new: Vec<char> = text.chars().collect();
        let len = self.len();
        let pre = self.rope.chars().zip(&new).take_while(|(a, b)| a == *b).count();
        let max_suf = (len - pre).min(new.len() - pre);
        let mut suf = 0;
        let mut it = self.rope.chars_at(len);
        while suf < max_suf && it.prev() == Some(new[new.len() - 1 - suf]) {
            suf += 1;
        }
        if pre == len && pre == new.len() {
            return;
        }
        let middle: String = new[pre..new.len() - suf].iter().collect();
        self.replace(v, vec![(pre, len - suf, middle)]);
    }

    /// Cambia varios rangos a la vez (ediciones de LSP, reemplazos) en un solo paso de deshacer. Los cursores se
    /// quedan donde estaban respecto al texto que los rodea.
    pub fn replace(&mut self, v: usize, mut changes: Vec<(usize, usize, String)>) {
        changes.sort_by_key(|c| c.0);
        // Rangos solapados no deberían llegar; si llegan, se recortan para no romper el texto.
        let mut prev = 0;
        for c in &mut changes {
            c.0 = c.0.max(prev).min(self.len());
            c.1 = c.1.max(c.0).min(self.len());
            prev = c.1;
        }
        self.apply(v, changes, Group::None);
        self.normalize(v);
    }

    /// Pone las selecciones de una vista (la última será la principal).
    pub fn set_sels(&mut self, v: usize, sels: Vec<Sel>) {
        if !sels.is_empty() {
            self.views[v].sels = sels;
            self.normalize(v);
        }
        self.group = Group::None;
    }

    pub fn select(&mut self, v: usize, anchor: usize, head: usize) {
        self.set_sels(v, vec![Sel::new(anchor, head)]);
    }

    /// Aplica cambios (ordenados y sin solaparse), guarda el paso de deshacer y mueve todas las posiciones
    /// guardadas de todas las vistas. Devuelve dónde quedó el texto nuevo de cada cambio.
    fn apply(&mut self, _v: usize, changes: Vec<(usize, usize, String)>, group: Group) -> Vec<(usize, usize)> {
        let lens: Vec<usize> = changes.iter().map(|c| c.2.chars().count()).collect();
        let mut out = Vec::with_capacity(changes.len());
        let mut d = 0isize;
        for ((s, e, _), n) in changes.iter().zip(&lens) {
            let a = (*s as isize + d) as usize;
            out.push((a, a + n));
            d += *n as isize - (e - s) as isize;
        }
        if changes.iter().all(|c| c.0 == c.1 && c.2.is_empty()) {
            return out;
        }
        let line = self.rope.char_to_line(changes[0].0);
        if group != Group::None && group == self.group && !self.undo.is_empty() {
            let last = self.undo.last_mut().unwrap();
            last.line = last.line.min(line);
        } else {
            self.undo.push(Snap { rope: self.rope.clone(), sels: self.views[_v].sels.clone(), view: _v, line });
            if self.undo.len() > UNDO_MAX {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.group = group;
        for (s, e, t) in changes.iter().rev() {
            self.rope.remove(*s..*e);
            self.rope.insert(*s, t);
        }
        self.version += 1;
        self.changed = self.changed.min(line);
        let map = |p: usize| {
            let mut d = 0isize;
            for ((s, e, _), n) in changes.iter().zip(&lens) {
                if *e <= p {
                    d += *n as isize - (e - s) as isize;
                } else if *s < p {
                    return (*s as isize + d) as usize + n;
                } else {
                    break;
                }
            }
            (p as isize + d) as usize
        };
        for view in &mut self.views {
            for s in &mut view.sels {
                (s.anchor, s.head) = (map(s.anchor), map(s.head));
            }
            for f in &mut view.folds {
                *f = map(*f);
            }
            view.hidden = None;
        }
        out
    }

    /// Añade al final sin paso de deshacer y vacía el historial: seguir un registro. Si no, cada lectura dejaría
    /// en el deshacer otro paso (hasta 1000) de un archivo que solo se mira.
    pub fn append_untracked(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let line = self.rope.len_lines() - 1;
        self.rope.insert(self.rope.len_chars(), text);
        (self.undo, self.redo, self.group) = (Vec::new(), Vec::new(), Group::None);
        self.version += 1;
        self.changed = self.changed.min(line);
        for view in &mut self.views {
            view.hidden = None;
        }
    }

    /// Ordena, junta las que se solapan y deja la principal al final.
    fn normalize(&mut self, v: usize) {
        let len = self.len();
        let sels = &mut self.views[v].sels;
        for s in sels.iter_mut() {
            (s.anchor, s.head) = (s.anchor.min(len), s.head.min(len));
        }
        let primary = *sels.last().unwrap();
        sels.sort_by_key(|s| (s.start(), s.end()));
        let mut out: Vec<Sel> = Vec::with_capacity(sels.len());
        for s in sels.drain(..) {
            match out.last_mut() {
                Some(last) if s.start() < last.end() || s.start() == last.start() => {
                    let (a, b) = (last.start(), last.end().max(s.end()));
                    *last = if s.head < s.anchor { Sel::new(b, a) } else { Sel::new(a, b) };
                }
                _ => out.push(s),
            }
        }
        let i = out.iter().position(|s| s.start() <= primary.head && primary.head <= s.end()).unwrap_or(out.len() - 1);
        let p = out.remove(i);
        out.push(p);
        *sels = out;
    }

    /// Cambia cada selección por lo que diga `f`: `(desde, hasta, texto, cursor dentro del texto nuevo)`.
    fn each(&mut self, v: usize, group: Group, mut f: impl FnMut(&Rope, Sel) -> (usize, usize, String, usize)) {
        let sels = self.views[v].sels.clone();
        let mut order: Vec<usize> = (0..sels.len()).collect();
        order.sort_by_key(|&i| sels[i].start());
        let mut carets = Vec::with_capacity(sels.len());
        let mut changes = Vec::with_capacity(sels.len());
        let mut prev = 0;
        for &i in &order {
            let (s, e, t, c) = f(&self.rope, sels[i]);
            let s = s.max(prev);
            let e = e.max(s);
            prev = e;
            changes.push((s, e, t));
            carets.push(c);
        }
        let ranges = self.apply(v, changes, group);
        let mut new = sels;
        for (k, &i) in order.iter().enumerate() {
            new[i] = Sel::caret(ranges[k].0 + carets[k]);
        }
        self.views[v].sels = new;
        self.normalize(v);
    }

    /// Lo que se escribe con el teclado: cierra paréntesis y comillas, o «pisa» el cierre que ya está delante.
    pub fn type_text(&mut self, v: usize, text: &str) {
        let mut cs = text.chars();
        let one = match (cs.next(), cs.next()) {
            (Some(c), None) => Some(c),
            _ => None,
        };
        let len = self.len();
        self.each(v, Group::Type, |r, s| {
            let at = |i: usize| (i < len).then(|| r.char(i));
            if let (Some(c), true) = (one, s.is_empty()) {
                let p = s.head;
                if matches!(c, ')' | ']' | '}' | '"' | '\'' | '`') && at(p) == Some(c) {
                    return (p, p, String::new(), 1);
                }
                if let Some(close) = closer(c) {
                    // Solo si detrás no hay texto pegado (así `f(x` o `don't` no reciben un cierre que sobra).
                    let free = at(p).is_none_or(|n| n.is_whitespace() || ")]},;:".contains(n));
                    let prev = p.checked_sub(1).and_then(at);
                    let quote = close == c;
                    if free && !(quote && prev.is_some_and(|q| q.is_alphanumeric() || q == c || q == '\\')) {
                        return (p, p, format!("{c}{close}"), 1);
                    }
                }
            }
            (s.start(), s.end(), text.to_owned(), text.chars().count())
        });
    }

    /// Pegar: el texto tal cual en cada cursor.
    pub fn paste(&mut self, v: usize, text: &str) {
        let n = text.chars().count();
        self.each(v, Group::None, |_, s| (s.start(), s.end(), text.to_owned(), n));
    }

    /// Intro: copia la sangría, añade un nivel tras `{ ( [` y, si el cierre estaba detrás, lo baja a su línea.
    pub fn enter(&mut self, v: usize) {
        let unit = indent_unit(&self.rope);
        let len = self.len();
        self.each(v, Group::None, |r, s| {
            let (a, b) = (s.start(), s.end());
            let before = r.slice(r.line_to_char(r.char_to_line(a))..a).to_string();
            let indent: String = before.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
            let mut t = format!("\n{indent}");
            let mut caret = t.chars().count();
            if let Some(o) = before.trim_end().chars().last().filter(|c| "{([".contains(*c)) {
                t.push_str(&unit);
                caret += unit.chars().count();
                if (b < len).then(|| r.char(b)) == closer(o) {
                    t.push('\n');
                    t.push_str(&indent);
                }
            }
            (a, b, t, caret)
        });
    }

    /// Tab: con una selección de varias líneas las sangra; si no, mete la sangría del archivo en cada cursor.
    pub fn tab(&mut self, v: usize) {
        let r = &self.rope;
        if self.views[v].sels.iter().any(|s| r.char_to_line(s.start()) != r.char_to_line(s.end())) {
            return self.indent(v, false);
        }
        let unit = indent_unit(r);
        let n = unit.chars().count();
        self.each(v, Group::Type, |_, s| (s.start(), s.end(), unit.clone(), n));
    }

    /// Líneas que tocan las selecciones (sin la última si la selección acaba justo al empezarla), en bloques
    /// `(primera, última)` ordenados; los contiguos van juntos.
    fn blocks(&self, v: usize) -> Vec<(usize, usize)> {
        let r = &self.rope;
        let mut b: Vec<(usize, usize)> = self.views[v]
            .sels
            .iter()
            .map(|s| {
                let (f, mut l) = (r.char_to_line(s.start()), r.char_to_line(s.end()));
                if l > f && s.end() == r.line_to_char(l) {
                    l -= 1;
                }
                (f, l)
            })
            .collect();
        b.sort();
        let mut out: Vec<(usize, usize)> = Vec::new();
        for (f, l) in b {
            match out.last_mut() {
                Some(last) if f <= last.1 + 1 => last.1 = last.1.max(l),
                _ => out.push((f, l)),
            }
        }
        out
    }

    /// Sangra (o quita un nivel de sangría a) las líneas de las selecciones.
    pub fn indent(&mut self, v: usize, outdent: bool) {
        let unit = indent_unit(&self.rope);
        let width = if unit == "\t" { 4 } else { unit.len() };
        let r = &self.rope;
        let mut changes = Vec::new();
        for (f, l) in self.blocks(v) {
            for line in f..=l {
                let a = r.line_to_char(line);
                let text = line_str(r, line);
                if !outdent {
                    if !text.trim().is_empty() {
                        changes.push((a, a, unit.clone()));
                    }
                } else {
                    let n = if text.starts_with('\t') { 1 } else { text.chars().take(width).take_while(|&c| c == ' ').count() };
                    if n > 0 {
                        changes.push((a, a + n, String::new()));
                    }
                }
            }
        }
        if !changes.is_empty() {
            self.apply(v, changes, Group::None);
            self.normalize(v);
        }
    }

    pub fn backspace(&mut self, v: usize, word: bool) {
        self.each(v, Group::Delete, |r, s| {
            let p = s.head;
            let a = if !s.is_empty() { s.start() } else if word { word_left(r, p) } else { p.saturating_sub(1) };
            (a, if s.is_empty() { p } else { s.end() }, String::new(), 0)
        });
    }

    pub fn delete(&mut self, v: usize, word: bool) {
        let len = self.len();
        self.each(v, Group::Delete, |r, s| {
            let p = s.head;
            let b = if !s.is_empty() { s.end() } else if word { word_right(r, p) } else { (p + 1).min(len) };
            (if s.is_empty() { p } else { s.start() }, b, String::new(), 0)
        });
    }

    /// Texto de las selecciones (una por línea) para copiar; vacío si no hay nada seleccionado.
    pub fn selected_text(&self, v: usize) -> String {
        let mut sels = self.views[v].sels.clone();
        sels.sort_by_key(|s| s.start());
        let parts: Vec<String> = sels.iter().filter(|s| !s.is_empty()).map(|s| self.rope.slice(s.start()..s.end()).to_string()).collect();
        parts.join("\n")
    }

    /// Mueve el cursor de cada selección con `f`, que devuelve la posición nueva y la columna deseada.
    fn move_with(&mut self, v: usize, extend: bool, f: impl Fn(&Rope, Sel) -> (usize, Option<usize>)) {
        for s in &mut self.views[v].sels {
            (s.head, s.goal) = f(&self.rope, *s);
            if !extend {
                s.anchor = s.head;
            }
        }
        self.normalize(v);
        self.group = Group::None;
    }

    pub fn left(&mut self, v: usize, extend: bool, word: bool) {
        self.move_with(v, extend, |r, s| {
            let p = if !extend && !word && !s.is_empty() { s.start() } else if word { word_left(r, s.head) } else { s.head.saturating_sub(1) };
            (p, None)
        });
    }

    pub fn right(&mut self, v: usize, extend: bool, word: bool) {
        let len = self.len();
        self.move_with(v, extend, |r, s| {
            let p = if !extend && !word && !s.is_empty() { s.end() } else if word { word_right(r, s.head) } else { (s.head + 1).min(len) };
            (p, None)
        });
    }

    /// Sube o baja `lines` líneas visibles (saltando las plegadas), conservando la columna.
    pub fn vertical(&mut self, v: usize, extend: bool, lines: isize) {
        let hidden = self.hidden(v).to_vec();
        let len = self.len();
        self.move_with(v, extend, |r, s| {
            let line = r.char_to_line(s.head);
            let col = s.goal.unwrap_or(s.head - r.line_to_char(line));
            let t = step_lines(&hidden, line, lines, r.len_lines());
            match t {
                None if lines < 0 => (0, None),
                None => (len, None),
                Some(t) => (r.line_to_char(t) + col.min(line_len(r, t)), Some(col)),
            }
        });
    }

    /// ↑↓ con ajuste de línea: `rows` filas de `w` columnas (una línea larga ocupa varias). La meta es la columna
    /// dentro de la fila.
    pub fn vertical_rows(&mut self, v: usize, extend: bool, rows: isize, w: usize, cols_of: ColsOf) {
        let hidden = self.hidden(v).to_vec();
        let len = self.len();
        self.move_with(v, extend, |r, s| {
            let mut line = r.char_to_line(s.head);
            let mut st = row_starts(r, line, w, cols_of);
            let col = s.head - r.line_to_char(line);
            let mut seg = st.partition_point(|&p| p <= col) - 1;
            let goal = s.goal.unwrap_or(col - st[seg]);
            for _ in 0..rows.unsigned_abs() {
                if rows > 0 && seg + 1 < st.len() {
                    seg += 1;
                } else if rows < 0 && seg > 0 {
                    seg -= 1;
                } else {
                    match step_lines(&hidden, line, rows.signum(), r.len_lines()) {
                        None if rows < 0 => return (0, None),
                        None => return (len, None),
                        Some(t) => {
                            st = row_starts(r, t, w, cols_of);
                            (line, seg) = (t, if rows > 0 { 0 } else { st.len() - 1 });
                        }
                    }
                }
            }
            // En una fila que no es la última de su línea, el final es el principio de la siguiente: no se llega.
            let max = if seg + 1 < st.len() { st[seg + 1] - 1 } else { line_len(r, line) };
            (r.line_to_char(line) + (st[seg] + goal).min(max), Some(goal))
        });
    }

    /// Inicio: primero donde acaba la sangría y, si ya estaba ahí, la columna 0.
    pub fn home(&mut self, v: usize, extend: bool) {
        self.move_with(v, extend, |r, s| {
            let ls = r.line_to_char(r.char_to_line(s.head));
            let first = ls + line_str(r, r.char_to_line(s.head)).chars().take_while(|c| *c == ' ' || *c == '\t').count();
            (if s.head == first { ls } else { first }, None)
        });
    }

    pub fn end(&mut self, v: usize, extend: bool) {
        self.move_with(v, extend, |r, s| (line_end(r, r.char_to_line(s.head)), None));
    }

    /// Ctrl+Inicio / Ctrl+Fin.
    pub fn edge(&mut self, v: usize, extend: bool, end: bool) {
        let p = if end { self.len() } else { 0 };
        self.move_with(v, extend, |_, _| (p, None));
        self.single(v);
    }

    pub fn select_all(&mut self, v: usize) {
        self.select(v, 0, self.len());
    }

    /// Clic: pone el cursor, extiende la selección (Mayús) o añade un cursor (Alt).
    pub fn click(&mut self, v: usize, p: usize, extend: bool, add: bool) {
        let sels = &mut self.views[v].sels;
        if add {
            sels.push(Sel::caret(p));
        } else if extend {
            let anchor = sels.last().unwrap().anchor;
            *sels = vec![Sel::new(anchor, p)];
        } else {
            *sels = vec![Sel::caret(p)];
        }
        self.normalize(v);
        self.group = Group::None;
    }

    /// Arrastrar: lleva el cursor de la selección principal.
    pub fn drag(&mut self, v: usize, p: usize) {
        let s = self.views[v].sels.last_mut().unwrap();
        (s.head, s.goal) = (p, None);
        self.normalize(v);
    }

    /// Doble clic.
    pub fn select_word(&mut self, v: usize, p: usize) {
        let (a, b) = run_at(&self.rope, p);
        self.select(v, a, b);
    }

    /// Triple clic: la línea entera con su salto.
    pub fn select_line(&mut self, v: usize, p: usize) {
        let l = self.rope.char_to_line(p.min(self.len()));
        let b = if l + 1 < self.rope.len_lines() { self.rope.line_to_char(l + 1) } else { self.len() };
        self.select(v, self.rope.line_to_char(l), b);
    }

    /// Esc: deja solo el cursor principal. `true` si había más.
    pub fn single(&mut self, v: usize) -> bool {
        let sels = &mut self.views[v].sels;
        let many = sels.len() > 1;
        let p = *sels.last().unwrap();
        *sels = vec![p];
        many
    }

    /// Ctrl+Alt+↑/↓: un cursor más en la línea de encima del primero o debajo del último.
    pub fn add_cursor_vertical(&mut self, v: usize, down: bool) {
        let r = &self.rope;
        let sels = &self.views[v].sels;
        let from = if down { sels.iter().max_by_key(|s| s.head) } else { sels.iter().min_by_key(|s| s.head) };
        let from = *from.unwrap();
        let line = r.char_to_line(from.head);
        let col = from.goal.unwrap_or(from.head - r.line_to_char(line));
        let Some(t) = (if down { Some(line + 1).filter(|&t| t < r.len_lines()) } else { line.checked_sub(1) }) else { return };
        let p = r.line_to_char(t) + col.min(line_len(r, t));
        self.views[v].sels.push(Sel { anchor: p, head: p, goal: Some(col) });
        self.normalize(v);
    }

    /// Ctrl+D: sin selección, coge la palabra del cursor; con ella, añade su siguiente aparición (da la vuelta).
    /// Devuelve la selección nueva para hacerla visible.
    pub fn add_next(&mut self, v: usize) -> Option<(usize, usize)> {
        let p = self.primary(v);
        if p.is_empty() {
            let (a, b) = run_at(&self.rope, p.head);
            if a == b || !is_word(self.rope.char(a)) {
                return None;
            }
            *self.views[v].sels.last_mut().unwrap() = Sel::new(a, b);
            self.normalize(v);
            return Some((a, b));
        }
        let needle = self.rope.slice(p.start()..p.end()).to_string();
        let from = self.rope.char_to_byte(p.end());
        let hit = find_from(&self.rope, &needle, from).or_else(|| find_from(&self.rope, &needle, 0))?;
        let a = self.rope.byte_to_char(hit);
        let b = a + (p.end() - p.start());
        if self.views[v].sels.iter().any(|s| s.start() == a) {
            return None;
        }
        self.views[v].sels.push(Sel::new(a, b));
        self.normalize(v);
        Some((a, b))
    }

    /// Alt+↑/↓: sube o baja las líneas de las selecciones. `false` si ya están en el borde.
    pub fn move_lines(&mut self, v: usize, up: bool) -> bool {
        let blocks = self.blocks(v);
        let r = &self.rope;
        let last = r.len_lines() - 1;
        if up && blocks[0].0 == 0 || !up && blocks.last().unwrap().1 >= last {
            return false;
        }
        let mut changes = Vec::new();
        let mut shifts = Vec::new();
        for &(f, l) in &blocks {
            let (other, start, end, block_a, block_b, shift);
            if up {
                other = line_str(r, f - 1);
                (start, end) = (r.line_to_char(f - 1), line_end(r, l));
                (block_a, block_b) = (r.line_to_char(f), end);
                shift = -(other.chars().count() as isize + 1);
            } else {
                other = line_str(r, l + 1);
                (start, end) = (r.line_to_char(f), line_end(r, l + 1));
                (block_a, block_b) = (start, line_end(r, l));
                shift = other.chars().count() as isize + 1;
            }
            let block = r.slice(block_a..block_b).to_string();
            changes.push((start, end, if up { format!("{block}\n{other}") } else { format!("{other}\n{block}") }));
            shifts.push((block_a, block_b, shift));
        }
        let old = self.views[v].sels.clone();
        self.apply(v, changes, Group::None);
        let new = old
            .iter()
            .map(|s| {
                let d = shifts.iter().find(|(a, b, _)| *a <= s.start() && s.start() <= *b).map_or(0, |x| x.2);
                Sel::new((s.anchor as isize + d) as usize, (s.head as isize + d) as usize)
            })
            .collect();
        self.views[v].sels = new;
        self.normalize(v);
        true
    }

    /// Mayús+Alt+↓: duplica las líneas de las selecciones debajo y deja las selecciones en la copia.
    pub fn duplicate_lines(&mut self, v: usize) {
        let blocks = self.blocks(v);
        let r = &self.rope;
        let mut changes = Vec::new();
        let mut spans = Vec::new();
        let mut acc = 0;
        for &(f, l) in &blocks {
            let (a, b) = (r.line_to_char(f), line_end(r, l));
            let block = r.slice(a..b).to_string();
            let n = b - a + 1;
            spans.push((a, b, acc + n));
            acc += n;
            changes.push((b, b, format!("\n{block}")));
        }
        let old = self.views[v].sels.clone();
        self.apply(v, changes, Group::None);
        let new = old
            .iter()
            .map(|s| {
                let d = spans.iter().find(|(a, b, _)| *a <= s.start() && s.start() <= *b).map_or(0, |x| x.2);
                Sel::new(s.anchor + d, s.head + d)
            })
            .collect();
        self.views[v].sels = new;
        self.normalize(v);
    }

    /// Ctrl+/: comenta las líneas de las selecciones con `(inicio, fin)` (fin vacío: comentario de línea) o, si
    /// ya lo están todas, las descomenta. El comentario va en la columna de la línea menos sangrada.
    pub fn toggle_comment(&mut self, v: usize, (open, close): (&str, &str)) {
        let r = &self.rope;
        let mut lines = Vec::new();
        for (f, l) in self.blocks(v) {
            lines.extend((f..=l).filter(|&n| !line_str(r, n).trim().is_empty()));
        }
        if lines.is_empty() {
            return;
        }
        let commented = |t: &str| t.trim_start().starts_with(open.trim_end()) && t.trim_end().ends_with(close.trim_start());
        let undo = lines.iter().all(|&n| commented(&line_str(r, n)));
        let col = lines.iter().map(|&n| line_str(r, n).chars().take_while(|c| c.is_whitespace()).count()).min().unwrap_or(0);
        let mut changes = Vec::new();
        for n in lines {
            let (a, t) = (r.line_to_char(n), line_str(r, n));
            let indent = t.chars().take_while(|c| c.is_whitespace()).count();
            let body: String = t.chars().skip(indent).collect();
            if undo {
                let o = open.trim_end();
                let o_len = o.chars().count() + usize::from(body[o.len()..].starts_with(' '));
                changes.push((a + indent, a + indent + o_len, String::new()));
                if !close.is_empty() {
                    let end = a + t.trim_end().chars().count();
                    let c = close.trim_start();
                    let c_len = c.chars().count() + usize::from(t.trim_end()[..t.trim_end().len() - c.len()].ends_with(' '));
                    changes.push((end - c_len, end, String::new()));
                }
            } else {
                changes.push((a + col, a + col, format!("{open} ")));
                if !close.is_empty() {
                    let end = a + t.trim_end().chars().count();
                    changes.push((end, end, format!(" {close}")));
                }
            }
        }
        self.apply(v, changes, Group::None);
        self.normalize(v);
    }

    /// Ctrl+Mayús+L: un cursor en cada aparición de la selección (o de la palabra del cursor).
    pub fn select_all_matches(&mut self, v: usize) -> bool {
        if self.primary(v).is_empty() && self.add_next(v).is_none() {
            return false;
        }
        let p = self.primary(v);
        let needle = self.rope.slice(p.start()..p.end()).to_string();
        let n = p.end() - p.start();
        let (mut sels, mut from) = (Vec::new(), 0);
        while let Some(hit) = find_from(&self.rope, &needle, from) {
            let a = self.rope.byte_to_char(hit);
            if a != p.start() {
                sels.push(Sel::new(a, a + n));
            }
            from = hit + needle.len();
        }
        sels.push(p); // la de partida sigue siendo la principal
        self.views[v].sels = sels;
        self.normalize(v);
        true
    }

    pub fn undo(&mut self, v: usize) -> bool {
        self.swap(v, true)
    }

    pub fn redo(&mut self, v: usize) -> bool {
        self.swap(v, false)
    }

    fn swap(&mut self, _v: usize, undo: bool) -> bool {
        let (from, to) = if undo { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        let Some(s) = from.pop() else { return false };
        to.push(Snap { rope: self.rope.clone(), sels: self.views[s.view].sels.clone(), view: s.view, line: s.line });
        self.rope = s.rope;
        self.views[s.view].sels = s.sels;
        self.version += 1;
        self.changed = self.changed.min(s.line);
        self.group = Group::None;
        let len = self.len();
        for (i, view) in self.views.iter_mut().enumerate() {
            view.folds.retain(|&f| f <= len);
            view.hidden = None;
            if i != s.view {
                for x in &mut view.sels {
                    (x.anchor, x.head) = (x.anchor.min(len), x.head.min(len));
                }
            }
        }
        self.normalize(s.view);
        true
    }

    /// Líneas ocultas `(primera, última)` de una vista, ordenadas.
    pub fn hidden(&mut self, v: usize) -> &[(usize, usize)] {
        let fresh = matches!(self.views[v].hidden, Some((ver, _)) if ver == self.version);
        if !fresh {
            let r = &self.rope;
            let mut heads: Vec<usize> = self.views[v].folds.iter().map(|&c| r.char_to_line(c.min(r.len_chars()))).collect();
            heads.sort();
            heads.dedup();
            let mut out: Vec<(usize, usize)> = Vec::new();
            let mut keep = Vec::new();
            for h in heads {
                if out.last().is_some_and(|&(a, b)| h >= a && h <= b) {
                    keep.push(h); // pliegue dentro de otro: se conserva para cuando se abra el de fuera
                } else if let Some(end) = fold_end(r, h) {
                    out.push((h + 1, end));
                    keep.push(h);
                }
            }
            self.views[v].folds = keep.iter().map(|&l| r.line_to_char(l)).collect();
            self.views[v].hidden = Some((self.version, out));
        }
        &self.views[v].hidden.as_ref().unwrap().1
    }

    pub fn is_folded(&self, v: usize, line: usize) -> bool {
        self.views[v].folds.iter().any(|&c| self.rope.char_to_line(c.min(self.len())) == line)
    }

    /// Pliega o despliega el bloque que empieza en `line`. Los cursores que queden dentro suben a esa línea.
    pub fn toggle_fold(&mut self, v: usize, line: usize) {
        let r = &self.rope;
        let view = &mut self.views[v];
        view.hidden = None;
        let before = view.folds.len();
        view.folds.retain(|&c| r.char_to_line(c.min(r.len_chars())) != line);
        if view.folds.len() != before {
            return;
        }
        let Some(end) = fold_end(r, line) else { return };
        view.folds.push(r.line_to_char(line));
        let (a, b) = (r.line_to_char(line + 1), line_end(r, end) + 1);
        let header = line_end(r, line);
        for s in &mut view.sels {
            for p in [&mut s.anchor, &mut s.head] {
                if *p >= a && *p < b {
                    *p = header;
                }
            }
        }
        self.normalize(v);
    }

    /// Abre los pliegues que esconden algún cursor (tras escribir, buscar o ir a una línea).
    pub fn unfold_cursors(&mut self, v: usize) {
        let lines: Vec<usize> = self.views[v].sels.iter().map(|s| self.rope.char_to_line(s.head)).collect();
        let hidden = self.hidden(v).to_vec();
        let r = &self.rope;
        let view = &mut self.views[v];
        for (a, b) in hidden {
            if lines.iter().any(|&l| l >= a && l <= b) {
                // El pliegue de fuera esconde este tramo; los de dentro se quedan.
                view.folds.retain(|&c| r.char_to_line(c.min(r.len_chars())) != a - 1);
                view.hidden = None;
            }
        }
    }
}

/// Byte de la primera aparición de `needle` desde el byte `from`, recorriendo los trozos de la cuerda sin
/// copiar el texto entero.
pub fn find_from(r: &Rope, needle: &str, from: usize) -> Option<usize> {
    let (chunks, chunk_start, _, _) = r.chunks_at_byte(from);
    let mut buf = String::new();
    let mut base = from;
    for (i, chunk) in chunks.enumerate() {
        buf.push_str(if i == 0 { &chunk[from - chunk_start..] } else { chunk });
        if let Some(at) = buf.find(needle) {
            return Some(base + at);
        }
        // Se guarda solo la cola que aún puede empezar una aparición partida entre dos trozos.
        let mut cut = buf.len().saturating_sub(needle.len().saturating_sub(1));
        while !buf.is_char_boundary(cut) {
            cut -= 1;
        }
        buf.drain(..cut);
        base += cut;
    }
    None
}

/// Línea a la que se llega dando `n` pasos (negativo = arriba) desde `line` sin pisar líneas ocultas.
/// `None` si se sale del documento.
pub fn step_lines(hidden: &[(usize, usize)], line: usize, n: isize, total: usize) -> Option<usize> {
    let mut t = line as isize;
    for _ in 0..n.unsigned_abs() {
        t += n.signum();
        if let Some(&(a, b)) = hidden.iter().find(|h| h.0 as isize <= t && t <= h.1 as isize) {
            t = if n > 0 { b as isize + 1 } else { a as isize - 1 };
        }
        if t < 0 || t >= total as isize {
            return None;
        }
    }
    Some(t as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Como la vista con una fuente que tiene los caracteres anchos.
    const WIDE: ColsOf = &|c| if c == '\t' { 4 } else if c.is_ascii() { 1 } else { 2 };

    #[test]
    fn row_starts_count_tabs_and_wide_chars() {
        let r = Rope::from_str("abcdefghij\n\tab\tcd\n日本語日本語x\n");
        assert_eq!(row_starts(&r, 0, 4, WIDE), vec![0, 4, 8]);
        assert_eq!(row_starts(&r, 1, 5, WIDE), vec![0, 2, 4], "cada tabulador ocupa 4");
        assert_eq!(row_starts(&r, 2, 4, WIDE), vec![0, 2, 4, 6], "cada carácter ancho ocupa 2");
        assert_eq!(row_starts(&r, 0, 40, WIDE), vec![0]);
    }

    #[test]
    fn append_untracked_leaves_no_undo() {
        let mut b = buf("a\n", &[0]);
        b.type_text(0, "x");
        b.append_untracked("b\n");
        assert_eq!(b.rope.to_string(), "xa\nb\n");
        assert!(!b.undo(0));
    }

    fn buf(text: &str, carets: &[usize]) -> Buffer {
        let mut b = Buffer::new(text);
        b.set_sels(0, carets.iter().map(|&p| Sel::caret(p)).collect());
        b
    }

    fn heads(b: &Buffer) -> Vec<usize> {
        let mut h: Vec<usize> = b.views[0].sels.iter().map(|s| s.head).collect();
        h.sort();
        h
    }

    #[test]
    fn comments_toggle() {
        let mut b = buf("fn a() {\n    x();\n\n    y();\n}", &[]);
        b.set_sels(0, vec![Sel::new(9, 27)]);
        b.toggle_comment(0, ("//", ""));
        assert_eq!(b.rope.to_string(), "fn a() {\n    // x();\n\n    // y();\n}");
        b.toggle_comment(0, ("//", ""));
        assert_eq!(b.rope.to_string(), "fn a() {\n    x();\n\n    y();\n}");
        let mut b = buf("  <p>hola</p>", &[3]);
        b.toggle_comment(0, ("<!--", "-->"));
        assert_eq!(b.rope.to_string(), "  <!-- <p>hola</p> -->");
        b.toggle_comment(0, ("<!--", "-->"));
        assert_eq!(b.rope.to_string(), "  <p>hola</p>");
        // Sangrías distintas: todas a la columna de la menos sangrada.
        let mut b = buf("a\n  b", &[]);
        b.set_sels(0, vec![Sel::new(0, 5)]);
        b.toggle_comment(0, ("#", ""));
        assert_eq!(b.rope.to_string(), "# a\n#   b");
    }

    #[test]
    fn all_matches() {
        let mut b = buf("uno dos uno tres uno", &[9]);
        assert!(b.select_all_matches(0));
        assert_eq!(b.views[0].sels.len(), 3);
        assert_eq!(b.primary(0), Sel::new(8, 11));
    }

    #[test]
    fn types_with_many_cursors_and_undoes_as_one() {
        let mut b = buf("ab\ncd\n", &[1, 4]);
        b.type_text(0, "x");
        b.type_text(0, "y");
        assert_eq!(b.rope.to_string(), "axyb\ncxyd\n");
        assert_eq!(heads(&b), [3, 8]);
        b.backspace(0, false);
        assert_eq!(b.rope.to_string(), "axb\ncxd\n");
        assert!(b.undo(0));
        assert_eq!(b.rope.to_string(), "axyb\ncxyd\n");
        assert!(b.undo(0));
        assert_eq!(b.rope.to_string(), "ab\ncd\n");
        assert_eq!(heads(&b), [1, 4]);
        assert!(b.redo(0));
        assert_eq!(b.rope.to_string(), "axyb\ncxyd\n");
    }

    #[test]
    fn closes_and_overtypes_pairs() {
        let typing = |text: &str, at: usize, c: &str| {
            let mut b = buf(text, &[at]);
            b.type_text(0, c);
            (b.rope.to_string(), b.primary(0).head)
        };
        assert_eq!(typing("f", 1, "("), ("f()".into(), 2));
        assert_eq!(typing("f()", 2, ")"), ("f()".into(), 3));
        assert_eq!(typing("x = ", 4, "\""), ("x = \"\"".into(), 5));
        assert_eq!(typing("don", 3, "'"), ("don'".into(), 4), "apóstrofo dentro de una palabra");
        assert_eq!(typing("fx", 1, "("), ("f(x".into(), 2), "texto pegado detrás: no cierra");
        assert_eq!(typing("ñ ", 2, "["), ("ñ []".into(), 3));
    }

    #[test]
    fn indents_after_enter_and_tab() {
        let mut b = buf("  void f() {}", &[12]);
        b.enter(0);
        assert_eq!(b.rope.to_string(), "  void f() {\n    \n  }");
        assert_eq!(b.primary(0).head, 17);
        let mut b = buf("    x = 1;", &[10]);
        b.enter(0);
        assert_eq!(b.rope.to_string(), "    x = 1;\n    ");
        let mut b = buf("a\n  b", &[1]);
        b.tab(0);
        assert_eq!(b.rope.to_string(), "a  \n  b", "Tab mete la sangría del archivo");
        let mut b = buf("a\n  b\nc", &[]);
        b.select_all(0);
        b.indent(0, false);
        assert_eq!(b.rope.to_string(), "  a\n    b\n  c");
        b.indent(0, true);
        b.indent(0, true);
        assert_eq!(b.rope.to_string(), "a\nb\nc");
        assert_eq!(indent_unit(&Rope::from_str("fn a() {\n\tlet x;\n}")), "\t");
    }

    #[test]
    fn moves_and_duplicates_lines() {
        let mut b = buf("uno\ndos\ntres", &[5]);
        assert!(b.move_lines(0, true));
        assert_eq!(b.rope.to_string(), "dos\nuno\ntres");
        assert_eq!(b.primary(0).head, 1);
        assert!(!b.move_lines(0, true), "ya está arriba");
        assert!(b.move_lines(0, false));
        assert!(b.move_lines(0, false));
        assert_eq!(b.rope.to_string(), "uno\ntres\ndos");
        let mut b = Buffer::new("a\nbb\nc");
        b.select(0, 2, 3);
        b.duplicate_lines(0);
        assert_eq!(b.rope.to_string(), "a\nbb\nbb\nc");
        assert_eq!((b.primary(0).anchor, b.primary(0).head), (5, 6));
    }

    #[test]
    fn ctrl_d_and_vertical_cursors() {
        let mut b = buf("uno dos uno uno", &[1]);
        assert_eq!(b.add_next(0), Some((0, 3)));
        assert_eq!(b.add_next(0), Some((8, 11)));
        assert_eq!(b.add_next(0), Some((12, 15)));
        assert_eq!(b.add_next(0), None, "ya están todas");
        b.type_text(0, "x");
        assert_eq!(b.rope.to_string(), "x dos x x");
        assert!(b.single(0));
        assert_eq!(b.views[0].sels.len(), 1);
        let mut b = buf("abc\nd\nefgh", &[2]);
        b.add_cursor_vertical(0, true);
        b.add_cursor_vertical(0, true);
        assert_eq!(heads(&b), [2, 5, 8], "conserva la columna al pasar por una línea corta");
    }

    #[test]
    fn finds_across_chunks() {
        let text = "ñ".repeat(3000) + "aguja" + &"x".repeat(3000) + "aguja";
        let r = Rope::from_str(&text);
        assert!(r.chunks().count() > 2, "la prueba necesita varios trozos");
        let first = text.find("aguja").unwrap();
        assert_eq!(find_from(&r, "aguja", 0), Some(first));
        assert_eq!(find_from(&r, "aguja", first + 1), Some(text.rfind("aguja").unwrap()));
        assert_eq!(find_from(&r, "ñx", 0), None);
        assert_eq!(find_from(&r, "ññag", 10), Some(first - 4));
    }

    #[test]
    fn moves_by_words_and_home() {
        let r = Rope::from_str("let foo_bar = 1;\n");
        assert_eq!(word_right(&r, 0), 3);
        assert_eq!(word_right(&r, 3), 11);
        assert_eq!(word_left(&r, 11), 4);
        assert_eq!(run_at(&r, 6), (4, 11));
        assert_eq!(run_at(&r, 11), (4, 11), "al final de la palabra");
        let mut b = buf("    x", &[5]);
        b.home(0, false);
        assert_eq!(b.primary(0).head, 4);
        b.home(0, false);
        assert_eq!(b.primary(0).head, 0);
    }

    #[test]
    fn other_view_cursor_follows_edits() {
        let mut b = buf("hola mundo", &[0]);
        b.views[1].sels = vec![Sel::caret(5)];
        b.type_text(0, "¡");
        assert_eq!(b.views[1].sels[0].head, 6);
    }

    #[test]
    fn folds_by_braces_and_indent() {
        let text = "fn a() {\n    x;\n    y;\n}\ndef f():\n    pass\n\n    pass\nz\n";
        let r = Rope::from_str(text);
        assert_eq!(fold_end(&r, 0), Some(2));
        assert_eq!(fold_end(&r, 4), Some(7));
        assert_eq!(fold_end(&r, 1), None);
        assert!(can_fold(&r, 0) && can_fold(&r, 4) && !can_fold(&r, 1));
        let mut b = buf(text, &[11]);
        b.toggle_fold(0, 0);
        assert_eq!(b.hidden(0), [(1, 2)]);
        assert_eq!(b.primary(0).head, 8, "el cursor oculto sube a la línea plegada");
        b.vertical(0, false, 1);
        assert_eq!(b.rope.char_to_line(b.primary(0).head), 3, "baja saltando lo plegado");
        // Escribir encima del pliegue lo mueve con su línea.
        b.set_sels(0, vec![Sel::caret(0)]);
        b.type_text(0, "\n");
        assert_eq!(b.hidden(0), [(2, 3)]);
        b.set_sels(0, vec![Sel::caret(16)]);
        b.unfold_cursors(0);
        assert!(b.hidden(0).is_empty());
    }

    #[test]
    fn vertical_by_rows() {
        // Filas de 4: «abcdefghij» ocupa 3 (abcd, efgh, ij); «xy», una.
        let mut b = buf("abcdefghij\nxy\n", &[1]);
        b.vertical_rows(0, false, 1, 4, WIDE);
        assert_eq!(b.primary(0).head, 5, "baja a la segunda fila de la misma línea");
        b.vertical_rows(0, false, 1, 4, WIDE);
        assert_eq!(b.primary(0).head, 9);
        b.vertical_rows(0, false, 1, 4, WIDE);
        assert_eq!(b.primary(0).head, 12, "a la línea siguiente, con la columna recortada");
        b.vertical_rows(0, false, -1, 4, WIDE);
        assert_eq!(b.primary(0).head, 9, "sube a la última fila de la línea larga, recuerda la columna 1");
        b.vertical_rows(0, false, -2, 4, WIDE);
        assert_eq!(b.primary(0).head, 1);
        b.vertical_rows(0, false, -1, 4, WIDE);
        assert_eq!(b.primary(0).head, 0, "arriba del todo, al principio");
        b.set_sels(0, vec![Sel::caret(3)]);
        b.vertical_rows(0, false, 1, 4, WIDE);
        assert_eq!(b.primary(0).head, 7);
    }

    #[test]
    fn lsp_positions_and_brackets() {
        let r = Rope::from_str("a😀b\nñx");
        assert_eq!(lsp_pos(&r, 2), (0, 3), "el emoji ocupa 2 unidades UTF-16");
        assert_eq!(from_lsp(&r, (0, 3)), 2);
        assert_eq!(from_lsp(&r, (1, 99)), 6);
        assert_eq!(from_lsp(&r, (9, 0)), 6);
        let r = Rope::from_str("f(a[1], {b})");
        assert_eq!(bracket_pair(&r, 2), Some((1, 11)));
        assert_eq!(bracket_pair(&r, 12), Some((1, 11)));
        assert_eq!(bracket_pair(&r, 4), Some((3, 5)));
        assert_eq!(bracket_pair(&Rope::from_str("(()"), 1), None);
    }

    #[test]
    fn replace_keeps_cursors_around() {
        let mut b = buf("a b c", &[4]);
        b.replace(0, vec![(2, 3, "BBB".into()), (0, 1, "".into())]);
        assert_eq!(b.rope.to_string(), " BBB c");
        assert_eq!(b.primary(0).head, 5);
        b.undo(0);
        assert_eq!(b.rope.to_string(), "a b c");
        let mut b = buf("uno\ndos\ntres", &[1, 10]);
        b.set_text(0, "uno\nDOS!\ntres");
        assert_eq!(heads(&b), [1, 11], "los cursores fuera del cambio se quedan en su sitio");
        b.set_text(0, "uno\nDOS!\ntres");
        assert_eq!(b.version, 1, "sin cambios no hay paso de deshacer");
    }
}
