# Kadro

Kadro 是一个开源的视频播放器，Linux、Android、Windows、macOS 和 iOS 共用一套代码。本地文件、网页直链和 WebDAV 上的影片，都可以随意拖动、倍速播放。快捷键沿用 PotPlayer 的习惯。

界面由 [NSH](https://github.com/longbridge/nsh) 画成各平台的原生控件，播放用它的 `Video` 组件。片库、云端协议、网络缓存和字幕用 Rust 写成，各平台共用。名字是世界语里的「画格」。

> 还没有发布过版本。Linux 版和 Android 版已经能用；iOS、macOS、Windows 版还没有构建过，见[平台](#平台)。

![片库：上次看到哪里，就印着哪一格](docs/pictures/library.webp)

## 能做什么

- **倍速**：0.25× 到 4×，每格 0.05，声音不变调。每部影片记得自己的速度。
- **云端**：网页直链和 WebDAV，支持账号密码和自签名证书。边看边存，拖动和倍速不用重新等。
- **字幕**：自动找到影片旁边的字幕文件，也读影片自带的，包括蓝光的图片字幕。时间、大小、颜色和位置都能调。
- **接着看**：从上次停下的地方继续，放完自动接下一部。有历史记录、播放列表和播放队列。
- **精细控制**：进度条预览、逐格前后、循环一段、保存画面、切换音轨。
- **各平台自己的操作**：桌面用键盘、滚轮和右键菜单，手机用手势。窗口变大变小、手机横过来，布局都跟着变。
- **十种语言**：简体中文、繁体中文、英语、日语、韩语、德语、法语、西班牙语、葡萄牙语、俄语。译文还没有请母语者校对过。

![播放器：移到进度条上，就看得见那里的画面](docs/pictures/player.webp)

<p align="center">
  <img src="docs/pictures/phone-library.webp" width="24%" alt="手机上的片库">
  <img src="docs/pictures/phone-speed.webp" width="24%" alt="手机上的倍速盘">
  <img src="docs/pictures/phone-queue.webp" width="24%" alt="手机上的播放队列">
  <img src="docs/pictures/phone-subtitles.webp" width="24%" alt="手机上的字幕面板">
  <img src="docs/pictures/phone-side.webp" width="97%" alt="手机横过来看，带着外挂字幕">
</p>

常用的键：空格暂停，← → 退进 5 秒（Ctrl 30 秒，Shift 1 分钟），↑ ↓ 音量，X C Z 减速、加速、恢复，D F 前后一格，Enter 全屏，A 换音轨，L 队列，I 影片信息。完整的一张表在 设置 → 快捷键。

## 网络影片

系统的播放器读网络上的文件时，一般只开一个连接、提前缓冲几秒，一拖动就全部丢掉重来。Kadro 在播放器和服务器之间加了一层（`crates/kadro-stream`）：

- 几个连接同时下载，按影片的码率和正在用的倍速决定提前多少。
- 手指停在进度条上的哪里，就先取哪里的数据，不等松手。
- 看过的部分留在本机，默认最多 2 GB。往回拖、下次再看都不用重新下载。
- 连接断了自动接上。

![倍速盘上的蓝色，是当前网速跟得上的速度](docs/pictures/cloud.webp)

下面是同一部影片（1080p，8 Mbit/s）在两种模拟线路上的测量。每种速度放 12 秒，再拖动 5 次，一共测三遍，百分比取中间的一遍：

| | GStreamer 直接播放 | 经过 Kadro |
| --- | --- | --- |
| **国内的服务器**：每次请求等 40 毫秒，每个连接 2.5 MB/s | | |
| 画面停住的时间，1× / 2× / 3× | 5% / 45% / 63% | 2% / 1% / 1% |
| 拖动后多久接着放 | 1.8–3.5 秒 | 0.2–0.8 秒 |
| **另一个大洲的服务器**：每次请求等 200 毫秒，每个连接 1.5 MB/s | | |
| 画面停住的时间，1× / 2× / 3× | 11% / 72% / 85% | 7% / 1% / 1% |
| 拖动后多久接着放 | 3.2–6.4 秒 | 0.6–2.3 秒 |

自己测：`KADRO_FILM=film.mkv cargo test --release -p kadro-gst -- --ignored --nocapture smooth`

## 平台

| 平台 | 播放和解码 | 做到哪里 |
| --- | --- | --- |
| Linux（GTK 4.14、GStreamer 1.24 以上） | GStreamer，由 `crates/kadro-gst` 接到 GTK。NVIDIA、Intel 和 AMD 显卡硬解；HDR 影片转换到普通屏幕 | 在 Ubuntu 26.04 上用 NVIDIA 显卡运行，在 Ubuntu 24.04 上通过全部测试。没有在 Intel 和 AMD 显卡上试过 |
| Android 8.0 以上 | 系统的 `MediaPlayer`，硬解由它决定 | 在 Android 16 和 Android 11 的模拟器上运行，没有在真机上试过 |
| iOS 15、macOS 14 以上 | 系统的 `AVPlayer`，硬解由它决定 | 没有构建过。Rust 部分通过了这两个系统的编译检查，界面只跑过不开窗口的测试 |
| Windows 10 1809 以上 | 系统的 Media Foundation，硬解由它决定 | 同上 |

NSH 的 `Video` 不提供音轨和取画面的接口，Linux 和 Android 上由 Kadro 自己补上。进度条预览、保存画面和切换音轨因此只在这两个平台上有。

## 格式

Linux 上能放什么，取决于装了哪些 GStreamer 插件。下面是 Debian 和 Ubuntu 的包名，Kadro 的 `.deb` 会带上前五个：

| 软件包 | 用来 |
| --- | --- |
| `gstreamer1.0-plugins-base` | 播放的主干，Ogg |
| `gstreamer1.0-plugins-good` | MKV、WebM、MP4、AVI、FLV，VP8、VP9，变速不变调 |
| `gstreamer1.0-plugins-bad` | TS、MPEG、MXF，用显卡解码 |
| `gstreamer1.0-libav` | H.264、H.265、MPEG-2、MPEG-4，AAC、AC-3、DTS 等 |
| `gstreamer1.0-gl` | 用显卡处理画面 |
| `gstreamer1.0-plugins-ugly` | WMV、RealMedia |
| `va-driver-all` | Intel 和 AMD 显卡的驱动 |

AV1 用处理器解码的部分编在 Kadro 里，不用另装。

其他系统上由系统的播放器决定：`AVPlayer` 不认 MKV、WebM 和 AVI；Android 的 `MediaPlayer` 不认 AVI、WMV 和 MPEG-2，多数手机也没有 DTS 和 AC-3。遇到放不了的，Kadro 会说出缺的是哪一种格式。只缺声音或只缺画面时，剩下的照样放。

TS（`.ts`、`.m2ts`，录下来的电视和蓝光）在 Android 上多一道工序。系统的播放器在 TS 里往后跳，要把中间的部分全部读一遍，里面的 H.265 它也不认。所以 Kadro 边读边把 TS 换成 MKV 的封装再交给它，画面和声音原样不动，也不占额外的空间。AC-3 和 DTS 的声音换不过去：片子里还有 AAC、MP3 或 MP2 时只带上这些；只有 AC-3 或 DTS、而手机又能解码时，就把 TS 原样交给系统，往后跳会慢。

没有索引的 MKV（例如没录完就断掉的）在 Android 上要等系统读完整个文件才开始放。

字幕不依赖系统。外挂的认 SRT、ASS、SSA、WebVTT、SAMI、MicroDVD 和 LRC，自动识别编码；影片自带的认 SRT、ASS、WebVTT、MP4 的文字字幕和蓝光的 PGS。

## 构建

需要 Rust 1.97 以上，和 [NSH](https://nsh.dev/docs/installation) 0.11.1：

```sh
curl -fsSL https://nsh.dev/install.sh | NSH_VERSION=v0.11.1 sh
```

### Linux

在 Ubuntu 24.04 上试过：

```sh
sudo apt install build-essential clang pkg-config dpkg-dev \
  libgtk-4-dev libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev libdav1d-dev \
  gstreamer1.0-plugins-{base,good,bad,ugly} gstreamer1.0-libav gstreamer1.0-gl

cd app
nsh run --target linux    # 运行
tools/linux.py            # 打包：.nsh/out/ 里的 .deb 和 .tar.gz
```

打出来的包能装在同样新和更新的系统上，所以要给别人用，就在 Ubuntu 24.04 上打包。

### Android

需要 JDK 21、Android SDK 36 和 NDK：

```sh
rustup target add aarch64-linux-android
export ANDROID_HOME=~/Android/Sdk

cd app
tools/android.sh    # 编译 Kadro 自己的 Java 类，克隆之后和改动它们之后各一次
nsh package App.tsx --target android --abi arm64-v8a    # .nsh/out/Kadro.apk
```

这样打出来的 APK 用的是调试密钥。正式发布时用 `--keystore` 换成自己的。

### iOS、macOS、Windows

要在对应的系统上构建：macOS 上 `nsh run --target macos` 或 `ios`，Windows 上 `nsh run --target windows`。[CI](.github/workflows/ci.yml) 里写了每个平台的步骤，但还没有运行过，第一次构建可能要修些小问题。

## 开发

| 目录 | 内容 |
| --- | --- |
| `app/` | 应用：界面（`src/`）、文字（`locales/`）、设计规范（`DESIGN.md`） |
| `app/ext/kadro-native/` | 把 Rust 核心交给界面的桥 |
| `crates/kadro-stream/` | 网络影片：直链与 WebDAV、多连接下载、预读、缓存，读容器里的索引、音轨和字幕 |
| `crates/kadro-library/` | 片库、历史、播放列表、服务器（SQLite，密码在系统的钥匙串里） |
| `crates/kadro-files/` | 本地文件夹：浏览、排序 |
| `crates/kadro-subtitle/` | 字幕：各种格式、编码识别、和影片配对 |
| `crates/kadro-gst/` | Linux 的播放后端 |
| `crates/kadro-origin/` | 测试用的服务器：可以限速、断线、不响应 |

测试：

```sh
xvfb-run -a cargo test --workspace    # 核心。Linux 的播放后端要在有显示的环境里测

cd app
nsh check                             # 类型，和漏掉的译文
tools/test.sh                         # 界面，不开窗口
tools/test.sh --linux                 # 在真实的 GTK 和 GStreamer 上播放影片
```

- **改外观**：先改 `app/DESIGN.md` 和 `app/theme.json`，再改代码。`nsh run gallery.tsx --target linux` 摆出所有组件的每种样子。
- **加一种语言**：在 `app/locales/` 里照 `en.yml` 写一份，设置里的语言列表会自己多出一项。`nsh check` 会指出漏掉的句子。
- **试坏网络**：`cargo run -p kadro-origin -- --total 1M --delay 200 ~/Videos` 起一个慢服务器，`--help` 里有断线、限制连接数、要求登录等选项。
- **换了依赖**：运行 `app/tools/notices.py`，更新随应用附带的许可清单。

## 还没有做的

- iOS、macOS 和 Windows 上的构建、试用和打包签名
- iOS、macOS 和 Windows 上的进度条预览、保存画面和切换音轨
- 媒体键和系统的播放控件上的「上一部」「下一部」：NSH 现在只传播放、暂停和停止
- DVD 的 VobSub 字幕，和单独的 `.sup` 文件
- Linux 上杜比视界 profile 5 的颜色

## 许可

代码以 [Apache-2.0](LICENSE) 授权。附带的 [Lucide](https://lucide.dev) 图标（ISC）和 [Martian Mono](https://github.com/evilmartians/mono) 字体（OFL）各有许可，编进应用的所有第三方代码列在 [NOTICES.txt](app/assets/NOTICES.txt)。

截图里的影片是 Blender 基金会的开放电影：[Tears of Steel](https://mango.blender.org)、[Sintel](https://durian.blender.org)、[Big Buck Bunny](https://peach.blender.org)（CC BY 3.0）和 [Elephants Dream](https://orange.blender.org)（CC BY 2.5）。《钢铁之泪》各集是从 Tears of Steel 切出来的片段。
