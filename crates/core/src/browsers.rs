//! Descoberta de navegadores a partir dos arquivos `.desktop` instalados
//! (pacotes do sistema, Flatpak, Snap e `~/.local/share/applications`).
//! O usuário nunca precisa informar o comando: ele vem do campo `Exec` do `.desktop`.

use std::{
    collections::HashSet,
    env, fs,
    path::{Path, PathBuf},
};

use crate::{
    SELF_DESKTOP_ID,
    error::{Error, Result},
};

const MAX_DEPTH: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Browser {
    /// ID do desktop entry, ex.: `firefox.desktop` ou `app.zen_browser.zen.desktop`.
    pub desktop_id: String,
    pub name: String,
    /// Valor cru do campo `Exec`.
    pub exec: String,
    /// Valor cru do campo `Icon` (nome do tema ou caminho absoluto); veja [`crate::icons`].
    pub icon: Option<String>,
    pub source: PathBuf,
}

/// Comando pronto para ser executado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchCommand {
    pub program: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

impl Browser {
    /// Monta o comando a partir do `Exec`, expandindo os códigos de campo
    /// (`%u`, `%U`, `%f`, `%F` viram a URL; os demais são descartados).
    pub fn command(&self, url: &str) -> Result<LaunchCommand> {
        let no_exec = || Error::NoExec(self.desktop_id.clone());
        let tokens = shell_words::split(&self.exec).map_err(|_| no_exec())?;
        let mut tokens = tokens.into_iter().peekable();

        // `Exec=env VAR=valor navegador %u`
        let mut env = Vec::new();
        if tokens.peek().map(String::as_str) == Some("env") {
            tokens.next();
            while let Some((k, v)) = tokens.peek().and_then(|t| split_env(t)) {
                env.push((k, v));
                tokens.next();
            }
        }

        // O programa não pode ser um código de campo (senão a URL viraria o executável).
        if tokens.peek().is_none_or(|t| t.starts_with('%')) {
            return Err(no_exec());
        }

        let mut used_url = false;
        let mut argv: Vec<String> = tokens
            .filter_map(|t| expand_field_codes(&t, url, &mut used_url))
            .collect();
        if argv.is_empty() {
            return Err(no_exec());
        }
        if !used_url {
            argv.push(url.to_owned());
        }
        let program = argv.remove(0);
        Ok(LaunchCommand {
            program,
            args: argv,
            env,
        })
    }
}

fn split_env(token: &str) -> Option<(String, String)> {
    let (k, v) = token.split_once('=')?;
    let valid = !k.is_empty()
        && !k.starts_with(|c: char| c.is_ascii_digit())
        && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    valid.then(|| (k.to_owned(), v.to_owned()))
}

fn expand_field_codes(token: &str, url: &str, used_url: &mut bool) -> Option<String> {
    if matches!(token, "%u" | "%U" | "%f" | "%F") {
        *used_url = true;
        return Some(url.to_owned());
    }
    let mut out = String::new();
    let mut chars = token.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('%') => out.push('%'),
            Some('u' | 'U' | 'f' | 'F') => {
                *used_url = true;
                out.push_str(url);
            }
            _ => {} // %i, %c, %k...: não se aplicam a navegadores
        }
    }
    (!(out.is_empty() && token.starts_with('%'))).then_some(out)
}

/// Diretórios `applications/` em ordem de precedência (XDG), mais os locais
/// de exportação de Flatpak e Snap, caso o ambiente não os inclua.
pub fn applications_dirs() -> Vec<PathBuf> {
    let home = env::var_os("HOME").map(PathBuf::from);
    let mut dirs = Vec::new();

    let data_home = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| home.as_ref().map(|h| h.join(".local/share")));
    dirs.extend(data_home.map(|d| d.join("applications")));

    let data_dirs = env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".to_owned());
    dirs.extend(
        data_dirs
            .split(':')
            .filter(|s| !s.is_empty())
            .map(|d| Path::new(d).join("applications")),
    );

    dirs.push("/var/lib/flatpak/exports/share/applications".into());
    dirs.extend(home.map(|h| h.join(".local/share/flatpak/exports/share/applications")));
    dirs.push("/var/lib/snapd/desktop/applications".into());

    let mut seen = HashSet::new();
    dirs.retain(|d| seen.insert(d.clone()));
    dirs
}

/// Navegadores instalados, ordenados por nome.
pub fn discover() -> Vec<Browser> {
    discover_in(&applications_dirs())
}

pub fn discover_in(dirs: &[PathBuf]) -> Vec<Browser> {
    let mut seen = HashSet::new();
    let mut found = Vec::new();
    for dir in dirs {
        walk(dir, dir, 0, &mut seen, &mut found);
    }
    found.sort_by_key(|b| (b.name.to_lowercase(), b.desktop_id.clone()));
    found
}

fn walk(root: &Path, dir: &Path, depth: usize, seen: &mut HashSet<String>, out: &mut Vec<Browser>) {
    let Ok(read) = fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = read.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        // `metadata` segue symlinks: o Flatpak exporta seus .desktop como links.
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if meta.is_dir() {
            if depth < MAX_DEPTH {
                walk(root, &path, depth + 1, seen, out);
            }
            continue;
        }
        if path.extension().is_none_or(|e| e != "desktop") {
            continue;
        }
        let Some(id) = desktop_id(root, &path) else {
            continue;
        };
        // Pela spec XDG, o primeiro diretório que tem o ID vence (mesmo que
        // não seja um navegador, ele esconde os de menor precedência).
        if !seen.insert(id.clone()) {
            continue;
        }
        let Ok(content) = fs::read_to_string(&path) else {
            continue;
        };
        if let Some(browser) = parse_browser(&id, &path, &content) {
            out.push(browser);
        }
    }
}

/// `applications/kde/foo.desktop` tem ID `kde-foo.desktop`.
fn desktop_id(root: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(root).ok()?;
    let parts: Vec<_> = rel.iter().map(|c| c.to_str()).collect::<Option<_>>()?;
    Some(parts.join("-"))
}

/// `programa` (caminho ou nome procurado no `PATH`) existe e é executável?
fn program_exists(program: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let executable = |p: &Path| {
        p.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    if program.contains('/') {
        return executable(Path::new(program));
    }
    env::var_os("PATH")
        .is_some_and(|paths| env::split_paths(&paths).any(|d| executable(&d.join(program))))
}

/// Interpreta um `.desktop`. Devolve `Some` apenas se for um navegador
/// (trata `http`/`https` ou tem a categoria `WebBrowser`) que não seja o próprio linkrouter.
pub fn parse_browser(id: &str, source: &Path, content: &str) -> Option<Browser> {
    if id == SELF_DESKTOP_ID {
        return None;
    }
    let (mut typ, mut name, mut exec, mut icon, mut try_exec) = (None, None, None, None, None);
    let (mut mime, mut categories, mut hidden) = ("", "", false);
    let mut in_entry = false;

    for line in content.lines().map(str::trim) {
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "Type" => typ = Some(value),
            "Name" => name = Some(value),
            "Exec" => exec = Some(value),
            "TryExec" => try_exec = Some(value),
            "Icon" => icon = Some(value),
            "MimeType" => mime = value,
            "Categories" => categories = value,
            // `NoDisplay` esconde do menu (ex.: editores de favoritos que tratam http).
            "Hidden" | "NoDisplay" => hidden |= value == "true",
            _ => {}
        }
    }

    let handles_web = mime
        .split(';')
        .any(|m| matches!(m, "x-scheme-handler/https" | "x-scheme-handler/http"))
        || categories.split(';').any(|c| c == "WebBrowser");
    if hidden || typ != Some("Application") || !handles_web {
        return None;
    }
    // `TryExec` é como o .desktop diz que o programa foi desinstalado: um arquivo
    // esquecido não pode esconder o navegador do sistema nem virar destino de links.
    if try_exec.is_some_and(|t| !t.is_empty() && !program_exists(t)) {
        return None;
    }
    let exec = exec.filter(|e| !e.is_empty())?;
    Some(Browser {
        desktop_id: id.to_owned(),
        name: name.filter(|n| !n.is_empty()).unwrap_or(id).to_owned(),
        exec: exec.to_owned(),
        icon: icon.filter(|i| !i.is_empty()).map(str::to_owned),
        source: source.to_owned(),
    })
}

/// Encontra um navegador por ID exato (`zen.desktop` ou `zen`) ou, se não houver,
/// por trecho do ID/nome (`zen`, `fire`). Erra se não achar ou se for ambíguo.
pub fn resolve<'a>(browsers: &'a [Browser], query: &str) -> Result<&'a Browser> {
    let q = query.trim().to_lowercase();
    let q_id = q.strip_suffix(".desktop").unwrap_or(&q);

    if let Some(b) = browsers
        .iter()
        .find(|b| b.desktop_id.to_lowercase().trim_end_matches(".desktop") == q_id)
    {
        return Ok(b);
    }
    let partial: Vec<_> = browsers
        .iter()
        .filter(|b| b.desktop_id.to_lowercase().contains(&q) || b.name.to_lowercase().contains(&q))
        .collect();
    match partial.as_slice() {
        [one] => Ok(one),
        [] => Err(Error::Browser(format!(
            "navegador `{query}` não encontrado"
        ))),
        many => Err(Error::Browser(format!(
            "`{query}` é ambíguo, pode ser: {}",
            many.iter()
                .map(|b| b.desktop_id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desktop(name: &str, exec: &str, extra: &str) -> String {
        format!("[Desktop Entry]\nType=Application\nName={name}\nExec={exec}\n{extra}\n")
    }

    fn browser(exec: &str) -> Browser {
        Browser {
            desktop_id: "x.desktop".into(),
            name: "X".into(),
            exec: exec.into(),
            icon: None,
            source: PathBuf::new(),
        }
    }

    #[test]
    fn parses_browser_and_ignores_actions_and_localized_names() {
        let content = "[Desktop Entry]\nType=Application\nName=Zen Browser\nName[pt_BR]=Navegador Zen\n\
                       Exec=zen-browser %u\nMimeType=text/html;x-scheme-handler/https;\n\
                       [Desktop Action new-window]\nName=Nova janela\nExec=zen-browser --new-window\n";
        let b = parse_browser("zen.desktop", Path::new("/x"), content).unwrap();
        assert_eq!(b.name, "Zen Browser");
        assert_eq!(b.exec, "zen-browser %u");
        assert_eq!(b.icon, None);
    }

    #[test]
    fn parses_icon_and_skips_no_display() {
        let with_icon = desktop(
            "B",
            "b %u",
            "MimeType=x-scheme-handler/https;\nIcon=firefox",
        );
        let b = parse_browser("b.desktop", Path::new("/x"), &with_icon).unwrap();
        assert_eq!(b.icon.as_deref(), Some("firefox"));

        let hidden = desktop(
            "B",
            "b %u",
            "MimeType=x-scheme-handler/https;\nNoDisplay=true",
        );
        assert!(parse_browser("b.desktop", Path::new("/x"), &hidden).is_none());
    }

    #[test]
    fn try_exec_must_point_to_an_existing_program() {
        let web = "MimeType=x-scheme-handler/https;";
        let parses = |extra: &str| {
            let content = desktop("B", "b %u", &format!("{web}\n{extra}"));
            parse_browser("b.desktop", Path::new("/x"), &content).is_some()
        };
        assert!(parses(""));
        assert!(parses("TryExec="));
        assert!(parses("TryExec=/bin/sh"));
        assert!(parses("TryExec=sh")); // procurado no PATH
        assert!(!parses("TryExec=/nao/existe/navegador"));
        assert!(!parses("TryExec=programa-que-nao-existe-xyz"));
    }

    #[test]
    fn rejects_non_browsers_hidden_and_self() {
        let editor = desktop("Editor", "edit %f", "MimeType=text/plain;");
        assert!(parse_browser("edit.desktop", Path::new("/x"), &editor).is_none());

        let hidden = desktop("B", "b %u", "MimeType=x-scheme-handler/https;\nHidden=true");
        assert!(parse_browser("b.desktop", Path::new("/x"), &hidden).is_none());

        let me = desktop(
            "Link Router",
            "linkrouter %u",
            "MimeType=x-scheme-handler/https;",
        );
        assert!(parse_browser(SELF_DESKTOP_ID, Path::new("/x"), &me).is_none());
    }

    #[test]
    fn category_web_browser_is_enough() {
        let c = desktop("Navegador", "nav %u", "Categories=Network;WebBrowser;");
        assert!(parse_browser("nav.desktop", Path::new("/x"), &c).is_some());
    }

    #[test]
    fn command_expands_field_codes() {
        let c = browser("zen-browser --new-tab %U --icon=%i")
            .command("https://a.com/?x=1&y=2")
            .unwrap();
        assert_eq!(c.program, "zen-browser");
        assert_eq!(c.args, ["--new-tab", "https://a.com/?x=1&y=2", "--icon="]);

        let c = browser("br --url=%u").command("https://a.com").unwrap();
        assert_eq!(c.args, ["--url=https://a.com"]);
    }

    #[test]
    fn command_handles_env_prefix_quotes_and_missing_field_code() {
        let c = browser(r#"env MOZ_ENABLE_WAYLAND=1 FOO=bar "/opt/My Browser/br" --private"#)
            .command("https://a.com")
            .unwrap();
        assert_eq!(
            c.env,
            [
                ("MOZ_ENABLE_WAYLAND".into(), "1".into()),
                ("FOO".into(), "bar".into())
            ]
        );
        assert_eq!(c.program, "/opt/My Browser/br");
        assert_eq!(c.args, ["--private", "https://a.com"]); // sem %u: a URL vai no fim
    }

    #[test]
    fn command_keeps_flatpak_markers() {
        let c = browser(
            "/usr/bin/flatpak run --branch=stable --file-forwarding app.zen_browser.zen @@u %U @@",
        )
        .command("https://a.com")
        .unwrap();
        assert_eq!(c.program, "/usr/bin/flatpak");
        assert_eq!(&c.args[c.args.len() - 3..], ["@@u", "https://a.com", "@@"]);
    }

    #[test]
    fn command_errors_on_empty_exec() {
        assert!(browser("").command("https://a.com").is_err());
        assert!(browser("%u").command("https://a.com").is_err());
    }

    #[test]
    fn discovery_respects_precedence_ids_and_symlinks() {
        let tmp = tempfile::tempdir().unwrap();
        let user = tmp.path().join("user");
        let system = tmp.path().join("system");
        fs::create_dir_all(user.join("sub")).unwrap();
        fs::create_dir_all(&system).unwrap();

        let web = "MimeType=x-scheme-handler/https;";
        fs::write(
            user.join("firefox.desktop"),
            desktop("Firefox (usuário)", "ff %u", web),
        )
        .unwrap();
        fs::write(
            system.join("firefox.desktop"),
            desktop("Firefox (sistema)", "ff2 %u", web),
        )
        .unwrap();
        fs::write(
            system.join("zen.desktop"),
            desktop("Zen Browser", "zen %u", web),
        )
        .unwrap();
        fs::write(
            system.join("editor.desktop"),
            desktop("Editor", "ed %f", ""),
        )
        .unwrap();
        fs::write(
            user.join("sub/chrome.desktop"),
            desktop("Chrome", "chrome %U", web),
        )
        .unwrap();
        fs::write(
            system.join(SELF_DESKTOP_ID),
            desktop("Link Router", "lr %u", web),
        )
        .unwrap();
        // Flatpak exporta .desktop como symlink
        let real = tmp.path().join("real.desktop");
        fs::write(&real, desktop("Brave", "brave %U", web)).unwrap();
        std::os::unix::fs::symlink(&real, system.join("brave.desktop")).unwrap();

        let found = discover_in(&[user, system, tmp.path().join("nao-existe")]);
        let ids: Vec<_> = found.iter().map(|b| b.desktop_id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "brave.desktop",
                "sub-chrome.desktop",
                "firefox.desktop",
                "zen.desktop"
            ]
        );
        assert_eq!(
            found
                .iter()
                .find(|b| b.desktop_id == "firefox.desktop")
                .unwrap()
                .name,
            "Firefox (usuário)"
        );
    }

    #[test]
    fn resolve_by_id_name_and_ambiguity() {
        let mk = |id: &str, name: &str| Browser {
            desktop_id: id.into(),
            name: name.into(),
            exec: "x %u".into(),
            icon: None,
            source: PathBuf::new(),
        };
        let list = [
            mk("firefox.desktop", "Firefox"),
            mk("app.zen_browser.zen.desktop", "Zen Browser"),
            mk("chromium.desktop", "Chromium"),
            mk("google-chrome.desktop", "Google Chrome"),
        ];
        assert_eq!(resolve(&list, "firefox.desktop").unwrap().name, "Firefox");
        assert_eq!(resolve(&list, "FIREFOX").unwrap().name, "Firefox");
        assert_eq!(resolve(&list, "zen").unwrap().name, "Zen Browser");
        assert!(
            resolve(&list, "chrom")
                .unwrap_err()
                .to_string()
                .contains("ambíguo")
        );
        assert!(resolve(&list, "opera").is_err());
    }
}
