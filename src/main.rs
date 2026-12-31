mod context_menu;
mod state;
mod theme;
mod ui;

use std::path::PathBuf;

use gpui::{
    App, AppContext, Bounds, QuitMode, TaskExt, TitlebarOptions, WindowBounds, WindowOptions, px,
    size,
};
use gpui_platform::application;

use crate::state::ZipFlow;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if context_menu::run_context_action(&args) {
        return;
    }

    // Accept `zipflow.exe <archive>`, `--context-open <archive>`,
    // or `--context-extract-dialog <archive>`.
    let (initial, extract_dialog) = match args.get(1).map(|s| s.as_str()) {
        Some("--context-open") => (args.get(2).map(PathBuf::from), false),
        Some("--context-extract-dialog") => (args.get(2).map(PathBuf::from), true),
        Some(arg) if !arg.starts_with("--") => (Some(PathBuf::from(arg)), false),
        _ => (None, false),
    };
    let startup = initial.filter(|p| p.is_file()).map(|p| (p, extract_dialog));

    // If the executable was moved since registration, refresh shell command paths.
    context_menu::repair_if_moved();

    application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            let bounds = Bounds::centered(None, size(px(1180.0), px(760.0)), cx);
            let init = startup.clone();
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("ZipFlow — 轻量安全解压缩".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                move |_, cx| cx.new(|cx| ZipFlow::new(cx, init)),
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
