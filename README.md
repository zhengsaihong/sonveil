# Sonveil · 揭声

轻量桌面工具：选择单个文件夹（仅扫描第一层，不含子目录），提取视频首条音轨为 MP3（VBR `-q:a 2`，输出至 `<文件夹>/audio/<文件名>.mp3`，已存在的非空 MP3 跳过不覆盖）。

## 支持的视频扩展名

`mkv`、`mp4`、`mov`、`webm`、`avi`、`flv`、`m4v`

## 开发与打包

```bash
npm run tauri dev
npm run tauri build
```

打包时需将对应平台的 `ffmpeg` 放在 `src-tauri/binaries/` 下（命名遵循 Tauri externalBin 规则，例如 macOS Apple Silicon 为 `ffmpeg-aarch64-apple-darwin`）。