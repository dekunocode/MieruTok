#![cfg_attr(not(test), windows_subsystem = "windows")]

mod gui;

use gpui::{App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size};
use gpui_platform::application;
use gui::view::TokenLensView;

fn main() {
    application().run(move |cx: &mut App| {
        let window_bounds = WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1240.0), px(840.0)),
            cx,
        ));

        cx.open_window(
            WindowOptions {
                window_bounds: Some(window_bounds),
                window_min_size: Some(size(px(960.0), px(640.0))),
                titlebar: Some(TitlebarOptions {
                    title: Some("TokenLens".into()),
                    ..Default::default()
                }),
                is_resizable: true,
                is_minimizable: true,
                ..Default::default()
            },
            move |window, cx| cx.new(|cx| TokenLensView::new(window, cx)),
        )
        .detach_and_log_err(cx);

        cx.activate(true);
    });
}
