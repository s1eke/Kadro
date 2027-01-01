# 安全

## 报告漏洞

请[私下报告](https://github.com/s1eke/Kadro/security/advisories/new)，不要写在公开的 issue 里。写上受影响的版本和系统、怎么重现；能附上引发问题的影片或服务器设置更好。

Kadro 会打开来路不明的影片和字幕，也会连接别人的服务器，所以下面这些尤其想知道：

- 一个文件或一台服务器能让 Kadro 崩溃、执行代码，或者读写不该碰的文件
- 保存的服务器密码被别的应用读到，或者发给了别的服务器
- 安装包或发布流程被人动手脚

## 支持的版本

只修最新的[每日构建](https://github.com/s1eke/Kadro/releases/tag/nightly)。

## 核对下载的文件

每个安装包都带有 GitHub 签发的来源证明，说明它是由这个仓库的哪个提交构建的。核对要 2.49 以上的 [`gh`](https://cli.github.com)，Debian 和 Ubuntu 自带的可能更旧：

```sh
gh attestation verify Kadro-linux-x86_64.deb --repo s1eke/Kadro
```

Android 版一直用同一把密钥签名，证书的 SHA-256 指纹是：

```
84:E6:14:A1:59:FA:D8:AE:8E:55:95:7D:AD:7E:49:69:9B:D4:AA:59:46:98:16:6C:FB:25:AE:F3:FB:DB:F3:B5
```
