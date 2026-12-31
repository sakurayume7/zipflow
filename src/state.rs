use std::path::PathBuf;

use async_channel::{Receiver, Sender};
use gpui::Context;

use crate::context_menu;
use zipflow_core::utils::{format_bytes, is_image_extension, is_text_extension};
use zipflow_core::{
    ArchiveFormat, ArchiveInfo, CompressionLevel, ExtractOptions, Preview, Progress,
    create_archive, extract_archive, list_archive, preview_entry,
};

pub enum UiEvent {
    ArchiveLoaded(Result<ArchiveInfo, String>),
    PreviewLoaded {
        path: String,
        result: Result<Preview, String>,
    },
    Progress(Progress),
    TaskDone {
        status: String,
        error: Option<String>,
    },
}

pub struct ZipFlow {
    pub archives: Vec<PathBuf>,
    pub current: Option<ArchiveInfo>,
    pub selected_path: Option<String>,
    pub filter: String,
    pub preview: Option<Preview>,
    pub preview_png: Option<PathBuf>,
    pub status: String,
    pub error: Option<String>,
    pub busy: bool,
    pub progress: Option<Progress>,
    pub create_format: ArchiveFormat,
    pub level: CompressionLevel,
    pub ctx_installed: bool,
    pending_extract_dialog: bool,
    tx: Sender<UiEvent>,
    rx: Receiver<UiEvent>,
}

impl ZipFlow {
    pub fn new(cx: &mut Context<Self>, initial: Option<(PathBuf, bool)>) -> Self {
        let (tx, rx) = async_channel::unbounded();
        let mut this = Self {
            archives: Vec::new(),
            current: None,
            selected_path: None,
            filter: String::new(),
            preview: None,
            preview_png: None,
            status: "就绪 · 点击「打开压缩包」或使用右键菜单开始".into(),
            error: None,
            busy: false,
            progress: None,
            create_format: ArchiveFormat::Zip,
            level: CompressionLevel::Balanced,
            ctx_installed: context_menu::is_installed(),
            pending_extract_dialog: false,
            tx,
            rx,
        };

        let receiver = this.rx.clone();
        cx.spawn(async move |view, cx| {
            while let Ok(event) = receiver.recv().await {
                let _ = view.update(cx, |this, cx| this.handle_event(event, cx));
            }
        })
        .detach();

        if let Some((path, extract_dialog)) = initial {
            this.pending_extract_dialog = extract_dialog;
            this.open_archive(path, cx);
        }

        this
    }

    pub fn toggle_context_menu(&mut self, cx: &mut Context<Self>) {
        let result = if self.ctx_installed {
            context_menu::uninstall().map(|_| false)
        } else {
            context_menu::install().map(|_| true)
        };
        match result {
            Ok(installed) => {
                self.ctx_installed = installed;
                self.status = if installed {
                    "右键菜单已安装 · 若未立即显示，请重启资源管理器".into()
                } else {
                    "右键菜单已卸载".into()
                };
                self.error = None;
            }
            Err(e) => {
                self.status = "右键菜单操作失败".into();
                self.error = Some(e);
            }
        }
        cx.notify();
    }

    fn handle_event(&mut self, event: UiEvent, cx: &mut Context<Self>) {
        match event {
            UiEvent::ArchiveLoaded(result) => {
                self.busy = false;
                self.progress = None;
                match result {
                    Ok(info) => {
                        let first = info
                            .entries
                            .iter()
                            .find(|e| !e.is_dir)
                            .map(|e| e.path.clone());
                        self.status = format!(
                            "{} · {} 个文件 · 原始 {} · 归档 {}",
                            info.path.file_name().unwrap_or_default().to_string_lossy(),
                            info.file_count(),
                            format_bytes(info.total_uncompressed),
                            format_bytes(info.archive_size),
                        );
                        self.error = None;
                        self.filter.clear();
                        self.current = Some(info);
                        self.selected_path = first.clone();
                        if let Some(path) = first {
                            self.request_preview(path, cx);
                        }
                        if self.pending_extract_dialog {
                            self.pending_extract_dialog = false;
                            self.extract_dialog(cx);
                        }
                    }
                    Err(e) => {
                        self.status = "打开失败".into();
                        self.error = Some(e);
                    }
                }
                cx.notify();
            }
            UiEvent::PreviewLoaded { path, result } => {
                if self.selected_path.as_deref() != Some(path.as_str()) {
                    return;
                }
                self.preview_png = None;
                match result {
                    Ok(Preview::Image { rgba, width, height, format }) => {
                        if let Ok(png) = encode_preview_png(&rgba, width, height) {
                            self.status = format!("图片预览 · {format} · {width}×{height}");
                            self.preview_png = Some(png);
                            self.preview = None;
                        } else {
                            self.error = Some("图片预览编码失败".into());
                        }
                    }
                    Ok(preview) => {
                        self.preview = Some(preview);
                        self.error = None;
                    }
                    Err(e) => {
                        self.preview = None;
                        self.error = Some(e);
                    }
                }
                cx.notify();
            }
            UiEvent::Progress(p) => {
                self.progress = Some(p);
                cx.notify();
            }
            UiEvent::TaskDone { status, error } => {
                self.busy = false;
                self.progress = None;
                self.status = status;
                self.error = error;
                cx.notify();
            }
        }
    }

    pub fn filtered_entries(&self) -> Vec<&zipflow_core::ArchiveEntry> {
        let Some(info) = &self.current else {
            return Vec::new();
        };
        info.entries
            .iter()
            .filter(|e| match self.filter.as_str() {
                "text" => !e.is_dir && is_text_extension(&e.path),
                "image" => !e.is_dir && is_image_extension(&e.path),
                "archive" => {
                    !e.is_dir
                        && matches!(
                            e.path.rsplit('.').next().unwrap_or("").to_ascii_lowercase().as_str(),
                            "zip" | "7z" | "tar" | "gz" | "zst" | "rar"
                        )
                }
                _ => true,
            })
            .collect()
    }

    pub fn open_archive(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.busy = true;
        self.error = None;
        self.status = format!("正在读取 {} …", path.display());
        cx.notify();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let result = list_archive(&path).map_err(|e| e.to_string());
            let _ = tx.send_blocking(UiEvent::ArchiveLoaded(result));
        });
    }

    pub fn open_dialog(&mut self, cx: &mut Context<Self>) {
        let picked = rfd::FileDialog::new()
            .set_title("打开压缩包")
            .add_filter(
                "压缩包",
                &["zip", "7z", "tar", "gz", "tgz", "zst", "tzst", "xz", "txz", "bz2", "tbz2"],
            )
            .add_filter("所有文件", &["*"])
            .pick_file();
        if let Some(path) = picked {
            self.open_archive(path, cx);
        }
    }

    pub fn request_preview(&mut self, path: String, cx: &mut Context<Self>) {
        let Some(archive) = self.current.as_ref().map(|i| i.path.clone()) else {
            return;
        };
        if self.selected_path.as_deref() == Some(path.as_str()) && self.preview.is_some() {
            return;
        }
        self.selected_path = Some(path.clone());
        self.preview = None;
        self.preview_png = None;
        cx.notify();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let result = preview_entry(&archive, &path).map_err(|e| e.to_string());
            let _ = tx.send_blocking(UiEvent::PreviewLoaded { path, result });
        });
    }

    pub fn extract_all(&mut self, dest: PathBuf, cx: &mut Context<Self>) {
        let Some(archive) = self.current.as_ref().map(|i| i.path.clone()) else {
            return;
        };
        self.busy = true;
        self.error = None;
        self.status = "正在安全解压…".into();
        cx.notify();
        let tx = self.tx.clone();
        let tx_progress = tx.clone();
        std::thread::spawn(move || {
            let callback = |p: Progress| {
                let _ = tx_progress.send_blocking(UiEvent::Progress(p));
            };
            let result = extract_archive(&archive, &dest, &ExtractOptions::default(), Some(&callback));
            let (status, error) = match result {
                Ok(report) => (
                    format!(
                        "解压完成 · {} 个文件 · {} → {}",
                        report.files,
                        format_bytes(report.total_bytes),
                        report.dest.display()
                    ),
                    None,
                ),
                Err(e) => ("解压失败".to_string(), Some(e.to_string())),
            };
            let _ = tx.send_blocking(UiEvent::TaskDone { status, error });
        });
    }

    pub fn extract_dialog(&mut self, cx: &mut Context<Self>) {
        if self.current.is_none() {
            return;
        }
        if let Some(dest) = rfd::FileDialog::new().set_title("选择解压目标文件夹").pick_folder() {
            self.extract_all(dest, cx);
        }
    }

    pub fn create_dialog(&mut self, folders: bool, cx: &mut Context<Self>) {
        let dialog = rfd::FileDialog::new().set_title("选择要压缩的内容");
        let picked = if folders {
            dialog.pick_folders()
        } else {
            dialog.pick_files()
        };
        let Some(sources) = picked.filter(|s| !s.is_empty()) else {
            return;
        };
        let format = self.create_format;
        let default_name = sources[0]
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "archive".into());
        let Some(output) = rfd::FileDialog::new()
            .set_title("保存压缩包")
            .set_file_name(format!("{default_name}.{}", format.default_extension()))
            .add_filter("压缩包格式", &["zip", "7z", "tar.gz", "tar.zst", "tar"])
            .save_file()
        else {
            return;
        };
        // Derive format from chosen extension if user changed it.
        let final_format = output
            .extension()
            .and_then(|e| e.to_str())
            .and_then(ArchiveFormat::from_extension)
            .unwrap_or(format);
        self.busy = true;
        self.error = None;
        self.status = format!("正在创建 {} 压缩包…", final_format.label());
        cx.notify();
        let tx = self.tx.clone();
        let tx_progress = tx.clone();
        let level = self.level;
        std::thread::spawn(move || {
            let callback = |p: Progress| {
                let _ = tx_progress.send_blocking(UiEvent::Progress(p));
            };
            let result = create_archive(final_format, &sources, &output, level, Some(&callback));
            let (status, error, open_path) = match result {
                Ok(bytes) => (
                    format!(
                        "压缩完成 · {} → {} ({})",
                        output.file_name().unwrap_or_default().to_string_lossy(),
                        output.display(),
                        format_bytes(bytes)
                    ),
                    None,
                    Some(output),
                ),
                Err(e) => ("压缩失败".to_string(), Some(e.to_string()), None),
            };
            let _ = tx.send_blocking(UiEvent::TaskDone { status, error });
            if let Some(p) = open_path {
                let _ = tx.send_blocking(UiEvent::ArchiveLoaded(list_archive(&p).map_err(|e| e.to_string())));
            }
        });
    }

    pub fn set_create_format(&mut self, format: ArchiveFormat, cx: &mut Context<Self>) {
        self.create_format = format;
        cx.notify();
    }

    pub fn set_filter(&mut self, value: String, cx: &mut Context<Self>) {
        self.filter = value;
        cx.notify();
    }

    pub fn open_recent(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if !self.archives.contains(&path) {
            self.archives.insert(0, path.clone());
            self.archives.truncate(12);
        }
        self.open_archive(path, cx);
    }
}

fn encode_preview_png(rgba: &[u8], width: u32, height: u32) -> std::io::Result<PathBuf> {
    use image::{ImageBuffer, Rgba, codecs::png::PngEncoder, ImageEncoder};
    let img: ImageBuffer<Rgba<u8>, &[u8]> =
        ImageBuffer::from_raw(width, height, rgba).ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, "invalid RGBA buffer")
        })?;
    let path = std::env::temp_dir().join(format!("zipflow_preview_{}.png", std::process::id()));
    let file = std::fs::File::create(&path)?;
    PngEncoder::new(file).write_image(img.as_raw(), width, height, image::ExtendedColorType::Rgba8)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
    Ok(path)
}
