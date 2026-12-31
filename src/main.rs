mod state;
mod theme;
mod ui;

use gpui::{
    App, AppContext, Bounds, QuitMode, TaskExt, TitlebarOptions, WindowBounds, WindowOptions, px,
    size,
};
use gpui_platform::application;

use crate::state::ZipFlow;

fn main() {
    application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            let bounds = Bounds::centered(None, size(px(1180.0), px(760.0)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("ZipFlow — 轻量安全解压缩".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                |_, cx| cx.new(|cx| ZipFlow::new(cx)),
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
