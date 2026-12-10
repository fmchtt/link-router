//! Janela de configurações (aberta quando o linkrouter roda sem URL): mostra as regras
//! salvas e permite adicionar, editar e remover.

use gpui::{
    AnyElement, Context, ElementId, Entity, Focusable, FontWeight, KeyDownEvent, SharedString,
    Window, div, prelude::*, px, rgb, size,
};
use linkrouter_core::{
    browsers,
    config::{self, Config, Rule},
};

use crate::{
    text_input::TextInput,
    ui::{self, Entry, Palette},
};

const WIDTH: f32 = 680.0;
const HEIGHT: f32 = 620.0;
const DANGER: u32 = 0xda4453;

/// Abre a janela e bloqueia até ela ser fechada. `false` se não deu para mostrá-la.
pub fn run() -> bool {
    let entries: Vec<Entry> = browsers::discover().iter().map(Entry::new).collect();
    ui::run_window(size(px(WIDTH), px(HEIGHT)), true, move |window, cx| {
        let palette = Palette::new(ui::is_dark(window));
        let input = cx.new(|cx| {
            TextInput::new(
                "Regex aplicada à URL completa, ou um link/domínio para gerar",
                palette.clone(),
                cx,
            )
        });
        input.focus_handle(cx).focus(window);
        cx.new(|_| Manager::new(palette, entries, input))
    })
}

struct Manager {
    palette: Palette,
    entries: Vec<Entry>,
    config: Config,
    input: Entity<TextInput>,
    /// Índice em `entries` do navegador da regra no formulário.
    selected: usize,
    /// Regra sendo editada; `None` = o formulário cria uma nova.
    editing: Option<Rule>,
    error: Option<SharedString>,
}

impl Manager {
    fn new(palette: Palette, entries: Vec<Entry>, input: Entity<TextInput>) -> Self {
        let mut this = Self {
            palette,
            entries,
            config: Config::default(),
            input,
            selected: 0,
            editing: None,
            error: None,
        };
        this.reload();
        this.selected = this.default_browser();
        this
    }

    /// Relê o arquivo: um link clicado com a janela aberta também pode gravar nele.
    fn reload(&mut self) {
        match Config::load() {
            Ok(config) => self.config = config,
            Err(e) => self.error = Some(e.to_string().into()),
        }
    }

    fn default_browser(&self) -> usize {
        let fallback = self.config.fallback.as_deref();
        self.entries
            .iter()
            .position(|e| Some(e.desktop_id.as_str()) == fallback)
            .unwrap_or(0)
    }

    fn clear_form(&mut self, cx: &mut Context<Self>) {
        self.editing = None;
        self.error = None;
        self.input.update(cx, |i, cx| i.set_content("", cx));
        cx.notify();
    }

    fn fail(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.error = Some(message.into());
        cx.notify();
    }

    /// Troca o link ou domínio digitado no campo pela regex sugerida para ele.
    fn generate(&mut self, cx: &mut Context<Self>) {
        let text = self.input.read(cx).content();
        match Rule::from_link(&text, "") {
            Ok(rule) => {
                self.error = None;
                self.input
                    .update(cx, |i, cx| i.set_content(&rule.pattern, cx));
                cx.notify();
            }
            Err(_) => self.fail(
                "Digite um link ou domínio no campo, por exemplo github.com",
                cx,
            ),
        }
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let text = self.input.read(cx).content();
        // uma regex vazia casaria com qualquer URL
        if text.trim().is_empty() {
            return self.fail("Digite a regex da regra", cx);
        }
        let Some(browser) = self.entries.get(self.selected) else {
            return self.fail("Nenhum navegador encontrado", cx);
        };
        let rule = match Rule::new(&text, &browser.desktop_id) {
            Ok(rule) => rule,
            Err(e) => return self.fail(ui::regex_error(&e), cx),
        };
        let editing = self.editing.clone();
        let saved = Config::update(|c| match &editing {
            Some(old) => c.replace_rule(old, rule),
            None => {
                c.add_rule(rule);
                true
            }
        });
        match saved {
            Ok(true) => {
                self.clear_form(cx);
                self.reload();
            }
            Ok(false) => self.fail("Já existe outra regra com essa regex", cx),
            Err(e) => self.fail(e.to_string(), cx),
        }
    }

    fn edit(&mut self, rule: Rule, window: &mut Window, cx: &mut Context<Self>) {
        // navegador desinstalado: mantém a seleção atual
        if let Some(i) = self
            .entries
            .iter()
            .position(|e| e.desktop_id == rule.browser)
        {
            self.selected = i;
        }
        self.input
            .update(cx, |i, cx| i.set_content(&rule.pattern, cx));
        self.input.focus_handle(cx).focus(window);
        self.editing = Some(rule);
        self.error = None;
        cx.notify();
    }

    fn remove(&mut self, rule: &Rule, cx: &mut Context<Self>) {
        // procura pela regra em si: o índice na tela pode estar desatualizado
        let removed = Config::update(|c| {
            if let Some(i) = c.rules.iter().position(|r| r == rule) {
                c.remove_rule(i);
            }
        });
        if self.editing.as_ref() == Some(rule) {
            self.clear_form(cx);
        }
        match removed {
            Ok(()) => self.reload(),
            Err(e) => self.error = Some(e.to_string().into()),
        }
        cx.notify();
    }

    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev.keystroke.key.as_str() {
            "enter" => self.submit(cx),
            "escape" if self.editing.is_some() => self.clear_form(cx),
            "escape" => window.remove_window(),
            _ => {}
        }
    }

    fn rule_row(&self, ix: usize, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let rule = self.config.rules[ix].clone();
        let invalid = Rule::new(&rule.pattern, &rule.browser).is_err();
        let editing = self.editing.as_ref() == Some(&rule);
        let entry = self.entries.iter().find(|e| e.desktop_id == rule.browser);
        let browser = div()
            .flex()
            .items_center()
            .gap_2()
            .text_xs()
            .text_color(p.muted)
            .when_some(entry, |d, e| {
                d.child(e.icon_sized(p, 16.)).child(e.name.clone())
            })
            .when(entry.is_none(), |d| {
                d.child(format!("{} (não instalado)", rule.browser))
            })
            .when(invalid, |d| {
                d.child(div().text_color(rgb(DANGER)).child("regex inválida"))
            });
        let (to_edit, to_remove) = (rule.clone(), rule.clone());
        div()
            .flex_none()
            .px_3()
            .py_2()
            .flex()
            .items_center()
            .gap_3()
            .rounded(px(10.))
            .bg(p.card)
            .border_1()
            .border_color(if editing { p.accent } else { p.border })
            .child(
                div()
                    .flex_none()
                    .w(px(20.))
                    .text_xs()
                    .text_color(p.muted)
                    .child(format!("{}", ix + 1)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().truncate().text_sm().child(rule.pattern.clone()))
                    .child(browser),
            )
            .child(button(("edit", ix), "Editar", false, p).on_click(
                cx.listener(move |this, _, window, cx| this.edit(to_edit.clone(), window, cx)),
            ))
            .child(
                button(("remove", ix), "Remover", false, p)
                    .on_click(cx.listener(move |this, _, _, cx| this.remove(&to_remove, cx))),
            )
            .into_any_element()
    }

    fn browser_chip(&self, ix: usize, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let e = &self.entries[ix];
        let selected = ix == self.selected;
        div()
            .id(("browser", ix))
            .flex_none()
            .h(px(34.))
            .px_2p5()
            .flex()
            .items_center()
            .gap_2()
            .rounded(px(8.))
            .border_1()
            .border_color(if selected { p.accent } else { p.border })
            .bg(if selected { p.accent_soft } else { p.card })
            .cursor_pointer()
            .text_sm()
            .child(e.icon_sized(p, 18.))
            .child(e.name.clone())
            .on_click(cx.listener(move |this, _, _, cx| {
                this.selected = ix;
                cx.notify();
            }))
            .into_any_element()
    }
}

/// `primary` destaca a ação principal do formulário.
fn button(
    id: impl Into<ElementId>,
    label: &'static str,
    primary: bool,
    p: &Palette,
) -> gpui::Stateful<gpui::Div> {
    let hover = p.accent_soft;
    div()
        .id(id)
        .flex_none()
        .h(px(30.))
        .px_3()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(7.))
        .text_sm()
        .cursor_pointer()
        // o GPUI dá panic se `hover` for definido duas vezes no mesmo elemento
        .map(|b| {
            if primary {
                b.bg(p.accent)
                    .text_color(gpui::white())
                    .hover(|s| s.opacity(0.9))
            } else {
                b.bg(p.chip).hover(move |s| s.bg(hover))
            }
        })
        .child(label)
}

impl Render for Manager {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette.clone();

        let fallback = match self.config.fallback.as_deref() {
            Some(id) => self
                .entries
                .iter()
                .find(|e| e.desktop_id == id)
                .map_or_else(|| id.to_owned(), |e| e.name.to_string()),
            None => "o primeiro navegador detectado".to_owned(),
        };
        let header = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Configurações"),
            )
            .child(
                div()
                    .truncate()
                    .text_xs()
                    .text_color(p.muted)
                    .child(shown_path(&config::config_path())),
            )
            .child(div().text_xs().text_color(p.muted).child(format!(
                "Sem regra e sem como perguntar, abre em: {fallback}"
            )));

        let rows: Vec<_> = (0..self.config.rules.len())
            .map(|i| self.rule_row(i, &p, cx))
            .collect();
        let list = div()
            .id("rules")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_1p5()
            .overflow_y_scroll()
            .when(rows.is_empty(), |l| {
                l.child(
                    div()
                        .py_4()
                        .text_sm()
                        .text_color(p.muted)
                        .child("Nenhuma regra salva. Adicione a primeira abaixo."),
                )
            })
            .children(rows);

        let chips: Vec<_> = (0..self.entries.len())
            .map(|i| self.browser_chip(i, &p, cx))
            .collect();
        let editing = self.editing.is_some();
        let form = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap_2()
            .child(section(if editing {
                "Editar regra"
            } else {
                "Nova regra"
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(self.input.clone()))
                    .child(
                        button("generate", "Gerar de link/domínio", false, &p)
                            .on_click(cx.listener(|this, _, _, cx| this.generate(cx))),
                    ),
            )
            .child(div().flex().flex_wrap().gap_1p5().children(chips))
            .when_some(self.error.clone(), |f, e| {
                f.child(div().text_xs().text_color(rgb(DANGER)).child(e))
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .when(editing, |d| {
                        d.child(
                            button("cancel", "Cancelar", false, &p)
                                .on_click(cx.listener(|this, _, _, cx| this.clear_form(cx))),
                        )
                    })
                    .child(
                        button(
                            "submit",
                            if editing { "Salvar" } else { "Adicionar" },
                            true,
                            &p,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
                    ),
            );

        div()
            .on_key_down(cx.listener(Self::on_key))
            .size_full()
            .p_5()
            .flex()
            .flex_col()
            .gap_3()
            .bg(p.bg)
            .text_color(p.text)
            .child(header)
            .child(section("Regras (a primeira que casar vence)"))
            .child(list)
            .child(form)
    }
}

/// Caminho com `~` no lugar da pasta pessoal, mais curto e legível.
fn shown_path(path: &std::path::Path) -> String {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    match home.as_deref().and_then(|h| path.strip_prefix(h).ok()) {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

fn section(title: &'static str) -> impl IntoElement {
    div()
        .flex_none()
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .child(title)
}
