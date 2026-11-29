---
layout: default
title: "VeraX 扩展"
lang: zh-CN
---

# VeraX 扩展 <a id="verax-extension"></a>

[English](../verax.md) · **简体中文** · [Deutsch](../de/verax.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


VeraX 是 VERA20K 自己的第一方扩展命名空间，独立于 Ares、Phobos 和 NPatch 兼容性功能。明确地构建它：

```sh
cargo run --release --bin vera20k --features verax
```

`verax` 功能目前仅编译冲突地图热重载。 Ctrl+D 智能命令（以前称为 AutoLoad）现在是每个版本中的第一方便利功能。 “起源和相关的第一方作品”中的半透明雾和高地势建筑电梯选项以及人行道覆盖是相邻的 VERA 作品，而不是 VeraX 功能。

## AutoLoad（已移出 VeraX） <a id="autoload-moved-out-of-verax"></a>

Ctrl+D 最初是 VeraX AutoLoad：它发出普通的 Enter 命令，将选定的步兵和车辆平衡到附近的运输工具中。此后，它被提升为默认构建、仅限单人游戏的便利热键：它从整个选择中选择九个上下文操作之一（运输负载、驻军、工程师维修/捕获、C4破坏、间谍渗透、伊万炸弹、特斯拉线圈充电、坦克掩体进入和生物反应器供给），每个命令发出普通命令并由引擎自己的只读许可控制。该模式是从每个选定单元共享的最具体的能力中选择的；混合组除了运输装载之外什么都不做。保留`HotkeyCommand::AutoLoad` 和`AutoLoad=` 配置文件绑定以实现保存/回放兼容性，但行为不再由`verax` 控制。实现是`src/app/input/smart_command.rs`。

## 地图热重载 <a id="map-hot-reload"></a>

如果没有此扩展，冲突地图列表将在启动时扫描一次，因此复制到游戏目录中的地图仅在重新启动后才可见。每次“小冲突选择地图”对话框打开时，VeraX 版本都会重新扫描目录（再次`SessionClass::ScanMultiplayerMapFiles` @`0x00699980`），因此新的松散`.pkt`、`.yrm` 或`.yro` 地图及其行无需重新启动即可显示。已列出的行不会重复，并且当重新扫描移动其索引时，当前选择将继续遵循相同的映射文件。

这不是目录观察器：列表在下次打开选择器时发生变化。网络大厅保留其启动快照，因为映射列表是本地的，并且每个对等点仍然必须比较相同的目录。

## 起源和相关的第一方工作 <a id="origins-and-related-first-party-work"></a>

VeraX 不捆绑第三方二进制文件或源代码。其想法和相关演示作品来自：

- **AutoLoad**遵循Bilibili用户[335956233](https://space.bilibili.com/335956233)视频中展示的车辆装载理念。 VERA实施自己的分配、范围和指挥政策；创建者的二进制文件和源代码不会被使用，也不需要重现观察到的行为。
- **半透明雾**是VERA自己的想法，不是从扩展中复制的。它是一个客户端图形选项（`[graphics] translucent_fog=true`，零售外观默认关闭），可以保持地形在雾中可见，同时隐藏看不见的敌方物体、敌方射弹和墙壁。它不受 `verax` 功能的控制。
- **高地形建筑升降机**是 VERA 自己的客户端图形选项（`[graphics] high_terrain_building_lift=true`，默认关闭以匹配原始版本）。从地形级别 15 开始，原始游戏在其图块行下方 1-2 像素处绘制一座建筑物，并且图块隐藏了其底部的那条线。该选项改为在其图块行处绘制建筑物。它仅改变图片。
- **步行路径台阶**是诊断覆盖而不是扩展功能。在 `dev-overlays` 构建中，`Ctrl+Shift+O` 为选定的移动单元 (`src/app/diagnostics/debug_overlays.rs`) 绘制剩余的路径单元和步骤标签。发布版本 (`--no-default-features`) 不包含它。其演示遵循 Bilibili 用户 [1995852436](https://space.bilibili.com/1995852436) 的视频；不使用第三方二进制文件或源代码。

## 命名空间 <a id="namespace"></a>

`--features verax` 编译`rules::VERAX_ENABLED`。仅 VeraX 的读者在 `#[cfg(feature = "verax")]` 下获取密钥和命令。 AutoLoad的分布和范围是VeraX输入策略；其普通的输入命令和登机入场重用本地派生的发动机所有者（`FootClass::ClickedAction``0x004D74E0`，`UnitClass::Receive_Radio``0x00737430`）。 VeraX 与其他扩展正交：它与每个版本都拥有的 Ares 结合 ([Ares](ares.md))，并与 `phobos` 和 `npatch` (`--features phobos,npatch,verax`) 结合。两个扩展接触一个本机站点的兼容性规则和模式位于 [NPatch compatibility](npatch.md#cross-extension-compatibility) 中。

简体中文：[扩展支持与原作者](zh-CN/credits.md)。
