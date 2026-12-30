---
layout: default
title: "VERA20k"
lang: zh-CN
---

# VERA20k

[English](../en/) · **简体中文** · [Deutsch](../de/) · [العربية](../ar/) · [Русский](../ru/) · [Svenska](../sv/) · [ไทย](../th/) · [Türkçe](../tr/)

《红色警戒2：尤里的复仇》——用 Rust 从零重写。

这是一份简短的代码导览。如果它与代码不一致，以代码为准。每个模块开头的 `//!` 注释写明了它做什么、可以依赖谁。

## 代码结构

以下源码路径都在 `src/` 下。工作区有这些 crate：

- `vera20k-util`（`src/util/Cargo.toml`）包含共享工具。
- `vera20k-assets`（`src/assets/Cargo.toml`）包含资源格式读取器。
- `vera20k-rules`（`src/rules/Cargo.toml`）包含游戏规则：原版 INI 文件、它们的分层以及定义的类型。
- `vera20k-map`（`src/map/Cargo.toml`）包含地图、地形、战场（theater）、触发器、遭遇战模式与随机地图生成器。
- `vera20k-core`（`src/Cargo.toml`）包含模拟、网络与无头/遭遇战入口；重新导出 util、assets、rules 与 map。
- `vera20k-i18n`（`src/i18n/Cargo.toml`）包含 VERA 的本地化文本。
- `vera20k-ui`（`src/ui/Cargo.toml`）包含菜单与侧边栏的布局和状态。
- `vera20k-audio`（`src/audio/Cargo.toml`）包含音效与音乐播放。
- `vera20k-render`（`src/render/Cargo.toml`）包含 wgpu 渲染器。
- `vera20k-asset-tools`（`src/asset_tools/Cargo.toml`）包含 `asset` 程序背后的资源检查工具。
- `vera20k`（`Cargo.toml`）包含应用与游戏可执行文件；重新导出其他 crate 的模块。

- `sim/` — 全部游戏状态与确定性的玩法逻辑。
- `render/` — 基于 wgpu 的渲染器。
- `app/` — 窗口、输入、加载与存档；把 sim、render、ui、audio 与 net 连接起来。
- `ui/` — 菜单、对话框、游戏内界面与侧边栏。
- `audio/` — 音效与音乐。
- `net/` — LAN 与联机的 UDP 传输、可靠投递与同步命令交换。[Networking.md](Networking.md) 说明 LAN 与联机对局如何运作。
- `rules/` — 原版 INI 文件及其分层。
- `map/` — 地图、地形（theater）、地貌、触发器与随机地图生成器。
- `assets/` — 原版文件格式的解析器（`.mix`、`.shp`、`.vxl`、`.pal`、Bink 视频等）。
- `util/`、`asset_tools/` 与 `bin/` — 共享辅助代码、资源检查与额外程序。

## 各部分如何协作

`Simulation`（`src/sim/world/mod.rs`）持有可变的玩法状态。`SimRuntime` 把它绑定到对局资源；`SimRuntime::advance_frame()` 推进确定性的帧阶段。

应用把玩家输入转换成发给模拟的命令。每帧结束后，它把新状态交给渲染器，并播放这一帧产生的声音。渲染只读取模拟状态，而 `sim/` 从不依赖 `render/`、`ui/`、`audio/` 或 `net/`。

![应用把命令发送给模拟，模拟返回世界状态；应用把绘制数据发送给渲染。](../images/architecture.png)

## 确定性

相同的状态、输入与随机种子，在任何平台和 CPU 上都必须得到相同的结果。

- 模拟数学优先用定点 `SimFixed`，而不是浮点。
- 三条随机数流对应原版的三个生成器。在错误的流上抽取一次，会改变之后每一次抽取。
- 对象按原版的活动对象顺序依次行动。

正常游戏每 15 帧对整个状态计算一次哈希，写入诊断回放日志；测试与基准可以每帧计算。多人对战另有逐帧同步校验和，其计算、交换与比较由模拟、会话与网络命令的所有者处理。

## 功能文档

- [回放导出视频](replay-video.md)：用真实渲染器与 ffmpeg 把录像渲染成 MP4。
- [战役清单](campaign-manifest.md)：关卡、角色、结转、本地检查与房间设置。
- [自动修复](auto-repair.md)：在选项中开启后，受损建筑会自行修复。
- [战役游戏速度](campaign-game-speed.md)：游戏控制栏在每场战役任务中显示游戏速度，重新开始与下一关沿用你玩过的速度。
- [自动存档](autosave.md)：`[VERA] AutosaveMinutes=` 每隔几分钟保存一场离线对局。
- [存档压缩](save-compression.md)：`[VERA] SaveCompression=` 压缩新存档，而读取页仍能读出其文件头。
- [影片字幕](../en/movie-subtitles.md)：修复后的 CJK 字形裁切、`[VERA] MovieSubtitleOutline=` 选项，以及离线 `subtitle-preview` 渲染器。
- [色觉滤镜](color-vision-config.md)：`[VERA] ColorVisionMode=` 全视口色盲校正选项。
- [迷雾隐藏物体](fog-hides-objects.md)：`[VERA] FogHidesObjects=` 客户端选项，在战争迷雾下隐藏视野外的敌方物体并保留原版迷雾外观。
- [宽屏图片](../en/widescreen.md)：mod 或玩家自备的图片，用于 `[VERA] WideMainMenu=` 菜单、计分页与载入画面。
- [高清素材](../en/hd-art.md)：`[VERA] HdArtWithPack=` 开关、滚轮缩放的战场上叠加 AI 放大素材，以及高清侧边栏（Page Up 切换）。
- [Opus 音效与音乐](../en/opus-audio.md)：用 `<name>.opus` 文件替代某个音效、音乐或嘲讽语音播放。
- [WebM 影片](webm-movies.md)：用 `<name>.webm` 文件（AV1 与 Opus）替代 Bink 影片播放。
- [游戏结束画面](ini-end-game-screens.md)：判定卡、其主题与计分页自绘。
- [轮渡命令](ferry.md)：按 J 并点落点，让运输单位把人送过去，再回来接。
- [阵型线](formation-line.md)：按住 F 并用左键拖拽，把一队单位沿所画直线排开。
- [生命条显示模式](health-bars.md)：客户端选项 `[VERA] HealthBars=`。
- [RA2 模式](ra2-mode.md)：在选项中勾选，下次启动即玩原版《红色警戒2》。
- [修正原版游戏性 bug](original-bug-fixes.md)介绍了开启这项遭遇战选项后会修正哪些问题。
- [大厅玩家颜色](skirmish-colors.md)：大厅列出的三十种颜色，以及供 mod 自定义的 `[SkirmishColors]`。
- [界面布局](interface-layout.md)：`veraui.ini`，供 mod 自定义侧边栏、命令栏及其各部件的位置。
- [VERA AI](vera-ai.md)：遭遇战与联机对局所玩的更强电脑对手，以及把原版游戏 AI 换回来的选项框。
- [日志与崩溃诊断](logging.md)：日志行格式、队列上限、紧急日志、崩溃报告与浏览器日志导出。
- [电脑玩家选择最近的敌人](ai-nearest-enemy.md)：`[General] AINearestEnemy=` 让混战中的电脑玩家不把人类选为敌人。
- [跳跃喷气机降落在被占格旁](jumpjet-land-nearby.md)：`[JumpjetControls] LandNearby=` 让被拒绝降落的夜鹰改降最近的空格。
- [平滑 Jumpjet 朝向](jumpjet-smooth-facing.md)：`[JumpjetControls] SmoothFacing=` 让夜鹰起飞与卸载时不再甩动躯体。
- [高桥桥面高度](level-bridge-decks.md)：高桥只保留一个桥面高度，因此地图可以让它跨过谷地或斜坡。
- [小地图信标](minimap-beacons.md)：在选项中开启，按 B 点小地图，即可在远处放置信标。
- [菜单清单](menu-reference.md)：玩家能打开的所有页面与菜单，对局内外都有，并写明每项设置保存到哪里。
- [地图格式](map-format.md)：更大的地图、最多 30 名玩家，面向地图编辑器与工具作者。
- [主工厂轮换](primary-rotation.md)：选中多个工厂按 I，让它们轮流担任主工厂。
- [随机地图附加内容](random-map-extras.md)：分享码、预设与选项，以及供 mod 自定义的 `RMGMD.INI [Extras]`。
- [外部启动](spawn.md)：`vera20k --probe` 与 `--generate-map`，供启动器在 `-SPAWN` 对局前调用，以及浏览器的 `probe()` 与 `generate_map()`。
- [关系颜色](relation-colours.md)：按 Alt+A，把己方画成蓝色、盟友绿色、敌人红色。
- [SHP 建筑炮塔](ini-shp-turret-anims.md)：把建筑炮塔画成 32 帧动画的规则键。
- [侧边栏建造列表列数](sidebar-columns.md)：在侧边栏自身宽度内每行排三到五个建造图标的选项列表。
- [遭遇战作弊码](skirmish-cheats.md)：在离线对局中给钱、开图与刷车。
- [地形变形](terrain-deformation.md)：遭遇战“游戏选项”里的开关，让爆炸压出凹痕、核弹留下弹坑。
- [超级武器限制](superweapon-limit.md)：遭遇战“游戏选项”的滑块，每类超级武器最多 20 个、各自充能，以及 `SuperWeaponPerBuilding=` 键。
- [升级宝箱上限](upgrade-crate-limit.md)：遭遇战“游戏选项”的滑块，让同一单位最多可拾取 1024 次同类护甲、火力或速度宝箱。
- [额外升级宝箱](extra-upgrade-crates.md)：遭遇战“游戏选项”的复选框，增加射程、射速、生命值与治疗宝箱。
- [禁止自动攻击矿车](no-harvester-auto-attack.md)：游戏选项里的复选框，让单位不再自行把矿车选为目标，而矿车仍会受伤。
- [泰伯利亚之日冰面](ts-ice.md)：Ice Lake、雪地图自带的冰块，以及 Firestorm 的冰机制。
- [原版保留但未启用的规则](dormant-stock-rules.md)：`Assaulter=`、`CanDetonateTimeBomb=` 等只有 mod 或地图才会开启的 gamemd 键。
- [泰伯利亚之日离子炮](ts-ion-cannon.md)：`Type=IonCannon`，向格子发射离子炮的泰伯利亚之日超级武器，由 mod 或地图列出后开启。
- [闪电风暴并发](lightning-storm-concurrency.md)：`[General] LightningStormMaxConcurrent=` 让 mod 或地图同时运行多场风暴；不写该键则维持原版单风暴玩法。
- [泰伯利亚之日附着雷](ts-limpets.md)：`LimpetFactor=`、`AV=`、`IsLimpetMine=` 与 `IsLimpetDrone=`，Firestorm 的附着雷会拖慢载具，并让攻击者能看穿它。
- [泰伯利亚之日碎片音效](ts-anim-sounds.md)：尤里的复仇丢弃的 `BounceSound=` 与 `ExpireSound=` 键，用于弹跳碎片与 `[VoxelAnims]`。
- [泰伯利亚之日网](ts-webs.md)：Firestorm 的 `Webby=` 弹头把步兵钉在原地，配合 `IsWebImmune=` 与 `Struggle` 序列。
