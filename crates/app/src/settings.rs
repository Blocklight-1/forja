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
        ui.horizontal(|ui| {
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
            if ui.selectable_label(matches!(page, Page::About), "Acerca de y licencias").clicked() {
                page = Page::About;
            }
            if ui.button("Cerrar").clicked() {
                // Las fuentes de la vista previa dejan de hacer falta.
                look::set_fonts(ui.ctx(), &self.settings.look, &self.settings.look);
                self.settings_open = false;
            }
        });
        ui.separator();
        match &mut page {
            Page::General => {
                ui.strong("Avisos");
                let names = [("binario", "Aviso al abrir un archivo binario"), ("editar-binario", "Aviso antes de editar un archivo binario")];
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
            Page::About => {
                ui.heading(format!("Forja {}", env!("CARGO_PKG_VERSION")));
                ui.label("Editor de código en Rust. Icono y diseño propios.");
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
}
