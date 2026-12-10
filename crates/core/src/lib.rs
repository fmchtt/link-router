//! Núcleo do linkrouter. Não depende de nenhuma UI, então é testável isoladamente.

pub mod browsers;
pub mod config;
pub mod error;
pub mod icons;
pub mod launcher;
pub mod matcher;

pub use error::{Error, Result};

/// ID do `.desktop` do próprio linkrouter. Nunca é listado como navegador,
/// senão ele poderia abrir links nele mesmo (loop infinito).
pub const SELF_DESKTOP_ID: &str = "linkrouter.desktop";
