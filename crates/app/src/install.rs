//! Registro do linkrouter como handler padrão de http/https (XDG).

use std::{env, fs, path::PathBuf, process::Command};

use anyhow::{Context, Result};
use linkrouter_core::{SELF_DESKTOP_ID, config::Config};

fn desktop_path() -> Result<PathBuf> {
    let data_home = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .context("não achei HOME nem XDG_DATA_HOME")?;
    Ok(data_home.join("applications").join(SELF_DESKTOP_ID))
}

pub fn install() -> Result<()> {
    let exe = env::current_exe().context("não consegui descobrir o caminho do executável")?;
    let path = desktop_path()?;

    // Guarda o navegador padrão atual: vira o fallback (quando não dá para
    // perguntar) e é restaurado pelo `uninstall`.
    let current = query(&["get", "default-web-browser"]);
    if let Some(prev) = current.filter(|p| p != SELF_DESKTOP_ID) {
        println!("Navegador padrão anterior: {prev}");
        Config::update(|c| {
            c.previous_default = Some(prev.clone());
            c.fallback.get_or_insert(prev);
        })?;
    }

    fs::create_dir_all(path.parent().unwrap())?;
    fs::write(&path, desktop_entry(&exe.to_string_lossy()))
        .with_context(|| format!("ao gravar {}", path.display()))?;
    println!("Criado {}", path.display());

    set_default(SELF_DESKTOP_ID)?;
    refresh_desktop_database(&path);
    println!("linkrouter registrado como navegador padrão.");
    Ok(())
}

pub fn uninstall() -> Result<()> {
    let cfg = Config::load()?;
    match cfg
        .previous_default
        .as_deref()
        .filter(|p| *p != SELF_DESKTOP_ID)
    {
        Some(prev) => {
            set_default(prev)?;
            println!("Navegador padrão restaurado: {prev}");
            Config::update(|c| c.previous_default = None)?;
        }
        None => eprintln!(
            "Não sei qual era o navegador padrão anterior; escolha um em \
             Configurações > Aplicativos padrão."
        ),
    }
    let path = desktop_path()?;
    match fs::remove_file(&path) {
        Ok(()) => println!("Removido {}", path.display()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e).with_context(|| format!("ao remover {}", path.display())),
    }
    refresh_desktop_database(&path);
    Ok(())
}

fn set_default(desktop_id: &str) -> Result<()> {
    run(
        "xdg-mime",
        &[
            "default",
            desktop_id,
            "x-scheme-handler/http",
            "x-scheme-handler/https",
        ],
    )?;
    run("xdg-settings", &["set", "default-web-browser", desktop_id])
}

fn run(program: &str, args: &[&str]) -> Result<()> {
    let status = Command::new(program)
        .args(args)
        .status()
        .with_context(|| format!("ao executar `{program}` (está instalado?)"))?;
    anyhow::ensure!(
        status.success(),
        "`{program} {}` falhou ({status})",
        args.join(" ")
    );
    Ok(())
}

fn query(args: &[&str]) -> Option<String> {
    let out = Command::new("xdg-settings").args(args).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (out.status.success() && !text.is_empty()).then_some(text)
}

/// Melhor esforço: atualiza o cache de .desktop (falhar aqui não é grave).
fn refresh_desktop_database(desktop_file: &std::path::Path) {
    if let Some(dir) = desktop_file.parent() {
        let _ = Command::new("update-desktop-database").arg(dir).status();
    }
}

fn desktop_entry(exe: &str) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Link Router\n\
         Comment=Abre cada link no navegador certo\n\
         Exec={} %u\n\
         Icon=internet-web-browser\n\
         Terminal=false\n\
         Categories=Network;WebBrowser;\n\
         MimeType=x-scheme-handler/http;x-scheme-handler/https;\n",
        exec_quote(exe)
    )
}

/// Quoting de argumento do campo `Exec` (Desktop Entry Spec): aspas duplas e
/// escape de `"`, `` ` ``, `$` e `\`, com as barras dobradas de novo no nível
/// da string; `%` literal vira `%%`.
fn exec_quote(s: &str) -> String {
    if s.chars()
        .all(|c| c.is_ascii_alphanumeric() || "/._-+".contains(c))
    {
        return s.to_owned();
    }
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' => out.push_str(r"\\\\"),
            '"' | '`' | '$' => {
                out.push_str(r"\\");
                out.push(c);
            }
            '%' => out.push_str("%%"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exec_quote_plain_and_special() {
        assert_eq!(
            exec_quote("/home/u/.cargo/bin/linkrouter"),
            "/home/u/.cargo/bin/linkrouter"
        );
        assert_eq!(
            exec_quote("/home/u/Meus Apps/lr"),
            "\"/home/u/Meus Apps/lr\""
        );
        assert_eq!(exec_quote("/a b/$x"), r#""/a b/\\$x""#);
    }

    #[test]
    fn desktop_entry_is_registered_for_web() {
        let e = desktop_entry("/usr/bin/linkrouter");
        assert!(e.contains("Exec=/usr/bin/linkrouter %u"));
        assert!(e.contains("MimeType=x-scheme-handler/http;x-scheme-handler/https;"));
        assert!(e.contains("Categories=Network;WebBrowser;"));
    }
}
