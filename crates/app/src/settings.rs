//! Ajustes y página de modelos.

use super::*;

impl App {
    pub(crate) fn models_page(&mut self, ui: &mut egui::Ui, m: &mut ModelsPage) {
        let s = &mut self.settings;
        let mut save = false;
        // Resultados de las cargas de modelos que han terminado.
        m.loading.retain(|(name, slot)| {
            let Some(res) = slot.lock().unwrap().take() else { return true };
            match res {
                Ok(models) => {
                    m.notes.insert(name.clone(), format!("{} modelos cargados", models.len()));
                    self.toasts.add(format!("{name}: {} modelos cargados", models.len()));
                    if let Some(p) = s.providers.iter_mut().find(|p| &p.name == name) {
                        p.context = models.iter().filter_map(|(m, c)| Some((m.clone(), (*c)?))).collect();
                        p.models = models.into_iter().map(|(m, _)| m).collect();
                        save = true;
                    }
                }
                Err(e) => {
                    m.notes.insert(name.clone(), format!("No se pudieron cargar los modelos: {e}"));
                }
            }
            false
        });
        let wake = self.lsp.wake.clone();
        let load = |m: &mut ModelsPage, p: &forja_config::Provider| {
            let slot: Slot<_> = Arc::new(Mutex::new(None));
            let (sl, prov, wake) = (slot.clone(), p.clone(), wake.clone());
            std::thread::spawn(move || {
                *sl.lock().unwrap() = Some(forja_agent::list_models(&prov, forja_agent::key::load(&prov.name)));
                wake();
            });
            m.notes.insert(p.name.clone(), "Cargando modelos…".into());
            m.loading.push((p.name.clone(), slot));
        };

        ui.heading("Modelos y API keys");
        ui.weak("Usa el proveedor y el modelo que quieras: ninguno viene elegido de serie. Las claves se guardan en el Administrador de credenciales de Windows y solo salen de este equipo hacia su proveedor.");
        ui.add_space(8.0);
        ui.columns(2, |c| {
            let ui = &mut c[0];
            ui.strong("Tus proveedores");
            if s.providers.is_empty() {
                ui.weak("Todavía no hay ninguno: añádelo a la derecha.");
            }
            let mut remove = None;
            for (i, p) in s.providers.iter().enumerate() {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.strong(&p.name);
                        let prefix = forja_config::PRESETS.iter().find(|x| x.2 == p.base_url && !x.4.is_empty()).map(|x| x.4);
                        let key = match (forja_agent::key::load(&p.name), prefix) {
                            (None, _) => "sin clave",
                            (Some(k), Some(pre)) if !k.starts_with(pre) => "la clave guardada no parece de este proveedor",
                            _ => "clave guardada",
                        };
                        ui.weak(format!("· {} modelos · {key}", p.models.len()));
                    });
                    if !p.base_url.is_empty() {
                        ui.weak(&p.base_url);
                    }
                    if let Some(n) = m.notes.get(&p.name) {
                        ui.label(n);
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Cargar modelos").clicked() {
                            load(m, p);
                        }
                        if ui.button("Quitar").on_hover_text("Borra también su clave").clicked() {
                            remove = Some(i);
                        }
                    });
                });
            }
            if let Some(i) = remove {
                let p = s.providers.remove(i);
                forja_agent::key::delete(&p.name);
                if s.default_model.as_deref().is_some_and(|d| d.starts_with(&format!("{}/", p.name))) {
                    s.default_model = None;
                }
                save = true;
            }
            ui.add_space(8.0);
            ui.strong("Modelo por defecto del chat");
            let shown = s.default_model.clone().unwrap_or_else(|| "Ninguno: preguntar al abrir el chat".into());
            egui::ComboBox::from_id_salt("defecto").width(300.0).selected_text(shown).show_ui(ui, |ui| {
                save |= ui.selectable_value(&mut s.default_model, None, "Ninguno: preguntar al abrir el chat").changed();
                for p in &s.providers {
                    for model in &p.models {
                        let v = format!("{}/{model}", p.name);
                        save |= ui.selectable_value(&mut s.default_model, Some(v.clone()), v).changed();
                    }
                }
            });

            let ui = &mut c[1];
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.strong("Añadir proveedor");
                let presets = forja_config::PRESETS;
                let before = m.preset;
                egui::ComboBox::from_id_salt("tipo").width(260.0).selected_text(presets[m.preset].0).show_index(ui, &mut m.preset, presets.len(), |i| presets[i].0);
                let (pname, kind, url, needs_key, prefix) = presets[m.preset];
                if before != m.preset || m.name.is_empty() && m.url.is_empty() {
                    m.name = pname.to_owned();
                    m.url = url.to_owned();
                }
                ui.label("Nombre");
                ui.text_edit_singleline(&mut m.name);
                if kind == forja_config::Kind::OpenAi {
                    ui.label("URL base");
                    ui.text_edit_singleline(&mut m.url);
                }
                ui.label(if needs_key { "API key" } else { "API key (no hace falta)" });
                ui.add(egui::TextEdit::singleline(&mut m.key).password(true));
                let typed = m.key.trim();
                if !prefix.is_empty() && !typed.is_empty() && !typed.starts_with(prefix) {
                    ui.colored_label(ui.visuals().warn_fg_color, format!("{} Las claves de {pname} suelen empezar por «{prefix}». ¿Seguro que es la clave?", ph::WARNING));
                }
                ui.weak("Al guardar, Forja pide la lista de modelos al proveedor. Con el nombre de uno que ya tengas, cambias su clave.");
                let name = m.name.trim().to_owned();
                let ok = !name.is_empty() && !name.contains('/') && (kind == forja_config::Kind::Anthropic || m.url.starts_with("http"));
                if ui.add_enabled(ok, egui::Button::new("Guardar y cargar modelos")).clicked() {
                    let key = std::mem::take(&mut m.key);
                    if !key.trim().is_empty() && !forja_agent::key::save(&name, key.trim()) {
                        self.toasts.error("No se pudo guardar la clave en el Administrador de credenciales de Windows.");
                    } else {
                        let url = if kind == forja_config::Kind::Anthropic { String::new() } else { m.url.trim().trim_end_matches('/').to_owned() };
                        let p = forja_config::Provider { name: name.clone(), kind, base_url: url, models: Vec::new(), context: Default::default() };
                        match s.providers.iter_mut().find(|q| q.name == name) {
                            Some(q) => (q.kind, q.base_url) = (p.kind, p.base_url.clone()),
                            None => s.providers.push(p.clone()),
                        }
                        load(m, &p);
                        save = true;
                    }
                }
            });
        });
        if save {
            if let Err(e) = self.settings.save() {
                self.toasts.error(&format!("No se pudieron guardar los ajustes: {e}"));
            }
        }
    }

    /// Ajustes en el centro de la ventana, en lugar del editor.
    pub(crate) fn settings_ui(&mut self, ui: &mut egui::Ui) {
        let mut page = self.page.take().unwrap_or_else(|| Page::Look(look::Page::new(&self.settings, ui.visuals().dark_mode, self.hl.extra_names())));
        // Partida en varias filas si la ventana es estrecha: si no, lo último (buscar, Cerrar) se queda fuera.
        ui.horizontal_wrapped(|ui| {
            ui.heading("Ajustes");
            ui.add_space(16.0);
            if ui.selectable_label(matches!(page, Page::General), "General").clicked() {
                page = Page::General;
            }
            if ui.selectable_label(matches!(page, Page::Extensions), "Extensiones").clicked() {
                page = Page::Extensions;
            }
            if ui.selectable_label(matches!(page, Page::Look(_)), "Apariencia").clicked() && !matches!(page, Page::Look(_)) {
                page = Page::Look(look::Page::new(&self.settings, ui.visuals().dark_mode, self.hl.extra_names()));
            }
            if ui.selectable_label(matches!(page, Page::Models(_)), "Modelos y API keys").clicked() && !matches!(page, Page::Models(_)) {
                page = Page::Models(ModelsPage::default());
            }
            if ui.selectable_label(matches!(page, Page::Keys), "Atajos").clicked() {
                page = Page::Keys;
            }
            if ui.selectable_label(matches!(page, Page::About), "Acerca de y licencias").clicked() {
                page = Page::About;
            }
            ui.add(egui::TextEdit::singleline(&mut self.settings_query).hint_text(format!("{} Buscar en Ajustes", ph::MAGNIFYING_GLASS)).desired_width(180.0));
            if ui.button("Cerrar").clicked() {
                // Las fuentes de la vista previa dejan de hacer falta.
                look::set_fonts(ui.ctx(), &self.settings.look, &self.settings.look);
                self.settings_open = false;
            }
        });
        ui.separator();
        // Buscador: lo que coincide, con su página; un clic lleva a ella.
        let q = self.settings_query.trim().to_lowercase();
        if !q.is_empty() {
            let mut go = None;
            let found: Vec<_> = SEARCH.iter().filter(|(_, what)| what.to_lowercase().contains(&q)).collect();
            if found.is_empty() {
                ui.weak("Nada coincide en Ajustes.");
            }
            for (where_, what) in found {
                if ui.add(egui::Button::selectable(false, format!("{where_}  ›  {what}"))).clicked() {
                    go = Some(*where_);
                }
            }
            if let Some(w) = go {
                self.settings_query.clear();
                page = match w {
                    "General" => Page::General,
                    "Extensiones" => Page::Extensions,
                    "Modelos y API keys" => Page::Models(ModelsPage::default()),
                    "Atajos" => Page::Keys,
                    "Acerca de" => Page::About,
                    _ => Page::Look(look::Page::new(&self.settings, ui.visuals().dark_mode, self.hl.extra_names())),
                };
            }
            if self.settings_open {
                self.page = Some(page);
            }
            return;
        }
        match &mut page {
            Page::General => {
                ui.strong("Editor");
                let mut changed = false;
                changed |= ui.checkbox(&mut self.settings.autosave, "Guardar automáticamente (un segundo después de dejar de escribir)").changed();
                changed |= ui.checkbox(&mut self.settings.wrap, "Ajuste de línea: las líneas largas siguen debajo (Alt+Z)").changed();
                if ui.checkbox(&mut self.settings.blame, "Autor de cada línea (git blame) al final de la línea del cursor").changed() {
                    for d in &mut self.docs {
                        d.blame = None;
                    }
                    changed = true;
                }
                ui.add_space(8.0);
                ui.strong("Sistema");
                ui.horizontal(|ui| {
                    if ui.button(format!("{} Añadir Forja a «Abrir con»", ph::ARROW_SQUARE_OUT)).on_hover_text("Así sale en el menú «Abrir con» del Explorador para texto, código, imágenes y PDF. No hace falta ser administrador").clicked() {
                        match crate::open_with::register() {
                            Ok(m) => self.toasts.add(m),
                            Err(e) => self.toasts.error(format!("No se pudo: {e}")),
                        }
                    }
                });
                if crate::open_with::from_build_dir() {
                    ui.colored_label(ui.visuals().warn_fg_color, "Este Forja corre desde la carpeta de compilación (target): cada vez que se compila se reescribe y, mientras tanto, «Abrir con» falla. Mejor cópialo a una carpeta fija y añádelo desde ahí.");
                }
                ui.add_space(8.0);
                ui.strong("Visor hexadecimal");
                let mut keep = !self.settings.hex_no_backup;
                if ui.checkbox(&mut keep, "Antes de guardar el primer cambio de un binario, copiar el original en la carpeta de copias").changed() {
                    if keep {
                        self.settings.hex_no_backup = false;
                        changed = true;
                    } else {
                        (self.modal, self.modal_mute) = (Some(Modal::NoHexBackup), false);
                    }
                }
                ui.add_space(8.0);
                ui.strong("Pendientes");
                ui.horizontal(|ui| {
                    ui.label(format!("Además de {}:", crate::search_panel::TODO_WORDS.join(", ")));
                    let mut words = self.settings.todo_words.join(", ");
                    let r = ui.add(egui::TextEdit::singleline(&mut words).hint_text("NOTA, REVISAR").desired_width(180.0));
                    if r.changed() {
                        self.settings.todo_words = words.split(',').map(|w| w.trim().to_owned()).filter(|w| !w.is_empty()).collect();
                        self.todos = None;
                    }
                    changed |= r.lost_focus();
                });
                ui.add_space(8.0);
                ui.strong("Al abrir Forja sin nada");
                changed |= ui.radio_value(&mut self.settings.open_last, false, "La bienvenida").changed();
                changed |= ui.radio_value(&mut self.settings.open_last, true, "La última carpeta, con sus pestañas").changed();
                ui.add_space(8.0);
                ui.strong("Versiones");
                if UPDATES_REPO.is_empty() {
                    ui.add_enabled(false, egui::Checkbox::new(&mut self.settings.check_updates, "Avisar en la campana si hay una versión nueva"))
                        .on_disabled_hover_text("Forja aún no publica versiones en ningún sitio");
                } else {
                    changed |= ui.checkbox(&mut self.settings.check_updates, "Avisar en la campana si hay una versión nueva (lo mira al abrir Forja)").changed();
                }
                if changed {
                    if let Err(e) = self.settings.save() {
                        self.toasts.error(format!("No se pudieron guardar los ajustes: {e}"));
                    }
                }
                ui.add_space(8.0);
                ui.strong("Avisos");
                let names = [("editar-hex", "Aviso antes de editar un archivo en hexadecimal")];
                let mut unmute = None;
                for (key, name) in names {
                    ui.horizontal(|ui| {
                        if self.muted(key) {
                            ui.label(format!("{name}: no se muestra"));
                            if ui.button("Volver a mostrarlo").clicked() {
                                unmute = Some(key);
                            }
                        } else {
                            ui.weak(format!("{name}: se muestra"));
                        }
                    });
                }
                if let Some(k) = unmute {
                    self.settings.muted.retain(|m| m != k);
                    if let Err(e) = self.settings.save() {
                        self.toasts.error(&format!("No se pudieron guardar los ajustes: {e}"));
                    }
                }
            }
            Page::Extensions => self.extensions_page(ui),
            Page::Look(p) => {
                if look::page(ui, p, &mut self.settings) {
                    look::apply(ui.ctx(), &self.settings);
                    self.toasts.add(format!("Apariencia aplicada: {}", self.settings.look.name));
                    self.side_open = self.settings.look.explorer != Side::Hidden;
                    if let Err(e) = self.settings.save() {
                        self.toasts.error(&format!("No se pudieron guardar los ajustes: {e}"));
                    }
                }
            }
            Page::Models(m) => self.models_page(ui, m),
            Page::Keys => self.keys_page(ui),
            Page::About => {
                ui.heading(format!("Forja {}", env!("CARGO_PKG_VERSION")));
                ui.label("Editor de código en Rust. Icono y diseño propios.");
                ui.horizontal(|ui| {
                    ui.label("¿Un fallo? Escribe a");
                    ui.hyperlink_to(BUGS_EMAIL, format!("mailto:{BUGS_EMAIL}?subject=Fallo%20en%20Forja%20{}", env!("CARGO_PKG_VERSION")));
                });
                let data = forja_config::dir();
                if forja_config::portable(std::env::current_exe().ok().as_deref()).is_some() {
                    ui.label(format!("Modo portátil: ajustes, conversaciones y extensiones en {}", data.display()));
                } else {
                    ui.weak(format!("Datos de Forja en {}", data.display()));
                }
                ui.weak("Incluye software, fuentes (Archivo, Martian Mono, las de egui) e iconos (Phosphor, Seti) de terceros, todos con licencias libres que permiten usarlos y redistribuirlos citando a sus autores. Estos son sus avisos:");
                ui.add_space(6.0);
                let total = LICENSES.lines().count();
                let row = ui.text_style_height(&egui::TextStyle::Monospace);
                // Dentro del desplazamiento de Ajustes: sin un alto máximo dibujaría las miles de líneas.
                let max = ui.ctx().content_rect().height() - 260.0;
                egui::ScrollArea::both().id_salt("licencias").auto_shrink(false).max_height(max.max(200.0)).show_rows(ui, row, total, |ui, rows| {
                    for line in LICENSES.lines().skip(rows.start).take(rows.len()) {
                        ui.add(egui::Label::new(egui::RichText::new(line).monospace()).wrap_mode(egui::TextWrapMode::Extend));
                    }
                });
            }
        }
        if self.settings_open {
            self.page = Some(page);
        }
    }

    /// Ajustes › Atajos: cada orden con su atajo; un clic en él apunta el siguiente que se pulse.
    fn keys_page(&mut self, ui: &mut egui::Ui) {
        ui.weak("Pulsa un atajo para cambiarlo y luego la combinación nueva (Esc cancela, Retroceso lo quita). Los del editor solo valen con el editor enfocado.");
        ui.add_space(6.0);
        // Apuntando: la primera tecla con su combinación, sin contar los modificadores solos.
        if let Some(id) = self.capturing.clone() {
            let got = ui.input_mut(|i| {
                let e = i.events.iter().find_map(|e| match e {
                    egui::Event::Key { key, pressed: true, modifiers, .. } => Some((*key, *modifiers)),
                    _ => None,
                });
                i.events.clear();
                e
            });
            match got {
                Some((egui::Key::Escape, _)) => self.capturing = None,
                Some((egui::Key::Backspace, m)) if m.is_none() => {
                    self.settings.keys.insert(id, String::new());
                    self.capturing = None;
                }
                Some((k, m)) if keys::KEYS.contains(&k) => {
                    let combo = keys::format(egui::KeyboardShortcut::new(m, k));
                    // Si ya lo usaba otra orden, se lo quita y avisa.
                    if let Some((other, name, _)) = keys::all().find(|(o, ..)| *o != id && self.key_of(o) == combo) {
                        self.settings.keys.insert(other.to_string(), String::new());
                        self.toasts.add(format!("{combo} era de «{name}»: ahora esa orden no tiene atajo"));
                    }
                    self.settings.keys.insert(id, combo);
                    self.capturing = None;
                }
                _ => {}
            }
            if self.capturing.is_none() {
                keys::refresh_labels(&self.settings.keys);
                if let Err(e) = self.settings.save() {
                    self.toasts.error(format!("No se pudieron guardar los ajustes: {e}"));
                }
            }
        }
        let mut reset = None;
        egui::Grid::new("atajos").num_columns(3).striped(true).spacing([16.0, 4.0]).show(ui, |ui| {
            for (id, name, default) in keys::all() {
                if *id == keys::EDITOR[0].0 {
                    ui.strong("Editor");
                    ui.end_row();
                }
                ui.label(*name);
                let now = self.key_of(id);
                let text = if self.capturing.as_deref() == Some(id) { "Pulsa el atajo…".to_owned() } else if now.is_empty() { "(sin atajo)".to_owned() } else { now.clone() };
                if ui.add(egui::Button::new(egui::RichText::new(text).monospace())).on_hover_text("Cambiar").clicked() {
                    self.capturing = Some(id.to_string());
                }
                if now != *default {
                    if ui.small_button(format!("De serie: {default}")).clicked() {
                        reset = Some(*id);
                    }
                } else {
                    ui.label("");
                }
                ui.end_row();
            }
        });
        if let Some(id) = reset {
            self.settings.keys.remove(id);
            keys::refresh_labels(&self.settings.keys);
            if let Err(e) = self.settings.save() {
                self.toasts.error(format!("No se pudieron guardar los ajustes: {e}"));
            }
        }
    }
}

/// Lo que encuentra el buscador de Ajustes: (página, qué).
const SEARCH: &[(&str, &str)] = &[
    ("General", "Guardar automáticamente"),
    ("General", "Ajuste de línea (líneas largas)"),
    ("General", "Autor de cada línea (git blame)"),
    ("General", "Avisar si hay una versión nueva"),
    ("General", "Avisos de archivos binarios"),
    ("Extensiones", "Instalar, activar y quitar extensiones"),
    ("Extensiones", "Permisos de las extensiones (disco, red, procesos)"),
    ("Apariencia", "Diseño (los de serie y los guardados)"),
    ("Apariencia", "Modo claro u oscuro"),
    ("Apariencia", "Colores del código (tema)"),
    ("Apariencia", "Editar los colores del modo"),
    ("Apariencia", "Interfaz: letra y tamaño"),
    ("Apariencia", "Editor: letra, tamaño y alto de línea"),
    ("Apariencia", "Números de línea"),
    ("Apariencia", "Densidad"),
    ("Apariencia", "Esquinas y bordes"),
    ("Apariencia", "Paneles como tarjetas"),
    ("Apariencia", "Barra lateral y barra de iconos vertical"),
    ("Apariencia", "Barra de estado"),
    ("Apariencia", "Posición del chat"),
    ("Apariencia", "Animaciones"),
    ("Modelos y API keys", "Proveedores de IA (Anthropic, OpenAI, Gemini, Mistral, Ollama…)"),
    ("Modelos y API keys", "API key"),
    ("Modelos y API keys", "Modelo por defecto del chat"),
    ("Atajos", "Atajos de teclado: cambiar, quitar, de serie"),
    ("Acerca de", "Versión de Forja"),
    ("Acerca de", "Licencias de terceros"),
];

/// Repositorio de GitHub («usuario/nombre») donde se publican las versiones; vacío mientras no lo haya.
/// A dónde se mandan los fallos.
pub(crate) const BUGS_EMAIL: &str = "pepelacor847@gmail.com";

pub(crate) const UPDATES_REPO: &str = "Blocklight-1/forja";

/// `true` si la versión `latest` («v0.2.0» o «0.2.0») es más nueva que `current`.
pub(crate) fn newer(latest: &str, current: &str) -> bool {
    let nums = |v: &str| v.trim_start_matches('v').split('.').map(|n| n.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    nums(latest) > nums(current)
}

/// Última versión publicada (etiqueta de la última release de GitHub), si es más nueva que esta. En otro hilo.
pub(crate) fn check_update() -> Option<String> {
    let url = format!("https://api.github.com/repos/{UPDATES_REPO}/releases/latest");
    let client = reqwest::blocking::Client::builder().timeout(std::time::Duration::from_secs(15)).user_agent("forja").build().ok()?;
    let body = client.get(url).send().ok()?.error_for_status().ok()?.text().ok()?;
    let v: serde_json::Value = serde_json::from_str(&body).ok()?;
    let tag = v["tag_name"].as_str()?.to_owned();
    newer(&tag, env!("CARGO_PKG_VERSION")).then_some(tag)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        assert!(newer("v0.2.0", "0.1.0") && newer("0.1.10", "0.1.9") && !newer("0.1.0", "0.1.0") && !newer("v0.0.9", "0.1.0"));
    }
}
