<img src="../images/new-conscirpt-hero-image.png" alt="VERA20K 横幅" width="100%">

<p align="center" dir="ltr">
  <a href="README.vi.md" lang="vi">Tiếng Việt</a> · <a href="README.sv.md" lang="sv">Svenska</a> · <strong>简体中文</strong> · <a href="README.zh-TW.md" lang="zh-TW">繁體中文</a> · <a href="README.de.md" lang="de">Deutsch</a> · <a href="README.ar.md" lang="ar" dir="rtl"><img src="../images/readme-arabic.svg" height="24" align="top" alt="العربية"></a> · <a href="README.es.md" lang="es">Español</a> · <a href="README.ko.md" lang="ko">한국어</a> · <a href="README.ru.md" lang="ru">Русский</a> · <a href="README.th.md" lang="th">ไทย</a> · <a href="README.tr.md" lang="tr">Türkçe</a> · <a href="../../README.md" lang="en">English</a>
</p>
<p align="center" dir="ltr">
  <a href="https://discord.gg/kmjRUn5m5F"><img src="https://img.shields.io/badge/dynamic/xml?url=https://badgen.net/discord/online-members/kmjRUn5m5F&amp;query=substring-after%28/%2A/%40aria-label%2C%20%27%3A%20%27%29&amp;label=VERA20K%20Discord&amp;style=flat&amp;color=5865F2&amp;logo=discord&amp;logoColor=white&amp;cacheSeconds=3600" alt="加入 Discord" height="23" align="middle"></a>
  <img src="https://img.shields.io/badge/VERA20K_QQ-1097193563-1EBAFC?style=flat&amp;logo=qq&amp;logoColor=white" alt="QQ 群 (VERA20K)" height="23" align="middle">
  <img src="https://img.shields.io/badge/RA20K.com_QQ-319832195-1EBAFC?style=flat&amp;logo=qq&amp;logoColor=white" alt="QQ 群 (RA20K.com)" height="23" align="middle">
  <a href="https://space.bilibili.com/3747591147752186"><img src="https://img.shields.io/badge/Bilibili-VERA20K-FB7299?style=flat&amp;labelColor=FB7299&amp;logo=bilibili&amp;logoColor=white" alt="哔哩哔哩上的 VERA20K" height="23" align="middle"></a>
  <a href="https://space.bilibili.com/24957695"><img src="https://img.shields.io/badge/Bilibili-Rust%E7%BA%A2%E8%AD%A6-FB7299?style=flat&amp;labelColor=FB7299&amp;logo=bilibili&amp;logoColor=white" alt="哔哩哔哩上的 Rust红警" height="23" align="middle"></a>
</p>

# VERA20K

VERA20K 是一个由社区主导、使用 Rust 重新实现的《红色警戒2：尤里的复仇》开源引擎。无论是开发还是游玩，都请自行准备一份该游戏。

VERA20K 由玩家打造、为玩家而做，项目的方向由玩家说了算。

<img src="../images/vera20k-screenshots.png" alt="VERA20K 遭遇战设置界面和游戏画面" width="100%">

## 下载与游玩

1. 从 Steam 或 EA app 安装《红色警戒2：尤里的复仇》。
2. 从[发布页面](https://github.com/YuriPlanet/vera20k/releases)下载适合你系统的 VERA20K。
3. 打开下载的文件。它会找到你的游戏，并把 VERA20K 安装到单独的文件夹。

遇到问题？请看[帮助页面](https://vera20k.org/zh/help)。

想在 Android 手机或平板（64 位 ARM）上玩？从 v0.4.8 起，可以在 [Android 版发布页](https://github.com/YuriPlanet/vera20k-shell/releases)下载 APK。

想在 Nintendo Switch 上玩？可以试试 chumenzuoguai 制作的非官方[自制软件移植版](https://gitee.com/chumenzuoguai/vera20k-switch/releases)。

想在鸿蒙电脑上玩？可以试试 IChuJianI 制作的非官方 [HRA20K 移植版](https://github.com/IChuJianI/HRA20K/releases)。

## 现状

遭遇战、局域网和在线对战都已经能玩，VERA20K 还有不少原版没有的功能，比如阵型指令、地形变形和 RA2 模式。模组和地图还可以用 [Wasm 模块](../zh-CN/wasm-modules/guide.md)加入自己的代码。战役还没做完。接下来我们想把战役做完，让大规模战斗在旧电脑上也能流畅运行，再加入新的游戏模式和功能。我们还想修复 bug，改进随机地图生成器，并把界面做得更好，尤其是多人游戏的界面。

## 参与贡献

**我们重视的 PR** — 代码重构、性能优化、寻路、UI/UX、随机地图生成器。

贡献者可以负责引擎的某些部分，并有很大的自由度去做推动 VERA20K 发展的改动。

维护者会协助审查、集成和合并。你的贡献会完整保留你的署名。贡献条款请参阅 [CONTRIBUTING.md](../../CONTRIBUTING.md)。

管理员：[Halvor Nikolai Rusten](https://github.com/hrusten)、[Randerion(HaoJun0823)](https://github.com/HaoJun0823)、[libi](https://github.com/libi)、[Norrapat Nimmanee](https://github.com/icharge)

维护者：[风雨声](https://github.com/996666925)、[Kironix](https://github.com/EncoreAlpha)、[zzzzzzzh321](https://github.com/zzzzzzzh321)、[八音盒](https://github.com/1372704087)、[hathlife](https://github.com/hathlife)、[IronShock](https://github.com/IronShock)

讨论在 [Discord](https://discord.gg/kmjRUn5m5F) 和 QQ 群（1097193563）进行。

## 架构

引擎分为三个主要部分：

- **模拟层：** 负责游戏状态和逻辑。
- **渲染层：** 使用原版游戏的美术素材，在 GPU 上绘制地形、单位和建筑。
- **应用层：** 处理输入、菜单、音频和平台集成，并连接各个系统。

这种分离有助于保持游戏行为的确定性。

箭头表示数据流向：

![应用层向模拟层发送指令并接收世界状态，再向渲染层发送绘制数据。](../images/architecture.zh-CN.png)

### 引擎与平台壳

本仓库是引擎。对每个平台，它只包含 Rust 入口和与平台桥接的原生一侧，不包含平台应用。平台壳负责把引擎做成应用：平台工程、引擎调用的平台语言代码（Kotlin、Swift、ArkTS 等）、图标等应用素材、打包、签名和应用发布。

- [vera20k-shell](https://github.com/YuriPlanet/vera20k-shell) 存放官方的各平台壳：目前是 Android，iOS、鸿蒙、Nintendo Switch 和 ARM Linux 在计划中。
- 其他嵌入引擎的应用（例如 VERA20K 启动器的 Android 版）是各自独立的壳，直接基于本仓库构建。

Windows、macOS 和 Linux 的桌面安装包目前仍在本仓库构建。

## 编译与运行

<p dir="ltr">
  <a href="https://github.com/YuriPlanet/vera20k/actions/workflows/linux.yml?query=branch%3Amain" title="最近一次手动运行的 Linux 库测试"><img src="https://github.com/YuriPlanet/vera20k/actions/workflows/linux.yml/badge.svg?branch=main" alt="Linux 库测试" height="23" align="middle"></a>
  <a href="https://github.com/YuriPlanet/vera20k/actions/workflows/windows.yml?query=branch%3Amain" title="最近一次手动运行的 Windows 库测试"><img src="https://github.com/YuriPlanet/vera20k/actions/workflows/windows.yml/badge.svg?branch=main" alt="Windows 库测试" height="23" align="middle"></a>
  <a href="https://yuriplanet.github.io/vera20k/stats/" title="Rust 代码行数"><img src="https://yuriplanet.github.io/vera20k/stats/badges/rust-loc.svg" alt="Rust 代码行数" height="23" align="middle"></a>
  <a href="https://yuriplanet.github.io/vera20k/stats/#pillars" title="AI Rust 代码健康评级"><img src="https://yuriplanet.github.io/vera20k/stats/badges/rust-health.svg" alt="AI Rust 代码健康评级" height="23" align="middle"></a>
  <a href="https://yuriplanet.github.io/vera20k/stats/#subsystems" title="AI 技术债务比例"><img src="https://yuriplanet.github.io/vera20k/stats/badges/tech-debt.svg" alt="AI 技术债务比例" height="23" align="middle"></a>
</p>

你需要：

- **Rust 和 Git：** 通过 rustup 安装的 [Rust](https://rustup.rs/) 1.97 或更高版本，以及
  [Git](https://git-scm.com/)。
- **构建工具：** Windows 上需要 Visual Studio 的 C++ 生成工具，Rust 安装程序会提示安装；macOS 上运行
  `xcode-select --install`；Debian 和 Ubuntu 上运行 `sudo apt install build-essential libasound2-dev libxkbcommon-x11-0 pkg-config`。

```sh
git clone https://github.com/YuriPlanet/vera20k.git
cd vera20k
cp config.toml.example config.toml
# 运行前，编辑 config.toml，将 ra2_dir 设为你的游戏文件夹：
cargo run --release --bin vera20k
```

现在游戏应该会启动。祝你开发和测试愉快！

## 我们如何开发

贡献者在人工指导和审查下，借助 AI 编程助手构建和维护 VERA20K。我们研究原版游戏的行为，在 Rust 中重新实现兼容的游戏机制和文件格式，并通过[对比工具](../../tools/native_oracle.md)和实际游玩验证兼容性。AI 助手遵循 [AGENTS.md](../../AGENTS.md)。

<a href="https://yuriplanet.github.io/vera20k/stats/"><img src="https://yuriplanet.github.io/vera20k/stats/repo-stats.svg" alt="VERA20K 仓库统计：Rust 代码行数、AI 代码质量评分、技术债务与 150 天趋势" width="100%"></a>

<!-- Chinese-only section: intentionally absent from README.md and the other translations. -->
## 致中国玩家和开发者

VERA20K 的开发者都是你们的朋友。我们希望把庞大的中国红警玩家群体与世界各地的玩家联系在一起，让大家可以一起对战。

我们非常希望中国的开发者和玩家加入进来，和我们一起开发、一起游玩！
欢迎在 GitHub 上[提交 issue](https://github.com/YuriPlanet/vera20k/issues)，或者来 [Discord](https://discord.gg/kmjRUn5m5F) 或 QQ 群（群号 1097193563）找我们。
用中文写 issue 也完全没问题。

## 自定义

你可以添加自己的模组、地图、音乐等内容。这些文件放在 VERA20K 文件夹中：Windows 上是安装文件夹，macOS 上是 `~/Library/Application Support/VERA20k`，Linux 上是 `~/.local/share/VERA20k`。

VERA20K 默认使用《尤里的复仇》原版规则。你可以在 **Options** 菜单中调整声音、画面和操作设置，也可以开启 VERA 专属功能。游戏会将设置保存在 `VERA.INI` 中，其中 VERA 专属选项位于 `[VERA]` 节。

- **模组：** 在 **Options → Mods** 中，**Add Mod** 可以安装你下载的模组，**New Mod** 可以开始制作你自己的模组。每个模组在 `Mods` 中都有自己的文件夹。
- **地图：** 把 `.map`、`.mpr` 或 `.yrm` 文件放进 `Maps`，即可在遭遇战中游玩。在线下载的地图也会保存在这里。
- **音乐：** 把 WAV 或 AUD 文件放进 `musics`，并在其中添加 `music.ini`，在 `[Music]` 下写入 `enable=yes`。你的音乐会在对局中与游戏音乐一起播放；设置 `ExclusiveMode=yes` 则只播放你的音乐。
- **高清美术：** [高清美术包](../en/hd-art.md)的安装和选择方式与模组相同。之后在 **Options** 中开启 **HD art**。
- **语言：** `vera20k.<language>.ini` 文件可以添加语言或修改游戏文本。参见[翻译指南](../../src/i18n/README.md)。

大厅设置、模组和地图都能改变对局规则。模组和地图可以通过 INI 文件启用 VERA20K 支持的 [Ares](../en/ares.md)、[Phobos](../en/phobos.md) 和 [Kratos](../zh-CN/kratos.md) 功能。模组也可以通过附带 `ares.mix` 来启用 Ares。部分 Phobos 功能尚未移植，游戏中暂时没有。

想制作自己的模组，可以从[模组制作指南](../en/modding.md)开始。

## 支持项目

<a href="https://paypal.me/vera20k"><img src="https://img.shields.io/badge/Donate_via_PayPal-FFC439?style=flat&amp;logo=paypal&amp;logoColor=003087" alt="通过 PayPal 支持 VERA20K" height="23"></a>

所有收到的捐款都将根据
[TIBTRE 贡献账本](https://github.com/YuriPlanet/tibtre-ledger)分配给贡献者。

贡献者收款方式：

<p><img src="https://img.shields.io/badge/PayPal-003087?style=flat&amp;logo=paypal&amp;logoColor=white" alt="PayPal" height="23"> <img src="https://img.shields.io/badge/China_UnionPay-E21836?style=flat&amp;logo=data:image/svg%2Bxml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9Ii02IC02IDI2OCAxNzIiPjxwYXRoIGQ9Ik01MC4wNDE2MzEsMC4wMDA2Njc1NjMzMDUgTDExMy44MjAyMTEsMC4wMDA2Njc1NjMzMDUgQzEyMi43MjMxMjcsMC4wMDA2Njc1NjMzMDUgMTI4LjI2MDQzOCw3LjI1NzMxMzQ1IDEyNi4xODM1NTgsMTYuMTg5NzY1NyBMOTYuNDkwMDcxNSwxNDMuNjc1NDE2IEM5NC4zOTQ1MzY1LDE1Mi41NzY3NzcgODUuNDgwNzM5LDE1OS44Mzk2NDEgNzYuNTcxNjA1LDE1OS44Mzk2NDEgTDEyLjc5OTI0MzMsMTU5LjgzOTY0MSBDMy45MDg3NjQsMTU5LjgzOTY0MSAtMS42NDA5ODQ0NCwxNTIuNTc2Nzc3IDAuNDM1ODk2MjA4LDE0My42NzU0MTYgTDMwLjE0MTgxODYsMTYuMTg5NzY1NyBDMzIuMjE4Njk5Myw3LjI1NzMxMzQ1IDQxLjEyNzgzMzMsMC4wMDA2Njc1NjMzMDUgNTAuMDQxNjMxLDAuMDAwNjY3NTYzMzA1IiBmaWxsPSIjRTIxODM2IiBzdHJva2U9IiNmZmYiIHN0cm9rZS13aWR0aD0iOCIgc3Ryb2tlLWxpbmVqb2luPSJyb3VuZCIvPjxwYXRoIGQ9Ik0xMDguNTEzMjgzLDAuMDAwNjY3NTYzMzA1IEwxODEuODU3MDE4LDAuMDAwNjY3NTYzMzA1IEMxOTAuNzU4Mzc4LDAuMDAwNjY3NTYzMzA1IDE4Ni43NDQ1MjcsNy4yNTczMTM0NSAxODQuNjUwNTQ2LDE2LjE4OTc2NTcgTDE1NC45NjE3MjQsMTQzLjY3NTQxNiBDMTUyLjg3ODYyNSwxNTIuNTc2Nzc3IDE1My41Mjg0MjcsMTU5LjgzOTY0MSAxNDQuNjA4NDExLDE1OS44Mzk2NDEgTDcxLjI2NDY3NzUsMTU5LjgzOTY0MSBDNjIuMzQ0NjYxNSwxNTkuODM5NjQxIDU2LjgyNDQ0OTUsMTUyLjU3Njc3NyA1OC45MTk5ODUsMTQzLjY3NTQxNiBMODguNjA3MjUyNSwxNi4xODk3NjU3IEM5MC43MTUyMjQsNy4yNTczMTM0NSA5OS42MDU3MDM1LDAuMDAwNjY3NTYzMzA1IDEwOC41MTMyODMsMC4wMDA2Njc1NjMzMDUiIGZpbGw9IiMwMDQ0N0MiIHN0cm9rZT0iI2ZmZiIgc3Ryb2tlLXdpZHRoPSI4IiBzdHJva2UtbGluZWpvaW49InJvdW5kIi8%2BPHBhdGggZD0iTTE3OC45NDc4MywwLjAwMDY2NzU2MzMwNSBMMjQyLjcyNjQwOSwwLjAwMDY2NzU2MzMwNSBDMjUxLjY0MTc2MiwwLjAwMDY2NzU2MzMwNSAyNTcuMTc5MDc0LDcuMjU3MzEzNDUgMjU1LjA4NTA5MywxNi4xODk3NjU3IEwyMjUuMzk2MjcxLDE0My42NzU0MTYgQzIyMy4zMDA3MzYsMTUyLjU3Njc3NyAyMTQuMzgwNzE5LDE1OS44Mzk2NDEgMjA1LjQ2NjkyMiwxNTkuODM5NjQxIEwxNDEuNzE3ODc5LDE1OS44Mzk2NDEgQzEzMi43OTc4NjMsMTU5LjgzOTY0MSAxMjcuMjY1MjE1LDE1Mi41NzY3NzcgMTI5LjM1NDUzMiwxNDMuNjc1NDE2IEwxNTkuMDQ4MDE3LDE2LjE4OTc2NTcgQzE2MS4xMjQ4OTksNy4yNTczMTM0NSAxNzAuMDI3ODE0LDAuMDAwNjY3NTYzMzA1IDE3OC45NDc4MywwLjAwMDY2NzU2MzMwNSIgZmlsbD0iIzAwN0I4NCIgc3Ryb2tlPSIjZmZmIiBzdHJva2Utd2lkdGg9IjgiIHN0cm9rZS1saW5lam9pbj0icm91bmQiLz48L3N2Zz4%3D" alt="China UnionPay" height="23"> <img src="https://img.shields.io/badge/Alipay-1677FF?style=flat&amp;logo=alipay&amp;logoColor=white" alt="Alipay" height="23"> <img src="https://img.shields.io/badge/Vipps-FF5B24?style=flat&amp;logo=data:image/svg%2Bxml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjQzLjUgMjEuNSAyNyAyNyI%2BPHBhdGggZD0iTTU3LjMsNDAuNmMzLjcsMCw1LjgtMS44LDcuOC00LjRjMS4xLTEuNCwyLjUtMS43LDMuNS0wLjlzMS4xLDIuMywwLDMuN2MtMi45LDMuOC02LjYsNi4xLTExLjMsNi4xIGMtNS4xLDAtOS42LTIuOC0xMi43LTcuN2MtMC45LTEuMy0wLjctMi43LDAuMy0zLjRzMi41LTAuNCwzLjQsMUM1MC41LDM4LjMsNTMuNSw0MC42LDU3LjMsNDAuNnogTTY0LjIsMjguM2MwLDEuOC0xLjQsMy0zLDMgcy0zLTEuMi0zLTNzMS40LTMsMy0zQzYyLjgsMjUuMyw2NC4yLDI2LjYsNjQuMiwyOC4zeiIgZmlsbD0iI2ZmZiIvPjwvc3ZnPg%3D%3D" alt="Vipps" height="23"> <img src="https://img.shields.io/badge/SEPA-2D4B9A?style=flat&amp;logo=sepa&amp;logoColor=white" alt="SEPA" height="23"> <img src="https://img.shields.io/badge/Bitcoin-F7931A?style=flat&amp;logo=bitcoin&amp;logoColor=white" alt="Bitcoin" height="23"></p>

## 媒体

<p>
  <img src="../images/cnc-vietnam.webp" width="64" height="64" align="left" alt="Command &amp; Conquer Vietnam (YouTube)">
  Command &amp; Conquer Vietnam 频道介绍了 VERA20K。<br>
  <a href="https://www.youtube.com/watch?v=njpQRCTZ_MY">Arctic Circle 30：1 对 29 个冷酷 AI</a>&nbsp;·
  <a href="https://www.youtube.com/watch?v=7r_z_7w0InA&amp;t=1440s">Survival Fortress 5.0</a>&nbsp;·
  <a href="https://www.youtube.com/watch?v=wHDX_ixacF0&amp;t=329s">FlyingZ Elite Survival Map</a><br clear="all">
</p>

<p>
  <img src="../images/haojun0823.webp" width="64" height="64" align="left" alt="HaoJun0823">
  HaoJun0823 频道介绍了 VERA20K。<br>
  <a href="https://www.youtube.com/watch?v=ucz-EiMeW88">在 VERA20K 0.41 中玩《红色警戒 2》</a>&nbsp;·
  <a href="https://www.youtube.com/watch?v=VSY0hmheC1Y">下载与安装指南及常见问题</a><br clear="all">
</p>

## 地图编辑器

<p>
  <a href="https://github.com/996666925/ra2-map-editor"><img src="https://ra2.diy/favicon.svg" width="64" height="64" align="left" alt="YR Map Editor"></a>
  <a href="https://github.com/996666925/ra2-map-editor">YR Map Editor</a><br>
  制作《尤里的复仇》地图，并在 VERA20K 中试玩。<br clear="all">
</p>

<p>
  <a href="https://play.thaira2.com/fa2/"><img src="https://play.thaira2.com/fa2/assets/fa2/logo.png" width="64" height="64" align="left" alt="RA2:YR web map editor"></a>
  <a href="https://play.thaira2.com/fa2/">RA2:YR web map editor</a>（THAI RA2 LOVERS 制作）<br>
  在浏览器中用你自己的游戏文件制作《尤里的复仇》地图。<br clear="all">
</p>

<p>
  <a href="https://github.com/handama/FA2sp/releases"><img src="https://avatars.githubusercontent.com/u/55939089?s=128" width="64" height="64" align="left" alt="handama"></a>
  <a href="https://github.com/handama/FA2sp/releases">FA2sp HDM Edition</a>（handama 制作）<br>
  在 Windows 上制作《尤里的复仇》地图，附带大量额外工具和修复。<br clear="all">
</p>

## 致谢与法律声明

感谢 OpenRA、XCC Mixer、ModEnc wiki、Project Perfect Mod、EA 以 GPL 许可证发布的
《命令与征服》和《红色警戒》源码、World-Altering Editor、Final Alert、YRpp、Ares、Phobos，
以及其他为此做出贡献的项目和社区。

版权所有 © 2026 Halvor Nikolai Rusten 及 VERA20K 贡献者。
VERA20K 是一个使用 Rust 编写的独立重新实现，旨在兼容零售版《红色警戒2：尤里的复仇》的游戏文件。本项目不分发 `gamemd.exe` 或其他零售版《尤里的复仇》文件。VERA20K 的源代码采用 [GPLv3](../../LICENSE-GPL) 许可证，并在适用范围内附带[附加条款](../../LEGAL.md#additional-terms)（参见 [LEGAL.md](../../LEGAL.md)）。本项目还包含各自遵循其对应许可证的第三方开源组件，包括下方署名的项目。VERA20K 的独立品牌美术资源保留所有权利（All Rights Reserved），不采用 GPLv3 授权，且 GPLv3 不授予任何商标或品牌使用权（参见 [LEGAL.md](../../LEGAL.md#vera20k-branding)）。

玩家需自行提供《红色警戒2：尤里的复仇》的游戏文件。Command & Conquer、Red Alert 和 Yuri's Revenge 是 Electronic Arts Inc. 的商标。零售版游戏文件仍归 Electronic Arts 所有，截图和应用图标（《红色警戒2》的红星）中展示了 Electronic Arts 所有的游戏美术资源。VERA20K 与 Electronic Arts 无隶属关系，也未获其认可。

This product includes software developed by the [Ares Contributors](../../LICENSES/Ares.txt).

This product includes software developed by the [Phobos Developers](../en/phobos.md#original-project-and-authors).

This product includes software developed by the [Kratos Authors](../zh-CN/kratos.md).

**在分享、出售或复刻（fork）VERA20K 之前，请先阅读[法律声明](../../LEGAL.md)。**

## 文档

- [文档地形图](https://yuriplanet.github.io/vera20k/atlas/)：按玩法、扩展、构建、规则、界面与联机等主题，在线浏览全部文档。
- [引擎统计与 Rust 代码健康](https://yuriplanet.github.io/vera20k/stats/)：代码规模、150 天趋势，以及由 AI 评估的 Rust 代码质量与技术债务。
- [WebAssembly 预览版](../zh-CN/wasm.md)：在浏览器中运行的可选单人版本。
- [模组制作指南](../en/modding.md)：模组能做什么、不能做什么，以及 VERA20K 与原版游戏的区别。
- [INI 配置方案](../en/ini-roots.md)：选择规则、美术和 AI 文件。
- [Ares](../en/ares.md)、[Phobos](../en/phobos.md)、[Kratos](../zh-CN/kratos.md)、[NPatch](../en/npatch.md) 和 [VeraX](../zh-CN/verax.md)：扩展的支持情况与限制。
- [引擎概览](../en/index.md)：代码结构以及引擎各部分如何协同工作。
- [开发者工具](../../tools/README.md)：构建、测试和资源检查。
- [地图测试](../../tools/map_observation.md)：脚本化场景、截图和对局观察。
- [原版对比](../../tools/native_oracle.md)：将行为与原版游戏进行对比。

本文件译自 [README.md](../../README.md)，请与英文版保持同步。
