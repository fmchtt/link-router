use std::{
    os::unix::process::CommandExt,
    process::{Command, Stdio},
};

use crate::{
    browsers::Browser,
    error::{Error, Result},
};

/// Abre `url` no navegador, desacoplado do linkrouter (o navegador continua
/// vivo depois que o linkrouter termina) e sem esperar por ele.
pub fn launch(browser: &Browser, url: &str) -> Result<()> {
    // Uma "URL" começando com `-` seria interpretada pelo navegador como opção.
    if url.is_empty() || url.starts_with('-') {
        return Err(Error::InvalidUrl(url.to_owned()));
    }
    let cmd = browser.command(url)?;
    Command::new(&cmd.program)
        .args(&cmd.args)
        .envs(cmd.env)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map(drop)
        .map_err(|source| Error::Io {
            path: cmd.program.into(),
            source,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn rejects_option_like_urls() {
        let b = Browser {
            desktop_id: "x.desktop".into(),
            name: "X".into(),
            exec: "true %u".into(),
            icon: None,
            source: PathBuf::new(),
        };
        assert!(matches!(launch(&b, "--help"), Err(Error::InvalidUrl(_))));
        assert!(matches!(launch(&b, ""), Err(Error::InvalidUrl(_))));
        assert!(launch(&b, "https://example.com").is_ok());
    }
}
