# Kadro

Kadro 是一个开源的视频播放器，Linux、Android、Windows、macOS 和 iOS 共用一套代码。本地文件、NAS 和网盘、网页直链上的影片，都可以随意拖动、倍速播放。快捷键沿用 PotPlayer 的习惯。

界面由 [NSH](https://github.com/longbridge/nsh) 画成各平台的原生控件，播放用它的 `Video` 组件。片库、网络协议、缓存和字幕用 Rust 写成，各平台共用。名字是世界语里的「画格」。

> 还没有发布过版本。Linux、Android 和 Windows 版已经能用，其中 Windows 版只在虚拟机里试过；iOS 和 macOS 版还没有构建过，见[平台](#平台)。

![片库：上次看到哪里，就印着哪一格](docs/pictures/library.webp)

## 能做什么

- **倍速**：0.25× 到 4×，每格 0.05，声音不变调。每部影片记得自己的速度。
- **网络**：SMB 和 NFS 共享、WebDAV、网页直链。边看边存，拖动和倍速时很少停下来等。
- **字幕**：自动找到影片旁边的字幕文件，也读影片自带的，包括蓝光的图片字幕。时间、大小、颜色和位置都能调。
- **接着看**：从上次停下的地方继续，放完自动接下一部。有历史记录和播放队列。
- **播放列表**：本机和网络上的影片可以排在同一个列表里。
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

有的服务器只能从头传文件，要不了中间的一段，例如 `python3 -m http.server`。这时 Kadro 用一个连接把整个文件取到本机，同时开始放：到了的部分随便拖动，没到的会说还要等多久。这样的影片放着的时候可以超过缓存的上限，关掉之后再删到上限以内。有几种要多等一会儿：

- 索引在文件最后的 MP4 和 MOV，整个文件到了才开始放。MKV 没有这个问题。
- TS 在 Linux 上整个文件到了才能拖动，在 Android 和 Windows 上到了才开始放。
- 没写明时长的 MKV 和 WebM，在 Linux 和 Windows 上立刻开始放，整个文件到了以后重新打开一次才能拖动；在 Android 上到了才开始放。
- 本机磁盘放不下的，在 Linux 和 Windows 上只能从头往后放，在 Android 上放不了。其中 AVI 和索引在最后的 MP4、MOV，在 Windows 上还要先等整个文件传完。

### 连接服务器

点侧栏「网络」旁的加号添加服务器。加好之后像本机文件夹一样浏览、播放、加进播放列表，里面常用的文件夹可以固定到侧栏。

| 协议 | |
| --- | --- |
| SMB | Windows 共享、NAS、Samba。支持 SMB 2 和 3，包括签名和加密，可以用访客身份；不支持 SMB 1 |
| NFS | 第 3 版。没有密码，按用户和组的编号认人。从 Linux 和 Android 连接时，服务器要允许非特权端口：Linux 上是 `insecure`，群晖上是「允许来自非特权端口的连接」 |
| WebDAV | HTTP 和 HTTPS，可以信任自签名证书 |

只放一部影片时不用添加服务器，直接打开它的地址：`https://…`、`smb://nas/films/a.mkv`、`nfs://nas/films/a.mkv`，或者 `\\nas\films\a.mkv`。密码存在系统的钥匙串里。

### 存在本机的东西

服务器上没放过的影片也有封面：第一次看到时从服务器取几 MB 数据，做成一张小图存在本机，片库、文件夹和播放列表共用这一张。按流量计费的网络上不取，也可以关掉。

封面和看过的部分都放在本机的缓存文件夹里，超过上限时先删最久没用的。设置 → 存储 里看得到各占多少、在哪里，可以分别清除，也可以一次全部清除。历史和播放列表不在里面，不会跟着丢。

### 快多少

下面是同一部影片（1080p，8 Mbit/s）在两种模拟线路上的测量。「直接」是系统自己的播放器去读服务器：Linux 上是 GStreamer，Windows 上是 Media Foundation。服务器限制每个连接的速度，几个连接加起来最多是它的四倍。

每种速度放 12 秒，再拖动 5 次，一共测三遍。拖动写的是最快和最慢的一次，其余取中间的一遍：

| | Linux 直接 | Linux 经过 Kadro | Windows 直接 | Windows 经过 Kadro |
| --- | --- | --- | --- | --- |
| **国内的服务器**：每次请求等 40 毫秒，每个连接 2.5 MB/s | | | | |
| 打开后多久开始放 | 0.8 秒 | 0.5 秒 | 2.7 秒 | 0.5 秒 |
| 画面停住的时间，1× / 2× / 3× | 0 / 14 / 38% | 0 / 0 / 0% | 0 / 0 / 0% | 0 / 0 / 0% |
| 拖动后多久接着放 | 1.2–2.0 秒 | 0.2–0.3 秒 | 1.1–2.1 秒 | 0.1–0.2 秒 |
| **另一个大洲的服务器**：每次请求等 200 毫秒，每个连接 1.5 MB/s | | | | |
| 打开后多久开始放 | 1.8 秒 | 1.7 秒 | 5.4 秒 | 1.6 秒 |
| 画面停住的时间，1× / 2× / 3× | 0 / 49 / 65% | 0 / 0 / 0% | 0 / 0 / 23% | 4 / 0 / 0% |
| 拖动后多久接着放 | 2.4–3.8 秒 | 0.2–1.6 秒 | 2.4–3.8 秒 | 0.1–1.5 秒 |

Linux 是 Ubuntu 26.04，Windows 是 Windows 11 的虚拟机。

自己测要一部五分钟以上的影片，`KADRO_FILM` 写它的完整路径：

```sh
KADRO_FILM=~/Videos/film.mkv cargo test --release -p kadro-gst -- --ignored --nocapture smooth
```

Windows 上在 PowerShell 里：

```powershell
$env:KADRO_FILM = "$HOME\Videos\film.mkv"
cargo test --release -p kadro-native -- --ignored --nocapture smooth
```

## 平台

| 平台 | 播放和解码 | 做到哪里 |
| --- | --- | --- |
| Linux（GTK 4.14、GStreamer 1.24 以上） | GStreamer，由 `crates/kadro-gst` 接到 GTK。NVIDIA、Intel 和 AMD 显卡硬解；HDR 影片转换到普通屏幕 | 在 Ubuntu 26.04 上用 NVIDIA 显卡运行，在 Ubuntu 24.04 上通过全部测试。没有在 Intel 和 AMD 显卡上试过 |
| Android 10 以上 | 系统的 `MediaPlayer`，硬解由它决定。它不会解的声音由 `crates/kadro-sound` 解 | 在 Android 10、11 和 16 的模拟器上运行，没有在真机上试过 |
| iOS 15、macOS 14 以上 | 系统的 `AVPlayer`，硬解由它决定 | 没有构建过。Rust 部分通过了这两个系统的编译检查，界面只跑过不开窗口的测试 |
| Windows 10 1809 以上 | 系统的 Media Foundation，影片由 `crates/kadro-mf` 交给它，硬解由它决定。它不会解的声音由 `crates/kadro-sound` 解 | 在 Windows 11 的虚拟机里运行。虚拟机没有显卡，所以没有见过它硬解 |

NSH 的 `Video` 不提供音轨和取画面的接口，Linux、Android 和 Windows 上由 Kadro 自己补上。封面、进度条预览、保存画面和切换音轨因此在 iOS 和 macOS 上还没有。

Android 10 上不能按文件夹浏览设备：那里还没有「所有文件访问权限」，NSH 又不让应用在清单里声明 `requestLegacyExternalStorage`。影片从「本机视频」、系统的文件选择器和网络上打开。

设备上影片旁边的字幕文件在那里也不会自动加载，因为系统不让应用看见它。在字幕面板里点「选择文件…」，打开的就是影片所在的文件夹。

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

其他系统上由系统的播放器决定：

- **Windows** 认 MKV、WebM、MP4、TS、AVI、WMV 和 MPEG。DTS、TrueHD、FLAC、ALAC、Opus、Vorbis 这些它不会解或解不全的声音由 Kadro 解。H.265、AV1、VP9 和 MPEG-2 的画面有时要到 Microsoft Store 装微软的扩展，Kadro 会说缺哪一个，并带你过去。FLV、RMVB、10 bit 的 H.264，和 AVI 里标成 `avc1` 的 H.264 放不了。
- **Android** 的 `MediaPlayer` 不认 AVI 和 WMV，也不会解 MPEG-2 的画面。它不会解或者放不对的声音由 Kadro 解：AC-3、E-AC-3、DTS、TrueHD、ALAC，欧洲电视常用的 MP2，5.1 以上的 Opus 和 Vorbis，24 位的 PCM，还有一种会让它连影片都打不开的 5.1 AAC。
- **iOS 和 macOS** 的 `AVPlayer` 不认 MKV、WebM 和 AVI。

遇到放不了的，Kadro 会说出缺的是哪一种格式。只缺声音或只缺画面时，剩下的照样放。

有些影片在 Android 上多一道工序：Kadro 边读边把它们换成 MKV 的封装再交给系统的播放器，画面原样不动，也不占额外的空间。

- TS（`.ts`、`.m2ts`，录下来的电视和蓝光）。系统的播放器在 TS 里往后跳，要把中间的部分全部读一遍，里面的 H.265 它也不认。
- 带着系统放不了的声音的 MKV、MP4 和 MOV。声音在途中解成 PCM，几条音轨照样可以切换。
- 没有索引的 MKV 和 WebM，例如没录完就断掉的、浏览器录下的。系统的播放器要先把整个文件读一遍才开始放；Kadro 立刻开始，拖到哪里再去找那里的画面。时长没有写明的，从文件末尾找出来。

从网络上放没有索引的 MKV 和 WebM 时，Linux 的 GStreamer 也不能拖动，Kadro 给它补一份索引。

Windows 上，网络影片的数据由 Kadro 直接交给系统的播放器，不用等它先存够几秒才开始放；网速跟不上时，画面和声音一起停、一起继续。下面几种还由 Kadro 先拆开，再把画面和声音一包一包地交过去，内容原样不动，拖到哪里就从哪里放：

- TS。系统的播放器按码率估计位置，拖动后会落在目标后面。
- 网络上的 MKV 和 WebM，和本机没有索引的。没有索引时，系统的播放器完全不能拖动。
- 带着 ALAC 或 DTS 的 MP4 和 MOV，带着 MP2、AC-3 或 E-AC-3 的 MOV。系统的播放器看不见这些音轨，有时连影片也打不开。
- 画面或声音被编辑列表挪动过的 MP4 和 MOV，常见的是带 B 帧的，还有不重新编码剪出来的。系统的播放器不理会这个列表，画面会比声音慢 45–62 毫秒，或者放出剪掉的开头。带旋转标记的手机竖拍视频，和含有 Kadro 不认识的声音的，仍由系统直接读，画面还会慢。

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

打包的最后一步大约要 8 GB 内存。这样打出来的 APK 用的是调试密钥，正式发布时用 `--keystore` 换成自己的：手机只接受同一把密钥签的新版本。

### Windows

需要 [Git](https://git-scm.com)、[LLVM](https://releases.llvm.org)，和 Visual Studio 2022 生成工具里的「使用 C++ 的桌面开发」（带 Windows 11 SDK）。在 PowerShell 里：

```powershell
$env:NSH_VERSION = "v0.11.1"; irm https://nsh.dev/install.ps1 | iex
$env:LIBCLANG_PATH = "C:\Program Files\LLVM\bin"
$env:RUST_MIN_STACK = "268435456"    # windows 这个包很大，编译器的栈要大一些

cd app
nsh run --target windows                   # 运行
nsh package App.tsx --target windows       # .nsh\out\Kadro.zip，装了 Inno Setup 6 还有安装程序
```

打出来的程序没有签名，Windows 会在第一次打开时提醒。

### iOS、macOS

在 macOS 上 `nsh run --target macos` 或 `ios`。这两个平台还没有构建过，第一次可能要修些小问题。

[CI](.github/workflows/ci.yml) 里写了每个平台的步骤，但还没有运行过。

## 开发

| 目录 | 内容 |
| --- | --- |
| `app/` | 应用：界面（`src/`）、文字（`locales/`）、设计规范（`DESIGN.md`） |
| `app/ext/kadro-native/` | 把 Rust 核心交给界面的桥 |
| `crates/kadro-stream/` | 网络影片：直链、WebDAV、SMB 和 NFS，多连接下载、预读、缓存，读容器里的索引、音轨和字幕 |
| `crates/kadro-library/` | 片库、历史、播放列表、服务器（SQLite，密码在系统的钥匙串里） |
| `crates/kadro-files/` | 本地文件夹：浏览、排序 |
| `crates/kadro-subtitle/` | 字幕：各种格式、编码识别、和影片配对 |
| `crates/kadro-gst/` | Linux 的播放后端 |
| `crates/kadro-mf/` | Windows 的播放后端：把影片交给 Media Foundation，补上它缺的声音、选音轨和取画面 |
| `crates/kadro-sound/` | 声音解码：AC-3、DTS、TrueHD、AAC、MP2、ALAC、FLAC、Opus、Vorbis、PCM |
| `crates/kadro-aac/` | 读 AAC 的头：声道怎么排 |
| `crates/kadro-origin/` | 测试用的服务器：可以限速、断线、不响应 |
| `crates/kadro-viewer/` | 测播放器在坏网络上停多久 |

测试：

```sh
xvfb-run -a cargo test --workspace    # 核心。Linux 的播放后端要在有显示的环境里测，SMB 要装 samba，没有就跳过

cd app
nsh check                             # 类型，和漏掉的译文
tools/test.sh                         # 界面，不开窗口
tools/test.sh --desktop               # 在本机真实的窗口和播放器里放影片
```

Windows 上直接运行 `cargo test --workspace`，`tools/test.sh` 在 Git Bash 里运行。

- **改外观**：先改 `app/DESIGN.md` 和 `app/theme.json`，再改代码。`nsh run gallery.tsx --target linux` 摆出所有组件的每种样子。
- **加一种语言**：在 `app/locales/` 里照 `en.yml` 写一份，设置里的语言列表会自己多出一项。`nsh check` 会指出漏掉的句子。
- **试坏网络**：`cargo run -p kadro-origin -- --total 1M --delay 200 ~/Videos` 起一个慢服务器，`--help` 里有断线、限制连接数、要求登录等选项。
- **换了依赖**：运行 `app/tools/notices.py`，更新随应用附带的许可清单。
- **提交**：提交说明的格式和提交前要跑的检查见 [CONTRIBUTING.md](CONTRIBUTING.md)。

## 还没有做的

- iOS 和 macOS 上的构建和试用，三个系统上的签名
- iOS 和 macOS 上的封面、进度条预览、保存画面和切换音轨
- 媒体键和系统的播放控件上的「上一部」「下一部」：NSH 现在只传播放、暂停和停止
- DVD 的 VobSub 字幕，和单独的 `.sup` 文件
- Linux 上杜比视界 profile 5 的颜色

## 许可

代码以 [Apache-2.0](LICENSE) 授权。附带的 [Lucide](https://lucide.dev) 图标（ISC）和 [Martian Mono](https://github.com/evilmartians/mono) 字体（OFL）各有许可，编进应用的所有第三方代码列在 [NOTICES.txt](app/assets/NOTICES.txt)。

截图里的影片是 Blender 基金会的开放电影：[Tears of Steel](https://mango.blender.org)、[Sintel](https://durian.blender.org)、[Big Buck Bunny](https://peach.blender.org)（CC BY 3.0）和 [Elephants Dream](https://orange.blender.org)（CC BY 2.5）。《钢铁之泪》各集是从 Tears of Steel 切出来的片段。
