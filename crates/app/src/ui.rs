//! Peças comuns às janelas em GPUI: abertura da janela, cores e navegadores com ícone.

use std::{borrow::Cow, cell::Cell, path::Path, rc::Rc, sync::Arc};

use gpui::{
    AnyElement, App, Application, AssetSource, Bounds, Entity, FontWeight, Hsla, ObjectFit, Pixels,
    Render, SharedString, Size, StyledImage, TitlebarOptions, Window, WindowAppearance,
    WindowBounds, WindowOptions, div, img, prelude::*, px, rgb, rgba,
};
use linkrouter_core::{Error, browsers::Browser, icons};

const TITLE: &str = "Link Router";

const CHECK_SVG: &str = include_str!("../assets/check.svg");

struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        Ok((path == "check.svg").then_some(Cow::Borrowed(CHECK_SVG.as_bytes())))
    }

    fn list(&self, _path: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

pub fn has_display() -> bool {
    ["WAYLAND_DISPLAY", "DISPLAY"]
        .iter()
        .any(|v| std::env::var_os(v).is_some_and(|s| !s.is_empty()))
}

pub fn is_dark(window: &Window) -> bool {
    matches!(
        window.appearance(),
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    )
}

/// Mensagem curta para mostrar ao lado de um campo de regex (só a última linha do erro).
pub fn regex_error(e: &Error) -> String {
    match e {
        Error::InvalidRegex { source, .. } => {
            let text = source.to_string();
            let line = text.lines().last().unwrap_or_default();
            format!("Regex inválida: {}", line.trim_start_matches("error: "))
        }
        other => other.to_string(),
    }
}

/// Abre uma janela com a view criada por `build` e bloqueia até ela ser fechada.
/// Devolve `false` se não foi possível mostrar a janela.
pub fn run_window<V: Render>(
    size: Size<Pixels>,
    resizable: bool,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) -> bool {
    let opened = Rc::new(Cell::new(false));
    let opened_flag = opened.clone();

    // Sem GPU/Vulkan o GPUI dá panic ao abrir a janela; isso vira "indisponível".
    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        Application::new()
            .with_assets(Assets)
            .run(move |cx: &mut App| {
                cx.on_window_closed(|cx| {
                    if cx.windows().is_empty() {
                        cx.quit();
                    }
                })
                .detach();

                crate::text_input::bind_keys(cx);
                let bounds = Bounds::centered(None, size, cx);
                let opened = cx.open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(bounds)),
                        titlebar: Some(TitlebarOptions {
                            title: Some(TITLE.into()),
                            ..Default::default()
                        }),
                        app_id: Some("linkrouter".into()),
                        is_resizable: resizable,
                        is_minimizable: resizable,
                        window_min_size: Some(size),
                        ..Default::default()
                    },
                    move |window, cx| {
                        window.set_window_title(TITLE);
                        build(window, cx)
                    },
                );
                match opened {
                    Ok(_) => {
                        opened_flag.set(true);
                        cx.activate(true);
                    }
                    Err(e) => {
                        eprintln!("linkrouter: não consegui abrir a janela: {e:#}");
                        cx.quit();
                    }
                }
            });
    }));

    ran.is_ok() && opened.get()
}

pub struct Entry {
    pub desktop_id: String,
    pub name: SharedString,
    icon: Option<Arc<Path>>,
    initial: SharedString,
}

impl Entry {
    pub fn new(b: &Browser) -> Self {
        Self {
            desktop_id: b.desktop_id.clone(),
            name: b.name.clone().into(),
            icon: b.icon.as_deref().and_then(icons::find).map(Into::into),
            initial: b
                .name
                .chars()
                .next()
                .map(|c| c.to_uppercase().to_string())
                .unwrap_or_default()
                .into(),
        }
    }

    /// Ícone do navegador; sem ícone, a inicial do nome.
    pub fn icon(&self, p: &Palette) -> AnyElement {
        self.icon_sized(p, 32.0)
    }

    pub fn icon_sized(&self, p: &Palette, side: f32) -> AnyElement {
        let placeholder = {
            let (soft, accent, initial) = (p.accent_soft, p.accent, self.initial.clone());
            move || {
                div()
                    .flex_none()
                    .size(px(side))
                    .rounded(px(side / 4.0))
                    .bg(soft)
                    .text_color(accent)
                    .font_weight(FontWeight::BOLD)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(initial.clone())
                    .into_any_element()
            }
        };
        match &self.icon {
            Some(path) => img(path.clone())
                .size(px(side))
                .flex_none()
                .object_fit(ObjectFit::Contain)
                .with_loading(placeholder.clone())
                .with_fallback(placeholder)
                .into_any_element(),
            None => placeholder(),
        }
    }
}

pub struct Palette {
    pub bg: Hsla,
    pub card: Hsla,
    pub border: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    pub accent_soft: Hsla,
    pub chip: Hsla,
}

impl Palette {
    /// Usa as cores do esquema do Plasma (`kdeglobals`), para a janela parecer nativa;
    /// sem elas, cai numa paleta clara/escura conforme a aparência informada pelo sistema.
    pub fn new(dark: bool) -> Self {
        Self::from_kde().unwrap_or_else(|| Self::builtin(dark))
    }

    fn from_kde() -> Option<Self> {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config"))
            })?;
        let content = std::fs::read_to_string(config.join("kdeglobals")).ok()?;
        let color = |section: &str, key: &str| kde_color(&content, section, key);
        let text = color("Colors:Window", "ForegroundNormal")?;
        let accent = color("Colors:Selection", "BackgroundNormal")
            .or_else(|| color("Colors:Window", "DecorationFocus"))?;
        Some(Self {
            bg: color("Colors:Window", "BackgroundNormal")?,
            card: color("Colors:View", "BackgroundNormal")?,
            border: text.opacity(0.16),
            muted: color("Colors:Window", "ForegroundInactive")?,
            accent_soft: accent.opacity(0.2),
            chip: text.opacity(0.1),
            text,
            accent,
        })
    }

    fn builtin(dark: bool) -> Self {
        let accent = rgb(0x3b82f6).into();
        if dark {
            Self {
                bg: rgb(0x1b1d21).into(),
                card: rgb(0x24272c).into(),
                border: rgb(0x33373d).into(),
                text: rgb(0xe8eaed).into(),
                muted: rgb(0x8d939c).into(),
                accent,
                accent_soft: rgba(0x3b82f630).into(),
                chip: rgb(0x2f3338).into(),
            }
        } else {
            Self {
                bg: rgb(0xf4f5f7).into(),
                card: rgb(0xffffff).into(),
                border: rgb(0xdfe2e7).into(),
                text: rgb(0x1c1f24).into(),
                muted: rgb(0x6b7280).into(),
                accent,
                accent_soft: rgba(0x3b82f61f).into(),
                chip: rgb(0xe8eaee).into(),
            }
        }
    }
}

/// Lê `Chave=R,G,B` de uma seção `[Secao]` do `kdeglobals`.
fn kde_color(content: &str, section: &str, key: &str) -> Option<Hsla> {
    let header = format!("[{section}]");
    let mut inside = false;
    for line in content.lines().map(str::trim) {
        if line.starts_with('[') {
            inside = line == header;
        } else if inside && let Some(v) = line.strip_prefix(key).and_then(|r| r.strip_prefix('=')) {
            let mut c = v.split(',').map(|n| n.trim().parse::<u8>());
            let (r, g, b) = (c.next()?.ok()?, c.next()?.ok()?, c.next()?.ok()?);
            return Some(rgb(u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)).into());
        }
    }
    None
}
