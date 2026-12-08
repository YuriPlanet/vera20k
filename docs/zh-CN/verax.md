---
layout: default
title: "VeraX 扩展"
lang: zh-CN
---

# VeraX 扩展

VeraX 是 VERA20K 自己的第一方扩展命名空间，独立于 Ares、Phobos 与 NPatch 兼容能力。要构建它需显式开启：

```sh
cargo run --release --bin vera20k --features verax
```

`verax` 特性目前只编译遭遇战地图热重载。Ctrl+D 智能命令（原 AutoLoad）现已成为每个构建都有的第一方便利功能。半透明迷雾、高地建筑抬升选项，以及“起源与相关第一方工作”里的人行路径覆盖层，属于 VERA 的相关工作，不是 VeraX 功能。

## AutoLoad（已移出 VeraX）

Ctrl+D 最初是 VeraX 的 AutoLoad：它发出普通的 Enter 命令，把选中的步兵与载具均衡地分到附近运输载具里。后来它被提升为默认构建、仅限单人使用的便利快捷键：它从整个选择中挑出九种情境动作之一（运输装载、进驻、工程师维修/占领、C4 破坏、间谍渗透、伊万炸弹、磁暴线圈充能、坦克掩体进入、生化反应炉投料），每个动作都发出普通命令，并由引擎自身的只读准入把关。模式按所有选中单位共同具备的最具体能力选取；混编队伍除了运输装载什么都不做。`HotkeyCommand::AutoLoad` 与 `AutoLoad=` 配置绑定为存档/录像兼容而保留，但其行为不再由 `verax` 门控。实现位于 `src/app/input/smart_command.rs`。

## 地图热重载

没有该扩展时，遭遇战地图列表只在启动时扫描一次，因此复制进游戏目录的地图要重启后才看得到。VeraX 构建在每次打开“遭遇战选择地图”对话框时重新扫描目录（再次调用 `SessionClass::ScanMultiplayerMapFiles` @ `0x00699980`），新放入的 `.pkt`、`.yrm` 或 `.yro` 地图及其行无需重启即可出现。已列出的行不会重复；重扫导致索引移动时，当前选择仍跟随同一张地图文件。

这不是目录监视器：列表只在下次打开选择器时变化。联机大厅保留启动时的快照，因为地图列表是本地的，而每个对端仍须比对同一份目录。

## 起源与相关第一方工作

VeraX 不捆绑任何第三方二进制或源码。它的想法及相关表现层工作来自：

- **AutoLoad** 沿用 Bilibili 用户 [335956233](https://space.bilibili.com/335956233) 视频中展示的载具装载思路。VERA 自行实现分配、距离与命令策略；未使用创作者的二进制与源码，复现所观察到的行为也不需要它们。
- **半透明迷雾** 是 VERA 自己的想法，不是从某个扩展抄来的。它是一个客户端图形选项（`[graphics] translucent_fog=true`，默认关闭以保持原版观感），让地形透过迷雾可见，同时仍遮蔽未看见的敌方物体、敌方弹丸与围墙。它不受 `verax` 特性门控。
- **高地建筑抬升** 是 VERA 自己的客户端图形选项（`[graphics] high_terrain_building_lift=true`，默认关闭以贴合原版）。从地形高度 15 起，原版会把建筑画在其所在格行下方 1–2 像素处，地形格便遮住了建筑底部那一条。该选项改为按格行绘制建筑。它只改画面。
- **人行路径步点** 是诊断覆盖层，而非扩展功能。在 `dev-overlays` 构建中，`Ctrl+Shift+O` 为选中的移动单位绘制剩余路径格与步点标签（`src/app/diagnostics/debug_overlays.rs`）。发布构建（`--no-default-features`）不含它。其表现形式参考 Bilibili 用户 [1995852436](https://space.bilibili.com/1995852436) 的视频；未使用任何第三方二进制或源码。

## 命名空间

`--features verax` 会编译出 `rules::VERAX_ENABLED`。仅 VeraX 使用的读取器把键与命令放在 `#[cfg(feature = "verax")]` 下。AutoLoad 的分配与距离属于 VeraX 输入策略；它发出的普通 Enter 命令与登载准入复用由原生推导出的引擎所有者（`FootClass::ClickedAction` @ `0x004D74E0`，`UnitClass::Receive_Radio` @ `0x00737430`）。VeraX 与其他扩展正交：可与每个构建都包含的 Ares（[Ares](ares.md)）组合，也可与 `phobos`、`npatch` 组合（`--features phobos,npatch,verax`）。两个扩展触及同一原生位置时的兼容规则与范式见 [NPatch 兼容性](npatch.md#cross-extension-compatibility)。

另见：[扩展支持与原作者](credits.md)。
