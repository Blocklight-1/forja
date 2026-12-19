//! Búsqueda dentro del archivo, en índices de carácter como los cursores del editor.

use regex::Regex;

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_matches_in_chars() {
        let re = regex::Regex::new("ñu").unwrap();
        assert_eq!(matches("ñu, año ñu", &re), [(0, 2), (8, 10)]);
        assert!(matches("abc", &regex::Regex::new("x*").unwrap()).is_empty());
    }
}
