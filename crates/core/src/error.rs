use std::{io, path::PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("erro de E/S em {}: {source}", path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error("config inválida em {}: {source}", path.display())]
    ParseConfig {
        path: PathBuf,
        #[source]
        source: toml::de::Error,
    },

    #[error("falha ao serializar a config: {0}")]
    Serialize(#[from] toml::ser::Error),

    #[error("regex inválida `{pattern}`: {source}")]
    InvalidRegex {
        pattern: String,
        #[source]
        source: regex::Error,
    },

    #[error("domínio inválido: `{0}`")]
    InvalidDomain(String),

    #[error("URL recusada: `{0}`")]
    InvalidUrl(String),

    #[error("o navegador `{0}` não tem um comando executável no .desktop")]
    NoExec(String),

    #[error("{0}")]
    Browser(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
