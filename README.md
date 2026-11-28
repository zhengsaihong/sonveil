<p align="center">
  <img src="src/logo.png" width="96" height="96" alt="Sonveil 揭声" />
</p>

<h1 align="center">Sonveil · 揭声</h1>

<p align="center">
  轻量、离线、零配置的桌面端批量视频音轨提取工具 —— 一键把文件夹里的视频首条音轨无损抽离转码为高质量 MP3。
</p>

<p align="center">
  <img src="https://img.shields.io/badge/platform-macOS%20(Apple%20Silicon)%20%7C%20Windows%20(x64)-2563eb" alt="Platform" />
  <img src="https://img.shields.io/badge/Tauri-v2-24C8DB" alt="Tauri v2" />
  <img src="https://img.shields.io/badge/license-MIT-16a34a" alt="MIT License" />
</p>

---

## 核心特性

- **不解码画面，极速提取**：直接跳过视频流解码（`-vn -sn -dn`），仅提取第一条音轨（`0:a:0`）并编码为 `libmp3lame` VBR `-q:a 2` 高音质 MP3。
- **多路并行处理**：自动根据 CPU 核心数开启最多 **4 路并行**提取，批量处理整套课程或长视频时大幅缩短总耗时。
- **实时进度与速度估算**：解析 `ffmpeg` 实时输出，展示总体进度、单文件百分比、合计倍速与剩余时间预估。
- **安全可中断 & 自动跳过已完成**：
  - 仅扫描所选文件夹的**第一层**（不递归子目录），避免误扫无关目录。
  - 输出统一写入 `<所选文件夹>/audio/<原文件名>.mp3`，已存在的非空 `.mp3` 自动跳过不覆盖。
  - 随时点击「停止」会立即终止所有进行中的任务并自动清理未完成的半成品，已转完的音频完整保留。
- **完全本地运行**：无网络请求、无账号体系、无需额外配置环境变量，安装包内置 `ffmpeg` 开箱即用。

## 支持的视频格式

支持以下常见视频扩展名（不区分大小写）：

`mkv` · `mp4` · `mov` · `webm` · `avi` · `flv` · `m4v`

## 下载与使用

1. 前往本仓库右侧的 **[Releases](https://github.com/zhengsaihong/sonveil/releases)** 页面下载对应系统安装包：
   - **macOS (Apple Silicon / M 系列芯片)**：`Sonveil_<version>_aarch64.dmg`
   - **Windows (64 位)**：`Sonveil_<version>_x64-setup.exe` 或 `.msi`
   - Windows 请先运行安装包，再从开始菜单启动 Sonveil。电脑缺少 Microsoft Edge WebView2 运行时时，安装器会联网下载并安装。
2. 打开 **Sonveil · 揭声**，点击「选择」挑中有视频的文件夹。
3. 确认列表中的待转换视频后，点击「开始提取」，转换结果会自动保存在该文件夹下的 `audio/` 子目录中。

> **macOS 首次打开提示「无法验证开发者」时**：在「系统设置 → 隐私与安全性」中点击「仍要打开」，或执行 `xattr -cr /Applications/Sonveil.app` 即可正常运行。

## 本地开发与打包

### 环境准备

- Node.js 20+
- Rust 工具链（`stable`）
- 对应平台的 `ffmpeg` 可执行文件（放置在 `src-tauri/binaries/` 下，命名遵循 Tauri `externalBin` 规则）：
  - macOS Apple Silicon：`src-tauri/binaries/ffmpeg-aarch64-apple-darwin`
  - Windows x86_64：`src-tauri/binaries/ffmpeg-x86_64-pc-windows-msvc.exe`

### 常用命令

```bash
# 安装依赖
npm install

# 启动本地开发窗口
npm run tauri dev

# 构建当前平台正式安装包
npm run tauri build
```

## 项目结构

```text
sonveil/
├── src/                        # 前端界面（原生 HTML / CSS / JS）
│   ├── index.html
│   ├── styles.css
│   ├── main.js
│   └── logo.png
├── src-tauri/                  # Tauri v2 + Rust 后端
│   ├── src/main.rs             # 目录扫描、并发调度、ffmpeg 进度解析与停止清理
│   ├── icons/                  # 应用图标资源
│   ├── binaries/               # 打包内置的 ffmpeg（已加入 .gitignore）
│   └── tauri.conf.json
└── .github/workflows/          # GitHub Actions 跨平台自动构建发布配置
```

## 开源许可

本项目基于 [MIT License](./LICENSE) 开源。
