use gpui::{div, img, prelude::*, px, Window};
use zipflow_core::utils::{format_bytes, is_image_extension, is_text_extension};
use zipflow_core::{ArchiveFormat, Preview, Progress};

use crate::state::ZipFlow;
use crate::theme;

fn action_button(
    label: &'static str,
    primary: bool,
    disabled: bool,
    cx: &mut Context<ZipFlow>,
    action: fn(&mut ZipFlow, &mut Context<ZipFlow>),
) -> impl IntoElement {
    let normal = if primary {
        theme::accent()
    } else if disabled {
        theme::panel()
    } else {
        theme::elevated()
    };
    let fg = if primary {
        theme::bg()
    } else if disabled {
        theme::subtle()
    } else {
        theme::text()
    };
    let hover_bg = if primary {
        theme::accent().opacity(0.85)
    } else {
        theme::hover()
    };
    let mut el = div()
        .id(label)
        .px_3()
        .py_2()
        .rounded_md()
        .bg(normal)
        .text_color(fg)
        .text_sm()
        .child(label);
    if !disabled {
        el = el
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .on_click(cx.listener(move |view, _, _, cx| action(view, cx)));
    }
    el
}

fn create_files(view: &mut ZipFlow, cx: &mut Context<ZipFlow>) {
    view.create_dialog(false, cx);
}

fn create_folders(view: &mut ZipFlow, cx: &mut Context<ZipFlow>) {
    view.create_dialog(true, cx);
}

fn filter_button(
    id: &'static str,
    value: &'static str,
    label: &'static str,
    active: bool,
    cx: &mut Context<ZipFlow>,
) -> impl IntoElement {
    div()
        .id(id)
        .px_2()
        .py_1()
        .rounded_md()
        .bg(if active {
            theme::accent_soft()
        } else {
            theme::panel()
        })
        .text_color(if active {
            theme::accent_text()
        } else {
            theme::muted()
        })
        .text_xs()
        .cursor_pointer()
        .hover(|s| s.bg(theme::hover()))
        .on_click(cx.listener(move |view, _, _, cx| view.set_filter(value.into(), cx)))
        .child(label)
}

fn format_button(
    format: ArchiveFormat,
    active: bool,
    cx: &mut Context<ZipFlow>,
) -> impl IntoElement {
    let id: &'static str = match format {
        ArchiveFormat::Zip => "fmt-zip",
        ArchiveFormat::SevenZip => "fmt-7z",
        ArchiveFormat::TarGz => "fmt-targz",
        ArchiveFormat::TarZst => "fmt-tarzst",
        _ => "fmt-other",
    };
    let label: &'static str = match format {
        ArchiveFormat::Zip => "ZIP",
        ArchiveFormat::SevenZip => "7Z",
        ArchiveFormat::TarGz => "TAR.GZ",
        ArchiveFormat::TarZst => "TAR.ZST",
        _ => "TAR",
    };
    div()
        .id(id)
        .px_2()
        .py_1()
        .rounded_md()
        .bg(if active {
            theme::accent_soft()
        } else {
            theme::panel()
        })
        .text_color(if active {
            theme::accent_text()
        } else {
            theme::muted()
        })
        .text_xs()
        .cursor_pointer()
        .hover(|s| s.bg(theme::hover()))
        .on_click(cx.listener(move |view, _, _, cx| view.set_create_format(format, cx)))
        .child(label)
}

impl Render for ZipFlow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entries = self.filtered_entries();
        let archives = self.archives.clone();
        let current_name = self
            .current
            .as_ref()
            .and_then(|i| i.path.file_name())
            .map(|n| n.to_string_lossy().to_string());
        let current_format = self.current.as_ref().map(|i| i.format.label());
        let selected = self.selected_path.clone();
        let preview = self.preview.clone();
        let preview_png = self.preview_png.clone();
        let status = self.error.clone().unwrap_or_else(|| self.status.clone());
        let has_error = self.error.is_some();
        let progress: Option<Progress> = self.progress.clone();
        let busy = self.busy;
        let filter = self.filter.clone();
        let create_format = self.create_format;
        let has_archive = self.current.is_some();
        let ctx_installed = self.ctx_installed;

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme::bg())
            .text_color(theme::text())
            .font_family("Microsoft YaHei")
            // Header
            .child(
                div()
                    .px_5()
                    .py_3()
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(theme::border())
                    .bg(theme::sidebar())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .w(px(26.))
                                    .h(px(26.))
                                    .rounded_md()
                                    .bg(theme::accent_soft())
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(theme::accent_text())
                                    .child("Z"),
                            )
                            .child(
                                div()
                                    .text_xl()
                                    .text_color(theme::text())
                                    .child("ZipFlow"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme::subtle())
                                    .child("轻量 · 安全 · 纯 Rust"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .bg(theme::panel())
                                    .text_xs()
                                    .text_color(theme::success())
                                    .child("Zip Slip / 炸弹防护已开启"),
                            )
                            .child(
                                div()
                                    .id("ctx-menu-toggle")
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .bg(if ctx_installed {
                                        theme::accent_soft()
                                    } else {
                                        theme::panel()
                                    })
                                    .text_xs()
                                    .text_color(if ctx_installed {
                                        theme::accent_text()
                                    } else {
                                        theme::muted()
                                    })
                                    .cursor_pointer()
                                    .hover(|s| s.bg(theme::hover()))
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.toggle_context_menu(cx)
                                    }))
                                    .child(if ctx_installed {
                                        "右键菜单已启用 · 点击卸载"
                                    } else {
                                        "安装右键菜单"
                                    }),
                            ),
                    ),
            )
            // Toolbar
            .child(
                div()
                    .px_5()
                    .py_3()
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(theme::border())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(action_button("打开压缩包", true, busy, cx, ZipFlow::open_dialog))
                            .child(action_button("解压全部", false, busy || !has_archive, cx, ZipFlow::extract_dialog))
                            .child(
                                div()
                                    .w(px(1.))
                                    .h(px(20.))
                                    .bg(theme::border()),
                            )
                            .child(action_button("压缩文件", false, busy, cx, create_files))
                            .child(action_button("压缩文件夹", false, busy, cx, create_folders)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().text_xs().text_color(theme::subtle()).child("输出格式"))
                            .child(format_button(ArchiveFormat::Zip, create_format == ArchiveFormat::Zip, cx))
                            .child(format_button(ArchiveFormat::SevenZip, create_format == ArchiveFormat::SevenZip, cx))
                            .child(format_button(ArchiveFormat::TarGz, create_format == ArchiveFormat::TarGz, cx))
                            .child(format_button(ArchiveFormat::TarZst, create_format == ArchiveFormat::TarZst, cx)),
                    ),
            )
            // Main 3-column body
            .child(
                div()
                    .flex_1()
                    .flex()
                    .overflow_hidden()
                    // Sidebar
                    .child(
                        div()
                            .w(px(224.))
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .gap_4()
                            .p_4()
                            .border_r_1()
                            .border_color(theme::border())
                            .bg(theme::sidebar())
                            .child(div().text_xs().text_color(theme::subtle()).child("最近打开"))
                            .child(
                                div()
                                    .flex_1()
                                    .id("recent-list")
                                    .overflow_y_scroll()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .children(archives.iter().enumerate().map(|(idx, path)| {
                                        let p = path.clone();
                                        let click_path = p.clone();
                                        let full_display = p.display().to_string();
                                        let name = p
                                            .file_name()
                                            .map(|n| n.to_string_lossy().to_string())
                                            .unwrap_or_else(|| p.display().to_string());
                                        div()
                                            .id(("recent", idx))
                                            .px_2()
                                            .py_2()
                                            .rounded_md()
                                            .bg(theme::panel())
                                            .cursor_pointer()
                                            .hover(|s| s.bg(theme::hover()))
                                            .on_click(cx.listener(move |view, _, _, cx| {
                                                view.open_recent(click_path.clone(), cx);
                                            }))
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .child(div().text_sm().child(name))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(theme::subtle())
                                                    .child(full_display),
                                            )
                                    })),
                            )
                            .child(
                                div()
                                    .p_3()
                                    .rounded_md()
                                    .bg(theme::panel())
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .child(div().text_xs().text_color(theme::accent_text()).child("安全与兼容"))
                                    .child(div().text_xs().text_color(theme::muted()).child("· 拒绝 Zip Slip 路径穿越"))
                                    .child(div().text_xs().text_color(theme::muted()).child("· 解压倍率与大小上限"))
                                    .child(div().text_xs().text_color(theme::muted()).child("· GBK 中文文件名自动修复"))
                                    .child(div().text_xs().text_color(theme::muted()).child("· 流式解压，内存友好")),
                            ),
                    )
                    // File list
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .overflow_hidden()
                            .child(
                                div()
                                    .px_4()
                                    .py_2()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .border_b_1()
                                    .border_color(theme::border())
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .text_color(theme::text())
                                                    .child(current_name.unwrap_or_else(|| "未打开归档".into())),
                                            )
                                            .child(
                                                current_format
                                                    .map(|f| {
                                                        div()
                                                            .px_2()
                                                            .py_1()
                                                            .rounded_md()
                                                            .bg(theme::accent_soft())
                                                            .text_xs()
                                                            .text_color(theme::accent_text())
                                                            .child(f.to_string())
                                                    })
                                                    .unwrap_or_else(|| div()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .child(filter_button("filter-all", "all", "全部", filter == "all", cx))
                                            .child(filter_button("filter-text", "text", "文本", filter == "text", cx))
                                            .child(filter_button("filter-image", "image", "图片", filter == "image", cx))
                                            .child(filter_button("filter-archive", "archive", "归档", filter == "archive", cx)),
                                    ),
                            )
                            .child(
                                div()
                                    .id("file-list")
                                    .flex_1()
                                    .overflow_y_scroll()
                                    .p_2()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .children(entries.iter().enumerate().map(|(idx, entry)| {
                                        let path = entry.path.clone();
                                        let is_sel = selected.as_deref() == Some(entry.path.as_str());
                                        let badge = if entry.is_dir {
                                            ("DIR", theme::warning())
                                        } else if is_image_extension(&entry.path) {
                                            ("IMG", theme::success())
                                        } else if is_text_extension(&entry.path) {
                                            ("TXT", theme::accent())
                                        } else {
                                            ("BIN", theme::subtle())
                                        };
                                        let size = if entry.is_dir {
                                            "—".to_string()
                                        } else {
                                            format_bytes(entry.size)
                                        };
                                        let click_path = path.clone();
                                        div()
                                            .id(("entry", idx))
                                            .px_3()
                                            .py_2()
                                            .rounded_md()
                                            .bg(if is_sel {
                                                theme::accent_soft()
                                            } else {
                                                theme::panel()
                                            })
                                            .hover(|s| s.bg(if is_sel {
                                                theme::accent_soft()
                                            } else {
                                                theme::hover()
                                            }))
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |view, _, _, cx| {
                                                if let Some(e) = view.current.as_ref() {
                                                    let is_dir = e.entries.iter().any(|x| {
                                                        x.path == click_path && x.is_dir
                                                    });
                                                    if !is_dir {
                                                        view.request_preview(click_path.clone(), cx);
                                                    }
                                                }
                                            }))
                                            .flex()
                                            .items_center()
                                            .gap_3()
                                            .child(
                                                div()
                                                    .w(px(36.))
                                                    .text_xs()
                                                    .text_color(badge.1)
                                                    .child(badge.0),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .text_sm()
                                                    .text_color(if is_sel {
                                                        theme::accent_text()
                                                    } else {
                                                        theme::text()
                                                    })
                                                    .child(path),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(theme::muted())
                                                    .child(size),
                                            )
                                    })),
                            ),
                    )
                    // Preview panel
                    .child(
                        div()
                            .w(px(340.))
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .border_l_1()
                            .border_color(theme::border())
                            .bg(theme::sidebar())
                            .child(
                                div()
                                    .px_4()
                                    .py_3()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .border_b_1()
                                    .border_color(theme::border())
                                    .child(div().text_sm().text_color(theme::text()).child("文件预览"))
                                    .child(
                                        selected
                                            .as_ref()
                                            .and_then(|s| s.rsplit(['/', '\\']).next())
                                            .map(|n| {
                                                div()
                                                    .text_xs()
                                                    .text_color(theme::muted())
                                                    .child(n.to_string())
                                            })
                                            .unwrap_or_else(|| div()),
                                    ),
                            )
                            .child(render_preview(&preview, &preview_png)),
                    ),
            )
            // Status bar
            .child(
                div()
                    .px_5()
                    .py_2()
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_t_1()
                    .border_color(theme::border())
                    .bg(theme::panel())
                    .child(
                        div()
                            .text_xs()
                            .text_color(if has_error {
                                theme::danger()
                            } else {
                                theme::muted()
                            })
                            .child(status),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(if busy {
                                div().text_xs().text_color(theme::accent_text()).child("处理中…")
                            } else {
                                div().text_xs().text_color(theme::success()).child("就绪")
                            })
                            .child(progress_bar(progress)),
                    ),
            )
    }
}

fn progress_bar(progress: Option<Progress>) -> impl IntoElement {
    let Some(p) = progress else {
        return div().w(px(100.)).h(px(4.)).rounded_md().bg(theme::border());
    };
    let pct = if p.total_bytes > 0 {
        (p.done_bytes as f32 / p.total_bytes as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    div()
        .w(px(100.))
        .h(px(4.))
        .rounded_md()
        .bg(theme::border())
        .child(
            div()
                .w(px(100.0 * pct))
                .h_full()
                .rounded_md()
                .bg(theme::accent()),
        )
}

fn render_preview(preview: &Option<Preview>, png: &Option<std::path::PathBuf>) -> impl IntoElement {
    let container = div().id("preview-scroll").flex_1().overflow_y_scroll().p_4();
    match (preview, png) {
        (_, Some(path)) => container
            .flex()
            .flex_col()
            .items_center()
            .gap_3()
            .child(
                div()
                    .p_2()
                    .rounded_md()
                    .bg(theme::panel())
                    .child(img(path.clone()).w(px(280.))),
            )
            .child(div().text_xs().text_color(theme::muted()).child("图片预览 · 支持 PNG / JPG / GIF / WebP / BMP")),
        (Some(Preview::Text { content, encoding, truncated }), _) => container
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .text_color(theme::muted())
                    .child(format!(
                        "文本 · {encoding}{}",
                        if *truncated { " · 已截断" } else { "" }
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0()
                    .children(
                        content
                            .lines()
                            .take(400)
                            .map(|line| div().text_xs().text_color(theme::text()).child(line.to_string())),
                    ),
            ),
        (Some(Preview::Hex { bytes, total_size }), _) => container
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .text_color(theme::muted())
                    .child(format!("二进制文件 · 共 {} bytes", total_size)),
            )
            .child(
                div().flex().flex_col().gap_1().children(
                    bytes.chunks(16).enumerate().map(|(row, chunk)| {
                        let hex: String = chunk
                            .iter()
                            .map(|b| format!("{b:02X} "))
                            .collect::<String>();
                        let offset = row * 16;
                        div()
                            .text_xs()
                            .text_color(theme::muted())
                            .child(format!("{offset:08X}  {hex}"))
                    }),
                ),
            ),
        _ => container
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_2()
            .child(div().text_sm().text_color(theme::muted()).child("选择文件以预览内容"))
            .child(
                div()
                    .text_xs()
                    .text_color(theme::subtle())
                    .child("支持文本、代码与常见图片格式"),
            ),
    }
}
