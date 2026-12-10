//! Seletor de navegador: janela em GPUI (`picker/window.rs`) que mostra o link, os
//! navegadores com seus ícones e um campo com a regex a salvar ("sempre abrir").

use linkrouter_core::browsers::Browser;

#[cfg(feature = "gui")]
mod window;

pub enum Outcome {
    /// O usuário fechou a janela: não abrir nada.
    Cancel,
    /// Não há como perguntar (sem tela ou sem a feature `gui`): usar o navegador de fallback.
    Unavailable,
    Open {
        browser: String,
        /// Regex (já validada) a salvar como regra para este navegador, se o usuário pediu.
        remember: Option<String>,
    },
}

#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub struct Request<'a> {
    pub url: &'a str,
    pub browsers: &'a [Browser],
    /// Regex sugerida para o link, que o usuário pode editar; sem ela, o campo e o
    /// checkbox "sempre abrir" não aparecem.
    pub pattern: Option<&'a str>,
    /// Navegador já selecionado ao abrir a janela (ex.: o `fallback` da config).
    pub preselect: Option<&'a str>,
}

pub fn pick(req: &Request) -> Outcome {
    #[cfg(debug_assertions)]
    if let Some(scripted) = scripted(req) {
        return scripted;
    }
    #[cfg(feature = "gui")]
    if crate::ui::has_display() {
        return window::run(req);
    }
    Outcome::Unavailable
}

/// Gancho de teste: `LINKROUTER_TEST_PICK=cancel`, `=<desktop_id>`, `=<desktop_id>,remember`
/// (salva a regex sugerida) ou `=<desktop_id>,remember=<regex>` responde no lugar da janela,
/// para os testes e2e cobrirem o fluxo "sem regra". Só existe em builds de debug: o binário
/// instalado (`--release`) nunca olha essa variável.
#[cfg(debug_assertions)]
fn scripted(req: &Request) -> Option<Outcome> {
    let v = std::env::var("LINKROUTER_TEST_PICK").ok()?;
    let (id, flag) = v.split_once(',').unwrap_or((&v, ""));
    if id == "cancel" || !req.browsers.iter().any(|b| b.desktop_id == id) {
        return Some(Outcome::Cancel);
    }
    let remember = match flag.strip_prefix("remember=") {
        Some(custom) => Some(custom.to_owned()),
        None if flag == "remember" => req.pattern.map(str::to_owned),
        None => None,
    };
    Some(Outcome::Open {
        browser: id.to_owned(),
        remember,
    })
}
