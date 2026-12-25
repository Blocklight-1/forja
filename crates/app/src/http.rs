//! Peticiones `.http`: cada una separada con `###`; «▶ Enviar» encima de cada una y la respuesta en un panel a la
//! derecha. Se envían en otro hilo; cerrar el panel suelta la respuesta.
// shortcut: sin variables (`@nombre = valor`) ni entornos; si se piden, sustituir `{{nombre}}` antes de enviar.

use super::*;

/// Del cuerpo de la respuesta se enseña como mucho esto.
const MAX_BODY: usize = 2 << 20;

pub(crate) fn is_http(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("http") || e.eq_ignore_ascii_case("rest"))
}

/// ¿Lleva «▶ Enviar» esta línea? Los `###` (encima de su petición) y la primera línea del archivo.
pub(crate) fn is_lens(text: &str, line: usize) -> bool {
    text.starts_with("###") || line == 0 && !text.starts_with("###")
}

#[derive(Debug, PartialEq)]
pub(crate) struct Request {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

/// La petición que empieza en la línea `at` (un `###` o la primera línea): línea de petición («GET url» o solo la
/// url), cabeceras hasta la primera línea en blanco y el cuerpo. Las líneas con `#` o `//` son comentarios.
pub(crate) fn request_at(text: &str, at: usize) -> Option<Request> {
    let mut lines = text.lines().skip(at).enumerate().take_while(|(i, l)| *i == 0 || !l.starts_with("###")).map(|(_, l)| l.trim_end());
    let comment = |l: &str| l.starts_with('#') || l.starts_with("//") || l.starts_with('@');
    let first = lines.find(|l| !l.trim().is_empty() && !comment(l.trim()))?;
    let mut parts = first.split_whitespace();
    let a = parts.next()?;
    let (method, url) = if a.chars().all(|c| c.is_ascii_uppercase()) { (a.to_owned(), parts.next()?.to_owned()) } else { ("GET".to_owned(), a.to_owned()) };
    let mut headers = Vec::new();
    for l in lines.by_ref() {
        if l.trim().is_empty() {
            break;
        }
        if comment(l.trim()) {
            continue;
        }
        if let Some((k, v)) = l.split_once(':') {
            headers.push((k.trim().to_owned(), v.trim().to_owned()));
        }
    }
    let body = lines.filter(|l| !comment(l.trim())).collect::<Vec<_>>().join("\n").trim().to_owned();
    Some(Request { method, url, headers, body })
}

pub(crate) struct Response {
    pub status: u16,
    pub reason: String,
    pub ms: u128,
    pub headers: Vec<(String, String)>,
    pub body: String,
    /// El cuerpo se cortó en `MAX_BODY`.
    pub cut: bool,
}

pub(crate) fn send(r: &Request) -> Result<Response, String> {
    let client = reqwest::blocking::Client::builder().timeout(std::time::Duration::from_secs(30)).user_agent("forja").build().map_err(|e| e.to_string())?;
    let method = reqwest::Method::from_bytes(r.method.as_bytes()).map_err(|_| format!("método no válido: {}", r.method))?;
    let mut req = client.request(method, &r.url);
    for (k, v) in &r.headers {
        req = req.header(k, v);
    }
    if !r.body.is_empty() {
        req = req.body(r.body.clone());
    }
    let t = std::time::Instant::now();
    let res = req.send().map_err(|e| e.to_string())?;
    let status = res.status();
    let headers: Vec<(String, String)> = res.headers().iter().map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("?").to_owned())).collect();
    let bytes = res.bytes().map_err(|e| e.to_string())?;
    let ms = t.elapsed().as_millis();
    let cut = bytes.len() > MAX_BODY;
    let mut body = String::from_utf8_lossy(&bytes[..bytes.len().min(MAX_BODY)]).into_owned();
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&body) {
        body = serde_json::to_string_pretty(&v).unwrap_or(body);
    }
    Ok(Response { status: status.as_u16(), reason: status.canonical_reason().unwrap_or("").to_owned(), ms, headers, body, cut })
}

/// Panel de la respuesta: qué se pidió, el trabajo mientras va y, al acabar, la respuesta con su cuerpo coloreado
/// con el mismo tema que el editor.
pub(crate) struct HttpPanel {
    pub title: String,
    pub job: Option<job::Job<Result<Response, String>>>,
    pub result: Option<Result<Response, String>>,
    /// El cuerpo como texto del editor, para colorearlo como un archivo (.json, .html…).
    body: Option<(forja_core::Rope, forja_syntax::Colors, PathBuf)>,
}

impl HttpPanel {
    pub fn start(r: Request, wake: forja_agent::Wake) -> HttpPanel {
        let title = format!("{} {}", r.method, r.url);
        HttpPanel { title, job: Some(job::Job::spawn("Enviando la petición", wake, move |_| send(&r))), result: None, body: None }
    }

    /// `true` si se cierra.
    pub fn ui(&mut self, ui: &mut egui::Ui, hl: &forja_syntax::Highlighter, theme: &str) -> bool {
        let mut close = false;
        parts::header(ui, ph::PAPER_PLANE_TILT, "Respuesta", |ui| close = parts::icon_button(ui, ph::X, "Cerrar").clicked());
        ui.add(egui::Label::new(egui::RichText::new(&self.title).weak()).truncate());
        if let Some(j) = &self.job {
            if j.ui(ui) {
                j.cancel();
            }
            if let Some(r) = j.take() {
                if let Ok(res) = &r {
                    let json = res.headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("content-type") && v.contains("json"));
                    let html = res.headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("content-type") && v.contains("html"));
                    let name = if json { "respuesta.json" } else if html { "respuesta.html" } else { "respuesta.txt" };
                    self.body = Some((forja_core::Rope::from_str(&res.body), Default::default(), PathBuf::from(name)));
                }
                (self.result, self.job) = (Some(r), None);
            }
        }
        match &self.result {
            None => {}
            Some(Err(e)) => {
                ui.colored_label(ui.visuals().error_fg_color, format!("No se pudo enviar: {e}"));
            }
            Some(Ok(res)) => {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let color = match res.status {
                        200..=299 => egui::Color32::from_rgb(80, 160, 90),
                        300..=399 => ui.visuals().warn_fg_color,
                        _ => ui.visuals().error_fg_color,
                    };
                    let (dot, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                    ui.painter().circle_filled(dot.center(), 4.5, color);
                    ui.strong(format!("{} {}", res.status, res.reason));
                    ui.weak(format!("{} ms", res.ms));
                });
                egui::CollapsingHeader::new(format!("Cabeceras ({})", res.headers.len())).id_salt("http-cab").show(ui, |ui| {
                    for (k, v) in &res.headers {
                        ui.horizontal_wrapped(|ui| {
                            ui.strong(format!("{k}:"));
                            ui.label(v);
                        });
                    }
                });
                if res.cut {
                    ui.weak(format!("El cuerpo ocupa más de {} MB: solo se ve el principio.", MAX_BODY >> 20));
                }
                ui.separator();
                if let Some((rope, colors, path)) = &mut self.body {
                    body_view(ui, rope, colors, path, hl, theme);
                }
            }
        }
        close
    }
}

/// El cuerpo, línea a línea y solo lo que se ve, con los colores del tema de código; se puede seleccionar y copiar.
fn body_view(ui: &mut egui::Ui, rope: &forja_core::Rope, colors: &mut forja_syntax::Colors, path: &Path, hl: &forja_syntax::Highlighter, theme: &str) {
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let row = ui.text_style_height(&egui::TextStyle::Monospace);
    let fg = hl.foreground(theme);
    let lines = rope.len_lines();
    egui::ScrollArea::both().id_salt("http-cuerpo").auto_shrink(false).show_rows(ui, row, lines, |ui, range| {
        ui.spacing_mut().item_spacing.y = 0.0;
        if !hl.prepare(colors, rope, path, theme, range.start, range.end) {
            ui.ctx().request_repaint();
        }
        for l in range {
            let text = rope.line(l).to_string().trim_end_matches(['\n', '\r']).to_owned();
            let mut job = egui::text::LayoutJob::default();
            let mut at = 0;
            for s in colors.line(l).unwrap_or_default() {
                let end = text.char_indices().nth(at + s.len as usize).map_or(text.len(), |(i, _)| i);
                let start = text.char_indices().nth(at).map_or(text.len(), |(i, _)| i);
                job.append(&text[start..end], 0.0, egui::TextFormat::simple(font.clone(), s.color));
                at += s.len as usize;
            }
            let start = text.char_indices().nth(at).map_or(text.len(), |(i, _)| i);
            job.append(&text[start..], 0.0, egui::TextFormat::simple(font.clone(), fg));
            ui.add(egui::Label::new(job).wrap_mode(egui::TextWrapMode::Extend).selectable(true));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests() {
        let text = "# lista\nGET https://x.dev/a\nAccept: application/json\n\n###\nPOST https://x.dev/b HTTP/1.1\nContent-Type: application/json\n\n{\"n\": 1}\n\n### solo la url\nhttps://x.dev/c\n";
        assert_eq!(request_at(text, 0), Some(Request { method: "GET".into(), url: "https://x.dev/a".into(), headers: vec![("Accept".into(), "application/json".into())], body: String::new() }));
        let post = request_at(text, 4).unwrap();
        assert_eq!((post.method.as_str(), post.body.as_str()), ("POST", "{\"n\": 1}"));
        assert_eq!(post.headers.len(), 1);
        assert_eq!(request_at(text, 10).unwrap().url, "https://x.dev/c");
        assert!(is_lens("### x", 4) && is_lens("# lista", 0) && !is_lens("GET a", 1));
    }
}
