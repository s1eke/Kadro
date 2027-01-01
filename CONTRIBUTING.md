# 参与开发

怎么构建和测试、代码放在哪里，见 [README](README.md#构建)。这里说怎么提交。

## 提交说明

按 [Conventional Commits 1.0.0](https://www.conventionalcommits.org/zh-hans/v1.0.0/) 写，用英文：

```
<type>(<scope>): <subject>

<body>

<footer>
```

例如：

```
fix(stream): resume as soon as the late data has arrived

A player that ran dry waited for five more seconds of film, as on a line
that is too slow. Usually a single request was a few tenths of a second
late, and the data after it was already here; such a stall took two to
three seconds. If the line is fast enough, wait only for what the player
reads next, usually a quarter of a second.
```

### 第一行

- 不超过 72 个字符，末尾不加句号。
- `subject` 用祈使句，小写开头：写 `add …`、`keep …`，不写 `added …`、`adds …`。
- 说的是用起来有什么变化，不是改了哪些文件。
- 不兼容的改动在冒号前加 `!`，并在脚注里用 `BREAKING CHANGE:` 说明。

`type` 从这些里选一个：

| type | 用于 |
| --- | --- |
| `feat` | 新功能 |
| `fix` | 修正错误 |
| `perf` | 更快或更省，结果不变 |
| `refactor` | 只改代码的结构，行为不变 |
| `docs` | 只改文档 |
| `style` | 只改排版 |
| `test` | 只改测试 |
| `build` | 构建、打包和依赖 |
| `ci` | GitHub Actions |
| `chore` | 以上都不是的杂事 |
| `revert` | 撤回以前的提交，正文里写明是哪一个 |

`scope` 说改在哪里。牵涉好几处、说不出主要是哪一处时不写：

| scope | 用于 |
| --- | --- |
| `app` | 界面，`app/src/` |
| `native` | 界面和核心之间的桥，`app/ext/kadro-native/` |
| `stream`、`library`、`files`、`subtitle`、`sound`、`aac`、`gst`、`mf`、`origin`、`viewer` | `crates/` 里的同名部分，省去 `kadro-` |
| `android`、`linux`、`windows`、`macos`、`ios` | 只和一个系统有关、跨了几个部分的改动 |
| `i18n` | 界面文字和译文 |

### 正文

- 和第一行隔一个空行，每行不超过 72 个字符。
- 先写原来的问题和原因，再写现在怎么做。从代码里看得出来的不用重复。
- 写到快慢，给出实际测得的数字；写到某个系统，说明是运行过还是只编译过。
- 同一件事的几个部分用 `-` 逐条列出。
- 看第一行就明白的改动可以不写正文。

### 脚注

`BREAKING CHANGE:`、`Fixes #12`、`Co-Authored-By:` 这些放在最后，和正文隔一个空行。

## 每个提交

一个提交只做一件事，单独拿出来也能构建、能通过测试。整理代码和增加功能分开提交。提交之前先运行：

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
xvfb-run -a cargo test --workspace
cd app && nsh check && tools/test.sh
```

## 推送之后

GitHub Actions 每次都会：

- 在 Linux、Windows 和 macOS 上跑测试，看 Android 和 iOS 的代码能不能编译（[ci.yml](.github/workflows/ci.yml)）。只改了文档的不跑。
- 查依赖里的已知漏洞和许可，查代码和工作流里的安全问题（[security.yml](.github/workflows/security.yml)）。依赖的规则在 [deny.toml](deny.toml) 里。

每天凌晨从 `main` 构建所有平台的安装包，测试全部通过才发布到 [nightly](https://github.com/s1eke/Kadro/releases/tag/nightly)（[nightly.yml](.github/workflows/nightly.yml)）。想提前拿到某个分支的安装包，在 Actions 页手动运行 Package。

GitHub 有时分不出 macOS 的机器，有时中途丢了机器。`main` 上因此没跑完的任务，由 [retry.yml](.github/workflows/retry.yml) 自动再跑；PR 上的要自己点 Re-run failed jobs。

Dependabot 每周提一次升级依赖的 PR。合并前在它的分支上运行 `app/tools/notices.py`，更新随应用附带的许可清单。
