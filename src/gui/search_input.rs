use crate::gui::theme::Theme;
use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, KeyDownEvent, MouseButton, SharedString,
    Window, div, prelude::*, px,
};

#[derive(Debug, Clone)]
pub enum SearchInputEvent {
    Changed,
    Submitted,
}

/// Compact single-line text input for Audit search and Snapshot naming.
pub struct SearchInput {
    id: SharedString,
    focus_handle: FocusHandle,
    value: String,
    placeholder: SharedString,
    theme: Theme,
}

impl EventEmitter<SearchInputEvent> for SearchInput {}

impl Focusable for SearchInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl SearchInput {
    pub fn new(
        id: impl Into<SharedString>,
        placeholder: impl Into<SharedString>,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            id: id.into(),
            focus_handle: cx.focus_handle(),
            value: String::new(),
            placeholder: placeholder.into(),
            theme,
        }
    }

    pub fn text(&self) -> &str {
        &self.value
    }

    pub fn set_placeholder(&mut self, placeholder: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.placeholder = placeholder.into();
        cx.notify();
    }

    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        if !self.value.is_empty() {
            self.value.clear();
            cx.emit(SearchInputEvent::Changed);
            cx.notify();
        }
    }

    pub fn set_text(&mut self, value: impl Into<String>, cx: &mut Context<Self>) {
        let next = value.into();
        if self.value != next {
            self.value = next;
            cx.emit(SearchInputEvent::Changed);
            cx.notify();
        }
    }

    fn handle_key_down(&mut self, ev: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        let ctrl = ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform;

        if ctrl {
            if key.eq_ignore_ascii_case("v")
                && let Some(item) = cx.read_from_clipboard()
                && let Some(text) = item.text()
            {
                let clean: String = text.chars().filter(|c| !c.is_control()).collect();
                if !clean.is_empty() {
                    self.value.push_str(&clean);
                    cx.emit(SearchInputEvent::Changed);
                    cx.notify();
                }
            }
            return;
        }

        match key {
            "backspace" => {
                if self.value.pop().is_some() {
                    cx.emit(SearchInputEvent::Changed);
                    cx.notify();
                }
            }
            "escape" => {
                self.clear(cx);
            }
            "enter" => {
                cx.emit(SearchInputEvent::Submitted);
            }
            _ => {
                if let Some(ch) = &ev.keystroke.key_char {
                    let clean: String = ch.chars().filter(|c| !c.is_control()).collect();
                    if !clean.is_empty() {
                        self.value.push_str(&clean);
                        cx.emit(SearchInputEvent::Changed);
                        cx.notify();
                    }
                }
            }
        }
    }
}

impl Render for SearchInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let focused = self.focus_handle.is_focused(window);
        let has_text = !self.value.is_empty();
        let display_text: SharedString = if has_text {
            if focused {
                format!("{}|", self.value).into()
            } else {
                self.value.clone().into()
            }
        } else {
            self.placeholder.clone()
        };

        div()
            .id(self.id.clone())
            .track_focus(&self.focus_handle)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.focus_handle.focus(window, cx);
                    cx.notify();
                }),
            )
            .on_key_down(cx.listener(Self::handle_key_down))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .h(px(32.0))
            .px(px(10.0))
            .rounded(px(6.0))
            .bg(t.input_bg)
            .border_1()
            .border_color(if focused { t.accent } else { t.border })
            .cursor_text()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(13.0))
                    .text_color(if has_text { t.text_primary } else { t.text_muted })
                    .child(display_text),
            )
            .when(has_text, |el| {
                el.child(
                    div()
                        .id(SharedString::from(format!("{}-clear", self.id)))
                        .flex_shrink_0()
                        .px(px(5.0))
                        .py(px(1.0))
                        .rounded(px(4.0))
                        .text_size(px(11.0))
                        .text_color(t.text_muted)
                        .hover(|s| s.bg(t.card_hover).text_color(t.text_primary))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.clear(cx);
                        }))
                        .child("×"),
                )
            })
    }
}
