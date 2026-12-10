//! Janela do seletor em GPUI.

use std::{cell::RefCell, rc::Rc};

use gpui::{
    App, Context, Entity, FontWeight, KeyDownEvent, ScrollHandle, SharedString, Window, div,
    prelude::*, px, rgb, size, svg,
};
use linkrouter_core::matcher;

use super::{Outcome, Request};
use crate::{
    text_input::TextInput,
    ui::{self, Entry, Palette},
};

const WIDTH: f32 = 520.0;
const DANGER: u32 = 0xda4453;
const ROW_H: f32 = 52.0;
const ROW_GAP: f32 = 4.0;
const VISIBLE_ROWS: usize = 6;

/// Abre a janela e bloqueia até o usuário escolher ou fechar.
pub fn run(req: &Request) -> Outcome {
    let entries: Vec<Entry> = req.browsers.iter().map(Entry::new).collect();
    let selected = req
        .preselect
        .and_then(|id| req.browsers.iter().position(|b| b.desktop_id == id))
        .unwrap_or(0);
    let url = req.url.to_owned();
    let pattern = req.pattern.map(str::to_owned);
    let host = matcher::host_of(req.url);

    let rows = entries.len().min(VISIBLE_ROWS) as f32;
    let list_h = rows * ROW_H + (rows - 1.0).max(0.0) * ROW_GAP;
    // campo (36) + checkbox (44) + aviso (16) + dica (16) + 3 espaçamentos de 10
    let footer_h = if pattern.is_some() { 142.0 } else { 16.0 };
    // padding (2 × 20) + cabeçalho + espaçamentos (2 × 16) + lista + rodapé
    let height = 40.0 + 54.0 + 32.0 + list_h + footer_h;

    let result = Rc::new(RefCell::new(Outcome::Cancel));
    let out = result.clone();

    let shown = ui::run_window(size(px(WIDTH), px(height)), false, move |window, cx| {
        let palette = Palette::new(ui::is_dark(window));
        let focus = cx.focus_handle();
        focus.focus(window);
        let input = pattern.map(|pattern| {
            cx.new(|cx| {
                let mut input =
                    TextInput::new("Regex que escolhe o navegador", palette.clone(), cx);
                input.set_content(&pattern, cx);
                input
            })
        });
        cx.new(|cx| {
            // Mexer no texto da regex indica que o usuário quer salvá-la.
            if let Some(input) = &input {
                cx.observe(input, |this: &mut Picker, input, cx| {
                    let text = input.read(cx).content();
                    if text != this.last_text {
                        this.last_text = text;
                        this.remember = true;
                        cx.notify();
                    }
                })
                .detach();
            }
            Picker {
                palette,
                entries,
                url: url.into(),
                host: host.unwrap_or_default().into(),
                last_text: input
                    .as_ref()
                    .map(|i| i.read(cx).content())
                    .unwrap_or_default(),
                input,
                selected,
                remember: false,
                focus,
                scroll: ScrollHandle::new(),
                out,
            }
        })
    });

    if !shown {
        return Outcome::Unavailable;
    }
    result.replace(Outcome::Cancel)
}

struct Picker {
    palette: Palette,
    entries: Vec<Entry>,
    url: SharedString,
    host: SharedString,
    /// Campo com a regex a salvar; `None` quando o link não permite sugerir uma.
    input: Option<Entity<TextInput>>,
    last_text: SharedString,
    selected: usize,
    remember: bool,
    focus: gpui::FocusHandle,
    scroll: ScrollHandle,
    out: Rc<RefCell<Outcome>>,
}

/// Situação da regex do campo em relação ao link.
enum Check {
    Ok,
    /// Regex válida, mas que não casa com este link.
    NoMatch,
    Empty,
    Invalid(String),
}

impl Picker {
    fn typing(&self, window: &Window, cx: &App) -> bool {
        self.input
            .as_ref()
            .is_some_and(|i| i.read(cx).focus.is_focused(window))
    }

    fn check(&self, cx: &App) -> Check {
        let Some(input) = &self.input else {
            return Check::Ok;
        };
        let text = input.read(cx).content();
        if text.trim().is_empty() {
            return Check::Empty;
        }
        match matcher::pattern_matches(&text, &self.url) {
            Ok(true) => Check::Ok,
            Ok(false) => Check::NoMatch,
            Err(e) => Check::Invalid(ui::regex_error(&e)),
        }
    }

    fn choose(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.entries.get(ix) else {
            return;
        };
        let mut remember = None;
        if let (true, Some(input)) = (self.remember, &self.input) {
            // regex inválida: o aviso já está na tela, e a janela continua aberta
            if matches!(self.check(cx), Check::Invalid(_) | Check::Empty) {
                return cx.notify();
            }
            remember = Some(input.read(cx).content().to_string());
        }
        *self.out.borrow_mut() = Outcome::Open {
            browser: e.desktop_id.clone(),
            remember,
        };
        window.remove_window();
    }

    fn select(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.selected != ix {
            self.selected = ix;
            self.scroll.scroll_to_item(ix);
            cx.notify();
        }
    }

    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let n = self.entries.len();
        let k = &ev.keystroke;
        if k.modifiers.control || k.modifiers.alt || k.modifiers.platform {
            return;
        }
        // com o foco no campo, dígitos e espaço são texto
        let typing = self.typing(window, cx);
        match k.key.as_str() {
            "escape" if typing => window.focus(&self.focus),
            "escape" => window.remove_window(),
            "enter" => self.choose(self.selected, window, cx),
            "down" => self.select((self.selected + 1) % n, cx),
            "up" => self.select((self.selected + n - 1) % n, cx),
            "tab" => {
                if let Some(input) = &self.input {
                    let target = if typing {
                        self.focus.clone()
                    } else {
                        input.read(cx).focus.clone()
                    };
                    window.focus(&target);
                }
            }
            "space" if !typing && self.input.is_some() => {
                self.remember = !self.remember;
                cx.notify();
            }
            d if !typing => {
                if let Some(ix) = d.parse::<usize>().ok().and_then(|v| v.checked_sub(1))
                    && ix < n.min(9)
                {
                    self.choose(ix, window, cx);
                }
            }
            _ => {}
        }
    }

    fn row(&self, ix: usize, p: &Palette, cx: &mut Context<Self>) -> gpui::AnyElement {
        let e = &self.entries[ix];
        let selected = ix == self.selected;
        div()
            .id(("row", ix))
            .flex_none()
            .h(px(ROW_H))
            .px_3()
            .flex()
            .items_center()
            .gap_3()
            .rounded(px(10.))
            .border_1()
            .border_color(if selected {
                p.accent
            } else {
                gpui::transparent_black()
            })
            .bg(if selected {
                p.accent_soft
            } else {
                gpui::transparent_black()
            })
            .cursor_pointer()
            .on_mouse_move(cx.listener(move |this, _, _, cx| this.select(ix, cx)))
            .on_click(cx.listener(move |this, _, window, cx| this.choose(ix, window, cx)))
            .child(e.icon(p))
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .text_base()
                    .font_weight(FontWeight::MEDIUM)
                    .child(e.name.clone()),
            )
            .when(ix < 9, |row| {
                row.child(
                    div()
                        .flex_none()
                        .min_w(px(20.))
                        .h(px(20.))
                        .px_1p5()
                        .rounded(px(5.))
                        .bg(p.chip)
                        .text_xs()
                        .text_color(p.muted)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(format!("{}", ix + 1)),
                )
            })
            .into_any_element()
    }

    fn remember_box(&self, p: &Palette, cx: &mut Context<Self>) -> gpui::AnyElement {
        let checked = self.remember;
        let browser = self.entries[self.selected].name.clone();
        div()
            .id("remember")
            .flex_none()
            .h(px(44.))
            .px_3()
            .flex()
            .items_center()
            .gap_3()
            .rounded(px(10.))
            .bg(p.card)
            .border_1()
            .border_color(p.border)
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| {
                this.remember = !this.remember;
                cx.notify();
            }))
            .child(
                div()
                    .flex_none()
                    .size(px(18.))
                    .rounded(px(5.))
                    .border_1()
                    .border_color(if checked { p.accent } else { p.muted })
                    .bg(if checked {
                        p.accent
                    } else {
                        gpui::transparent_black()
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(checked, |b| {
                        b.child(
                            svg()
                                .path("check.svg")
                                .size(px(12.))
                                .text_color(gpui::white()),
                        )
                    }),
            )
            .child(div().flex_1().truncate().text_sm().child(format!(
                "Sempre abrir links que casem com a regex no {browser}"
            )))
            .into_any_element()
    }
}

impl Render for Picker {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette.clone();

        let header = div()
            .flex_none()
            .h(px(54.))
            .flex()
            .flex_col()
            .justify_center()
            .gap_0p5()
            .child(
                div()
                    .truncate()
                    .text_xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(if self.host.is_empty() {
                        "Abrir link com…".into()
                    } else {
                        self.host.clone()
                    }),
            )
            .child(
                div()
                    .truncate()
                    .text_xs()
                    .text_color(p.muted)
                    .child(self.url.clone()),
            );

        let rows: Vec<_> = (0..self.entries.len())
            .map(|i| self.row(i, &p, cx))
            .collect();
        let list = div()
            .id("list")
            .flex()
            .flex_col()
            .gap(px(ROW_GAP))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .children(rows);

        let (note, note_color) = match self.check(cx) {
            Check::Invalid(msg) => (msg, rgb(DANGER).into()),
            Check::Empty if self.remember => ("Digite a regex".to_owned(), rgb(DANGER).into()),
            Check::NoMatch => ("Esta regex não casa com o link atual".to_owned(), p.muted),
            _ => (String::new(), p.muted),
        };
        let hint = if self.input.is_some() {
            "Enter abre  ·  Tab edita a regex  ·  Espaço marca “sempre”  ·  Esc cancela"
        } else {
            "Enter abre  ·  Esc cancela"
        };
        let footer = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap_2p5()
            .when_some(self.input.clone(), |f, input| {
                f.child(input).child(self.remember_box(&p, cx)).child(
                    div()
                        .h(px(16.))
                        .truncate()
                        .text_xs()
                        .text_color(note_color)
                        .child(note),
                )
            })
            .child(
                div()
                    .text_xs()
                    .text_color(p.muted)
                    .flex()
                    .justify_center()
                    .child(hint),
            );

        div()
            .id("root")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev, window, cx| this.on_key(ev, window, cx)))
            .size_full()
            .p_5()
            .flex()
            .flex_col()
            .gap_4()
            .bg(p.bg)
            .text_color(p.text)
            .child(header)
            .child(list)
            .child(footer)
    }
}
