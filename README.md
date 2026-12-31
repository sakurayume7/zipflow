# ZipFlow

一个用 **Rust + GPUI** 编写的 Windows 原生解压缩工具：轻量、界面清爽、默认安全，并内置归档内文件预览。

> 基于 Zed 团队的 GPUI 0.3（GPU 加速原生 UI）与纯 Rust 压缩核心构建，不内嵌浏览器运行时，无 Electron 开销。

## 特性

- **多格式解压与压缩**：ZIP、7z、TAR、TAR.GZ、TAR.ZST
- **不解压即可预览**：文本文件 / 代码（UTF-8 与 GBK 自动识别）、常见图片（PNG / JPG / GIF / WebP / BMP）、二进制 Hex 视图
- **中文文件名零乱码**：按整包采样非 UTF-8 条目名，自动识别 GBK / Big5 / Shift-JIS 等编码，修复 WinRAR / 7-Zip 在中文 Windows 下生成的 CP437 乱码
- **默认安全**：显式拒绝 Zip Slip / Tar Slip 路径穿越、Windows 保留设备名、符号链接逃逸；限制解压倍率、单文件大小与条目数量，防压缩炸弹
- **流式处理**：后台线程执行解压/压缩并实时回报进度，UI 不卡顿
- **资源管理器右键菜单**：免管理员权限，一键安装 / 卸载，压缩包右键直接打开或解压，文件夹 / 文件右键直接压缩
- **轻量**：原生单二进制，无 WebView / Chromium 依赖

## 格式支持

| 格式 | 读取 | 创建 | 实现 |
|---|---|---|---|
| ZIP (.zip / .apk / .jar / .docx 等) | 支持 | 支持 | `zip` v2.6 + `flate2` / `zstd` |
| 7z (.7z) | 支持 | 支持 | `sevenz-rust2` v0.30（纯 Rust，LZMA/LZMA2/BCJ/COPY/BZIP2/ZSTD） |
| TAR (.tar) | 支持 | 支持 | `tar` |
| TAR.GZ (.tar.gz / .tgz) | 支持 | 支持 | `flate2` |
| TAR.ZST (.tar.zst / .tzst) | 支持 | 支持 | `zstd` |
| TAR.XZ / TAR.BZ2 | 有限 | 计划中 | 需外部编解码依赖 |

加密压缩包（ZIP AES / 7z AES）目前会给出明确提示，尚未提供密码输入界面。RAR 因 `unrar` 许可限制暂不支持。

## 构建

需要 Rust stable（建议 1.85+）以及 Windows C/C++ 链接环境（MSVC Build Tools 或 MinGW-w64，GPUI 的 Windows 资源编译与 zstd-sys 需要 C 编译器）。

```powershell
cargo build --release
```

可执行文件位于 `target/release/zipflow.exe`。运行测试：

```powershell
cargo test --workspace
```

## 界面操作

- **打开压缩包**：选择归档文件，自动列出条目并预览首个文件
- **分类筛选**：`all` / `text` / `image` / `archive`
- **点击条目**：右侧预览文本内容、图片或十六进制转储
- **解压全部**：选择目标文件夹，后台流式解压并显示进度
- **压缩文件 / 压缩文件夹**：选择内容后指定输出路径，支持 ZIP / 7Z / TAR.GZ / TAR.ZST
- **最近打开**：左侧栏保留最近 12 个归档，单击即可重新打开
- **命令行打开**：`zipflow.exe C:\path\to\archive.zip`（便于与文件类型关联）

## 资源管理器右键菜单

菜单写入 `HKCU\Software\Classes`，**仅影响当前用户，无需管理员权限，不修改系统级设置**。

### 安装方式（任选其一）

1. 打开 ZipFlow，点击右上角「安装右键菜单」；再次点击可卸载（会切换为「右键菜单已启用 · 点击卸载」）。
2. 命令行静默安装 / 卸载：

```powershell
.\target\release\zipflow.exe --install-context-menu
.\target\release\zipflow.exe --uninstall-context-menu
```

> 若之后移动了 `zipflow.exe`，下次启动时会自动修正已注册的 exe 路径；也可以重新执行安装命令。

### 菜单项

| 触发位置 | 菜单项 | 行为 |
|---|---|---|
| 归档文件（.zip/.7z/.tar/.tgz/.tar.gz/.zst/.tzst/.xz/.txz/.bz2/.tbz2） | 使用 ZipFlow 打开查看 | 打开主界面并加载归档、直接预览 |
| 归档文件 | 解压到当前文件夹 | 静默解压到归档所在目录 |
| 归档文件 | 解压到同名文件夹 | 静默解压到 `<归档名>\` |
| 文件夹 / 文件 | 使用 ZipFlow 压缩为 ZIP | 在同级目录生成 `<名称>.zip` |
| 文件夹 | 使用 ZipFlow 压缩为 7Z | 在同级目录生成 `<名称>.7z` |
| 文件夹空白处 | 将当前文件夹压缩为 ZIP / 7Z | 在当前文件夹的父目录生成压缩包 |

静默解压 / 压缩沿用同一套 Zip Slip 与压缩炸弹防护；若输出已存在会自动追加 `(2)` 后缀，不会覆盖已有压缩包；失败时弹出错误提示框。

**两点说明**：
- Windows 11 的新型右键菜单会把传统 shell 动词收纳到「显示更多选项」（或右键时按 `Shift`）中；想要直接显示在顶层菜单，需要额外编译 COM Shell 扩展，本版本未包含。
- 传统注册表动词在同时选中多个文件时会被系统逐个调用，因此多选打包请直接打开 ZipFlow 主界面使用「压缩文件 / 压缩文件夹」，一次打包多个来源。

## 项目结构

```text
zipflow/
├── Cargo.toml                  # Workspace 配置
├── src/                        # GPUI 桌面应用
│   ├── main.rs                 # 应用启动、窗口配置与命令行分发
│   ├── state.rs                # 状态管理、后台任务与文件对话框
│   ├── ui.rs                   # 三栏界面、预览面板、状态栏
│   ├── context_menu.rs         # 资源管理器右键菜单注册与静默任务
│   └── theme.rs                # 深色主题配色
└── crates/zipflow-core/        # 纯 Rust 核心库（无 UI 依赖）
    ├── src/
    │   ├── format.rs           # 魔数 / 扩展名格式探测
    │   ├── list.rs             # 目录列举
    │   ├── extract.rs          # 流式安全解压
    │   ├── create.rs           # 压缩归档创建
    │   ├── preview.rs          # 单条目预览读取
    │   ├── encoding.rs         # 中文文件名编码探测
    │   ├── security.rs         # Zip Slip 与压缩炸弹防护
    │   ├── utils.rs            # 体积格式化与类型判断
    │   └── error.rs            # 统一错误类型
    └── tests/integration.rs    # 端到端与安全性测试
```

## 后续计划

- 窗口拖放打开文件 / 文件夹
- 单文件提取、密码压缩包输入
- 压缩级别与分卷配置
- Windows 11 顶层原生菜单 COM Shell 扩展
- 亮色主题与自定义主题

## License

MIT
