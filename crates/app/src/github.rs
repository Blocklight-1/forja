//! Cuenta de GitHub con un token personal (guardado en el Administrador de credenciales, como las API keys):
//! publicar el repositorio abierto (crea el repositorio, añade el remoto y hace push) y clonar uno de los tuyos.
//! El token va a git por variables de entorno (GIT_CONFIG_*), no en la orden ni en .git/config.
// shortcut: solo token pegado; el inicio de sesión con código (github.com/login/device) queda para más adelante.

use super::*;
use serde_json::{Value, json};

/// Nombre con el que se guarda el token (con @ para no chocar con un proveedor de IA que se llame igual).
pub(crate) const KEY: &str = "@github";
const API: &str = "https://api.github.com";
pub(crate) const NEW_TOKEN: &str = "https://github.com/settings/tokens/new?scopes=repo&description=Forja";

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Repo {
    pub name: String,
    pub clone_url: String,
    pub private: bool,
}

/// Lo que vuelve de GitHub a la ventana.
pub(crate) enum HubOut {
    Login(String, Result<String, String>),
    Repos(Result<Vec<Repo>, String>),
    Done(Result<String, String>),
    Cloned(Result<PathBuf, String>),
}

fn call(token: &str, req: reqwest::blocking::RequestBuilder) -> Result<Value, String> {
    let res = req
        .bearer_auth(token)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .send()
        .map_err(|e| format!("No se pudo hablar con GitHub: {e}"))?;
    let status = res.status();
    let v: Value = res.text().ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
    if status.is_success() {
        return Ok(v);
    }
    let msg = v["message"].as_str().unwrap_or("sin detalles");
    Err(match status.as_u16() {
        401 => "GitHub no acepta el token (¿caducado o mal copiado?)".to_owned(),
        403 | 404 => format!("El token no tiene permiso para esto ({msg}): necesita el permiso «repo»"),
        422 => format!("GitHub no lo acepta: {}", v["errors"][0]["message"].as_str().unwrap_or(msg)),
        _ => format!("GitHub respondió {status}: {msg}"),
    })
}

fn client() -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder().timeout(std::time::Duration::from_secs(30)).user_agent("forja").build().unwrap_or_default()
}

/// El usuario del token.
pub(crate) fn whoami(token: &str) -> Result<String, String> {
    let v = call(token, client().get(format!("{API}/user")))?;
    v["login"].as_str().map(str::to_owned).ok_or_else(|| "GitHub no dijo quién eres".into())
}

pub(crate) fn parse_repos(v: &Value) -> Vec<Repo> {
    v.as_array().map_or(&[][..], |a| a).iter().filter_map(|r| {
        Some(Repo { name: r["full_name"].as_str()?.to_owned(), clone_url: r["clone_url"].as_str()?.to_owned(), private: r["private"].as_bool().unwrap_or(false) })
    }).collect()
}

/// Tus repositorios, los últimos tocados primero (como mucho 100).
pub(crate) fn repos(token: &str) -> Result<Vec<Repo>, String> {
    Ok(parse_repos(&call(token, client().get(format!("{API}/user/repos?per_page=100&sort=updated&affiliation=owner,collaborator")))?))
}

/// Variables para que git use el token solo con github.com, sin escribirlo en ningún sitio.
pub(crate) fn auth_env(token: &str) -> [(&'static str, String); 3] {
    let basic = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, format!("x-access-token:{token}"));
    [("GIT_CONFIG_COUNT", "1".into()), ("GIT_CONFIG_KEY_0", "http.https://github.com/.extraheader".into()), ("GIT_CONFIG_VALUE_0", format!("AUTHORIZATION: basic {basic}"))]
}

fn git_with(dir: &Path, token: &str, args: &[&str]) -> Result<String, String> {
    let mut c = std::process::Command::new("git");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // sin ventana de consola
    }
    let out = c.arg("-C").arg(dir).args(args).envs(auth_env(token)).env("GIT_TERMINAL_PROMPT", "0").output().map_err(|e| format!("No se pudo ejecutar git: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
    }
}

/// Crea el repositorio en GitHub, lo pone como `origin` y sube la rama actual.
pub(crate) fn publish(root: &Path, token: &str, name: &str, private: bool) -> Result<String, String> {
    if git::git(root, &["remote", "get-url", "origin"]).is_ok() {
        return Err("Este repositorio ya tiene un remoto «origin»: usa Push".into());
    }
    if git::git(root, &["rev-parse", "HEAD"]).is_err() {
        return Err("Haz antes un commit: no hay nada que subir".into());
    }
    let v = call(token, client().post(format!("{API}/user/repos")).header("Content-Type", "application/json").body(json!({ "name": name, "private": private }).to_string()))?;
    let url = v["clone_url"].as_str().ok_or("GitHub no dio la dirección del repositorio")?.to_owned();
    git::git(root, &["remote", "add", "origin", &url])?;
    git_with(root, token, &["push", "-u", "origin", "HEAD"]).map_err(|e| format!("Repositorio creado, pero el push falló: {e}"))?;
    Ok(format!("Publicado en {}", v["html_url"].as_str().unwrap_or(&url)))
}

/// Clona `url` dentro de `parent`, en una carpeta con el nombre del repositorio.
pub(crate) fn clone(token: &str, url: &str, parent: &Path) -> Result<PathBuf, String> {
    let name = url.trim_end_matches(".git").rsplit('/').next().unwrap_or("repo");
    let dest = parent.join(name);
    if dest.exists() {
        return Err(format!("Ya existe {}", dest.display()));
    }
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    git_with(parent, token, &["clone", url, name])?;
    Ok(dest)
}

/// Lo que recuerda el apartado GitHub del panel Git.
#[derive(Default)]
pub(crate) struct Hub {
    /// El token guardado (leído una vez del Administrador de credenciales); `Some(None)` si no hay.
    pub token: Option<Option<String>>,
    pub token_input: String,
    /// Usuario conectado; `None` hasta comprobar el token.
    pub login: Option<String>,
    pub checked: bool,
    pub repos: Option<Vec<Repo>>,
    pub filter: String,
    pub name: String,
    pub public: bool,
    pub dest: String,
    pub note: Option<Result<String, String>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repos_and_auth() {
        let v = json!([{"full_name": "ana/forja", "clone_url": "https://github.com/ana/forja.git", "private": true}, {"full_name": "roto"}]);
        assert_eq!(parse_repos(&v), [Repo { name: "ana/forja".into(), clone_url: "https://github.com/ana/forja.git".into(), private: true }]);
        let env = auth_env("abc");
        assert_eq!(env[1].1, "http.https://github.com/.extraheader");
        assert_eq!(env[2].1, "AUTHORIZATION: basic eC1hY2Nlc3MtdG9rZW46YWJj"); // x-access-token:abc
    }
}

impl App {
    /// Apartado GitHub, debajo del panel Git: conectar con un token, publicar el repositorio abierto y clonar.
    pub(crate) fn github_ui(&mut self, ui: &mut egui::Ui) {
        let repo = self.root.clone().filter(|_| matches!(self.git.status, Some(Ok(_))));
        let busy = self.git_jobs.iter().any(|j| j.title.starts_with("GitHub"));
        let h = &mut self.hub;
        if h.token.is_none() {
            h.token = Some(forja_agent::key::load(KEY));
        }
        let mut bg: Vec<(String, Box<dyn FnOnce() -> GitOut + Send>)> = vec![];
        let mut disconnect = false;
        ui.separator();
        egui::CollapsingHeader::new(format!("{} GitHub", ph::GITHUB_LOGO)).id_salt("github").show(ui, |ui| {
            match h.token.clone().flatten() {
                None => {
                    ui.label("Conecta tu cuenta con un token personal para publicar repositorios y clonar los tuyos.");
                    ui.hyperlink_to(format!("{} Crear un token en GitHub", ph::ARROW_SQUARE_OUT), NEW_TOKEN)
                        .on_hover_text("Uno «clásico» con el permiso «repo», o uno de grano fino con Contents y Administration en lectura y escritura");
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut h.token_input).password(true).hint_text("Pega aquí el token").desired_width((ui.available_width() - 90.0).max(80.0)));
                        let t = h.token_input.trim().to_owned();
                        if ui.add_enabled(!t.is_empty() && !busy, egui::Button::new("Conectar")).clicked() {
                            bg.push(("GitHub: comprobando el token".into(), Box::new(move || GitOut::Hub(HubOut::Login(t.clone(), whoami(&t))))));
                        }
                    });
                    ui.weak("Se guarda en el Administrador de credenciales de Windows, como las API keys.");
                }
                Some(token) => {
                    if !h.checked && !busy {
                        h.checked = true;
                        let t = token.clone();
                        bg.push(("GitHub: comprobando el token".into(), Box::new(move || GitOut::Hub(HubOut::Login(t.clone(), whoami(&t))))));
                    }
                    ui.horizontal(|ui| {
                        ui.label(h.login.as_ref().map_or("Comprobando la cuenta…".to_owned(), |l| format!("Conectado como @{l}")));
                        disconnect = ui.small_button("Desconectar").on_hover_text("Borra el token de este equipo").clicked();
                    });
                    if let Some(root) = &repo {
                        ui.add_space(4.0);
                        ui.strong("Publicar esta carpeta");
                        if h.name.is_empty() {
                            h.name = root.file_name().unwrap_or_default().to_string_lossy().into_owned();
                        }
                        ui.horizontal(|ui| {
                            ui.add(egui::TextEdit::singleline(&mut h.name).hint_text("Nombre del repositorio").desired_width(160.0));
                            ui.checkbox(&mut h.public, "Público");
                        });
                        let tip = "Crea el repositorio en tu cuenta, lo añade como «origin» y sube la rama actual";
                        if ui.add_enabled(!busy && !h.name.trim().is_empty(), egui::Button::new(format!("{} Publicar en GitHub", ph::CLOUD_ARROW_UP))).on_hover_text(tip).clicked() {
                            let (r, t, name, private) = (root.clone(), token.clone(), h.name.trim().to_owned(), !h.public);
                            bg.push(("GitHub: publicando".into(), Box::new(move || GitOut::Hub(HubOut::Done(publish(&r, &t, &name, private))))));
                        }
                    }
                    ui.add_space(4.0);
                    ui.strong("Clonar uno de tus repositorios");
                    if h.dest.is_empty() {
                        let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default();
                        h.dest = self.root.as_ref().and_then(|r| r.parent()).map_or(home, Path::to_path_buf).display().to_string();
                    }
                    ui.horizontal(|ui| {
                        ui.label("En");
                        ui.add(egui::TextEdit::singleline(&mut h.dest).desired_width(220.0));
                    });
                    match &h.repos {
                        None => {
                            if ui.add_enabled(!busy, egui::Button::new("Ver mis repositorios")).clicked() {
                                let t = token.clone();
                                bg.push(("GitHub: leyendo tus repositorios".into(), Box::new(move || GitOut::Hub(HubOut::Repos(repos(&t))))));
                            }
                        }
                        Some(list) => {
                            ui.add(egui::TextEdit::singleline(&mut h.filter).hint_text(format!("{} Filtrar ({})", ph::MAGNIFYING_GLASS, list.len())).desired_width(f32::INFINITY));
                            let f = h.filter.to_lowercase();
                            egui::ScrollArea::vertical().id_salt("repos").max_height(180.0).show(ui, |ui| {
                                for r in list.iter().filter(|r| r.name.to_lowercase().contains(&f)) {
                                    ui.horizontal(|ui| {
                                        if ui.add_enabled(!busy, egui::Button::new("Clonar").small()).clicked() {
                                            let (t, url, parent) = (token.clone(), r.clone_url.clone(), PathBuf::from(h.dest.trim()));
                                            bg.push(("GitHub: clonando".into(), Box::new(move || GitOut::Hub(HubOut::Cloned(clone(&t, &url, &parent))))));
                                        }
                                        ui.label(if r.private { format!("{} {}", ph::LOCK, r.name) } else { r.name.clone() });
                                    });
                                }
                            });
                        }
                    }
                }
            }
            match &h.note {
                Some(Ok(t)) => {
                    ui.weak(t);
                }
                Some(Err(e)) => {
                    crate::parts::error_label(ui, "GitHub no lo hizo", e);
                }
                None => {}
            }
        });
        if disconnect {
            forja_agent::key::delete(KEY);
            self.hub = Hub { token: Some(None), ..Default::default() };
        }
        for (title, work) in bg {
            self.git_bg(&title, work);
        }
    }

    /// Lo que vuelve de GitHub.
    pub(crate) fn hub_done(&mut self, out: HubOut) {
        let h = &mut self.hub;
        match out {
            HubOut::Login(token, Ok(login)) => {
                if !forja_agent::key::save(KEY, &token) {
                    h.note = Some(Err("No se pudo guardar el token en el Administrador de credenciales".into()));
                }
                (h.token, h.login, h.checked, h.note) = (Some(Some(token)), Some(login), true, None);
                h.token_input.clear();
            }
            HubOut::Login(_, Err(e)) => h.note = Some(Err(e)),
            HubOut::Repos(r) => match r {
                Ok(list) => h.repos = Some(list),
                Err(e) => h.note = Some(Err(e)),
            },
            HubOut::Done(r) => {
                h.note = Some(r);
                self.git_refresh();
            }
            HubOut::Cloned(Ok(p)) => {
                h.note = Some(Ok(format!("Clonado en {}", p.display())));
                self.set_root(p);
            }
            HubOut::Cloned(Err(e)) => h.note = Some(Err(e)),
        }
    }
}
