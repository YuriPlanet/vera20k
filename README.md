<img src="docs/images/new-conscirpt-hero-image.png" alt="VERA20K hero image" width="100%">

<p align="center" dir="ltr">
  <a href="docs/readme/README.vi.md" lang="vi">Tiếng Việt</a> · <a href="docs/readme/README.sv.md" lang="sv">Svenska</a> · <a href="docs/readme/README.zh-CN.md" lang="zh-CN">简体中文</a> · <a href="docs/readme/README.zh-TW.md" lang="zh-TW">繁體中文</a> · <a href="docs/readme/README.de.md" lang="de">Deutsch</a> · <a href="docs/readme/README.ar.md" lang="ar" dir="rtl"><img src="docs/images/readme-arabic.svg" height="24" align="top" alt="العربية"></a> · <a href="docs/readme/README.es.md" lang="es">Español</a> · <a href="docs/readme/README.ko.md" lang="ko">한국어</a> · <a href="docs/readme/README.ru.md" lang="ru">Русский</a> · <a href="docs/readme/README.th.md" lang="th">ไทย</a> · <a href="docs/readme/README.tr.md" lang="tr">Türkçe</a> · <strong>English</strong>
</p>
<p align="center" dir="ltr">
  <a href="https://github.com/YuriPlanet/vera20k/actions/workflows/linux.yml?query=branch%3Amain" title="Latest Linux library test run (run manually)"><img src="https://github.com/YuriPlanet/vera20k/actions/workflows/linux.yml/badge.svg?branch=main" alt="Linux library tests" height="23" align="middle"></a>
  <a href="https://github.com/YuriPlanet/vera20k/actions/workflows/windows.yml?query=branch%3Amain" title="Latest Windows library test run (run manually)"><img src="https://github.com/YuriPlanet/vera20k/actions/workflows/windows.yml/badge.svg?branch=main" alt="Windows library tests" height="23" align="middle"></a>
  <a href="https://discord.gg/kmjRUn5m5F"><img src="https://img.shields.io/badge/dynamic/xml?url=https://badgen.net/discord/online-members/kmjRUn5m5F&amp;query=substring-after%28/%2A/%40aria-label%2C%20%27%3A%20%27%29&amp;label=VERA20K%20Discord&amp;style=flat&amp;color=5865F2&amp;logo=discord&amp;logoColor=white&amp;cacheSeconds=3600" alt="Join Discord" height="23" align="middle"></a>
  <img src="https://img.shields.io/badge/VERA20K_QQ-1097193563-1EBAFC?style=flat&amp;logo=qq&amp;logoColor=white" alt="QQ group (VERA20K)" height="23" align="middle">
  <img src="https://img.shields.io/badge/RA20K.com_QQ-319832195-1EBAFC?style=flat&amp;logo=qq&amp;logoColor=white" alt="QQ group (RA20K.com)" height="23" align="middle">
</p>

<!-- Keep all translated READMEs (docs/readme/) in sync when changing the text below. -->

# VERA20K

VERA20K is a community-led open-source reimplementation of the Red Alert 2: Yuri's Revenge engine
in Rust. Bring your own copy of the game to start developing or gaming.

VERA20K is made by gamers, for gamers, and gamers have the final say in where it goes.

<img src="docs/images/vera20k-screenshots.png" alt="VERA20K skirmish setup screen and in-game view" width="100%">

## Download and play

1. Install Red Alert 2: Yuri's Revenge from Steam or the EA app.
2. Download VERA20K for your system from the [releases page](https://github.com/YuriPlanet/vera20k/releases/latest).
3. Open the download and follow the setup instructions.

**On a Mac**, copy the entire Yuri’s Revenge game folder from your Windows installation.
Choose the DMG ending in `macos-arm64.dmg` for Apple silicon or `macos-x64.dmg` for Intel.
Drag VERA20K to Applications and open it. If prompted, select the folder that contains
both `ra2md.mix` and `ra2.mix`.

Stuck? See the [help page](https://vera20k.org/help).

On an Android phone or tablet with a 64-bit ARM chip? From v0.4.8, get the APK from the [Android releases](https://github.com/YuriPlanet/vera20k-shell/releases).

On a Nintendo Switch? Try the unofficial [homebrew port](https://gitee.com/chumenzuoguai/vera20k-switch/releases) by chumenzuoguai.

On a HarmonyOS PC? Try the unofficial [HRA20K port](https://github.com/IChuJianI/HRA20K/releases) by IChuJianI.

## Status

- **Skirmish and multiplayer:** Offline Skirmish (up to 120 players), LAN and online matches (up to 30 players), with Quick Match, ranked play, spectating, replays and shared armies.
- **Campaigns:** Playable solo and in co-op, though individual missions still need testing and fixes.
- **Platforms:** Windows, macOS, Linux and Android, plus an optional desktop launcher and a [browser preview](docs/en/wasm.md).
- **Beyond the original:** VERA AI, improved pathfinding, formation orders, [breakable ice sheets](docs/en/ts-ice.md), expanded random maps, an experimental Red Alert 2 mode and [Wasm modules](docs/en/wasm-modules/guide.md).

## Contributing

VERA20K needs all kinds of people to help out, whether you code, test, translate, write docs, make
maps or help in other ways. Just join the [VERA20K Discord](https://discord.gg/kmjRUn5m5F) and we'll
help each other out.

**Valued PRs** — refactoring, performance, pathfinding, UI/UX, random map generator.

Contributors can take responsibility for engine areas, with broad freedom to make changes that
move VERA20K forward.

Maintainers will help with review, integration and merging. You'll keep full credit for your
contribution. See [CONTRIBUTING.md](CONTRIBUTING.md) for contribution terms.

Admins: [Halvor Nikolai Rusten](https://github.com/hrusten), [Randerion(HaoJun0823)](https://github.com/HaoJun0823), [libi](https://github.com/libi), [Norrapat Nimmanee](https://github.com/icharge)

Maintainers: [风雨声](https://github.com/996666925), [Kironix](https://github.com/EncoreAlpha), [zzzzzzzh321](https://github.com/zzzzzzzh321), [八音盒](https://github.com/1372704087), [hathlife](https://github.com/hathlife), [IronShock](https://github.com/IronShock)

Discussion is on [Discord](https://discord.gg/kmjRUn5m5F) and in the QQ group (1097193563).

## Architecture

The engine has three main parts:

- **Simulation:** Owns gameplay state and logic.
- **Rendering:** Draws terrain, units and buildings on the GPU using the original game's art.
- **Application:** Handles input, menus, audio, and platform integration, connecting the systems.

This separation supports deterministic gameplay.

Arrows show data flow:

![Application sends commands to simulation, which returns world state; application sends draw data to rendering.](docs/images/architecture.png)

### Engine and platform shells

This repository is the engine. For each platform it holds only the Rust entry point and the native half of the bridge to the platform, not a platform app. A platform shell builds the app around the engine: the platform project, the platform-language code the engine calls (Kotlin, Swift, ArkTS and so on), icons and other app assets, packaging, signing and the app's releases.

- [vera20k-shell](https://github.com/YuriPlanet/vera20k-shell) holds the official shells: Android now, with iOS, HarmonyOS and Nintendo Switch planned.
- Other apps that embed the engine, such as the VERA20K launcher's Android app, are shells of their own and build against this repository directly.

The desktop installers for Windows, macOS and Linux (x64 and ARM64) are still built here.

## Build and run

You need:

- **Rust and Git:** [Rust](https://rustup.rs/) 1.97 or later, installed with rustup, and
  [Git](https://git-scm.com/).
- **Build tools:** on Windows, the Visual Studio C++ build tools, which the Rust installer offers
  to install; on macOS, `xcode-select --install`; on Debian and Ubuntu,
  `sudo apt install build-essential libasound2-dev libxkbcommon-x11-0 pkg-config`.

```sh
git clone https://github.com/YuriPlanet/vera20k.git
cd vera20k
cp VERA.INI.example VERA.INI
# Set [Paths] GameDir in VERA.INI to your game folder before running.
cargo run --locked --profile fast --bin vera20k
```

The game should now start up. Have fun developing and testing!

## How we work

Contributors build and maintain VERA20K with the help of AI coding agents under human direction
and review. We study how the original game behaves, reimplement compatible mechanics and file
formats in Rust, and verify compatibility with [comparison tools](tools/native_oracle.md) and
playtesting. Agents follow [AGENTS.md](AGENTS.md).

## Customization

You can add your own mods, maps, music and more. They go in the VERA20K folder: the install
folder on Windows, `~/Library/Application Support/VERA20k` on macOS and `~/.local/share/VERA20k`
on Linux.

VERA20K uses the original Yuri's Revenge rules by default. In **Options**, you can change
sound, graphics and controls or turn on VERA features. The game saves your preferences in
`VERA.INI`, with VERA-specific options under `[VERA]`. The same file holds your game
folder and mod selection under `[Paths]`. See [the example](VERA.INI.example) and
[profile locations and migration](docs/en/modding.md#the-vera20k-folder).

- **Mods:** in **Options → Mods**, **Add Mod** installs a mod you downloaded or, with **Make Your Own**, starts a new one. Each mod gets its own folder in `Mods`.
- **Maps:** put `.map`, `.mpr` or `.yrm` files in `Maps` or its subfolders to play them in Skirmish. Maps you download online are saved there too.
- **Music:** put WAV or AUD files in `musics` and add a `music.ini` there with `enable=yes` under `[Music]`. Your songs then play in matches alongside the game's music; `ExclusiveMode=yes` plays only yours.
- **HD art:** an [HD art pack](docs/en/hd-art.md) is installed and picked like a mod. Its art shows right away; you can turn **HD art** off in **Options**.
- **Languages:** a `vera20k.<language>.ini` file adds a language or changes the game's text. See [translating](src/i18n/README.md).

Lobby settings, mods and maps can change the rules for a match. Mods and maps can enable supported
[Ares](docs/en/ares.md), [Phobos](docs/en/phobos.md) and [Kratos](docs/en/kratos.md) features through their
INI files. A mod can also enable Ares by including `ares.mix`. Some Phobos features are not in the
game yet: they still wait to be ported.

To create a mod, start with the [modding guide](docs/en/modding.md).

## Support

<a href="https://paypal.me/vera20k"><img src="https://img.shields.io/badge/Donate_via_PayPal-FFC439?style=flat&amp;logo=paypal&amp;logoColor=003087" alt="Support VERA20K via PayPal" height="23"></a>

All donations received are distributed
to contributors according to the [TIBTRE contribution ledger](https://github.com/YuriPlanet/tibtre-ledger).

Payouts to contributors:

<p><img src="https://img.shields.io/badge/PayPal-003087?style=flat&amp;logo=paypal&amp;logoColor=white" alt="PayPal" height="23"> <img src="https://img.shields.io/badge/China_UnionPay-E21836?style=flat&amp;logo=data:image/svg%2Bxml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9Ii02IC02IDI2OCAxNzIiPjxwYXRoIGQ9Ik01MC4wNDE2MzEsMC4wMDA2Njc1NjMzMDUgTDExMy44MjAyMTEsMC4wMDA2Njc1NjMzMDUgQzEyMi43MjMxMjcsMC4wMDA2Njc1NjMzMDUgMTI4LjI2MDQzOCw3LjI1NzMxMzQ1IDEyNi4xODM1NTgsMTYuMTg5NzY1NyBMOTYuNDkwMDcxNSwxNDMuNjc1NDE2IEM5NC4zOTQ1MzY1LDE1Mi41NzY3NzcgODUuNDgwNzM5LDE1OS44Mzk2NDEgNzYuNTcxNjA1LDE1OS44Mzk2NDEgTDEyLjc5OTI0MzMsMTU5LjgzOTY0MSBDMy45MDg3NjQsMTU5LjgzOTY0MSAtMS42NDA5ODQ0NCwxNTIuNTc2Nzc3IDAuNDM1ODk2MjA4LDE0My42NzU0MTYgTDMwLjE0MTgxODYsMTYuMTg5NzY1NyBDMzIuMjE4Njk5Myw3LjI1NzMxMzQ1IDQxLjEyNzgzMzMsMC4wMDA2Njc1NjMzMDUgNTAuMDQxNjMxLDAuMDAwNjY3NTYzMzA1IiBmaWxsPSIjRTIxODM2IiBzdHJva2U9IiNmZmYiIHN0cm9rZS13aWR0aD0iOCIgc3Ryb2tlLWxpbmVqb2luPSJyb3VuZCIvPjxwYXRoIGQ9Ik0xMDguNTEzMjgzLDAuMDAwNjY3NTYzMzA1IEwxODEuODU3MDE4LDAuMDAwNjY3NTYzMzA1IEMxOTAuNzU4Mzc4LDAuMDAwNjY3NTYzMzA1IDE4Ni43NDQ1MjcsNy4yNTczMTM0NSAxODQuNjUwNTQ2LDE2LjE4OTc2NTcgTDE1NC45NjE3MjQsMTQzLjY3NTQxNiBDMTUyLjg3ODYyNSwxNTIuNTc2Nzc3IDE1My41Mjg0MjcsMTU5LjgzOTY0MSAxNDQuNjA4NDExLDE1OS44Mzk2NDEgTDcxLjI2NDY3NzUsMTU5LjgzOTY0MSBDNjIuMzQ0NjYxNSwxNTkuODM5NjQxIDU2LjgyNDQ0OTUsMTUyLjU3Njc3NyA1OC45MTk5ODUsMTQzLjY3NTQxNiBMODguNjA3MjUyNSwxNi4xODk3NjU3IEM5MC43MTUyMjQsNy4yNTczMTM0NSA5OS42MDU3MDM1LDAuMDAwNjY3NTYzMzA1IDEwOC41MTMyODMsMC4wMDA2Njc1NjMzMDUiIGZpbGw9IiMwMDQ0N0MiIHN0cm9rZT0iI2ZmZiIgc3Ryb2tlLXdpZHRoPSI4IiBzdHJva2UtbGluZWpvaW49InJvdW5kIi8%2BPHBhdGggZD0iTTE3OC45NDc4MywwLjAwMDY2NzU2MzMwNSBMMjQyLjcyNjQwOSwwLjAwMDY2NzU2MzMwNSBDMjUxLjY0MTc2MiwwLjAwMDY2NzU2MzMwNSAyNTcuMTc5MDc0LDcuMjU3MzEzNDUgMjU1LjA4NTA5MywxNi4xODk3NjU3IEwyMjUuMzk2MjcxLDE0My42NzU0MTYgQzIyMy4zMDA3MzYsMTUyLjU3Njc3NyAyMTQuMzgwNzE5LDE1OS44Mzk2NDEgMjA1LjQ2NjkyMiwxNTkuODM5NjQxIEwxNDEuNzE3ODc5LDE1OS44Mzk2NDEgQzEzMi43OTc4NjMsMTU5LjgzOTY0MSAxMjcuMjY1MjE1LDE1Mi41NzY3NzcgMTI5LjM1NDUzMiwxNDMuNjc1NDE2IEwxNTkuMDQ4MDE3LDE2LjE4OTc2NTcgQzE2MS4xMjQ4OTksNy4yNTczMTM0NSAxNzAuMDI3ODE0LDAuMDAwNjY3NTYzMzA1IDE3OC45NDc4MywwLjAwMDY2NzU2MzMwNSIgZmlsbD0iIzAwN0I4NCIgc3Ryb2tlPSIjZmZmIiBzdHJva2Utd2lkdGg9IjgiIHN0cm9rZS1saW5lam9pbj0icm91bmQiLz48L3N2Zz4%3D" alt="China UnionPay" height="23"> <img src="https://img.shields.io/badge/Alipay-1677FF?style=flat&amp;logo=alipay&amp;logoColor=white" alt="Alipay" height="23"> <img src="https://img.shields.io/badge/Vipps-FF5B24?style=flat&amp;logo=data:image/svg%2Bxml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjQzLjUgMjEuNSAyNyAyNyI%2BPHBhdGggZD0iTTU3LjMsNDAuNmMzLjcsMCw1LjgtMS44LDcuOC00LjRjMS4xLTEuNCwyLjUtMS43LDMuNS0wLjlzMS4xLDIuMywwLDMuN2MtMi45LDMuOC02LjYsNi4xLTExLjMsNi4xIGMtNS4xLDAtOS42LTIuOC0xMi43LTcuN2MtMC45LTEuMy0wLjctMi43LDAuMy0zLjRzMi41LTAuNCwzLjQsMUM1MC41LDM4LjMsNTMuNSw0MC42LDU3LjMsNDAuNnogTTY0LjIsMjguM2MwLDEuOC0xLjQsMy0zLDMgcy0zLTEuMi0zLTNzMS40LTMsMy0zQzYyLjgsMjUuMyw2NC4yLDI2LjYsNjQuMiwyOC4zeiIgZmlsbD0iI2ZmZiIvPjwvc3ZnPg%3D%3D" alt="Vipps" height="23"> <img src="https://img.shields.io/badge/SEPA-2D4B9A?style=flat&amp;logo=sepa&amp;logoColor=white" alt="SEPA" height="23"> <img src="https://img.shields.io/badge/Bitcoin-F7931A?style=flat&amp;logo=bitcoin&amp;logoColor=white" alt="Bitcoin" height="23"></p>

## Reporting a problem

For a crash, freeze or rendering fault, attach `logs/ra2.log`, `logs/session.json`, and the latest `logs/crashes/<run>/report.txt` with its `system.txt`. You can run `vera20k --export-diagnostics` locally to build a redacted ZIP package at `logs/diagnostics-<UTC>.zip` (one JSON summary line on stdout; the package is never uploaded automatically). See [logs and crash diagnostics](docs/en/logging.md#exporting-a-diagnostics-package) for details and the `--include-replay` option.

## Media

<p>
  <img src="docs/images/cnc-vietnam.webp" width="64" height="64" align="left" alt="Command &amp; Conquer Vietnam (YouTube)">
  VERA20K is featured on Command &amp; Conquer Vietnam.<br>
  <a href="https://www.youtube.com/watch?v=njpQRCTZ_MY">1 vs 29 Brutal AI on Arctic Circle 30</a>&nbsp;·
  <a href="https://www.youtube.com/watch?v=7r_z_7w0InA&amp;t=1440s">Survival Fortress 5.0</a>&nbsp;·
  <a href="https://www.youtube.com/watch?v=wHDX_ixacF0&amp;t=329s">FlyingZ Elite Survival Map</a><br clear="all">
</p>

<p>
  <img src="docs/images/haojun0823.webp" width="64" height="64" align="left" alt="HaoJun0823">
  VERA20K is featured on HaoJun0823.<br>
  <a href="https://www.youtube.com/watch?v=ucz-EiMeW88">Red Alert 2 in VERA20K 0.41</a>&nbsp;·
  <a href="https://www.youtube.com/watch?v=VSY0hmheC1Y">Download and installation guide &amp; FAQ</a><br clear="all">
</p>

## Map editors

<p>
  <a href="https://github.com/996666925/ra2-map-editor"><img src="https://ra2.diy/favicon.svg" width="64" height="64" align="left" alt="YR Map Editor"></a>
  <a href="https://github.com/996666925/ra2-map-editor">YR Map Editor</a><br>
  Create Yuri’s Revenge maps and playtest them in VERA20K.<br clear="all">
</p>

<p>
  <a href="https://play.thaira2.com/fa2/"><img src="https://play.thaira2.com/fa2/assets/fa2/logo.png" width="64" height="64" align="left" alt="RA2:YR web map editor"></a>
  <a href="https://play.thaira2.com/fa2/">RA2:YR web map editor</a> by THAI RA2 LOVERS<br>
  Make Yuri’s Revenge maps in your browser with your own game files.<br clear="all">
</p>

<p>
  <a href="https://github.com/handama/FA2sp/releases"><img src="https://avatars.githubusercontent.com/u/55939089?s=128" width="64" height="64" align="left" alt="handama"></a>
  <a href="https://github.com/handama/FA2sp/releases">FA2sp HDM Edition</a> by handama<br>
  Make Yuri’s Revenge maps on Windows, with many extra tools and fixes.<br clear="all">
</p>

## Credits and legal

Thanks to OpenRA, XCC Mixer, the ModEnc wiki, Project Perfect Mod, EA's GPL source release of
Command & Conquer and Red Alert, World-Altering Editor, Final Alert, YRpp, Ares, Phobos and
many others.

Copyright © 2026 Halvor Nikolai Rusten and VERA20K contributors.
VERA20K is an independent Rust reimplementation built for compatibility with retail Red Alert 2:
Yuri's Revenge game files. It does not distribute `gamemd.exe` or other retail Yuri's Revenge
files. VERA20K's source code is licensed under the [GPLv3](LICENSE-GPL) with
[additional terms](LEGAL.md#additional-terms) where applicable (see [LEGAL.md](LEGAL.md)). The
project also includes third-party open-source components under their respective licenses, including
those credited below. VERA20K's standalone branding artwork is All Rights Reserved (not licensed
under the GPLv3), and the GPLv3 grants no trademark or branding rights (see
[LEGAL.md](LEGAL.md#vera20k-branding)).

Players supply their own Yuri's Revenge game files. Command & Conquer, Red Alert and Yuri's Revenge
are trademarks of Electronic Arts Inc. The retail game files remain the property of Electronic Arts,
and the screenshots and the app icon (Red Alert 2's red star) show game art owned by Electronic
Arts. VERA20K is not affiliated with or endorsed by Electronic Arts.

This product includes software developed by the [Ares Contributors](LICENSES/Ares.txt).

This product includes software developed by the [Phobos Developers](docs/en/phobos.md#original-project-and-authors).

This product includes software developed by the [Kratos Authors](docs/en/kratos.md#original-project-and-authors).

**Read the [legal notice](LEGAL.md) before you share, sell or fork VERA20K.**

## Documentation

- [Documentation Atlas](https://yuriplanet.github.io/vera20k/atlas/): browse all documentation in the browser by topic — gameplay, extensions, build, rules, interface and multiplayer.
- [Repository Statistics](https://yuriplanet.github.io/vera20k/stats/): lines of Rust over 150 days, test counts, unsafe footprint and subsystem refactoring targets.
- [WebAssembly preview](docs/en/wasm.md): an opt-in browser build with single-player and optional online play (can join desktop rooms on the same build).
- [Modding guide](docs/en/modding.md): what mods can and can't do, and how VERA20K differs from the original game.
- [INI profiles](docs/en/ini-roots.md): choosing rules, art and AI files.
- [Ares](docs/en/ares.md), [Phobos](docs/en/phobos.md), [Kratos](docs/en/kratos.md)
  and [NPatch](docs/en/npatch.md): extension support and limitations.
- [Engine overview](docs/en/index.md): code layout and how the engine fits together.
- [Developer tools](tools/README.md): builds, tests and asset inspection.
- [Map testing](tools/map_observation.md): scripted scenarios, screenshots and match observations.
- [Native comparisons](tools/native_oracle.md): comparing behavior with the original game.

<a href="https://yuriplanet.github.io/vera20k/stats/"><img src="https://yuriplanet.github.io/vera20k/stats/repo-stats.svg" alt="VERA20K repository statistics: lines of Rust over 150 days, automated tests, workspace crates, safe Rust and technical debt counters" width="100%"></a>
