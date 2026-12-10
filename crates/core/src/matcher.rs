use regex::{Regex, RegexBuilder};
use url::Url;

use crate::{
    config::Rule,
    error::{Error, Result},
};

struct Compiled {
    rule: Rule,
    regex: Regex,
}

/// Regras compiladas, prontas para casar contra URLs.
pub struct Router {
    rules: Vec<Compiled>,
}

impl Router {
    /// Falha na primeira regra inválida. Útil para validar na UI/CLI.
    pub fn new(rules: &[Rule]) -> Result<Self> {
        let rules = rules.iter().map(compile).collect::<Result<_>>()?;
        Ok(Self { rules })
    }

    /// Ignora regras inválidas (um erro de digitação no TOML não pode impedir
    /// que o usuário abra links) e devolve os erros junto com o índice da regra.
    pub fn new_lenient(rules: &[Rule]) -> (Self, Vec<(usize, Error)>) {
        let mut ok = Vec::new();
        let mut errors = Vec::new();
        for (i, r) in rules.iter().enumerate() {
            match compile(r) {
                Ok(c) => ok.push(c),
                Err(e) => errors.push((i, e)),
            }
        }
        (Self { rules: ok }, errors)
    }

    /// Primeira regra que casa com a URL, na ordem da lista.
    pub fn resolve(&self, url: &str) -> Option<&Rule> {
        let norm = normalized(url);
        self.rules
            .iter()
            .find(|c| hits(&c.regex, url, norm.as_deref()))
            .map(|c| &c.rule)
    }
}

/// A URL como o navegador a enxerga (esquema e host em minúsculas, IDN em punycode),
/// só quando difere do texto recebido.
fn normalized(url: &str) -> Option<String> {
    let norm = Url::parse(url).ok()?.to_string();
    (norm != url).then_some(norm)
}

fn hits(re: &Regex, url: &str, norm: Option<&str>) -> bool {
    re.is_match(url) || norm.is_some_and(|n| re.is_match(n))
}

/// A regex `pattern` casa com `url`? Mesma regra usada pelo [`Router`].
pub fn pattern_matches(pattern: &str, url: &str) -> Result<bool> {
    let re = compile_regex(pattern)?;
    Ok(hits(&re, url, normalized(url).as_deref()))
}

fn compile(rule: &Rule) -> Result<Compiled> {
    Ok(Compiled {
        rule: rule.clone(),
        regex: compile_regex(&rule.pattern)?,
    })
}

pub fn compile_regex(pattern: &str) -> Result<Regex> {
    RegexBuilder::new(pattern)
        .size_limit(1 << 20)
        .build()
        .map_err(|source| Error::InvalidRegex {
            pattern: pattern.to_owned(),
            source,
        })
}

/// Host de uma URL, para mostrar na tela (minúsculo, sem `www.`, IDN em punycode).
pub fn host_of(url: &str) -> Option<String> {
    let host = Url::parse(url)
        .ok()?
        .host_str()?
        .trim_end_matches('.')
        .to_owned();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    (!host.is_empty()).then(|| host.to_owned())
}

/// Regex sugerida para um link: o protocolo e o host exatos, seguidos de porta, caminho,
/// query ou fragmento (`https://git.github.com/abc/abc123` vira
/// `^https://git\.github\.com(:[0-9]*)?([/?#].*)?$`).
///
/// Aceita também um domínio ou link sem protocolo (`github.com`, `git.github.com/abc`),
/// que casa `http` e `https`. O `^` impede que o host apareça só dentro de outra URL
/// (`?u=https://github.com`); a fronteira depois do host e os pontos escapados impedem
/// hosts parecidos (`github.com.evil.io`, `github.com@evil.io`, `github-com.evil.io`).
pub fn suggest_regex(input: &str) -> Option<String> {
    let input = input.trim();
    let (scheme, rest) = match input.split_once("://") {
        Some((s, r)) if matches!(s.to_ascii_lowercase().as_str(), "http" | "https") => {
            (Some(s.to_ascii_lowercase()), r)
        }
        Some(_) => return None,
        None => (None, input),
    };
    // `mailto:fulano@b.com` não é um domínio (o parser leria `fulano@` como usuário).
    if scheme.is_none() && rest.split(['/', '?', '#']).next()?.contains('@') {
        return None;
    }
    let url = Url::parse(&format!(
        "{}://{rest}",
        scheme.as_deref().unwrap_or("https")
    ))
    .ok()?;
    let host = url.host_str()?.trim_end_matches('.');
    // Só o que pode existir num host: letras, dígitos, `-`, `_`, `.` e IPv6 entre colchetes.
    let valid = !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.:[]".contains(c));
    valid.then(|| {
        let host = host
            .replace('.', r"\.")
            .replace('[', r"\[")
            .replace(']', r"\]");
        format!(
            "^{}://{host}(:[0-9]*)?([/?#].*)?$",
            scheme.as_deref().unwrap_or("https?")
        )
    })
}

/// Regex das versões antigas para uma regra `kind = "domain"`: o domínio e qualquer
/// subdomínio, com ou sem `www.`. Só é usada ao migrar configs antigas.
pub(crate) fn legacy_domain_regex(input: &str) -> Option<String> {
    let s = input.trim();
    let s = s.strip_prefix("*.").unwrap_or(s);
    let url = if s.contains("://") {
        Url::parse(s).ok()?
    } else {
        let url = Url::parse(&format!("http://{s}/")).ok()?;
        // `foo/bar` não é um domínio: o parser aceitaria `foo` e jogaria o resto em path.
        if url.path() != "/" || url.query().is_some() || url.fragment().is_some() {
            return None;
        }
        url
    };
    let host = url.host_str()?.trim_end_matches('.').to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    (!host.is_empty()).then(|| {
        format!(
            r"(?i)^https?://([^/?#\\]*@)?([^/?#\\@:]*\.)?{}\.?(:[0-9]*)?([/?#\\]|$)",
            regex::escape(host)
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn router(rules: &[Rule]) -> Router {
        Router::new(rules).unwrap()
    }

    /// Regra gerada a partir de um link, como o seletor e o `add --domain` fazem.
    fn from_link(link: &str, browser: &str) -> Rule {
        Rule::new(&suggest_regex(link).unwrap(), browser).unwrap()
    }

    #[test]
    fn suggest_regex_keeps_protocol_and_host() {
        let cases = [
            (
                "https://git.github.com/abc/abc123",
                r"^https://git\.github\.com(:[0-9]*)?([/?#].*)?$",
            ),
            (
                "http://Example.ORG:8080/a?b=1#c",
                r"^http://example\.org(:[0-9]*)?([/?#].*)?$",
            ),
            (
                "https://www.bbc.co.uk/news",
                r"^https://www\.bbc\.co\.uk(:[0-9]*)?([/?#].*)?$",
            ),
            (
                "http://localhost:3000/x",
                r"^http://localhost(:[0-9]*)?([/?#].*)?$",
            ),
            (
                "http://192.168.0.10/x",
                r"^http://192\.168\.0\.10(:[0-9]*)?([/?#].*)?$",
            ),
            (
                "http://[::1]:8080/",
                r"^http://\[::1\](:[0-9]*)?([/?#].*)?$",
            ),
            (
                "https://github.com./x",
                r"^https://github\.com(:[0-9]*)?([/?#].*)?$",
            ),
            (
                "https://my-site.com",
                r"^https://my-site\.com(:[0-9]*)?([/?#].*)?$",
            ),
            (
                "https://bücher.de/x",
                r"^https://xn--bcher-kva\.de(:[0-9]*)?([/?#].*)?$",
            ),
            // sem protocolo: aceita http e https
            ("github.com", r"^https?://github\.com(:[0-9]*)?([/?#].*)?$"),
            (
                "git.github.com/abc/abc123",
                r"^https?://git\.github\.com(:[0-9]*)?([/?#].*)?$",
            ),
            (
                "  GitHub.com  ",
                r"^https?://github\.com(:[0-9]*)?([/?#].*)?$",
            ),
        ];
        for (input, want) in cases {
            assert_eq!(suggest_regex(input).as_deref(), Some(want), "{input}");
        }
        for input in [
            "",
            "   ",
            "mailto:a@b.com",
            "ftp://github.com/x",
            "a b.com",
            "https://",
            "*.github.com",
        ] {
            assert_eq!(suggest_regex(input), None, "{input}");
        }
    }

    #[test]
    fn suggested_regex_matches_its_own_link_and_the_same_host_only() {
        for link in [
            "https://git.github.com/abc/abc123",
            "https://www.GitHub.com/x",
            "http://localhost:3000/x",
            "http://[::1]:8080/",
            "https://bücher.de/x",
        ] {
            let pattern = suggest_regex(link).unwrap();
            assert!(pattern_matches(&pattern, link).unwrap(), "{link}");
        }

        let r = router(&[from_link("https://github.com/x", "zen")]);
        for url in [
            "https://github.com",
            "https://github.com/foo/bar?x=1",
            "https://github.com?x=1",
            "https://github.com#topo",
            "https://github.com:8443/",
            "HTTPS://GitHub.com/x",
        ] {
            assert_eq!(
                r.resolve(url).map(|r| r.browser.as_str()),
                Some("zen"),
                "{url}"
            );
        }
        for url in [
            "http://github.com/",
            "https://notgithub.com",
            "https://gist.github.com/x",
            "https://github.com.evil.com/x",
            "https://github.com@evil.com/x",
            "https://github.com:x@evil.com/",
            "https://githubxcom/x",
            "https://github-com.evil.io/",
            "https://example.com/?u=https://github.com",
            "mailto:fulano@github.com",
            "não é url",
        ] {
            assert!(r.resolve(url).is_none(), "{url}");
        }

        // o escape dos pontos vale também para subdomínios
        let sub = router(&[from_link("https://git.github.com/x", "zen")]);
        assert!(sub.resolve("https://git.github.com/").is_some());
        for url in ["https://gitxgithub.com/", "https://git.github.com.evil.io/"] {
            assert!(sub.resolve(url).is_none(), "{url}");
        }
    }

    #[test]
    fn regex_matches_full_url_including_path() {
        let r = router(&[Rule::new(r"^https://github\.com/minha-org/", "zen").unwrap()]);
        assert!(r.resolve("https://github.com/minha-org/repo").is_some());
        assert!(r.resolve("https://github.com/outra-org/repo").is_none());
    }

    #[test]
    fn first_match_wins() {
        let r = router(&[
            Rule::new(r"^https://github\.com/minha-org/", "zen").unwrap(),
            from_link("https://github.com", "firefox"),
        ]);
        assert_eq!(
            r.resolve("https://github.com/minha-org/x").unwrap().browser,
            "zen"
        );
        assert_eq!(
            r.resolve("https://github.com/torvalds/linux")
                .unwrap()
                .browser,
            "firefox"
        );
    }

    #[test]
    fn lenient_router_skips_bad_rules() {
        let rules = vec![
            Rule {
                pattern: "(oops".into(),
                browser: "x".into(),
            },
            from_link("https://ok.com", "y"),
        ];
        let (r, errs) = Router::new_lenient(&rules);
        assert_eq!(errs.len(), 1);
        assert_eq!(errs[0].0, 0);
        assert_eq!(r.resolve("https://ok.com").unwrap().browser, "y");
        assert!(Router::new(&rules).is_err());
    }

    #[test]
    fn legacy_domain_regex_covers_subdomains_and_rejects_junk() {
        let r =
            router(&[Rule::new(&legacy_domain_regex("www.GitHub.com").unwrap(), "zen").unwrap()]);
        for url in [
            "https://github.com",
            "https://www.github.com/",
            "https://GIST.GitHub.com/x",
            "https://user:senha@github.com/",
            "http://a.b.github.com:8080/",
        ] {
            assert!(r.resolve(url).is_some(), "{url}");
        }
        for url in [
            "https://notgithub.com",
            "https://github.com.evil.io",
            "https://github.com:x@evil.io/",
            "https://evil.io/https://github.com",
        ] {
            assert!(r.resolve(url).is_none(), "{url}");
        }
        assert_eq!(legacy_domain_regex("foo/bar"), None);
        assert_eq!(legacy_domain_regex("a b.com"), None);
    }

    #[test]
    fn host_of_is_normalized() {
        assert_eq!(
            host_of("https://WWW.Git.GitHub.com/x").as_deref(),
            Some("git.github.com")
        );
        assert_eq!(host_of("mailto:a@b.com"), None);
    }
}
