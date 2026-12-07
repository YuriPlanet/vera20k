---
layout: default
title: "可选的 Phobos 数字显示"
lang: zh-CN
---

# 可选的 Phobos 数字显示

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

本功能在所有构建中都会编译，只有规则开关打开时才生效。它会注册 `[DigitalDisplayTypes]`，并在血条附近显示单位数值信息。该功能对应 Phobos 的 `DigitalDisplayTypeClass`（`src/New/Type/DigitalDisplayTypeClass.{h,cpp}`）与 `TechnoExt::ProcessDigitalDisplays`/`GetValuesForDisplay`（`src/Ext/Techno/Body.Visuals.cpp`），它们在 `TechnoClass::DrawHealthBar` 内的钩子 `0x6F65D1`（建筑）与 `0x6F683C`（机动单位）上运行。数值映射位于 `sim::digital_display`；定位、可见性与绘制位于 `app::presentation::digital_display`。

使用零售数据时该节不存在，目录为空，原版玩法不变；只要出现任意 Phobos 键（`[DigitalDisplayTypes]` 条目、`HealthBar.*` 开关或护盾键），`RuleSet::phobos()` 就会打开。客户端开关也必须打开：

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
HealthBar.Permanent=false       ; 布尔；空闲时也保留血条与数字显示
HealthBar.Permanent.PipScale=false ; 布尔；空闲时常驻显示额外 pips 与编组号
HealthBar.Hide=false            ; 布尔；隐藏整条血条、护盾条、数字显示与建筑选择框
HealthBar.HidePips=false        ; 布尔；隐藏建筑与移动单位的血条 pips
```

## 取值来源

`sim::digital_display::values_for_display` 是信息类型到 `(value, maximum)` 映射的唯一所有者；它只读取保留状态。值为负或最大值不为正时，表现层跳过该显示，与 Phobos 一致。

- Health 读取实体生命与类型的 `Strength`。`DigitalDisplay.Health.FakeAtDisguise` 在观看者与所有者不结盟时，用伪装类型的 `Strength` 替换最大值，并按比例换算当前值。
- Shield 读取 Phobos 护盾点数与类型 `Strength`；已破碎且不会重生的护盾不绘制任何内容。护盾链在所有构建中都会编译，并与本页共用 `RuleSet::phobos()` 运行时开关。
- Ammo、Passengers、Tiberium、Occupants 与 Experience 读取现有的弹药、货舱、储存、驻军与老兵所有者（`VeteranRatio * Cost`，最大值为其两倍）。
- MindControl 读取捕获管理器的计数与 `MaxControlNodes`。
- Spawns 读取存活/停靠/发射中计数。发射中即存活减停靠，对应 Phobos 的 `CountLaunchingSpawns` 类别。SpawnTimer 扫描 `Regenerating` 槽位，取最小的非零剩余时间。
- GattlingStage/GattlingTimer 读取共享的加特林状态与类型的 `WeaponStages` 阈值（精英时用精英阶段表）。
- ROF 与 Reload 读取重新装填与弹药装填计时器。计时器没有时长时，Reload 回退到 `Reload=`/`EmptyReload=`。
- ProduceCash、SuperWeapon、IronCurtain 与 FactoryProcess 仅限建筑。SuperWeapon 按 `InfoIndex` 选择 `SuperWeapon`、`SuperWeapon2` 或 Ares 的 `SuperWeapons=` 列表，然后读取所有者的充能计时器。
- TemporalLife 从链头的超时空链接读取 `WarpRemaining`，最大值用 `Strength * 10`。
- `PassengerKill` 读取 `PassengerDeletion.Rate=` 的倒计时；`AutoDeath` 在倒计时运行时读取 `AutoDeath.AfterDelay=`，否则在 `AutoDeath.OnAmmoDepletion=yes` 时读取当前/最大弹药。对应链没有可显示状态时，这一行不绘制。

## AutoDeath 与 PassengerDeletion

两条玩法链在所有构建中编译。它们的类型键通过 Phobos 读取器读取，因此其中任意一个键也会打开 `RuleSet::phobos()`。

`AutoDeath.Behavior=`（`Ext/Techno/Body.Update.cpp:138-255`）在 `TechnoExt::OnEarlyUpdate` 中、`ApplyMindControlRangeLimit` 之后运行。判定顺序为：limbo 门控、已锁存的 `ShouldBeDead`、`AutoDeath.OnAmmoDepletion=yes` 时的空弹、正的 `AutoDeath.AfterDelay=` 倒计时，然后是 `PlayerPowerState`、`PlayerMoney.Max/Min`、`TechnosDontExist` 与 `TechnosExist`。首次访问会启动倒计时，即使更早的测试已经致死。`kill` 用 `C4Warhead` 对自己造成伤害；`sell` 走普通出售；`vanish` 从 `AutoDeath.VanishAnimation=` 随机生成一个动画后移除对象。首次成功 Unlimbo 会把带有行为的对象注册到 `ScenarioExt::AutoDeathObjects`（`Ext/House/Hooks.cpp:185-207`）；每个 BombList 步都会访问每个不在逻辑中的已注册对象（`Ext/Scenario/Body.cpp:101-110`）。UnInit、清除该行为的类型转换和完成的死亡都会移除注册。`OnOwnerChange` 通过 `TechnoClass::Captured` 锁存死亡（`Ext/House/Hooks.cpp:210-258`），运输载具换主时若 `AllowLimboed=no` 会取消该锁存。

`PassengerDeletion.Rate=`（`Ext/Techno/Body.Update.cpp:261-448`）在 `TechnoExt::OnEarlyUpdate` 中、`ApplyMindControlRangeLimit` 之前运行。limbo 总是暂停倒计时；停用与 EMP 也会暂停，除非 `PassengerDeletion.UnderEMP=yes`。倒计时完成后会按货舱顺序断开最后一个合格乘客，播放 `ReportSound=`、生成 `Anim=`、按 `Soylent` 退款并重新选择炮手。`Rate.SizeMultiply` 把乘客 `Size` 四舍五入到整数；`UseCostAsRate` 使用 `Cost * CostMultiplier`，并由 `CostRateCap` 封顶。

```ini
[SOMETECHNO]
AutoDeath.Behavior=               ; kill|vanish|sell；未设置则禁用
AutoDeath.AfterDelay=0            ; 整数；0 表示无倒计时
AutoDeath.OnAmmoDepletion=false   ; 布尔
AutoDeath.PlayerPowerState=none   ; none|full/normal|low/consumer
AutoDeath.PlayerMoney.Max=-1      ; 整数；-1 关闭该边界
AutoDeath.PlayerMoney.Min=-1      ; 整数；-1 关闭该边界
AutoDeath.TechnosExist=            ; TechnoType 列表
AutoDeath.TechnosExist.Any=yes     ; 布尔；no 要求列表中的类型全部存在
AutoDeath.TechnosExist.Houses=owner ; AffectedHouse
AutoDeath.TechnosExist.AllowLimboed= ; 布尔；未设置用 [CombatDamage]
AutoDeath.TechnosDontExist=        ; TechnoType 列表
AutoDeath.TechnosDontExist.Any=no  ; 布尔；no 要求全部不存在
AutoDeath.TechnosDontExist.Houses=owner ; AffectedHouse
AutoDeath.TechnosDontExist.AllowLimboed= ; 布尔；未设置用 [CombatDamage]
AutoDeath.OnOwnerChange=no         ; 布尔；两个方向的master
AutoDeath.OnOwnerChange.HumanToComputer= ; 布尔；未设置用 master
AutoDeath.OnOwnerChange.ComputerToHuman= ; 布尔；未设置用 master
AutoDeath.OnOwnerChange.IgnoreRevertOnExit= ; 布尔；未设置用 [CombatDamage]
AutoDeath.AllowLimboed=             ; 布尔；未设置用 [CombatDamage]
AutoDeath.VanishAnimation=          ; AnimType 列表

PassengerDeletion.Rate=0            ; 整数；0 关闭显式速率
PassengerDeletion.Rate.SizeMultiply=yes ; 布尔
PassengerDeletion.UseCostAsRate=no   ; 布尔
PassengerDeletion.CostMultiplier=1.0 ; 浮点
PassengerDeletion.CostRateCap=       ; 整数；未设置表示不封顶
PassengerDeletion.AllowedHouses=all  ; AffectedHouse
PassengerDeletion.DontScore=no       ; 布尔
PassengerDeletion.Soylent=no         ; 布尔
PassengerDeletion.SoylentMultiplier=1.0 ; 浮点
PassengerDeletion.SoylentAllowedHouses=enemies ; AffectedHouse
PassengerDeletion.DisplaySoylent=no   ; 布尔
PassengerDeletion.DisplaySoylentToHouses=all ; AffectedHouse
PassengerDeletion.DisplaySoylentOffset=0,0 ; x,y 像素
PassengerDeletion.ReportSound=        ; 声音名
PassengerDeletion.Anim=               ; AnimType 列表
PassengerDeletion.UnderEMP=no          ; 布尔

[CombatDamage]
AutoDeath.AllowLimboed=true
AutoDeath.TechnosExist.AllowLimboed=false
AutoDeath.TechnosDontExist.AllowLimboed=false
AutoDeath.OnOwnerChange.IgnoreRevertOnExit=false
```

只写 `AutoDeath.Behavior=` 不会让这一行出现：只有类型同时设置 `AfterDelay`、`PlayerPowerState`、`PlayerMoney.*` 或 techno 列表时，才有时钟、弹药行或死亡。

## 定位与绘制

- 机动单位位置使用 `GetFootSelectBracketPosition`：步兵 8 格、机动单位 17 格的矩形，再套 `Anchor.Horizontal`/`Anchor.Vertical`。建筑使用 `GetBuildingSelectBracketPosition`：由 `Anchor.Building` 投影出的 Dimension2 边与六边形顶点。
- `PixelSelectionBracketDelta` 与护盾类型的 `BracketDelta` 对两条分支都生效。随后依次是 `Offset`、`Offset.ShieldDelta`（或护盾信息类型的默认 `0,-10`），再是建筑的 `Top`/`LeftTop` 调整。
- `HealthBar.Hide=` 在 `0x6F64A9` 直接返回，早于血条 pips、护盾条、两个 DigitalDisplay 钩子与建筑选择框，因此写了该键的类型不显示血条、数字显示或选择框。`HealthBar.HidePips=` 跳过建筑与移动单位的血条 pips，且在盾条和 DigitalDisplay 钩子之后返回，所以盾条与显示都保留。空闲的 `HealthBar.Permanent=` 对象仍保留生命 pips；未开 `HealthBar.Permanent.PipScale=` 时隐藏额外 scale pips 与编组号，开了则恢复。
- 文本使用 GAME.FNT、`FullShadow`、可选的黑色背景，以及按生命比例选取的绿/黄/红 `Text.Color` 三元组。存在护盾时，顶部锚点再减去原生 12px 文本高度加 4px。
- `Shape=` 数字使用原始（非居中）SHP 绘制。数字为帧 0-9（绿）、10-19（黄）、20-29（红）；分隔符从 30/32/34 起。右对齐会像 Phobos 那样反转字符顺序与间距。`Shape.PercentageFrame=yes` 则改为绘制按比例映射的单帧。目录按趟次保留每个非空 `Shape=`，加载时从最新名称向前尝试；后续文件加载失败会保留更早的图像，与 Phobos 保留的 `SHPStruct*` 一致，只有全部失败时才回退为文本。

## VERA20K 的归属

- `rules/digital_display.rs` —— `[DigitalDisplayTypes]` 目录、枚举拼写、默认值与 `[AudioVisual]` 全局项。
- `rules/object_type.rs` —— `DigitalDisplayTypes=`、`DigitalDisplay.Disable=`、`DigitalDisplay.Health.FakeAtDisguise=`、`HealthBar.Permanent=`、`HealthBar.Hide=`、`HealthBar.HidePips=` 与 `HealthBar.Permanent.PipScale=`。
- `rules/native_processing.rs` / `rules/ruleset.rs` —— 按趟有序读取、不可变投影、配置哈希与列表解析。目录在所有构建中都会读取；其中的键通过 Phobos 读取器记录后打开运行时开关。
- `sim/digital_display.rs` —— 只读的取值投影。
- `app/presentation/digital_display.rs` —— CanShow、锚点、格式化与文本/SHP 提交。
- `app/presentation/render/*` —— 状态段传输与字体/自定义 SHP 材质；`render/selection_overlay.rs` 每场比赛加载一次自定义 SHP。
- `app/persistence/phobos_settings.rs` —— `[Phobos]` 客户端开关。
- `app/presentation/ui_overlays.rs` —— 建筑血条几何、Foot 选择框、`HealthBar.Permanent=` 准入与三个血条可见性开关，与血条、护盾条共用。
- `rules/phobos_shields.rs` / `sim/shield.rs` —— `[ShieldTypes]` 目录、护盾状态、伤害吸收、存档与哈希。两者都在所有构建中编译，并由 `RuleSet::phobos()` 门控。
- `rules/phobos_auto_death.rs` / `sim/auto_death.rs` —— AutoDeath 设置、`ShouldBeDead` 锁存、倒计时与场景扫描。
- `rules/phobos_passenger_deletion.rs` / `sim/passenger_deletion.rs` —— 乘客倒计时、删除、Soylent 退款、炮手重选与效果。

DigitalDisplay 本身不新增模拟状态：它只是规则加绘制。它读取的护盾点属于独立的护盾所有者，由该所有者负责存档与哈希。只有写了会改变显示的 DigitalDisplay 值时，目录、`[AudioVisual]` 默认列表与每个类型的绑定才在 `phobos-digital-display-v1` 下参与哈希。四个 `HealthBar.*` 开关在 `phobos-health-bar-v1` 下参与哈希，护盾类型与绑定在 `phobos-shield-types-v1` 下参与哈希；原版游戏保持旧摘要。只有类型写了 AutoDeath 与 PassengerDeletion 键时，它们的设置才分别在 `phobos-auto-death-v1` 与 `phobos-passenger-deletion-v1` 下参与哈希；每个对象的计时器与锁存以 `phobos-auto-death-timer-v1`、`phobos-should-be-dead-v1`、`phobos-passenger-deletion-timer-v1` 参与哈希，注册表以 `phobos-auto-death-objects-v1` 参与哈希。

## 残留

- 常驻准入复用 VERA 的血条门控，没有逐条复刻 `0x6F5E37` 的分支顺序。源码所修复的可见结果已经对齐：常驻血条在空闲时保留、原生遮蔽检查仍会执行，且像源码跳转那样绕过伪装检查。
- `AutoDeath.OnOwnerChange.IgnoreRevertOnExit` 的回归分支只通过 Phobos `Passengers.SyncOwner`（`Ext/Techno/Hooks.Transport.cpp`）到达；VERA 没有 SyncOwner 所有者，因此该锁存当前恒为 false。其余换主键可用。
- Phobos 的 limbo 交付超武建筑会在交付时注册到 `ScenarioExt::AutoDeathObjects` 并启动倒计时（`Ext/SWType/FireSuperWeapon.cpp:161-168`）；VERA 没有 limbo 交付超武所有者，因此该注册随其缺失。
- `PassengerDeletion` 通过 VERA `Simulation::house_cost_factors` 退款。Phobos 的受限工厂厂加成属于该所有者，VERA 尚无该所有者；在它落地前，拥有受限工厂的房屋退款额可能不同。
- VERA 没有可门控的 Foot 选择框所有者：Phobos `0x6D9076` 也会对选中的机动单位应用 `HealthBar.Hide`，建筑选择框已遵守该键，但机动单位在 VERA 中本就不画选择框。
- 仅 Ares 的 `SuperWeapons=` 名称只在按 Ares 方式读取的游戏里可用（[Ares](ares.md)）。`InfoIndex` 3 及以上在其他任何游戏中都不绘制。
- 泰伯利亚数量按 VERA `Storage` 所有者中每个整包的 `Value=` 求和；原生的浮点额度槽位与混合小数储量仍不存在。
- 构造函数的 `VisibleToHouses` 默认是 `All`。随附的 Phobos 文档示例写的是 `owner`，但此处以源码构造函数为准。
- 自定义 `Shape=` 的帧原点按存储值应用（非居中），与 `BlitterFlags::None` 一致；按居中绘制设计的图形可能位置有偏差。
- `ValueAsTimer` 的形状分隔符使用 `%` 号帧：Phobos 的 `ShapeTextPrinter::SignSequence` 没有 `:`，额外帧的基准按生命颜色而不是符号选择。若 UI 文档中的图形为 `:` 单独留了一条帧带，它不会被绘制。此处以源码为准，文档不作数。
