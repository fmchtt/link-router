mod install;
#[cfg(feature = "gui")]
mod manager;
mod picker;
#[cfg(feature = "gui")]
mod text_input;
#[cfg(feature = "gui")]
mod ui;

use std::{io::Write, process::ExitCode};

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use linkrouter_core::{
    Error,
    browsers::{self, Browser},
    config::{self, Config, Rule},
    launcher,
    matcher::{self, Router},
};

/// Como `println!`, mas sem panic quando a saída fecha antes (`linkrouter rules | head`).
macro_rules! out {
    ($($arg:tt)*) => {{
        let _ = writeln!(std::io::stdout(), $($arg)*);
    }};
}

#[derive(Parser)]
#[command(
    name = "linkrouter",
    version,
    about = "Abre cada link no navegador certo. Registrado como handler de http/https, \
             recebe a URL, consulta as regras e abre no navegador mapeado; \
             se não houver regra, pergunta qual usar. Sem argumentos, abre as configurações."
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,

    /// URL a abrir (é o que o sistema passa quando o linkrouter é o handler padrão)
    url: Option<String>,
}

#[derive(Subcommand)]
enum Command {
    /// Registra o linkrouter como navegador padrão (http/https)
    Install,
    /// Remove o registro e restaura o navegador padrão anterior
    Uninstall,
    /// Lista os navegadores detectados nos arquivos .desktop
    Browsers,
    /// Lista as regras, em ordem de prioridade
    Rules,
    /// Adiciona uma regra: uma regex aplicada à URL completa
    Add {
        /// Expressão regular ou, com --domain, um link ou domínio (ex.: github.com)
        pattern: String,
        /// Navegador: ID do .desktop ou parte do nome (ex.: zen, firefox)
        browser: String,
        /// Gera a regex do link ou domínio informado: protocolo e host seguidos de `.*`
        #[arg(long, alias = "link")]
        domain: bool,
    },
    /// Remove a regra de número N (veja `linkrouter rules`)
    Remove { number: usize },
    /// Mostra o que aconteceria ao abrir uma URL, sem abrir nada
    Test { url: String },
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            // `{e:#}` repetiria a causa quando a própria mensagem já a inclui
            let mut msg = e.to_string();
            for cause in e.chain().skip(1).map(|c| c.to_string()) {
                if !msg.contains(&cause) {
                    msg = format!("{msg}: {cause}");
                }
            }
            eprintln!("linkrouter: {msg}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    match (cli.command, cli.url) {
        (Some(cmd), _) => run_command(cmd),
        (None, Some(url)) => open_url(&url),
        (None, None) => open_settings(),
    }
}

fn run_command(cmd: Command) -> Result<()> {
    match cmd {
        Command::Install => install::install(),
        Command::Uninstall => install::uninstall(),
        Command::Browsers => {
            let list = browsers::discover();
            if list.is_empty() {
                out!("Nenhum navegador encontrado.");
            }
            for b in list {
                out!("{:<32} {}", b.desktop_id, b.name);
            }
            Ok(())
        }
        Command::Rules => {
            let cfg = Config::load()?;
            if cfg.rules.is_empty() {
                out!("Nenhuma regra. Adicione com: linkrouter add --domain github.com zen");
            }
            for (i, r) in cfg.rules.iter().enumerate() {
                out!("{:>3}. {}  ->  {}", i + 1, r.pattern, r.browser);
            }
            Ok(())
        }
        Command::Add {
            pattern,
            browser,
            domain,
        } => {
            let list = browsers::discover();
            let b = browsers::resolve(&list, &browser)?;
            let rule = if domain {
                Rule::from_link(&pattern, &b.desktop_id)?
            } else {
                Rule::new(&pattern, &b.desktop_id)?
            };
            out!("{}  ->  {} ({})", rule.pattern, b.name, b.desktop_id);
            Config::update(|c| c.add_rule(rule))?;
            Ok(())
        }
        Command::Remove { number } => {
            let removed = Config::update(|c| number.checked_sub(1).and_then(|i| c.remove_rule(i)))?;
            match removed {
                Some(r) => out!("Removida: {} -> {}", r.pattern, r.browser),
                None => bail!("não existe a regra {number} (veja `linkrouter rules`)"),
            }
            Ok(())
        }
        Command::Test { url } => {
            let cfg = Config::load()?;
            let (router, errors) = Router::new_lenient(&cfg.rules);
            for (i, e) in errors {
                eprintln!("regra {} inválida (ignorada): {e}", i + 1);
            }
            match router.resolve(&url) {
                Some(r) => out!("{}  ->  {}", r.pattern, r.browser),
                None => {
                    out!("Nenhuma regra casa. O linkrouter perguntaria o navegador.");
                    if let Some(p) = matcher::suggest_regex(&url) {
                        out!("Regex sugerida para salvar: {p}");
                    }
                }
            }
            Ok(())
        }
    }
}

/// Caminho principal, executado a cada link clicado. Casar a regra e abrir o
/// navegador não depende de nenhuma UI, então o caso comum é rápido.
fn open_url(url: &str) -> Result<()> {
    let cfg = Config::load().unwrap_or_else(|e| {
        eprintln!("linkrouter: {e}");
        Config::default()
    });
    let list = browsers::discover();
    if list.is_empty() {
        bail!("nenhum navegador encontrado nos arquivos .desktop");
    }

    let (router, errors) = Router::new_lenient(&cfg.rules);
    for (i, e) in errors {
        eprintln!("linkrouter: regra {} ignorada: {e}", i + 1);
    }

    if let Some(rule) = router.resolve(url) {
        match find(&list, &rule.browser) {
            // um programa que sumiu do disco não pode derrubar o clique: cai no seletor
            Some(b) => match launcher::launch(b, url) {
                Ok(()) => return Ok(()),
                Err(e @ Error::InvalidUrl(_)) => return Err(e.into()),
                Err(e) => eprintln!(
                    "linkrouter: não consegui abrir em `{}` (regra `{}`): {e}; perguntando",
                    b.desktop_id, rule.pattern
                ),
            },
            None => eprintln!(
                "linkrouter: o navegador `{}` da regra `{}` não está instalado; perguntando",
                rule.browser, rule.pattern
            ),
        }
    }

    let pattern = matcher::suggest_regex(url);
    let request = picker::Request {
        url,
        browsers: &list,
        pattern: pattern.as_deref(),
        preselect: cfg.fallback.as_deref(),
    };
    match picker::pick(&request) {
        picker::Outcome::Cancel => Ok(()),
        picker::Outcome::Unavailable => {
            let preferred = cfg.fallback.as_deref().and_then(|id| find(&list, id));
            launch_any(&list, preferred, url)
        }
        picker::Outcome::Open { browser, remember } => {
            let b = find(&list, &browser).context("navegador escolhido sumiu")?;
            launcher::launch(b, url)?;
            // Salva depois de abrir, para o link não esperar o disco.
            if let Some(pattern) = remember {
                let saved = Rule::new(&pattern, &b.desktop_id)
                    .and_then(|rule| Config::update(|c| c.add_rule(rule)));
                if let Err(e) = saved {
                    eprintln!("linkrouter: não consegui salvar a regra: {e}");
                }
            }
            Ok(())
        }
    }
}

/// Aberto sem URL (menu de aplicativos ou terminal): janela de configurações.
/// Sem tela ou sem a feature `gui`, mostra a config no terminal.
fn open_settings() -> Result<()> {
    #[cfg(feature = "gui")]
    if ui::has_display() && manager::run() {
        return Ok(());
    }
    out!("Config: {}\n", config::config_path().display());
    run_command(Command::Rules)?;
    out!("\nVeja os demais comandos com: linkrouter --help");
    Ok(())
}

/// Abre no navegador preferido e, se ele falhar, no primeiro outro que funcionar.
fn launch_any(list: &[Browser], preferred: Option<&Browser>, url: &str) -> Result<()> {
    let others = list
        .iter()
        .filter(|b| preferred.is_none_or(|p| p.desktop_id != b.desktop_id));
    let mut last = None;
    for b in preferred.into_iter().chain(others) {
        match launcher::launch(b, url) {
            Ok(()) => return Ok(()),
            // URL recusada: nenhum navegador a aceitaria
            Err(e @ Error::InvalidUrl(_)) => return Err(e.into()),
            Err(e) => {
                eprintln!("linkrouter: não consegui abrir em `{}`: {e}", b.desktop_id);
                last = Some(e);
            }
        }
    }
    Err(last.map_or_else(
        || anyhow::anyhow!("nenhum navegador encontrado"),
        Into::into,
    ))
}

fn find<'a>(list: &'a [Browser], desktop_id: &str) -> Option<&'a Browser> {
    list.iter().find(|b| b.desktop_id == desktop_id)
}
