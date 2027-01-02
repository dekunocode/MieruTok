use crate::gui::theme::Theme;
use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, GlobalElementId, Hsla, KeyBinding,
    LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point,
    ShapedLine, SharedString, Style, TextRun, UTF16Selection, UnderlineStyle, Window, actions, div,
    fill, point, prelude::*, px, relative, size,
};
use std::ops::Range;

actions!(
    mierutok_input,
    [
        Backspace,
        Delete,
        Left,
        Right,
        SelectLeft,
        SelectRight,
        SelectAll,
        Home,
        End,
        Paste,
        Cut,
        Copy,
        Submit,
        Escape,
        MoveUp,
        MoveDown,
    ]
);

pub fn register_key_bindings(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, Some("MieruTokInput")),
        KeyBinding::new("delete", Delete, Some("MieruTokInput")),
        KeyBinding::new("left", Left, Some("MieruTokInput")),
        KeyBinding::new("right", Right, Some("MieruTokInput")),
        KeyBinding::new("shift-left", SelectLeft, Some("MieruTokInput")),
        KeyBinding::new("shift-right", SelectRight, Some("MieruTokInput")),
        KeyBinding::new("home", Home, Some("MieruTokInput")),
        KeyBinding::new("end", End, Some("MieruTokInput")),
        KeyBinding::new("ctrl-a", SelectAll, Some("MieruTokInput")),
        KeyBinding::new("ctrl-c", Copy, Some("MieruTokInput")),
        KeyBinding::new("ctrl-v", Paste, Some("MieruTokInput")),
        KeyBinding::new("ctrl-x", Cut, Some("MieruTokInput")),
        KeyBinding::new("enter", Submit, Some("MieruTokInput")),
        KeyBinding::new("escape", Escape, Some("MieruTokInput")),
        KeyBinding::new("up", MoveUp, Some("MieruTokInput")),
        KeyBinding::new("down", MoveDown, Some("MieruTokInput")),
    ]);
}

#[derive(Debug, Clone)]
pub enum SearchInputEvent {
    Changed,
    Submitted,
    Escape,
    ArrowUp,
    ArrowDown,
}

/// IME-capable single-line text input implementing GPUI 0.3.0 `EntityInputHandler`
/// (supports Japanese IME composition, cursor/selection, Ctrl+A/C/X/V, and mouse drag).
pub struct SearchInput {
    id: SharedString,
    focus_handle: FocusHandle,
    content: SharedString,
    placeholder: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    scroll_offset_x: Pixels,
    is_selecting: bool,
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
            content: SharedString::default(),
            placeholder: placeholder.into(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            last_layout: None,
            last_bounds: None,
            scroll_offset_x: px(0.0),
            is_selecting: false,
            theme,
        }
    }

    pub fn text(&self) -> &str {
        self.content.as_ref()
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle, cx);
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
        if !self.content.is_empty() || self.marked_range.is_some() {
            self.content = SharedString::default();
            self.selected_range = 0..0;
            self.selection_reversed = false;
            self.marked_range = None;
            self.scroll_offset_x = px(0.0);
            cx.emit(SearchInputEvent::Changed);
            cx.notify();
        }
    }

    pub fn set_text(&mut self, value: impl Into<String>, cx: &mut Context<Self>) {
        let next = value.into();
        if self.content.as_ref() != next {
            let len = next.len();
            self.content = next.into();
            self.selected_range = len..len;
            self.selection_reversed = false;
            self.marked_range = None;
            self.scroll_offset_x = px(0.0);
            cx.emit(SearchInputEvent::Changed);
            cx.notify();
        }
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn clamp_char_boundary(&self, offset: usize) -> usize {
        let mut idx = offset.min(self.content.len());
        while idx > 0 && !self.content.is_char_boundary(idx) {
            idx -= 1;
        }
        idx
    }

    fn prev_char_boundary(&self, offset: usize) -> usize {
        let clamped = self.clamp_char_boundary(offset);
        self.content[..clamped]
            .char_indices()
            .next_back()
            .map(|(idx, _)| idx)
            .unwrap_or(0)
    }

    fn next_char_boundary(&self, offset: usize) -> usize {
        let clamped = self.clamp_char_boundary(offset);
        self.content[clamped..]
            .chars()
            .next()
            .map(|ch| clamped + ch.len_utf8())
            .unwrap_or(self.content.len())
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        let clamped = self.clamp_char_boundary(offset);
        self.selected_range = clamped..clamped;
        self.selection_reversed = false;
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        let clamped = self.clamp_char_boundary(offset);
        if self.selection_reversed {
            self.selected_range.start = clamped;
        } else {
            self.selected_range.end = clamped;
        }
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        cx.notify();
    }

    fn offset_from_utf16(&self, utf16_offset: usize) -> usize {
        utf16_to_utf8_offset(self.content.as_ref(), utf16_offset)
    }

    fn offset_to_utf16(&self, utf8_offset: usize) -> usize {
        utf8_to_utf16_offset(self.content.as_ref(), utf8_offset)
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        let a = self.offset_from_utf16(range.start);
        let b = self.offset_from_utf16(range.end);
        a.min(b)..a.max(b)
    }

    fn clamp_range(&self, range: &Range<usize>) -> Range<usize> {
        let a = self.clamp_char_boundary(range.start);
        let b = self.clamp_char_boundary(range.end);
        a.min(b)..a.max(b)
    }

    fn index_for_mouse_position(&self, pos: Point<Pixels>) -> usize {
        if self.content.is_empty() {
            return 0;
        }
        let (Some(bounds), Some(line)) = (self.last_bounds.as_ref(), self.last_layout.as_ref())
        else {
            return self.content.len();
        };
        if pos.y < bounds.top() {
            return 0;
        }
        if pos.y > bounds.bottom() {
            return self.content.len();
        }
        let rel_x = pos.x - bounds.left() + self.scroll_offset_x;
        self.clamp_char_boundary(line.closest_index_for_x(rel_x))
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let prev = self.prev_char_boundary(self.cursor_offset());
            self.select_to(prev, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let next = self.next_char_boundary(self.cursor_offset());
            self.select_to(next, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let prev = self.prev_char_boundary(self.cursor_offset());
            self.move_to(prev, cx);
        } else {
            self.move_to(self.selected_range.start, cx);
        }
    }

    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let next = self.next_char_boundary(self.cursor_offset());
            self.move_to(next, cx);
        } else {
            self.move_to(self.selected_range.end, cx);
        }
    }

    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        let prev = self.prev_char_boundary(self.cursor_offset());
        self.select_to(prev, cx);
    }

    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        let next = self.next_char_boundary(self.cursor_offset());
        self.select_to(next, cx);
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.selected_range = 0..self.content.len();
        self.selection_reversed = false;
        cx.notify();
    }

    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
    }

    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.content.len(), cx);
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            return;
        }
        let range = self.clamp_range(&self.selected_range);
        let slice = &self.content[range];
        cx.write_to_clipboard(ClipboardItem::new_string(slice.to_string()));
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            return;
        }
        let range = self.clamp_range(&self.selected_range);
        let slice = self.content[range].to_string();
        cx.write_to_clipboard(ClipboardItem::new_string(slice));
        self.replace_text_in_range(None, "", window, cx);
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .filter(|t| !t.is_empty())
        {
            let clean: String = text
                .chars()
                .map(|c| if matches!(c, '\r' | '\n') { ' ' } else { c })
                .filter(|c| !c.is_control())
                .collect();
            if !clean.is_empty() {
                self.replace_text_in_range(None, &clean, window, cx);
            }
        }
    }

    fn submit(&mut self, _: &Submit, _: &mut Window, cx: &mut Context<Self>) {
        // Guard against firing Submit while Japanese IME composition is active
        if self.marked_range.is_some() {
            return;
        }
        cx.emit(SearchInputEvent::Submitted);
    }

    fn escape(&mut self, _: &Escape, _: &mut Window, cx: &mut Context<Self>) {
        if self.marked_range.take().is_some() {
            cx.notify();
            return;
        }
        cx.emit(SearchInputEvent::Escape);
    }

    fn move_up(&mut self, _: &MoveUp, _: &mut Window, cx: &mut Context<Self>) {
        if self.marked_range.is_some() {
            return;
        }
        cx.emit(SearchInputEvent::ArrowUp);
    }

    fn move_down(&mut self, _: &MoveDown, _: &mut Window, cx: &mut Context<Self>) {
        if self.marked_range.is_some() {
            return;
        }
        cx.emit(SearchInputEvent::ArrowDown);
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        window.focus(&self.focus_handle, cx);
        self.is_selecting = true;
        let idx = self.index_for_mouse_position(event.position);
        if event.modifiers.shift {
            self.select_to(idx, cx);
        } else {
            self.move_to(idx, cx);
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_selecting {
            let idx = self.index_for_mouse_position(event.position);
            self.select_to(idx, cx);
        }
    }
}

impl EntityInputHandler for SearchInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked_range.as_ref().map(|r| self.range_to_utf16(r))
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.marked_range = None;
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let raw_range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone());
        let range = self.clamp_range(&raw_range);

        let clean: String = new_text
            .chars()
            .filter(|c| !matches!(c, '\r' | '\n') && !c.is_control())
            .collect();
        let mut updated = String::with_capacity(self.content.len() + clean.len());
        updated.push_str(&self.content[..range.start]);
        updated.push_str(&clean);
        updated.push_str(&self.content[range.end..]);

        let cursor = range.start + clean.len();
        self.content = updated.into();
        self.selected_range = cursor..cursor;
        self.selection_reversed = false;
        self.marked_range = None;

        cx.emit(SearchInputEvent::Changed);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let raw_range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone());
        let range = self.clamp_range(&raw_range);

        let clean: String = new_text
            .chars()
            .filter(|c| !matches!(c, '\r' | '\n') && !c.is_control())
            .collect();
        let mut updated = String::with_capacity(self.content.len() + clean.len());
        updated.push_str(&self.content[..range.start]);
        updated.push_str(&clean);
        updated.push_str(&self.content[range.end..]);

        self.content = updated.into();
        self.marked_range = if clean.is_empty() {
            None
        } else {
            Some(range.start..range.start + clean.len())
        };
        self.selected_range = new_selected_range_utf16
            .as_ref()
            .map(|r| {
                let a = range.start + utf16_to_utf8_offset(&clean, r.start);
                let b = range.start + utf16_to_utf8_offset(&clean, r.end);
                a.min(b)..a.max(b)
            })
            .unwrap_or_else(|| {
                let c = range.start + clean.len();
                c..c
            });
        self.selection_reversed = false;
        cx.emit(SearchInputEvent::Changed);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let line = self.last_layout.as_ref()?;
        let range = self.range_from_utf16(&range_utf16);
        let start_x = line.x_for_index(range.start);
        let end_x = line.x_for_index(range.end);
        Some(Bounds::from_corners(
            point(bounds.left() + start_x - self.scroll_offset_x, bounds.top()),
            point(bounds.left() + end_x - self.scroll_offset_x, bounds.bottom()),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.offset_to_utf16(self.index_for_mouse_position(point)))
    }
}

struct InputTextElement {
    input: Entity<SearchInput>,
    accent: Hsla,
    selection_bg: Hsla,
    placeholder_color: Hsla,
}

struct InputPrepaint {
    line: Option<ShapedLine>,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
    scroll_offset_x: Pixels,
}

impl Element for InputTextElement {
    type RequestLayoutState = ();
    type PrepaintState = InputPrepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let input = self.input.read(cx);
        let is_empty = input.content.is_empty();
        let selected_range = input.clamp_range(&input.selected_range);
        let cursor_idx = input.clamp_char_boundary(input.cursor_offset());
        let marked_range = input.marked_range.clone();
        let mut scroll_x = input.scroll_offset_x;

        let style = window.text_style();
        let (display_text, text_color) = if is_empty {
            (input.placeholder.clone(), self.placeholder_color)
        } else {
            (input.content.clone(), style.color)
        };

        let base_run = TextRun {
            len: display_text.len(),
            font: style.font(),
            color: text_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };

        let runs = if !is_empty
            && let Some(mk) = marked_range
        {
            let mk_start = input.clamp_char_boundary(mk.start);
            let mk_end = input.clamp_char_boundary(mk.end).max(mk_start);
            vec![
                TextRun {
                    len: mk_start,
                    ..base_run.clone()
                },
                TextRun {
                    len: mk_end.saturating_sub(mk_start),
                    underline: Some(UnderlineStyle {
                        color: Some(self.accent),
                        thickness: px(1.5),
                        wavy: false,
                    }),
                    ..base_run.clone()
                },
                TextRun {
                    len: display_text.len().saturating_sub(mk_end),
                    ..base_run
                },
            ]
            .into_iter()
            .filter(|r| r.len > 0)
            .collect()
        } else {
            vec![base_run]
        };

        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window
            .text_system()
            .shape_line(display_text, font_size, &runs, None);

        let avail_w = (bounds.size.width - px(2.0)).max(px(1.0));
        let cursor_x = if is_empty {
            px(0.0)
        } else {
            line.x_for_index(cursor_idx)
        };

        if is_empty {
            scroll_x = px(0.0);
        } else {
            if cursor_x - scroll_x > avail_w {
                scroll_x = cursor_x - avail_w;
            }
            if cursor_x < scroll_x {
                scroll_x = cursor_x;
            }
            if scroll_x < px(0.0) {
                scroll_x = px(0.0);
            }
        }

        let (selection, cursor) = if selected_range.is_empty() {
            (
                None,
                Some(fill(
                    Bounds::new(
                        point(bounds.left() + cursor_x - scroll_x, bounds.top() + px(2.0)),
                        size(
                            px(2.0),
                            (bounds.bottom() - bounds.top() - px(4.0)).max(px(13.0)),
                        ),
                    ),
                    self.accent,
                )),
            )
        } else {
            let sel_left = (bounds.left() + line.x_for_index(selected_range.start) - scroll_x)
                .max(bounds.left());
            let sel_right = (bounds.left() + line.x_for_index(selected_range.end) - scroll_x)
                .min(bounds.right());
            (
                Some(fill(
                    Bounds::from_corners(
                        point(sel_left, bounds.top() + px(1.0)),
                        point(sel_right.max(sel_left), bounds.bottom() - px(1.0)),
                    ),
                    self.selection_bg,
                )),
                None,
            )
        };

        InputPrepaint {
            line: Some(line),
            cursor,
            selection,
            scroll_offset_x: scroll_x,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );

        let scroll_x = prepaint.scroll_offset_x;
        let line = prepaint.line.take().unwrap();

        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            if let Some(sel) = prepaint.selection.take() {
                window.paint_quad(sel);
            }
            let _ = line.paint(
                point(bounds.origin.x - scroll_x, bounds.origin.y),
                window.line_height(),
                gpui::TextAlign::Left,
                None,
                window,
                cx,
            );
            if focus_handle.is_focused(window)
                && let Some(cursor) = prepaint.cursor.take()
            {
                window.paint_quad(cursor);
            }
        });

        self.input.update(cx, |input, _| {
            input.last_layout = Some(line);
            input.last_bounds = Some(bounds);
            input.scroll_offset_x = scroll_x;
        });
    }
}

impl Render for SearchInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let focused = self.focus_handle.is_focused(window);
        let has_text = !self.content.is_empty();

        div()
            .id(self.id.clone())
            .key_context("MieruTokInput")
            .track_focus(&self.focus_handle)
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::submit))
            .on_action(cx.listener(Self::escape))
            .on_action(cx.listener(Self::move_up))
            .on_action(cx.listener(Self::move_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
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
            .text_size(px(13.0))
            .line_height(px(20.0))
            .text_color(t.text_primary)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .child(InputTextElement {
                        input: cx.entity(),
                        accent: t.accent,
                        selection_bg: t.accent_soft,
                        placeholder_color: t.text_muted,
                    }),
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
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.clear(cx);
                        }))
                        .child("×"),
                )
            })
    }
}

pub fn utf16_to_utf8_offset(s: &str, utf16_offset: usize) -> usize {
    let mut utf8_off = 0;
    let mut utf16_acc = 0;
    for ch in s.chars() {
        if utf16_acc >= utf16_offset {
            break;
        }
        utf16_acc += ch.len_utf16();
        utf8_off += ch.len_utf8();
    }
    utf8_off
}

pub fn utf8_to_utf16_offset(s: &str, utf8_offset: usize) -> usize {
    let mut utf8_acc = 0;
    let mut utf16_acc = 0;
    for ch in s.chars() {
        if utf8_acc >= utf8_offset {
            break;
        }
        utf8_acc += ch.len_utf8();
        utf16_acc += ch.len_utf16();
    }
    utf16_acc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_utf8_conversions_handle_ascii_japanese_and_emoji_surrogate_pairs() {
        // "A" (1B/1u16), "あ" (3B/1u16), "🚀" (4B/2u16), "漢" (3B/1u16)
        let s = "Aあ🚀漢";
        assert_eq!(utf8_to_utf16_offset(s, 0), 0);
        assert_eq!(utf8_to_utf16_offset(s, 1), 1);
        assert_eq!(utf8_to_utf16_offset(s, 4), 2);
        assert_eq!(utf8_to_utf16_offset(s, 8), 4);
        assert_eq!(utf8_to_utf16_offset(s, 11), 5);

        assert_eq!(utf16_to_utf8_offset(s, 0), 0);
        assert_eq!(utf16_to_utf8_offset(s, 1), 1);
        assert_eq!(utf16_to_utf8_offset(s, 2), 4);
        assert!(s.is_char_boundary(utf16_to_utf8_offset(s, 3)));
        assert_eq!(utf16_to_utf8_offset(s, 4), 8);
        assert_eq!(utf16_to_utf8_offset(s, 5), 11);
        assert_eq!(utf16_to_utf8_offset(s, 999), 11);
    }
}
