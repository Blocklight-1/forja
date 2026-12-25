//! Paleta de comandos: la lista de órdenes y ejecutarlas.

use super::*;

impl App {
    pub(crate) fn exec(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::OpenFolder => self.open_folder_dialog(),
            Cmd::OpenFile => self.open_file_dialog(),
            Cmd::Save => self.save_active(),
            Cmd::Close => {
                if !self.docs.is_empty() {
                    self.close(self.active)
                }
            }
            Cmd::Complete => self.request(Req::Completion),
            Cmd::Definition => self.request(Req::Definition),
            Cmd::Format => self.request(Req::Format),
            Cmd::Chat => self.chat.open = !self.chat.open,
            Cmd::Terminal => {
                self.term_open = !self.term_open;
                if self.term_open && self.procs.is_empty() {
                    self.new_terminal()
                }
            }
            Cmd::NewTerminal => self.new_terminal(),
            Cmd::Sidebar => self.side_open = !self.side_open,
            Cmd::Show(tab) => {
                // Pulsar otra vez el atajo de la pestaña abierta cierra la barra.
                self.side_open = !(self.side_open && self.side == tab);
                self.side = tab;
                if tab == Tab::Git && self.side_open {
                    self.git_refresh();
                }
                self.search.focus = tab == Tab::Search;
            }
            Cmd::GoToFile => {
                if let Some(r) = self.project_dir() {
                    self.files_job = Some(job::Job::spawn("Buscando archivos", self.lsp.wake.clone(), move |_| search::files(&r)));
                }
                self.palette = Some(Palette::new(Mode::Files, String::new()));
            }
            // La página de Apariencia se crea al dibujarse, con el modo (claro u oscuro) que se esté viendo.
            Cmd::Look => (self.settings_open, self.page) = (true, None),
            Cmd::Models => (self.settings_open, self.page) = (true, Some(Page::Models(ModelsPage::default()))),
            Cmd::Pull => {
                self.run("git pull", "git pull");
                self.pulling = true;
            }
            Cmd::Push => self.run("git push", "git push"),
            Cmd::Task(name, cmd) => self.task(&name, &cmd),
            Cmd::Open(path) => self.open(path),
            // Desde la paleta, «Ir a línea» abre el cuadro para escribir el número.
            Cmd::Line(usize::MAX, _) => self.palette = Some(Palette::new(Mode::Line, String::new())),
            Cmd::Line(l, c) => {
                self.mark();
                if let Some(d) = self.docs.get_mut(self.active) {
                    d.goto = Some(line_col(&d.text.rope, l, c));
                }
            }
            Cmd::Rename(name) => self.request(Req::Rename(name)),
            Cmd::Back(back) => self.go(back),
            Cmd::New(folder) => self.new_item(folder),
            Cmd::Create(path, folder) => self.create(path, folder),
            Cmd::Ext(name, id) => self.run_ext(&name, &id),
            Cmd::Help(section) => self.help(section),
            Cmd::References => self.request(Req::References),
            Cmd::Wrap => self.settings.wrap = !self.settings.wrap,
            Cmd::Usage => self.usage.open = true,
            Cmd::Blame => {
                self.settings.blame = !self.settings.blame;
                for d in &mut self.docs {
                    d.blame = None;
                }
            }
            Cmd::Move(from, to) => self.move_path(&from, &to),
            Cmd::QuickFix => self.request(Req::Actions),
            Cmd::Symbols => self.palette = Some(Palette::new(Mode::Symbols, String::new())),
            Cmd::Symbol(path, l, c) => {
                self.mark();
                self.open(path.clone());
                if let Some(d) = self.docs.get_mut(self.active).filter(|d| d.path == path) {
                    d.goto = Some(from_lsp(&d.text.rope, (l, c)));
                }
            }
            Cmd::Web => {
                let page = self.docs.get(self.active).map(|d| d.path.clone()).filter(|p| web_page(p));
                self.open_web(page.map_or("about:blank".into(), |p| p.display().to_string()));
            }
            Cmd::Split => self.split = if self.split.is_some() { None } else { Some(self.active) },
            Cmd::Find(replace) => {
                let f = self.find.get_or_insert_with(Find::default);
                f.replace |= replace;
                f.focus = true;
            }
        }
    }

    /// Todas las órdenes de Forja con su atajo, para la paleta (Ctrl+Mayús+P).
    pub(crate) fn commands(&self) -> Vec<(String, &'static str, Cmd)> {
        let mut v: Vec<(String, &str, Cmd)> = [
            (ph::FOLDER_OPEN, "Abrir carpeta", "Ctrl+Mayús+O", Cmd::OpenFolder),
            (ph::FILE_PLUS, "Abrir archivo", "Ctrl+O", Cmd::OpenFile),
            (ph::FILE_PLUS, "Nuevo archivo", "Ctrl+N", Cmd::New(false)),
            (ph::FOLDER_PLUS, "Nueva carpeta", "", Cmd::New(true)),
            (ph::FILES, "Ir a archivo", "Ctrl+P", Cmd::GoToFile),
            (ph::FLOPPY_DISK, "Guardar", "Ctrl+S", Cmd::Save),
            (ph::X, "Cerrar pestaña", "Ctrl+W", Cmd::Close),
            (ph::BRACKETS_CURLY, "Autocompletar", "Ctrl+Espacio", Cmd::Complete),
            (ph::CROSSHAIR, "Ir a definición", "F12", Cmd::Definition),
            (ph::LIST_MAGNIFYING_GLASS, "Buscar referencias", "Mayús+F12", Cmd::References),
            (ph::TEXT_ALIGN_LEFT, "Formatear documento", "Mayús+Alt+F", Cmd::Format),
            (ph::LIGHTBULB, "Arreglos rápidos y refactorizaciones", "Ctrl+.", Cmd::QuickFix),
            (ph::CODE, "Ir a un símbolo del proyecto", "Ctrl+T", Cmd::Symbols),
            (ph::MAGNIFYING_GLASS, "Buscar en el archivo", "Ctrl+F", Cmd::Find(false)),
            (ph::SWAP, "Reemplazar en el archivo", "Ctrl+H", Cmd::Find(true)),
            (ph::ARROW_RIGHT, "Ir a línea", "Ctrl+G", Cmd::Line(usize::MAX, 0)),
            (ph::COLUMNS, "Dividir el editor", "Ctrl+Mayús+D", Cmd::Split),
            (ph::TEXT_ALIGN_LEFT, "Ajuste de línea (activar o quitar)", "Alt+Z", Cmd::Wrap),
            (ph::GLOBE, "Visor web (el archivo .html activo o una dirección)", "", Cmd::Web),
            (ph::GAUGE, "Consumo: memoria de Forja, servidores, terminales y visores", "", Cmd::Usage),
            (ph::USER, "Git: autor de cada línea (blame), activar o quitar", "", Cmd::Blame),
            (ph::CHAT_CIRCLE_DOTS, "Mostrar/ocultar chat", "Ctrl+L", Cmd::Chat),
            (ph::TERMINAL_WINDOW, "Mostrar/ocultar terminal", "Ctrl+J", Cmd::Terminal),
            (ph::PLUS, "Nueva terminal", "", Cmd::NewTerminal),
            (ph::SWAP, "Mostrar/ocultar barra lateral", "Ctrl+B", Cmd::Sidebar),
            (ph::FILES, "Explorador", "Ctrl+Mayús+E", Cmd::Show(Tab::Files)),
            (ph::MAGNIFYING_GLASS, "Buscar en el proyecto", "Ctrl+Mayús+F", Cmd::Show(Tab::Search)),
            (ph::GIT_BRANCH, "Git: cambios y commit", "Ctrl+Mayús+G", Cmd::Show(Tab::Git)),
            (ph::ARROW_DOWN, "Git: pull", "", Cmd::Pull),
            (ph::ARROW_UP, "Git: push", "", Cmd::Push),
            (ph::PALETTE, "Ajustes: apariencia", "Ctrl+,", Cmd::Look),
            (ph::KEY, "Ajustes: modelos y API keys", "", Cmd::Models),
            (ph::ARROW_LEFT, "Atrás", "Alt+←", Cmd::Back(true)),
            (ph::ARROW_RIGHT, "Adelante", "Alt+→", Cmd::Back(false)),
            (ph::QUESTION, "Ayuda: guía de Forja", "F1", Cmd::Help(None)),
            (ph::KEYBOARD, "Ayuda: atajos de teclado", "", Cmd::Help(Some("Atajos de teclado"))),
        ]
        .into_iter()
        .map(|(i, n, k, c)| (format!("{i}  {n}"), k, c))
        .collect();
        for (name, m) in &self.exts {
            for (id, title) in &m.commands {
                v.push((format!("{}  {}: {title}", ph::PUZZLE_PIECE, m.title), "", Cmd::Ext(name.clone(), id.clone())));
            }
        }
        for (name, cmd) in self.root.as_deref().map(forja_tasks::detect).unwrap_or_default() {
            v.push((format!("{}  Tarea: {name}", ph::PLAY), "", Cmd::Task(name, cmd)));
        }
        v
    }

    pub(crate) fn palette_ui(&mut self, ctx: &egui::Context) {
        if let Some(f) = self.files_job.as_ref().and_then(|j| j.take()) {
            (self.files, self.files_job) = (f, None);
        }
        if self.palette.is_none() {
            return;
        }
        let (root, commands) = (self.project_dir().unwrap_or_default(), self.commands());
        let p = self.palette.as_mut().unwrap();
        let key = |k| ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, k));
        let (down, up, enter, esc) = (key(egui::Key::ArrowDown), key(egui::Key::ArrowUp), key(egui::Key::Enter), key(egui::Key::Escape));
        let mut why = "Nada coincide";
        let items: Vec<(String, String, Cmd)> = if p.mode == Mode::Rename {
            let name = p.query.trim();
            if name.is_empty() { Vec::new() } else { vec![(format!("{}  Renombrar a «{name}» en todo el proyecto", ph::PENCIL_SIMPLE), "Intro".into(), Cmd::Rename(name.to_owned()))] }
        } else if p.mode == Mode::Move {
            match new_path(self.new_in.parent().unwrap_or(&root), &p.query) {
                Ok(to) => {
                    let rel = to.strip_prefix(&root).unwrap_or(&to).display().to_string();
                    vec![(format!("{}  Renombrar a {rel}", ph::PENCIL_SIMPLE), "Intro".into(), Cmd::Move(self.new_in.clone(), to))]
                }
                Err(e) => {
                    why = e;
                    Vec::new()
                }
            }
        } else if let Mode::New(folder) = p.mode {
            match new_path(&self.new_in, &p.query) {
                Ok(path) => {
                    let rel = path.strip_prefix(&root).unwrap_or(&path).display().to_string();
                    let what = if folder { "la carpeta" } else { "el archivo" };
                    vec![(format!("{}  Crear {what} {rel}", if folder { ph::FOLDER_PLUS } else { ph::FILE_PLUS }), "Intro".into(), Cmd::Create(path, folder))]
                }
                Err(e) => {
                    why = e;
                    Vec::new()
                }
            }
        } else if p.mode == Mode::Symbols {
            // Se pregunta al servidor del archivo activo por lo escrito (cada vez que cambia).
            if self.ws_symbols.0 != p.query {
                self.ws_symbols = (p.query.clone(), vec![]);
                let active = self.docs.get(self.active).map(|d| d.path.clone());
                match active.as_ref().and_then(|a| self.lsp.get(a)) {
                    Some(s) if !p.query.trim().is_empty() => s.workspace_symbols(&p.query),
                    Some(_) => why = "Escribe el nombre de una clase, función…",
                    None => why = "Abre un archivo con servidor de lenguaje para buscar sus símbolos",
                }
            }
            let list = &self.ws_symbols.1;
            list.iter()
                .take(80)
                .map(|s| {
                    // Lo de fuera del proyecto (bibliotecas del lenguaje), solo con el nombre del archivo: su ruta no cabe.
                    let rel = s.path.strip_prefix(&root).map_or_else(|_| s.path.file_name().unwrap_or_default().to_string_lossy().into_owned(), |r| r.display().to_string());
                    let label = if s.container.is_empty() { format!("{}  {}", ph::CODE, s.name) } else { format!("{}  {}  ·  {}", ph::CODE, s.name, s.container) };
                    (label, rel, Cmd::Symbol(s.path.clone(), s.pos.0, s.pos.1))
                })
                .collect()
        } else if p.mode == Mode::Line {
            // «120» o «120:8» (línea y columna, desde 1).
            let mut nums = p.query.split([':', ',']).map(|n| n.trim().parse::<usize>().ok());
            match (nums.next().flatten(), nums.next().flatten()) {
                (Some(l), c) if l > 0 => vec![(format!("{}  Ir a la línea {l}", ph::ARROW_RIGHT), String::new(), Cmd::Line(l - 1, c.unwrap_or(1).saturating_sub(1)))],
                _ => Vec::new(),
            }
        } else if p.mode == Mode::Files {
            let mut scored: Vec<_> = self
                .files
                .iter()
                .filter_map(|f| {
                    // Con / o con \ (como se escriba): en Windows las rutas van con \.
                    let rel = f.strip_prefix(&root).unwrap_or(f).display().to_string().replace('\\', "/");
                    search::fuzzy(&rel, &p.query).map(|s| (s, rel, f))
                })
                .collect();
            scored.sort_by_key(|(s, ..)| -s);
            scored.into_iter().take(60).map(|(_, rel, f)| (rel, String::new(), Cmd::Open(f.clone()))).collect()
        } else {
            let q = p.query.to_lowercase();
            commands
                .into_iter()
                .filter(|(n, ..)| q.split_whitespace().all(|w| n.to_lowercase().contains(w)))
                .map(|(n, k, c)| (n, keys::label(k), c))
                .collect()
        };
        if items.is_empty() {
            p.selected = 0;
        } else {
            p.selected = p.selected.min(items.len() - 1);
            if down { p.selected = (p.selected + 1) % items.len() }
            if up { p.selected = (p.selected + items.len() - 1) % items.len() }
        }
        let mut run = enter.then(|| items.get(p.selected).map(|i| i.2.clone())).flatten();
        let mut close = esc || run.is_some();
        let width = (ctx.content_rect().width() * 0.5).clamp(360.0, 700.0);
        egui::Area::new(egui::Id::unique("paleta"))
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 40.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(width);
                    let hint = match p.mode {
                        Mode::Files => "Nombre del archivo",
                        Mode::Symbols => "Símbolo del proyecto (clase, función…)",
                        Mode::Line => "Número de línea (y :columna)",
                        Mode::Rename | Mode::Move => "Nombre nuevo",
                        Mode::New(false) => "Nombre del archivo nuevo (también con carpetas: src/nuevo.rs)",
                        Mode::New(true) => "Nombre de la carpeta nueva",
                        Mode::Commands => "Escribe una orden",
                    };
                    let out = egui::TextEdit::singleline(&mut p.query).hint_text(hint).desired_width(f32::INFINITY).show(ui);
                    if std::mem::take(&mut p.select_all) {
                        let mut st = out.state.clone();
                        st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(p.query.chars().count()))));
                        st.store(ui.ctx(), out.response.response.id);
                    }
                    let r = out.response.response;
                    r.request_focus();
                    if r.changed() {
                        p.selected = 0;
                    }
                    egui::ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
                        for (n, (name, keys, cmd)) in items.iter().enumerate() {
                            let r = ui.horizontal(|ui| {
                                let r = ui.selectable_label(n == p.selected, name);
                                if !keys.is_empty() {
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        ui.add_space(14.0); // sitio para la barra de desplazamiento
                                        ui.weak(keys)
                                    });
                                }
                                r
                            });
                            if n == p.selected && (up || down) {
                                r.inner.scroll_to_me(None);
                            }
                            if r.inner.clicked() {
                                run = Some(cmd.clone());
                                close = true;
                            }
                        }
                        if items.is_empty() {
                            ui.weak(match p.mode {
                                Mode::Files if self.files_job.is_some() => "Buscando archivos…",
                                Mode::Files if self.files.is_empty() => "Abre una carpeta para buscar archivos",
                                Mode::Line => "Escribe un número de línea",
                                Mode::Rename | Mode::Move => "Escribe el nombre nuevo",
                                _ => why,
                            });
                        }
                    });
                });
            });
        if close {
            self.palette = None;
        }
        if let Some(c) = run {
            self.exec(c);
        }
    }
}
