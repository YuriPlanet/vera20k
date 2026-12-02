---
layout: default
title: VERA20k 引擎
lang: zh-CN
---

# VERA20k

[English](../) · **简体中文** · [Deutsch](../de/) · [العربية](../ar/) · [Русский](../ru/) · [Svenska](../sv/) · [ไทย](../th/) · [Türkçe](../tr/)

《红色警戒2：尤里的复仇》——用 Rust 从零重写。

这是一份简短的代码导览。如果它与代码不一致，以代码为准。每个模块开头的 `//!` 注释写明了它的用途和可以依赖的模块。

## 代码结构

以下源码路径都在 `src/` 下。工作区有两个 crate：

- `vera20k-core`（`src/Cargo.toml`）包含资源、规则、地图、模拟、网络、共享工具，以及无头与遭遇战入口。
- `vera20k`（`Cargo.toml`）包含应用、渲染器、UI、音频、资源工具和游戏可执行文件，并重新导出 core 的模块。

- `sim/` — 全部游戏状态和确定性的游戏逻辑。
- `render/` — 基于 wgpu 的渲染器。
- `app/` — 窗口、输入、加载和存档；把 sim、render、ui、audio 和 net 连接在一起。
- `ui/` — 菜单、对话框、游戏内界面和侧边栏。
- `audio/` — 音效和音乐。
- `net/` — 确定性锁步同步。目前还没有网络传输层。
- `rules/` — 原版 INI 文件及其分层。
- `map/` — 地图、场景主题（theater）、地形、触发器和随机地图生成器。
- `assets/` — 原版文件格式的解析器（`.mix`、`.shp`、`.vxl`、`.pal`、Bink 视频等）。
- `util/`、`asset_tools/` 和 `bin/` — 通用辅助代码、资源检查工具和其他程序。

## 各部分如何协作

所有可变的游戏状态都放在同一个结构体 `Simulation`（`src/sim/world/mod.rs`）中。`SimRuntime::advance_frame()` 按原版游戏的帧顺序运行一帧。

应用层把玩家输入转换成发给模拟的命令。每帧结束后，它把新状态交给渲染器，并播放这一帧产生的声音。渲染只读取模拟状态，而 `sim/` 从不依赖 `render/`、`ui/`、`audio/` 或 `net/`。

![应用把命令发送给模拟，模拟返回世界状态；应用把绘制数据发送给渲染。](../images/architecture.png)

## 确定性

相同的状态、输入和随机种子，在任何平台和 CPU 上都必须得到相同的结果。

- 模拟中的数学运算优先使用定点数 `SimFixed`，而不是浮点数。
- 三条随机数流分别对应原版的三个随机数生成器。在错误的流上取一次随机数，会改变之后的每一次取值。
- 对象按原版的活动对象顺序依次行动。

正常游戏每 15 帧对整个状态计算一次哈希，记入诊断回放日志；测试和基准测试可以每帧都计算。多人对战另有逐帧同步校验和，计算、交换与比较由模拟、会话和网络命令的负责模块处理。

## 功能文档

- [战役清单](campaign-manifest.md)：关卡、角色、结转、本地检查与房间设置。
- [自动修复](auto-repair.md)：在选项中开启后，受损建筑会自行修复。
- [色觉滤镜](color-vision-config.md)：`[VERA] ColorVisionMode=` 全视口色盲校正选项。
- [游戏结束画面](ini-end-game-screens.md)：判定卡、其主题与计分页自绘。
- [轮渡命令](ferry.md)：按 J 点落点，运输单位过去并回来接更多人。
- [编队线](formation-line.md)：按住 F 并用左键拖拽，把队伍沿所画直线排开。
- [血条模式](health-bars.md)：客户端选项 `[VERA] HealthBars=`。
- [RA2 模式](ra2-mode.md)：在选项中开启，下次启动玩原版《红色警戒2》。
- [大厅玩家颜色](skirmish-colors.md)：大厅列出的三十种颜色，以及供 mod 自定义的 `[SkirmishColors]`。
- [界面布局](interface-layout.md)：`veraui.ini`，供 mod 自定义侧边栏、命令栏及其部件位置。
- [电脑玩家选择最近的敌人](ai-nearest-enemy.md)：`[General] AINearestEnemy=` 让混战中的电脑玩家不把人类选为敌人。
- [跳跃喷气机降落在被占格旁](jumpjet-land-nearby.md)：`[JumpjetControls] LandNearby=` 让被拒绝降落的夜鹰改降最近的空格。
- [平滑 Jumpjet 朝向](jumpjet-smooth-facing.md)：`[JumpjetControls] SmoothFacing=` 让夜鹰起飞与卸载时不再甩动躯体。
- [高桥桥面高度](level-bridge-decks.md)：高桥保持单一桥面高度，可跨谷或跨坡。
- [小地图信标](minimap-beacons.md)：在选项中开启，按 B 点小地图放置远处信标。
- [菜单清单](menu-reference.md)：玩家能打开的所有页面与菜单，以及每项设置的保存位置。
- [地图格式](map-format.md)：更大的地图、最多 30 名玩家，面向地图编辑器和工具作者。
- [主工厂轮换](primary-rotation.md)：选中多个工厂按 I，让它们轮流担任主工厂。
- [随机地图附加内容](random-map-extras.md)：分享码、预设与选项，以及供 mod 自定义的 `RMGMD.INI [Extras]`。
- [外部启动](spawn.md)：`vera20k --probe` 与 `--generate-map`，供启动器在 `-SPAWN` 对局前调用，以及浏览器的 `probe()` 与 `generate_map()`。
- [关系颜色](relation-colours.md)：按 Alt+A，己方画蓝、盟友画绿、敌人画红。
- [SHP 建筑炮塔](ini-shp-turret-anims.md)：以 32 帧动画绘制的建筑炮塔规则键。
- [侧边栏建造列](sidebar-columns.md)：在侧边栏自身宽度内每行排三到五个建造图标的选项列表。
- [遭遇战作弊码](skirmish-cheats.md)：在离线对局中给钱、开图和刷车。
- [地形变形](terrain-deformation.md)：遭遇战选项让爆炸留下凹痕、核弹留下弹坑。
- [超级武器限制](superweapon-limit.md)：每类最多 20 发、各自充能，以及 `SuperWeaponPerBuilding=` 键。
- [泰伯利亚之日冰面](ts-ice.md)：Ice Lake、雪地图自带冰块，以及 Firestorm 的冰机制。
- [原版保留但未启用的规则](dormant-stock-rules.md)：`Assaulter=`、`CanDetonateTimeBomb=` 等只有 mod 或地图才会开启的 gamemd 键。
- [泰伯利亚之日离子炮](ts-ion-cannon.md)：`Type=IonCannon`，向格子发射离子炮的超级武器，由 mod 或地图列出后开启。
- [泰伯利亚之日附着雷](ts-limpets.md)：`LimpetFactor=`、`AV=`、`IsLimpetMine=` 与 `IsLimpetDrone=`，Firestorm 的帽贝水雷会拖慢车辆。
- [泰伯利亚之日碎片音效](ts-anim-sounds.md)：尤里的复仇丢弃的 `BounceSound=` 与 `ExpireSound=` 键，用于弹跳碎片和 `[VoxelAnims]`。
- [泰伯利亚之日网](ts-webs.md)：Firestorm 的 `Webby=` 弹头把步兵定住，配合 `IsWebImmune=` 与 `Struggle` 序列。

