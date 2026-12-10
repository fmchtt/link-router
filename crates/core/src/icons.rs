//! Localiza o arquivo de imagem do campo `Icon` de um `.desktop`.
//!
//! Segue o essencial da spec de temas de ícones do freedesktop: caminho absoluto,
//! ou nome procurado no tema atual, no `hicolor` e em `pixmaps`. Prefere PNG em
//! tamanho de sobra para a interface (64, 128...) e usa SVG como último recurso.

use std::{
    env, fs,
    path::{Path, PathBuf},
};

use crate::browsers::applications_dirs;

/// Tamanhos de PNG, do mais desejável (nítido sem ser pesado) ao menos.
const PNG_SIZES: [u32; 7] = [64, 128, 48, 96, 256, 32, 512];

/// Resolve o ícone no sistema atual (tema configurado no KDE, diretórios XDG e Flatpak).
pub fn find(icon: &str) -> Option<PathBuf> {
    let bases: Vec<PathBuf> = applications_dirs()
        .iter()
        .filter_map(|d| d.parent().map(Path::to_path_buf))
        .collect();
    find_in(icon, &bases, current_theme().as_deref())
}

/// `bases` são diretórios de dados (`/usr/share`, `~/.local/share`...), que contêm
/// `icons/` e `pixmaps/`.
pub fn find_in(icon: &str, bases: &[PathBuf], theme: Option<&str>) -> Option<PathBuf> {
    if icon.is_empty() {
        return None;
    }
    if Path::new(icon).is_absolute() {
        return Path::new(icon).is_file().then(|| icon.into());
    }
    // Alguns .desktop trazem o nome com extensão (`Icon=firefox.png`).
    let name = ["png", "svg"]
        .iter()
        .find_map(|e| icon.strip_suffix(&format!(".{e}")))
        .unwrap_or(icon);

    let themes = theme.into_iter().chain(["hicolor"]);
    for theme in themes {
        for base in bases {
            if let Some(found) = in_theme(&base.join("icons").join(theme), name) {
                return Some(found);
            }
        }
    }
    bases.iter().find_map(|base| {
        ["png", "svg"]
            .iter()
            .map(|e| base.join("pixmaps").join(format!("{name}.{e}")))
            .find(|p| p.is_file())
    })
}

/// Cobre os dois layouts em uso: `64x64/apps/` (hicolor) e `apps/64/` (Breeze).
fn in_theme(dir: &Path, name: &str) -> Option<PathBuf> {
    if !dir.is_dir() {
        return None;
    }
    let png = format!("{name}.png");
    let svg = format!("{name}.svg");
    let sized = PNG_SIZES.iter().flat_map(|s| {
        [
            dir.join(format!("{s}x{s}/apps")).join(&png),
            dir.join(format!("apps/{s}")).join(&png),
        ]
    });
    let scalable = [
        dir.join("scalable/apps").join(&svg),
        dir.join("apps/scalable").join(&svg),
    ];
    sized.chain(scalable).find(|p| p.is_file())
}

/// Tema de ícones escolhido no KDE (`[Icons] Theme=` em `kdeglobals`).
fn current_theme() -> Option<String> {
    let config_home = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    theme_from_kdeglobals(&fs::read_to_string(config_home.join("kdeglobals")).ok()?)
}

fn theme_from_kdeglobals(content: &str) -> Option<String> {
    let mut in_icons = false;
    for line in content.lines().map(str::trim) {
        if line.starts_with('[') {
            in_icons = line == "[Icons]";
        } else if in_icons && let Some(v) = line.strip_prefix("Theme=") {
            return Some(v.trim().to_owned()).filter(|v| !v.is_empty());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(path: PathBuf) -> PathBuf {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "x").unwrap();
        path
    }

    #[test]
    fn absolute_path_is_used_when_it_exists() {
        let tmp = tempfile::tempdir().unwrap();
        let file = touch(tmp.path().join("meu.png"));
        assert_eq!(find_in(file.to_str().unwrap(), &[], None), Some(file));
        assert_eq!(find_in("/nao/existe.png", &[], None), None);
    }

    #[test]
    fn prefers_theme_png_over_svg_and_theme_over_hicolor() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().to_path_buf();
        let svg = touch(base.join("icons/hicolor/scalable/apps/zen.svg"));
        assert_eq!(find_in("zen", std::slice::from_ref(&base), None), Some(svg));

        let png = touch(base.join("icons/hicolor/48x48/apps/zen.png"));
        assert_eq!(find_in("zen", std::slice::from_ref(&base), None), Some(png));

        let big = touch(base.join("icons/hicolor/64x64/apps/zen.png"));
        assert_eq!(find_in("zen", std::slice::from_ref(&base), None), Some(big));

        // layout do Breeze (`apps/<tamanho>`) e precedência do tema atual
        let breeze = touch(base.join("icons/breeze/apps/64/zen.png"));
        assert_eq!(
            find_in("zen", std::slice::from_ref(&base), Some("breeze")),
            Some(breeze)
        );
        assert_eq!(
            find_in("zen.png", &[base], None),
            Some(tmp.path().join("icons/hicolor/64x64/apps/zen.png"))
        );
    }

    #[test]
    fn falls_back_to_pixmaps_across_bases() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b) = (tmp.path().join("a"), tmp.path().join("b"));
        fs::create_dir_all(&a).unwrap();
        let pix = touch(b.join("pixmaps/chatgpt.png"));
        assert_eq!(find_in("chatgpt", &[a, b], Some("breeze")), Some(pix));
        assert_eq!(find_in("inexistente", &[tmp.path().into()], None), None);
    }

    #[test]
    fn reads_theme_from_kdeglobals() {
        let c = "[General]\nTheme=errado\n[Icons]\nTheme=breeze-dark\n[KDE]\nx=1\n";
        assert_eq!(theme_from_kdeglobals(c).as_deref(), Some("breeze-dark"));
        assert_eq!(theme_from_kdeglobals("[Icons]\n"), None);
    }
}
