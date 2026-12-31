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
cargo build --release --workspace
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

## 资源管理器右键菜单（Bandizip 样式）

通过 COM Shell 扩展 `zipflow_shell.dll` 实现，**在 Windows 11 新型右键菜单顶层直接显示 `ZipFlow ▸` 子菜单**，不再折叠进「显示更多选项」。注册写入 `HKCU\Software\Classes`，仅影响当前用户、无需管理员权限。

### 安装方式（任选其一）

1. 打开 ZipFlow，点击右上角「安装右键菜单」；再次点击可卸载（按钮会切换为「右键菜单已启用 · 点击卸载」）。
2. 命令行静默安装 / 卸载：

```powershell
.\target\release\zipflow.exe --install-context-menu
.\target\release\zipflow.exe --uninstall-context-menu
```

> `zipflow.exe` 与 `zipflow_shell.dll` 必须位于同一目录（执行 `cargo build --release --workspace` 即自动满足）。安装后若菜单未立即出现，重启一次资源管理器即可。移动程序目录后下次启动会自动修正注册路径。

### 归档文件子菜单

| 菜单项 | 行为 |
|---|---|
| 解压到此处 | **不判断包内结构**，直接把全部内容解压到压缩包所在目录 |
| 智能解压到此处 | 包内顶层有多个条目时自动创建 `<压缩包名>\` 再解压；只有一个顶层条目时直接放到当前目录（Bandizip 智能解压语义） |
| 解压到 `<压缩包名>\` | 无论包内结构，直接把内容放到与压缩包同名的文件夹 |
| 解压到其他文件夹... | 打开 ZipFlow 并弹出目标文件夹选择框 |
| 用 ZipFlow 打开... | 打开主界面查看文件列表与预览 |

### 文件夹子菜单

| 菜单项 | 行为 |
|---|---|
| 使用 ZipFlow 压缩为 ZIP | 在同级目录生成 `<文件夹名>.zip` |
| 使用 ZipFlow 压缩为 7Z | 在同级目录生成 `<文件夹名>.7z` |

静默解压 / 压缩沿用同一套 Zip Slip 与压缩炸弹防护；解包时同名文件允许覆盖，压缩输出已存在时自动追加 `(2)` 后缀，失败时弹出错误提示框。同时选中多个归档时逐一执行对应动作。

## 项目结构

```text
zipflow/
├── Cargo.toml                  # Workspace 配置
├── src/                        # GPUI 桌面应用
│   ├── main.rs                 # 应用启动、窗口配置与命令行分发
│   ├── state.rs                # 状态管理、后台任务与文件对话框
│   ├── ui.rs                   # 三栏界面、预览面板、状态栏
│   ├── context_menu.rs         # COM 右键菜单注册、命令行分发与静默任务
│   └── theme.rs                # 深色主题配色
├── crates/zipflow-core/        # 纯 Rust 核心库（无 UI 依赖）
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
└── crates/zipflow-shell/       # COM Shell 扩展 DLL（Win11 顶层菜单）
    ├── src/lib.rs              # DllGetClassObject / CLSID
    └── src/menu.rs             # IShellExtInit + IContextMenu 子菜单
```

## 后续计划

- 窗口拖放打开文件 / 文件夹
- 单文件提取、密码压缩包输入
- 压缩级别与分卷配置
- 右键菜单图标与批量 zip 打包
- 亮色主题与自定义主题

## License

MIT
