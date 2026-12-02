---
layout: default
title: "可选的 Phobos 数字显示"
lang: zh-CN
---

# 可选的 Phobos 数字显示

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

用 `--features phobos` 构建会注册 `[DigitalDisplayTypes]`，并在血条附近显示单位数值信息。该功能对应 Phobos 的 `DigitalDisplayTypeClass`（`src/New/Type/DigitalDisplayTypeClass.{h,cpp}`）与 `TechnoExt::ProcessDigitalDisplays`/`GetValuesForDisplay`（`src/Ext/Techno/Body.Visuals.cpp`），它们在 `TechnoClass::DrawHealthBar` 内的钩子 `0x6F65D1`（建筑）与 `0x6F683C`（机动单位）上运行。数值映射位于 `sim::digital_display`；定位、可见性与绘制位于 `app::presentation::digital_display`。

默认构建保留原版血条，也不注册该节。`phobos` 构建仍需打开客户端开关：

```ini
; RA2MD.INI 的 [Phobos]，由配置档加载器一次性导入 VERA.INI
[Phobos]
DigitalDisplay.Enable=yes
```

开关在启动时从玩家配置档读取（`VERA.INI`，首次运行时由 `RA2MD.INI` 播种），默认为 `no`。修改后需要重启，因为 Phobos 每次启动只读一次 `RA2MD.INI`。

```ini
[DigitalDisplayTypes]
0=SOMEDIGITALDISPLAYTYPE

[AudioVisual]
Buildings.DefaultDigitalDisplayTypes=          ; DigitalDisplayTypes 列表
Infantry.DefaultDigitalDisplayTypes=           ; DigitalDisplayTypes 列表
Vehicles.DefaultDigitalDisplayTypes=           ; DigitalDisplayTypes 列表
Aircraft.DefaultDigitalDisplayTypes=           ; DigitalDisplayTypes 列表
DigitalDisplay.Health.FakeAtDisguise=true      ; 布尔

[SOMEDIGITALDISPLAYTYPE]
InfoType=Health                 ; Health|Shield|Ammo|MindControl|Spawns|Passengers|
                                ; Tiberium|Experience|Occupants|GattlingStage|ROF|
                                ; Reload|SpawnTimer|GattlingTimer|ProduceCash|
                                ; PassengerKill|AutoDeath|SuperWeapon|IronCurtain|
                                ; TemporalLife|FactoryProcess
InfoIndex=0                     ; 整数
Offset=0,0                      ; x,y
Offset.ShieldDelta=             ; x,y
Align=right                     ; left|center/centre|right
Anchor.Horizontal=right         ; left|center/centre|right
Anchor.Vertical=top             ; top|center/centre|bottom
Anchor.Building=top             ; top|lefttop|leftbottom|bottom|rightbottom|righttop
Percentage=false                ; 布尔
HideMaxValue=                   ; 布尔；未设置时步兵为 yes
VisibleToHouses=all             ; none|owner/self|allies/ally|team|enemies/enemy|
                                ; neutral|all
VisibleToHouses.Observer=true   ; 布尔
VisibleInSpecialState=true      ; 布尔
ValueScaleDivisor=              ; 整数；未设置时为 1，ValueAsTimer 时为 15
ValueAsTimer=false              ; 布尔
ShowType=cursorhover,selected   ; cursorhover|selected|idle|all
Text.Color=0,255,0              ; r,g,b
Text.Color.ConditionYellow=255,255,0
Text.Color.ConditionRed=255,0,0
Text.Background=false           ; 布尔
Shape=                          ; .shp 文件名；未设置则绘制游戏字体文本
Palette=palette.pal             ; Shape 用的 .pal 文件名
Shape.Spacing=                  ; x,y；未设置时建筑为 4,-2，其他为 4,0
Shape.PercentageFrame=false     ; 布尔

[SOMETECHNO]
DigitalDisplay.Disable=false    ; 布尔
DigitalDisplayTypes=            ; DigitalDisplayTypes 列表
DigitalDisplay.Health.FakeAtDisguise= ; 布尔；未设置继承 [AudioVisual]（true）
```

## 取值来源

`sim::digital_display::values_for_display` 是信息类型到 `(value, maximum)` 映射的唯一所有者；它只读取保留状态。值为负或最大值不为正时，表现层跳过该显示，与 Phobos 一致。

- Health 读取实体生命与类型的 `Strength`。`DigitalDisplay.Health.FakeAtDisguise` 在观看者与所有者不结盟时，用伪装类型的 `Strength` 替换最大值，并按比例换算当前值。
- Shield 读取 Phobos 护盾点数与类型 `Strength`；已破碎且不会重生的护盾不绘制任何内容。
- Ammo、Passengers、Tiberium、Occupants 与 Experience 读取现有的弹药、货舱、储存、驻军与老兵所有者（`VeteranRatio * Cost`，最大值为其两倍）。
- MindControl 读取捕获管理器的计数与 `MaxControlNodes`。
- Spawns 读取存活/停靠/发射中计数。发射中即存活减停靠，对应 Phobos 的 `CountLaunchingSpawns` 类别。SpawnTimer 扫描 `Regenerating` 槽位，取最小的非零剩余时间。
- GattlingStage/GattlingTimer 读取共享的加特林状态与类型的 `WeaponStages` 阈值（精英时用精英阶段表）。
- ROF 与 Reload 读取重新装填与弹药装填计时器。计时器没有时长时，Reload 回退到 `Reload=`/`EmptyReload=`。
- ProduceCash、SuperWeapon、IronCurtain 与 FactoryProcess 仅限建筑。SuperWeapon 按 `InfoIndex` 选择 `SuperWeapon`、`SuperWeapon2` 或 Ares 的 `SuperWeapons=` 列表，然后读取所有者的充能计时器。
- TemporalLife 从链头的超时空链接读取 `WarpRemaining`，最大值用 `Strength * 10`。
- `PassengerKill` 与 `AutoDeath` 在 VERA 中没有 Phobos 所有者，从不绘制。

## 定位与绘制

- 机动单位位置使用 `GetFootSelectBracketPosition`：步兵 8 格、机动单位 17 格的矩形，再套 `Anchor.Horizontal`/`Anchor.Vertical`。建筑使用 `GetBuildingSelectBracketPosition`：由 `Anchor.Building` 投影出的 Dimension2 边与六边形顶点。
- `PixelSelectionBracketDelta` 与护盾类型的 `BracketDelta` 对两条分支都生效。随后依次是 `Offset`、`Offset.ShieldDelta`（或护盾信息类型的默认 `0,-10`），再是建筑的 `Top`/`LeftTop` 调整。
- 文本使用 GAME.FNT、`FullShadow`、可选的黑色背景，以及按生命比例选取的绿/黄/红 `Text.Color` 三元组。存在护盾时，顶部锚点再减去原生 12px 文本高度加 4px。
- `Shape=` 数字使用原始（非居中）SHP 绘制。数字为帧 0-9（绿）、10-19（黄）、20-29（红）；分隔符从 30/32/34 起。右对齐会像 Phobos 那样反转字符顺序与间距。`Shape.PercentageFrame=yes` 则改为绘制按比例映射的单帧。Shape 或 Palette 文件缺失时会记录警告并回退为文本。

## VERA20K 的归属

- `rules/digital_display.rs` —— `[DigitalDisplayTypes]` 目录、枚举拼写、默认值与 `[AudioVisual]` 全局项。
- `rules/object_type.rs` —— `DigitalDisplayTypes=`、`DigitalDisplay.Disable=` 与 `DigitalDisplay.Health.FakeAtDisguise=`。
- `rules/native_processing.rs` / `rules/ruleset.rs` —— 按趟有序读取、不可变投影、配置哈希与列表解析。
- `sim/digital_display.rs` —— 只读的取值投影。
- `app/presentation/digital_display.rs` —— CanShow、锚点、格式化与文本/SHP 提交。
- `app/presentation/render/*` —— 状态段传输与字体/自定义 SHP 材质；`render/selection_overlay.rs` 每场比赛加载一次自定义 SHP。
- `app/persistence/phobos_settings.rs` —— `[Phobos]` 客户端开关。
- `app/presentation/ui_overlays.rs` —— 建筑血条几何与 Foot 选择框，与血条、护盾条共用。

不新增模拟状态：该功能只是规则加绘制，所以存档布局保持不变，只在进程规则注册表里多出一份新目录。目录与每个类型的绑定都在 `phobos-digital-display-v1` 下参与哈希。

## 残留

- `HealthBar.Permanent=` 未移植。它的 `0x6F5E37` 钩子保留伪装检查，并加入黑幕测试与 `HealthBar.Permanent.PipScale`；在该项落地之前，只有悬停或选中的科技对象会显示，`ShowType=idle` 从不绘制。
- `Shape=` 在名称缺少 `.shp` 时自动补上，与 Phobos 的 SHP 读取器一致；但后续某一趟指定的文件加载失败时，会替换掉先前的图像，而不是保留它。
- `PassengerKill` 与 `AutoDeath` 在 VERA 中没有所有者；即使写了配置也从不绘制。
- 仅 Ares 的 `SuperWeapons=` 名称只在按 Ares 方式读取的游戏里可用（[Ares](ares.md)）。`InfoIndex` 3 及以上在其他任何游戏中都不绘制。
- `FactoryProcess` 显示建筑自身的工厂。在非主要的人类建筑上，Phobos 的索引 0 读取阵营的主要工厂，索引 2 选择单独的防御主要工厂；VERA 每个工厂类别只有一个主要工厂，所以这两条分支不绘制，而不是去画另一座建筑的进度。
- 泰伯利亚数量是 VERA `Storage` 所有者给出的整包储量，不是原生的浮点额度槽位。
- 每个文本显示都先绘制自己的背景，再按列表顺序绘制字形。同一父级的所有 SHP 显示都在该父级的文本显示之后提交，与它们在 `DigitalDisplayTypes=` 中的顺序无关。只有文本/SHP 重叠时才会察觉。
- 构造函数的 `VisibleToHouses` 默认是 `All`。随附的 Phobos 文档示例写的是 `owner`，但此处以源码构造函数为准。
- 自定义 `Shape=` 的帧原点按存储值应用（非居中），与 `BlitterFlags::None` 一致；按居中绘制设计的图形可能位置有偏差。
- `ValueAsTimer` 的形状分隔符使用 `%` 号帧：Phobos 的 `ShapeTextPrinter::SignSequence` 没有 `:`，额外帧的基准按生命颜色而不是符号选择。若 UI 文档中的图形为 `:` 单独留了一条帧带，它不会被绘制。此处以源码为准，文档不作数。
