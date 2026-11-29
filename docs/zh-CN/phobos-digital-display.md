---
layout: default
title: "可选的 Phobos 数字显示器"
lang: zh-CN
---

# 可选的 Phobos 数字显示器 <a id="optional-phobos-digitaldisplay"></a>

[English](../phobos-digital-display.md) · **简体中文** · [Deutsch](../de/phobos-digital-display.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


使用`--features phobos` 进行构建以注册`[DigitalDisplayTypes]` 并在健康栏附近显示数字单位信息。该功能遵循 Phobos `DigitalDisplayTypeClass` (`src/New/Type/DigitalDisplayTypeClass.{h,cpp}`) 和 `TechnoExt::ProcessDigitalDisplays`/`GetValuesForDisplay` (`src/Ext/Techno/Body.Visuals.cpp`)，它们在 `TechnoClass::DrawHealthBar` 内的钩子 `0x6F65D1`（建筑物）和`0x6F683C`（移动设备）上运行。值映射位于`sim::digital_display`；定位、可见性和绘图都在 `app::presentation::digital_display` 中进行。

默认版本保留库存健康栏并且不注册该部分。 `phobos` 构建仍然需要打开客户端：

```ini
; RA2MD.INI [Phobos], imported once into VERA.INI by the profile loader
[Phobos]
DigitalDisplay.Enable=yes
```

该开关在启动时从播放器配置文件中读取（`VERA.INI`，首次运行时从`RA2MD.INI` 播种），默认为`no`。更改它需要重新启动，因为 Phobos 每次启动都会读取一次`RA2MD.INI`。

```ini
[DigitalDisplayTypes]
0=SOMEDIGITALDISPLAYTYPE

[AudioVisual]
Buildings.DefaultDigitalDisplayTypes=          ; List of DigitalDisplayTypes
Infantry.DefaultDigitalDisplayTypes=           ; List of DigitalDisplayTypes
Vehicles.DefaultDigitalDisplayTypes=           ; List of DigitalDisplayTypes
Aircraft.DefaultDigitalDisplayTypes=           ; List of DigitalDisplayTypes
DigitalDisplay.Health.FakeAtDisguise=true      ; boolean

[SOMEDIGITALDISPLAYTYPE]
InfoType=Health                 ; Health|Shield|Ammo|MindControl|Spawns|Passengers|
                                ; Tiberium|Experience|Occupants|GattlingStage|ROF|
                                ; Reload|SpawnTimer|GattlingTimer|ProduceCash|
                                ; PassengerKill|AutoDeath|SuperWeapon|IronCurtain|
                                ; TemporalLife|FactoryProcess
InfoIndex=0                     ; integer
Offset=0,0                      ; x,y
Offset.ShieldDelta=             ; x,y
Align=right                     ; left|center/centre|right
Anchor.Horizontal=right         ; left|center/centre|right
Anchor.Vertical=top             ; top|center/centre|bottom
Anchor.Building=top             ; top|lefttop|leftbottom|bottom|rightbottom|righttop
Percentage=false                ; boolean
HideMaxValue=                   ; boolean; unset means yes for Infantry
VisibleToHouses=all             ; none|owner/self|allies/ally|team|enemies/enemy|
                                ; neutral|all
VisibleToHouses.Observer=true   ; boolean
VisibleInSpecialState=true      ; boolean
ValueScaleDivisor=              ; integer; unset means 1, or 15 with ValueAsTimer
ValueAsTimer=false              ; boolean
ShowType=cursorhover,selected   ; cursorhover|selected|idle|all
Text.Color=0,255,0              ; r,g,b
Text.Color.ConditionYellow=255,255,0
Text.Color.ConditionRed=255,0,0
Text.Background=false           ; boolean
Shape=                          ; .shp filename; unset draws game-font text
Palette=palette.pal             ; .pal filename for Shape
Shape.Spacing=                  ; x,y; unset means 4,-2 for buildings, 4,0 otherwise
Shape.PercentageFrame=false     ; boolean

[SOMETECHNO]
DigitalDisplay.Disable=false    ; boolean
DigitalDisplayTypes=            ; List of DigitalDisplayTypes
DigitalDisplay.Health.FakeAtDisguise= ; boolean; unset inherits [AudioVisual] (true)
```

## 价值来源 <a id="value-source"></a>

`sim::digital_display::values_for_display` 是从信息类型到`(value, maximum)` 映射的单一所有者；它只读取保留状态。当值为负数或最大值不是正数时，演示文稿会跳过显示，与 Phobos 匹配。

- Health 读取实体的健康状况和类型的`Strength`。 `DigitalDisplay.Health.FakeAtDisguise` 用伪装类型的 `Strength` 替换最大值，并在观看者与所有者不结盟时缩放当前值。
- Shield 读取 Phobos Shield 点并输入`Strength`；破损的、不会重生的护盾不会产生任何效果。
- 弹药、乘客、泰伯利亚、居住者和经验读取现有的弹药、货物、仓库、驻军和退伍军人所有者（`VeteranRatio * Cost`，最大值的两倍）。
- MindControl 读取捕获管理器的计数和`MaxControlNodes`。
- Spawns 读取存活/停靠/发射计数。Phobos `CountLaunchingSpawns` 类别的发射正在进行，但没有对接。 SpawnTimer 扫描 `Regenerating` 槽并保留最小的非零剩余时间。
- GatdlingStage/GattlingTimer 读取共享的 gattling 状态和类型的 `WeaponStages` 阈值（精英时的精英阶段表）。
- ROF 和 Reload 读取重装和弹药重装计时器。当计时器没有持续时间时，重新加载会回退到 `Reload=`/`EmptyReload=`。
- ProduceCash、SuperWeapon、IronCurtain 和 FactoryProcess 仅限构建。 SuperWeapon 通过`InfoIndex` 选择`SuperWeapon`、`SuperWeapon2` 或Ares `SuperWeapons=` 列表，然后读取所有者的充电计时器。
- TemporalLife 从链头的时间链接读取 `WarpRemaining` 并使用 `Strength * 10` 作为最大值。
- `PassengerKill` 和 `AutoDeath` 在 VERA 中没有Phobos所有者，也从不抽奖。

## 位置和绘图 <a id="position-and-drawing"></a>

- 移动位置使用`GetFootSelectBracketPosition`：8点步兵或17点移动矩形，然后`Anchor.Horizontal`/`Anchor.Vertical`。建筑物使用`GetBuildingSelectBracketPosition`：从`Anchor.Building`投影的Dimension2边和六边形顶点。
- `PixelSelectionBracketDelta` 和屏蔽类型的 `BracketDelta` 适用于两个分支。 `Offset`，然后`Offset.ShieldDelta`（或护盾信息类型的默认`0,-10`），然后是建筑物`Top`/`LeftTop` 调整。
- 文本使用GAME.FNT、`FullShadow`、可选的黑色背景和按健康比例选择的绿/黄/红`Text.Color`三元组。当屏蔽存在时，顶部锚点减去原始 12px 文本高度加上 4px。
- `Shape=` 数字使用原始（非中心）SHP 抽签。数字为帧 0-9（绿色）、10-19（黄色）和 20-29（红色）；分隔符从 30/32/34 开始。与 Phobos 一样，右对齐会反转字符顺序和间距。 `Shape.PercentageFrame=yes` 相反，绘制根据比例映射的一帧。丢失的形状或调色板文件会记录警告并退回到文本。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/digital_display.rs` — `[DigitalDisplayTypes]` 目录、枚举拼写、默认值和 `[AudioVisual]` 全局变量。
- `rules/object_type.rs` — `DigitalDisplayTypes=`、`DigitalDisplay.Disable=` 和`DigitalDisplay.Health.FakeAtDisguise=`。
- `rules/native_processing.rs` / `rules/ruleset.rs` — 有序每次读取、不可变投影、配置哈希和列表解析。
- `sim/digital_display.rs` — 只读值投影。
- `app/presentation/digital_display.rs` — CanShow、锚点、格式和文本/SHP 发射。
- `app/presentation/render/*` — 状态运行传输和字体/自定义 SHP 材料； `render/selection_overlay.rs` 每场比赛加载一次自定义 SHP。
- `app/persistence/phobos_settings.rs` — `[Phobos]` 客户端切换。
- `app/presentation/ui_overlays.rs` — 建筑健康栏几何形状和脚选择支架，与健康栏和护盾栏共享。

不添加模拟状态：该功能是规则加绘图，因此保存时将其现有布局与流程规则注册表中的新目录分开。目录和每个类型的绑定都在 `phobos-digital-display-v1` 下进行哈希处理。

## 残差 <a id="residuals"></a>

- `HealthBar.Permanent=` 未移植。它的`0x6F5E37`钩子保留了伪装检查，添加了护罩测试和`HealthBar.Permanent.PipScale`；在着陆之前，只有悬停或选定的技术显示，`ShowType=idle` 永远不会绘制。
- 当名称缺少 `.shp` 时，`Shape=` 会获得 `.shp`，正如 Phobos 的 SHP 阅读器所做的那样，但稍后命名无法加载的文件会替换较早的图像，而不是保留它。
- `PassengerKill` 和 `AutoDeath` 在 VERA 中没有所有者；这些条目即使在创作时也从未绘制过。
- Ares-only `SuperWeapons=` 名称仅在游戏中可用，以 Ares 方式读取 ([Ares](ares.md))。 `InfoIndex` 3+ 在任何其他游戏中都没有任何吸引力。
- `FactoryProcess`显示了大楼自己的工厂。非主要人类建筑上的Phobos索引 0 读取房屋的主要工厂，索引 2 选择单独的防御主要； VERA 每个工厂类别都有一个主臂，因此这两个臂不会绘制任何内容，而不会绘制另一座建筑物的进度。
- 泰矿数量是来自 VERA 的 `Storage` 所有者的全部存储包，而不是本地浮动信用槽。
- 每个文本显示都会绘制自己的背景，然后按列表顺序绘制其字形。一位父级的所有 SHP 显示均在该父级的文本显示之后提交，无论它们在 `DigitalDisplayTypes=` 中的顺序如何。只有重叠的文本/SHP 对才能注意到。
- 构造函数的`VisibleToHouses`默认为`All`。附带的 Phobos 文档在其示例中显示了`owner`，但这里源构造函数是权威的。
- 自定义 `Shape=` 帧原点应用为存储（非居中），匹配 `BlitterFlags::None`；为居中绘制而创作的形状可能会有所不同。
- `ValueAsTimer`形状分隔符使用`%`符号框架：Phobos `ShapeTextPrinter::SignSequence`没有`:`，并且额外框架底座是通过健康颜色而不是通过符号来选择的。从 UI 文档中保留单独 `:` 带的形状将不会绘制它。来源对于这个怪癖的文档来说是权威的。
