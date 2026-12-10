//! Testes ponta a ponta do binário, com HOME/XDG isolados e "navegadores" falsos
//! (scripts que gravam os argumentos recebidos num arquivo).

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output},
    thread::sleep,
    time::{Duration, Instant},
};

struct Env {
    root: tempfile::TempDir,
}

impl Env {
    /// Cria dois navegadores falsos (`zen.desktop` e `firefox.desktop`) e uma config.
    fn new(config: &str) -> Self {
        let root = tempfile::tempdir().unwrap();
        let apps = root.path().join("data/applications");
        fs::create_dir_all(&apps).unwrap();
        fs::create_dir_all(root.path().join("config/linkrouter")).unwrap();

        for (id, name) in [("zen", "Zen Browser"), ("firefox", "Firefox")] {
            let script = root.path().join(format!("{id}.sh"));
            let log = root.path().join(format!("{id}.log"));
            fs::write(
                &script,
                format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\n", log.display()),
            )
            .unwrap();
            fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
            fs::write(
                apps.join(format!("{id}.desktop")),
                format!(
                    "[Desktop Entry]\nType=Application\nName={name}\nExec={} --new-tab %u\n\
                     MimeType=x-scheme-handler/https;\n",
                    script.display()
                ),
            )
            .unwrap();
        }
        fs::write(root.path().join("config/linkrouter/config.toml"), config).unwrap();
        Self { root }
    }

    fn run(&self, args: &[&str]) -> Output {
        self.run_with(args, &[])
    }

    fn run_with(&self, args: &[&str], extra_env: &[(&str, &str)]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_linkrouter"))
            .args(args)
            .env_clear()
            // Sem WAYLAND_DISPLAY/DISPLAY o seletor fica "indisponível" e o fluxo sem
            // regra cai no `fallback`; `LINKROUTER_TEST_PICK` responde no lugar da janela.
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.root.path().join("home"))
            .env("XDG_CONFIG_HOME", self.root.path().join("config"))
            .env("XDG_DATA_HOME", self.root.path().join("data"))
            .env("XDG_DATA_DIRS", self.root.path().join("empty"))
            .envs(extra_env.iter().copied())
            .output()
            .unwrap()
    }

    fn log(&self, id: &str) -> PathBuf {
        self.root.path().join(format!("{id}.log"))
    }

    fn wait_for(&self, id: &str) -> Option<String> {
        wait_file(&self.log(id))
    }
}

fn wait_file(path: &Path) -> Option<String> {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if let Ok(s) = fs::read_to_string(path)
            && !s.is_empty()
        {
            return Some(s);
        }
        sleep(Duration::from_millis(25));
    }
    None
}

const CONFIG: &str = r#"
[[rule]]
kind = "regex"
pattern = '^https://github\.com/minha-org/'
browser = "zen.desktop"

[[rule]]
kind = "domain"
pattern = "github.com"
browser = "firefox.desktop"
"#;

#[test]
fn known_domain_opens_in_mapped_browser() {
    let env = Env::new(CONFIG);
    let out = env.run(&["https://gist.github.com/torvalds/x?a=1&b=2"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let args = env.wait_for("firefox").expect("firefox não foi chamado");
    assert_eq!(
        args,
        "--new-tab\nhttps://gist.github.com/torvalds/x?a=1&b=2\n"
    );
    assert!(!env.log("zen").exists());
}

#[test]
fn regex_rule_has_priority_over_domain_rule() {
    let env = Env::new(CONFIG);
    env.run(&["https://github.com/minha-org/repo"]);
    assert!(
        env.wait_for("zen").is_some(),
        "zen deveria abrir o link da org"
    );
    assert!(!env.log("firefox").exists());
}

#[test]
fn option_like_url_is_never_passed_to_browser() {
    let env = Env::new("");
    let out = env.run(&["--help"]); // clap trata como flag dele; não chega a navegador algum
    assert!(out.status.success());
    let out = env.run(&["--", "--new-window"]);
    assert!(!out.status.success());
    sleep(Duration::from_millis(300));
    assert!(!env.log("zen").exists() && !env.log("firefox").exists());
}

#[test]
fn no_rule_without_dialog_uses_fallback_browser() {
    // Sem display => seletor indisponível => usa `fallback` da config.
    let env = Env::new("fallback = \"zen.desktop\"\n");
    let out = env.run(&["https://example.org/page"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        env.wait_for("zen").unwrap(),
        "--new-tab\nhttps://example.org/page\n"
    );
}

// usa o gancho LINKROUTER_TEST_PICK, que só existe em builds de debug
#[cfg(debug_assertions)]
#[test]
fn picked_browser_opens_and_remember_saves_the_suggested_regex() {
    let env = Env::new("");
    let out = env.run_with(
        &["https://git.github.com/abc/abc123"],
        &[("LINKROUTER_TEST_PICK", "zen.desktop,remember")],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        env.wait_for("zen").unwrap(),
        "--new-tab\nhttps://git.github.com/abc/abc123\n"
    );

    // protocolo e host exatos, com fronteira depois do host
    let rules = String::from_utf8(env.run(&["rules"]).stdout).unwrap();
    assert!(
        rules.contains(r"^https://git\.github\.com(:[0-9]*)?([/?#].*)?$  ->  zen.desktop"),
        "{rules}"
    );
    // vale para o mesmo host, mas não para outros
    let hit = |url: &str| String::from_utf8(env.run(&["test", url]).stdout).unwrap();
    assert!(hit("https://git.github.com/outra/coisa").contains("zen.desktop"));
    assert!(hit("https://notgit.github.com/").contains("Nenhuma regra"));
    assert!(hit("http://git.github.com/").contains("Nenhuma regra"));
    assert!(hit("https://git.github.com.evil.io/").contains("Nenhuma regra"));
    assert!(hit("https://gitxgithub.com/").contains("Nenhuma regra"));
}

// usa o gancho LINKROUTER_TEST_PICK, que só existe em builds de debug
#[cfg(debug_assertions)]
#[test]
fn edited_regex_from_the_picker_is_what_gets_saved() {
    let env = Env::new("");
    env.run_with(
        &["https://git.github.com/abc/abc123"],
        &[(
            "LINKROUTER_TEST_PICK",
            r"firefox.desktop,remember=^https://git\.github\.com/abc/",
        )],
    );
    assert!(env.wait_for("firefox").is_some());
    let rules = String::from_utf8(env.run(&["rules"]).stdout).unwrap();
    assert!(
        rules.contains(r"^https://git\.github\.com/abc/  ->  firefox.desktop"),
        "{rules}"
    );
}

// usa o gancho LINKROUTER_TEST_PICK, que só existe em builds de debug
#[cfg(debug_assertions)]
#[test]
fn picked_browser_without_remember_saves_nothing_and_cancel_opens_nothing() {
    let env = Env::new("");
    env.run_with(
        &["https://example.org/a"],
        &[("LINKROUTER_TEST_PICK", "firefox.desktop")],
    );
    assert!(env.wait_for("firefox").is_some());
    let rules = String::from_utf8(env.run(&["rules"]).stdout).unwrap();
    assert!(rules.contains("Nenhuma regra"), "{rules}");

    let out = env.run_with(
        &["https://example.org/b"],
        &[("LINKROUTER_TEST_PICK", "cancel")],
    );
    assert!(out.status.success());
    sleep(Duration::from_millis(300));
    assert!(!env.log("zen").exists());
}

#[test]
fn cli_add_rules_test_and_remove() {
    let env = Env::new("");
    let ok = |args: &[&str]| {
        let o = env.run(args);
        assert!(
            o.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        String::from_utf8_lossy(&o.stdout).into_owned()
    };

    let added = ok(&["add", "--domain", "https://www.Reddit.com/r/rust", "zen"]);
    assert!(
        added.contains(r"^https://www\.reddit\.com(:[0-9]*)?([/?#].*)?$"),
        "{added}"
    );
    ok(&["add", r"^https://youtube\.com/watch", "firefox"]);

    let rules = ok(&["rules"]);
    assert!(
        rules.contains(r"^https://www\.reddit\.com(:[0-9]*)?([/?#].*)?$  ->  zen.desktop"),
        "{rules}"
    );
    assert!(
        rules.contains(r"^https://youtube\.com/watch  ->  firefox.desktop"),
        "{rules}"
    );

    assert!(ok(&["test", "https://www.reddit.com/r/rust/x"]).contains("zen.desktop"));
    let none = ok(&["test", "https://old.reddit.com/a"]);
    assert!(none.contains("Nenhuma regra"), "{none}");
    assert!(
        none.contains(r"^https://old\.reddit\.com(:[0-9]*)?([/?#].*)?$"),
        "{none}"
    );

    // navegador inexistente e regex inválida são recusados e não gravam nada
    assert!(!env.run(&["add", "a\\.com", "opera"]).status.success());
    assert!(!env.run(&["add", "(oops", "zen"]).status.success());
    assert!(!ok(&["rules"]).contains("opera"));
    assert!(!ok(&["rules"]).contains("(oops"));

    ok(&["remove", "1"]);
    assert!(!ok(&["rules"]).contains("reddit"));
    assert!(!env.run(&["remove", "9"]).status.success());
}

#[test]
fn no_arguments_without_display_prints_the_saved_rules() {
    let env = Env::new(CONFIG);
    let out = env.run(&[]);
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("config.toml"), "{text}");
    assert!(text.contains("minha-org"), "{text}");
}

const DEAD: &str = "[Desktop Entry]\nType=Application\nName=Morto\n\
                     Exec=/nao/existe/navegador %u\nMimeType=x-scheme-handler/https;\n";

#[test]
fn rule_browser_that_vanished_from_disk_does_not_break_the_click() {
    let env = Env::new(
        "fallback = \"zen.desktop\"\n[[rule]]\npattern = '^https://a\\.com'\nbrowser = \"dead.desktop\"\n",
    );
    fs::write(env.root.path().join("data/applications/dead.desktop"), DEAD).unwrap();
    let out = env.run(&["https://a.com/x"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // sem tela para perguntar, cai no fallback
    assert_eq!(env.wait_for("zen").unwrap(), "--new-tab\nhttps://a.com/x\n");
    assert!(String::from_utf8_lossy(&out.stderr).contains("dead.desktop"));
}

#[test]
fn dead_fallback_tries_the_other_browsers() {
    let env = Env::new("fallback = \"dead.desktop\"\n");
    fs::write(env.root.path().join("data/applications/dead.desktop"), DEAD).unwrap();
    let out = env.run(&["https://b.com/"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        env.wait_for("firefox").unwrap(),
        "--new-tab\nhttps://b.com/\n"
    );
}

#[test]
fn desktop_with_missing_try_exec_is_not_listed() {
    let env = Env::new("");
    fs::write(
        env.root.path().join("data/applications/ghost.desktop"),
        format!("{DEAD}TryExec=/nao/existe/navegador\n"),
    )
    .unwrap();
    let out = String::from_utf8(env.run(&["browsers"]).stdout).unwrap();
    assert!(!out.contains("ghost.desktop"), "{out}");
    assert!(out.contains("zen.desktop"), "{out}");
}

#[test]
fn closed_stdout_does_not_panic() {
    let env = Env::new(CONFIG);
    let mut child = Command::new(env!("CARGO_BIN_EXE_linkrouter"))
        .arg("rules")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("XDG_CONFIG_HOME", env.root.path().join("config"))
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take()); // leitor fecha antes de a saída ser escrita
    let out = child.wait_with_output().unwrap();
    assert!(!String::from_utf8_lossy(&out.stderr).contains("panicked"));
}

#[test]
fn browsers_command_lists_discovered_and_skips_self() {
    let env = Env::new("");
    fs::write(
        env.root.path().join("data/applications/linkrouter.desktop"),
        "[Desktop Entry]\nType=Application\nName=Link Router\nExec=lr %u\nMimeType=x-scheme-handler/https;\n",
    )
    .unwrap();
    let out = String::from_utf8(env.run(&["browsers"]).stdout).unwrap();
    assert!(
        out.contains("zen.desktop") && out.contains("firefox.desktop"),
        "{out}"
    );
    assert!(!out.contains("linkrouter.desktop"), "{out}");
}
