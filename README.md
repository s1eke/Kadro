# Kadro

开源视频播放器，桌面和手机用同一套代码。本地文件、网页直链和 WebDAV 上的影片，都能随意拖动、倍速播放。

界面由 [NSH](https://github.com/longbridge/nsh) 画成各平台的原生控件，播放用它的 `Video` 组件。片库、云端协议、网络缓存和字幕都是 Rust 写的，各平台共用。

> 还在开发中，没有发布过版本。

## 平台

| 平台 | 播放由谁完成 | 状态 |
| --- | --- | --- |
| Linux | GStreamer，经 `crates/kadro-gst` 接到 GTK | 在开发机上运行 |
| Android 8.0 以上 | 系统的 `MediaPlayer` | 在模拟器上运行 |
| iOS、macOS | 系统的 `AVPlayer` | 还没有构建过 |
| Windows | 系统的 `MediaPlayer` | 还没有构建过 |

## 目录

| 目录 | 内容 |
| --- | --- |
| `app/` | 应用：界面（`src/`）、文字（`locales/`）、设计规范（`DESIGN.md`） |
| `app/ext/kadro-native/` | 把 Rust 核心交给界面的桥 |
| `crates/kadro-stream/` | 网络影片：直链与 WebDAV、多连接下载、预读、缓存 |
| `crates/kadro-library/` | 片库、历史、播放列表、服务器（SQLite） |
| `crates/kadro-files/` | 本地文件夹：扫描、排序 |
| `crates/kadro-subtitle/` | 外挂字幕：SRT、ASS、WebVTT 等，自动识别编码 |
| `crates/kadro-gst/` | Linux 的播放后端：0.25× 到 4×，变速不变调 |
| `crates/kadro-origin/` | 测试用的服务器：可以限速、断线、不响应 |

## 开发

需要 Rust 1.92 以上和 [NSH 命令行工具](https://github.com/longbridge/nsh)。Linux 上还需要 GTK 4.14、GStreamer 1.24 以上的开发包。

```sh
cargo test                 # 核心的测试
cd app
nsh check                  # 类型检查，也检查缺少的译文
nsh run --target linux     # 在 Linux 上运行
```

Android 需要 SDK、NDK 和 JDK。`tools/android.sh` 编译应用自己的 Java 类，克隆之后和改动它们之后各运行一次：

```sh
cd app
tools/android.sh
nsh package App.tsx --target android --abi arm64-v8a
```

## 许可

代码以 [Apache-2.0](LICENSE) 授权。附带的 [Lucide](https://lucide.dev) 图标（ISC）和 [Martian Mono](https://github.com/evilmartians/mono) 字体（OFL）各有许可，见 `app/assets/`。
