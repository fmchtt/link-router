use std::{
    env,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{
    error::{Error, Result},
    matcher::{compile_regex, legacy_domain_regex, suggest_regex},
};

const APP_DIR: &str = "linkrouter";

/// Toda regra é uma regex aplicada à URL completa.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "StoredRule")]
pub struct Rule {
    pub pattern: String,
    /// ID do `.desktop` do navegador (ex.: `zen.desktop`).
    pub browser: String,
}

impl Rule {
    /// Cria uma regra, validando que a regex compila.
    pub fn new(pattern: &str, browser: &str) -> Result<Self> {
        compile_regex(pattern)?;
        Ok(Self {
            pattern: pattern.to_owned(),
            browser: browser.to_owned(),
        })
    }

    /// Gera a regex sugerida para um link ou domínio (veja [`suggest_regex`]):
    /// `https://git.github.com/abc` vira `^https://git.github.com.*`.
    pub fn from_link(link: &str, browser: &str) -> Result<Self> {
        let pattern = suggest_regex(link).ok_or_else(|| Error::InvalidDomain(link.to_owned()))?;
        Self::new(&pattern, browser)
    }
}

/// Formato lido do TOML. Versões antigas gravavam `kind = "domain" | "regex"`.
#[derive(Deserialize)]
struct StoredRule {
    kind: Option<String>,
    pattern: String,
    browser: String,
}

impl From<StoredRule> for Rule {
    fn from(r: StoredRule) -> Self {
        let pattern = match r.kind.as_deref() {
            // Mantém o comportamento antigo (domínio e subdomínios). Um domínio impossível
            // de converter vira uma regex que não compila: a regra é ignorada com aviso,
            // em vez de casar URLs que não deveria.
            Some("domain") => legacy_domain_regex(&r.pattern)
                .unwrap_or_else(|| format!("(domínio inválido: {}", r.pattern)),
            _ => r.pattern,
        };
        Self {
            pattern,
            browser: r.browser,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Navegador usado quando não há regra e a UI de escolha não está disponível.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fallback: Option<String>,

    /// Navegador padrão antes do `install`, restaurado pelo `uninstall`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_default: Option<String>,

    /// Regras em ordem de prioridade: a primeira que casar vence.
    #[serde(rename = "rule", skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<Rule>,
}

impl Config {
    /// Adiciona a regra no fim da lista. Se já existe uma regra com a mesma regex,
    /// apenas troca o navegador dela (mantendo a posição).
    pub fn add_rule(&mut self, rule: Rule) {
        match self.rules.iter_mut().find(|r| r.pattern == rule.pattern) {
            Some(existing) => existing.browser = rule.browser,
            None => self.rules.push(rule),
        }
    }

    /// Troca `old` por `new` na mesma posição (se `old` sumiu, adiciona no fim).
    /// Recusa, devolvendo `false`, se outra regra já usa a regex de `new`.
    pub fn replace_rule(&mut self, old: &Rule, new: Rule) -> bool {
        let index = self.rules.iter().position(|r| r == old);
        let taken = self
            .rules
            .iter()
            .enumerate()
            .any(|(i, r)| Some(i) != index && r.pattern == new.pattern);
        if taken {
            return false;
        }
        match index {
            Some(i) => self.rules[i] = new,
            None => self.rules.push(new),
        }
        true
    }

    pub fn remove_rule(&mut self, index: usize) -> Option<Rule> {
        (index < self.rules.len()).then(|| self.rules.remove(index))
    }

    pub fn load() -> Result<Self> {
        Self::load_from(&config_path())
    }

    /// Arquivo inexistente equivale a uma config vazia.
    pub fn load_from(path: &Path) -> Result<Self> {
        match fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).map_err(|source| Error::ParseConfig {
                path: path.to_owned(),
                source,
            }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(source) => Err(Error::Io {
                path: path.to_owned(),
                source,
            }),
        }
    }

    /// Escrita atômica: grava num temporário no mesmo diretório e renomeia.
    pub fn save_to(&self, path: &Path) -> Result<()> {
        let dir = path.parent().unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(dir).map_err(io_err(dir))?;
        let body = toml::to_string_pretty(self)?;
        let tmp = dir.join(format!(".config.toml.{}.tmp", std::process::id()));
        let write = || -> io::Result<()> {
            let mut f = fs::File::create(&tmp)?;
            f.write_all(body.as_bytes())?;
            f.sync_all()
        };
        write().map_err(io_err(&tmp))?;
        fs::rename(&tmp, path).map_err(io_err(path))
    }

    /// Lê, altera e grava a config sob um lock exclusivo (flock), para que dois
    /// links clicados ao mesmo tempo não se atropelem.
    pub fn update<T>(f: impl FnOnce(&mut Config) -> T) -> Result<T> {
        Self::update_at(&config_path(), f)
    }

    pub fn update_at<T>(path: &Path, f: impl FnOnce(&mut Config) -> T) -> Result<T> {
        let dir = path.parent().unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(dir).map_err(io_err(dir))?;
        let lock_path = dir.join("config.lock");
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&lock_path)
            .map_err(io_err(&lock_path))?;
        lock.lock().map_err(io_err(&lock_path))?;

        let mut cfg = Self::load_from(path)?;
        let out = f(&mut cfg);
        cfg.save_to(path)?;
        Ok(out) // o lock é liberado quando `lock` sai de escopo
    }
}

/// `$XDG_CONFIG_HOME` (só se for absoluto, como manda a especificação XDG) ou `~/.config`.
pub fn xdg_config_home() -> Option<PathBuf> {
    env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
}

pub fn config_dir() -> PathBuf {
    xdg_config_home()
        .unwrap_or_else(|| PathBuf::from(".config"))
        .join(APP_DIR)
}

pub fn config_path() -> PathBuf {
    config_dir().join("config.toml")
}

fn io_err(path: &Path) -> impl FnOnce(io::Error) -> Error + '_ {
    move |source| Error::Io {
        path: path.to_owned(),
        source,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_is_empty_config() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = Config::load_from(&dir.path().join("nope.toml")).unwrap();
        assert_eq!(cfg, Config::default());
    }

    #[test]
    fn roundtrip_and_format() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub/config.toml");
        let mut cfg = Config {
            fallback: Some("firefox.desktop".into()),
            ..Default::default()
        };
        cfg.add_rule(Rule::from_link("https://www.GitHub.com/x", "zen.desktop").unwrap());
        cfg.add_rule(Rule::new(r"^https?://meet\.google\.com/", "firefox.desktop").unwrap());
        cfg.save_to(&path).unwrap();

        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("[[rule]]"), "{text}");
        assert!(!text.contains("kind"), "{text}");
        assert_eq!(Config::load_from(&path).unwrap(), cfg);
    }

    #[test]
    fn add_rule_replaces_browser_in_place() {
        let mut cfg = Config::default();
        cfg.add_rule(Rule::from_link("https://a.com", "x.desktop").unwrap());
        cfg.add_rule(Rule::from_link("https://b.com", "x.desktop").unwrap());
        cfg.add_rule(Rule::from_link("https://A.com/y", "y.desktop").unwrap());
        assert_eq!(cfg.rules.len(), 2);
        assert_eq!(cfg.rules[0].browser, "y.desktop");
    }

    #[test]
    fn replace_rule_keeps_position_and_refuses_duplicates() {
        let rule = |p: &str| Rule::new(p, "x").unwrap();
        let mut cfg = Config {
            rules: vec![rule("a"), rule("b")],
            ..Default::default()
        };
        assert!(cfg.replace_rule(&rule("a"), rule("c")));
        assert_eq!(cfg.rules, [rule("c"), rule("b")]);
        assert!(!cfg.replace_rule(&rule("c"), rule("b")));
        assert_eq!(cfg.rules, [rule("c"), rule("b")]);
        assert!(cfg.replace_rule(&rule("sumiu"), rule("d")));
        assert_eq!(cfg.rules, [rule("c"), rule("b"), rule("d")]);
    }

    #[test]
    fn invalid_rules_are_rejected() {
        assert!(Rule::from_link("", "x.desktop").is_err());
        assert!(Rule::from_link("mailto:a@b.com", "x.desktop").is_err());
        assert!(Rule::new("(unclosed", "x.desktop").is_err());
    }

    #[test]
    fn old_domain_rules_are_migrated_to_regex() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(
            &path,
            "[[rule]]\nkind = \"domain\"\npattern = \"google.com\"\nbrowser = \"a\"\n\
             [[rule]]\nkind = \"regex\"\npattern = '^https://x/'\nbrowser = \"b\"\n\
             [[rule]]\nkind = \"domain\"\npattern = \"foo/bar\"\nbrowser = \"c\"\n",
        )
        .unwrap();
        Config::update_at(&path, |_| ()).unwrap();

        let cfg = Config::load_from(&path).unwrap();
        let legacy = legacy_domain_regex("google.com").unwrap();
        assert_eq!(cfg.rules[0], Rule::new(&legacy, "a").unwrap());
        assert_eq!(cfg.rules[1], Rule::new("^https://x/", "b").unwrap());
        // o domínio inválido não pode virar uma regex que casa alguma coisa
        assert!(Rule::new(&cfg.rules[2].pattern, "c").is_err());
        assert!(!fs::read_to_string(&path).unwrap().contains("kind"));
    }

    #[test]
    fn update_is_persisted_and_corrupt_file_is_not_clobbered() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        Config::update_at(&path, |c| {
            c.add_rule(Rule::from_link("https://a.com", "x.desktop").unwrap())
        })
        .unwrap();
        assert_eq!(Config::load_from(&path).unwrap().rules.len(), 1);

        fs::write(&path, "isto não é toml [[[").unwrap();
        assert!(Config::update_at(&path, |_| ()).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "isto não é toml [[[");
    }
}
