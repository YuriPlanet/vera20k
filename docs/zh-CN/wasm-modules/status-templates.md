---
layout: default
title: "状态模板"
lang: zh-CN
---

# 状态模板

[English](../../en/wasm-modules/status-templates.md) | [简体中文](status-templates.md)

VERA20K 功能。mod 或地图可以在本地玩家看到的每个对象上绘制自己的状态条、点行、图标和数字：其他血条、来自模块变量的能量条、弹药行、某个类型上的图标。原版的血条、点、标记和编组数字可以隐藏。

只有该玩家的屏幕显示它们：不经过网络，也不影响存档和回放。模板显示的内容不会超过屏幕：对象被绘制且属于该玩家或在其视野内（`FogOfWar` 下的当前视野）时才计入。对玩家伪装的对象显示为其伪装的样子：伪装类型和所属方、其占伪装 `Strength=` 的血量比例，并且不显示它自己的任何数量。观战者只能读取 `Public` 和 `InSight` 变量。

## 来源

- mod 的 `veraui.ini` 和地图在 `[VeraStatus]` 中列出它们：

  ```ini
  [VeraStatus]
  Templates=Energy,Ammo
  HideNative=HealthBars        ; HealthBars、Pips、Marks、Groups
  ```

  并给每个模板一个 `[VeraStatus.<name>]` 段。
- 客户端模块（`ui.wasm`）用相同的键调用 `client_status`，`Name=` 在最前：Rust 的 `StatusTemplates::set`，TypeScript 的 `StatusTemplates.set`。模块已有同名的模板会替换它；没有 `ElementN=` 的会移除它（`StatusTemplates::remove`）。停止运行的模块会失去它的模板。

`HideNative=`（在 `[VeraStatus]` 或某个模板中）会在整场对局中隐藏原版的这些类别。mod 的模板可以；地图的模板只有在 mod 设置 `[VeraWasm] MapUI=full` 时才可以，和它的节点一样。`MapUI=no` 时不读取地图的模板。

## 一个模板

```ini
[VeraStatus.Energy]
Category=Vehicle,Infantry          ; Vehicle、Infantry、Building、Aircraft；空：全部
Relation=Own,Ally                  ; Own、Ally、Enemy；空：全部
State=Selected                     ; Selected、Hovered、Damaged；空：总是
Types=MTNK,HTNK                    ; 空：所有类型
When1=AtLeast,Var:Energy,1         ; 最多 When16：Present、BelowMax、AtLeast、AtMost
Element1=Bar,-16,-30,32,3,Var:Energy/100,#000000,50:#00C0FF,0:#0040FF
Element2=Number,18,-34,Var:Energy,#FFFFFF
```

最多 `Element32=`，每个 `Kind,` 后跟它的值。位置是相对对象锚点的像素：原版血条开始的地方（移动单位的中心下移 `PixelSelectionBracketDelta=`，建筑的第一个血点）。缩放时保持像素大小。

| 种类 | 值 |
| --- | --- |
| `Bar` | x、y、宽度、高度、数量、背景（`#RRGGBB`、`#RRGGBBAA` 或 `none`），然后是色带 `percent:#colour`（从该百分比满值向上） |
| `Segments` | x、y、宽度、高度、x 步长、y 步长、数量、数量值、满图、空图（可选） |
| `Icon` | x、y、宽度、高度、图片（宽度或高度为 0：使用图片自身尺寸） |
| `Number` | x、y、数量、颜色 |

和数量一样长的行（原版自己的 `Pips`）不提供：它可能占用整个对象的绘制命令份额。用带数量的 `Segments`；`count` 张图片中按数量比例填满，因此 10 级等级行是 `Segments,...,10,Var:Level/10,star.shp,nostar.shp`。

图片按文件名查找，包括扩展名（`pips.shp`、`mtnkicon.shp`、`mylogo.pcx`），和模块节点的 `Art` 一样：游戏能找到的任何 SHP 或 PCX，用侧边栏调色板绘制（第 0 帧）。

数量：`Health`（按 `Strength=`）、`Shield`（Phobos 护盾）、`Ammo`（按 `Ammo=`）、`Passengers`（按 `Passengers=`）、`Rank`（取值为 0、1 或 2，最大值为 2），以及 `Var:<name>`，即对象作用域的模块变量，`/<max>` 可以是数字或 `Var:<name>` 表示其最大值。变量只在此玩家可读取的地方显示：任何可见对象的 `Public` 和 `InSight`，自身对象及双向结盟所属方对象的 `Allies`，自身对象的 `Private`。不带 `mod.` 或 `map.` 的变量名是模板来源自己的。对象没有的数量会隐藏读取它的内容。

## 限制

一场对局最多 256 个模板，其中原版的模板占用所需数量，其余共享四分之三；每个模板最多 32 个元素和 16 个条件；所有模板合计每个对象最多 384 条绘制命令；最多 16 个不同的变量数量。超过限制的模板会被拒绝。

## 残留

- 模板在战场对象之后绘制，而不是按每个对象的深度绘制，因此前面的建筑不会遮住单位的条。
- `Storage`（矿石和泰伯利亚储量）和生产进度还不是数量；驻军建筑不报告 `Passengers`。
- `HideNative=HealthBars` 也会隐藏驻军的点：它们共享血条的列表。

## 代码

`src/app/ui_modules/status.rs`（模板、其文本和数量）、`src/app/ui_modules/field.rs`（绘制在战场之上的层）、`ui_overlays::module_status_anchor`（哪些对象计入及其锚点）、`presentation::frame::StatusFacts`（随帧捕获的数量），以及 `vera20k-gui` 的 `status::World`。
