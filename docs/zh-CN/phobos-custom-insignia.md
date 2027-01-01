---
layout: default
title: "Phobos 自定义军衔"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos 自定义军衔

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

这个 Phobos 功能在每个构建中都包含。Phobos 在该局运行时，它会替换原版的军衔绘制；仅当游戏数据打开 Phobos 时才生效（[Phobos](phobos.md#the-phobos-switch)）。Phobos 关闭时，保留 Ares 军衔绘制（Ares 运行时）或原版 PIPS 军衔绘制。Ares 的单位军衔键在两种规则读取模式下都会读取，因此当 Ares 因其他键在没有 `ares.mix` 时运行时，其军衔绘制仍会使用自定义 SHP；Ares 关闭时保留原版军衔绘制。两者同时开启时 Phobos 优先。

原生身份是 Phobos `TechnoExt::DrawInsignia`（`src/Ext/Techno/Body.Visuals.cpp`），挂在 `TechnoClass_DrawExtras_Insignia @ 0x6F534E`；该钩子在 `0x6F5388` 跳过原版军衔绘制并调用 `DrawInsignia`。类型注册表是 Phobos `InsigniaTypeClass`（`src/New/Type/InsigniaTypeClass.cpp`）。

## 全局可见性与位置

```ini
[General]
EnemyInsignia=yes                 ; 默认 yes；与 Ares 共用
DisguiseBlinkingVisibility=owner  ; 默认 owner；逗号分隔的 AffectedHouse 标志

[AudioVisual]
DrawInsignia.OnlyOnSelected=no    ; 默认 no
DrawInsignia.UsePixelSelectionBracketDelta=no ; 默认 no
DrawInsignia.AdjustPos.Infantry=5,2            ; 默认 5,2
DrawInsignia.AdjustPos.Units=10,6             ; 默认 10,6
DrawInsignia.AdjustPos.Buildings=10,6         ; 默认 10,6
DrawInsignia.AdjustPos.BuildingsAnchor=       ; 未设置：不对齐；top|lefttop|leftbottom|bottom|rightbottom|righttop
```

`EnemyInsignia` 是单位自身 `Insignia.ShowEnemy` 的默认值：当观察者与所有者结盟、观察者是观察者阵营，或生效的 `ShowEnemy` 为真时，会绘制敌方军衔。伪装单位在观察者看不穿伪装时，按被伪装类型及其所属阵营绘制。

`DisguiseBlinkingVisibility` 是 `AffectedHouse` 受众（`owner`、`allies`、`enemies`、`neutral`、`team`、`others`、`all`、`none`，或逗号分隔的组合），决定谁能看穿伪装单位的闪烁。原生调用是 `CanTargetHouse(flags, owner, current player)`：伪装对象的真实所有者是 source，当前玩家是 target，方向不能反过来。观察者阵营始终能看穿。国家/HouseType 节可以覆盖全局值：

```ini
[Americans]
DisguiseBlinkingVisibility=neutral
```

在该覆盖中，`none` 表示没有受众；`<default>` 清除覆盖；无效文本保留上一次的值。

`OnlyOnSelected=yes` 时，只有已选中或鼠标悬停的对象显示军衔；Phobos 开启时仍会跳过原版军衔块。

偏移量是在对象军衔位置之后追加的屏幕像素。建筑设置 `BuildingsAnchor=` 时，先从建筑选择框的锚点定位，再加建筑偏移；未设置时直接加在对象自身位置。`UsePixelSelectionBracketDelta` 会把单位的 `PixelSelectionBracketDelta` 加到所有类别的垂直位置。

## TechnoType 键

```ini
[TechnoType]
Insignia=                         ; 所有军衔的基础 SHP
Insignia.Rookie=                  ; 单军衔；覆盖基础图像
Insignia.Veteran=
Insignia.Elite=
InsigniaFrame=-1                  ; 基础帧，-1 保持默认
InsigniaFrame.Rookie=-1
InsigniaFrame.Veteran=-1
InsigniaFrame.Elite=-1
InsigniaFrames=-1,-1,-1           ; 新兵、老兵、精英的简写；单帧优先
Insignia.ShowEnemy=               ; 未设置保留；none/<none>/<default> 继承 EnemyInsignia；yes/no 设置值
```

名称是不带 `.shp` 后缀的 SHP 文件名；VERA 在缺失时补上后缀。通用 `Insignia` 与 `InsigniaFrame` 作用于三个军衔，单军衔键覆盖各自的军衔。每个到达的 Rules 层都按相同规则累积：后写的名称追加到保留列表，加载失败的文件不会取代之前加载成功的文件。`InsigniaFrames` 是三元组简写；显式 `InsigniaFrame` 值不为 -1 时优先于对应简写值。

`Insignia.ShowEnemy` 与 Ares 共用。Phobos 绘制时使用 Phobos 的 `Nullable<bool>` 规则：未设置的键保留当前值（初始没有覆盖，由 `[General] EnemyInsignia` 决定）；`none`、`<none>` 或 `<default>` 清除覆盖；`yes` 和 `no` 设置值。Phobos 关闭时，Ares 路径保留 Ares 自己的 nullable 规则（`none` 为 false，`<none>` 被拒绝）。基础 `Insignia` 和 `InsigniaFrame` 在 Phobos 关闭时也按 Ares 方式读取；Phobos 专属键是 `InsigniaFrames`、`InsigniaType*` 和 `DrawInsignia.*` 全局项。

## 炮塔与载员变体

```ini
[TechnoType]
Gunner=yes                        ; 只有炮塔单位才有武器块
WeaponCount=2

Insignia.Weapon1=                 ; N 从 1 开始，与 Phobos 一致
Insignia.Weapon1.Rookie=
Insignia.Weapon1.Veteran=
Insignia.Weapon1.Elite=
InsigniaFrame.Weapon1=-1
InsigniaFrame.Weapon1.Rookie=-1
InsigniaFrame.Weapon1.Veteran=-1
InsigniaFrame.Weapon1.Elite=-1
InsigniaFrames.Weapon1=-1,-1,-1

Insignia.Passengers0=             ; N 为载员数，0..Passengers
Insignia.Passengers0.Rookie=
Insignia.Passengers0.Veteran=
Insignia.Passengers0.Elite=
InsigniaFrame.Passengers0=-1
InsigniaFrames.Passengers0=-1,-1,-1
```

炮塔变体按对象当前武器编号选择。载员变体按当前载员数选择；`Passengers.BySize=yes`（默认 yes）时改用载员总尺寸，并钳制到 `Passengers=`。武器变体在载员变体之后合并，因此两者都设置时，武器形状和帧优先。

索引遵循 Phobos 源码：`InsigniaType.WeaponN`、`Insignia.WeaponN`、`InsigniaFrame.WeaponN`、`InsigniaFrames.WeaponN` 的 N 从 1 开始；`PassengersN` 系列按载员数从 0 开始。源码用 `idx + 1` 构造武器键；旧文档若把类型键描述为从 0 开始，只是对同一个槽位用了不同编号。直接键的值会跨 Rules 层保留；没有自身键的变体继承基础变体。

## 类型注册表与 `InsigniaType`

军衔类型在规则中注册，每个条目就是一个普通节：

```ini
[InsigniaTypes]
0=SOMEINSIGNIATYPE
1=OTHERINSIGNIATYPE

[SOMEINSIGNIATYPE]
Insignia=PIPS
Insignia.Rookie=
Insignia.Veteran=
Insignia.Elite=
InsigniaFrame=-1
InsigniaFrame.Rookie=-1
InsigniaFrame.Veteran=-1
InsigniaFrame.Elite=-1
```

TechnoType 用 `InsigniaType=` 应用整个条目，或用
`InsigniaType.WeaponN=` / `InsigniaType.PassengersN=` 按变体应用：

```ini
[TechnoType]
InsigniaType=SOMEINSIGNIATYPE
InsigniaType.Weapon1=SOMEINSIGNIATYPE
InsigniaType.Passengers0=OTHERINSIGNIATYPE
```

激活的类型为该变体提供形状和帧；类型条目没有帧向量。类型保持激活时，该变体的直接 `Insignia*` 键仍会保存，但不参与绘制。未知名称会保留当前类型指针；若没有激活类型，直接键继续绘制，若有激活类型，未知名称不会让直接键重新可见。类型指针跨 Rules 层保留：后续层没有该键时仍沿用之前的类型，并从注册表重新读取该条目的当前值。空值、`none` 或 `<none>` 会清除指针，之后已保存的直接键重新绘制。确实存在名为 `none` 的条目时，该条目优先解析，仍是可用名称。`none`/`<none>` 可由普通 INI 触发；空值重置仍只可能来自内存或合成条目，因为 VERA 的原始 INI 读取器会丢弃空值。

类型条目只读取 `Insignia=` 与其军衔键，以及 `InsigniaFrame=` 与其军衔键；不读取 `InsigniaFrames`、调色板或炮塔/载员变体。`DisguiseBlinkingVisibility` 不是类型键；它是 `[General]` 全局项，并可由国家/HouseType 覆盖。

## 形状与帧选择

绘制依次解析基础变体、载员变体、武器变体。每次赋值只有在 SHP 指针非空时才替换之前的形状；没有形状的变体保留上一层。所选层中最新成功加载的文件优先，因此后一个文件加载失败会回退到更早的文件，而不是原版美术。

没有任何自定义形状时使用原版 `PIPS.SHP`。自定义形状在未设置帧时默认帧 0；原版 PIPS 形状使用原版默认值（老兵 14、精英 15、新兵不绘制）。最终帧优先取变体的单帧 `InsigniaFrame`（不为 -1 时），否则取该军衔的 `InsigniaFrames`，再否则取默认值。类型条目也遵循同样的优先级。自定义/原版选择由最终解析出的形状决定，因此自定义文件缺失时也会回退到原版帧。

## 测试场景

`tests/maps/phobos-custom-insignia.map` 是从 placement-preview 地图派生的交互场景。玩家有 3 辆 MTNK 和 3 个 GI，分别为新兵/老兵/精英；还有两辆玩家变体运输单位（`FV` 使用 `InsigniaType.Weapon1=`，`HTK` 使用 `InsigniaType.Passengers0=`）、1 个玩家 `GAPOWR` 和 2 辆苏联坦克。单位布局与预期结果见 `tests/maps/phobos-custom-insignia.md`。

## VERA20K 的归属

- `rules/insignia_type.rs` —— `[InsigniaTypes]` 注册表、每类型变体累积、类型解析与 `DrawInsignia.*` 全局项。
- `rules/ruleset.rs` —— 国家/HouseType 的 `DisguiseBlinkingVisibility` 覆盖；`rules/ruleset/country_side.rs` 提供查询。
- `rules/object_type.rs` —— 每类型的 Phobos 军衔块与 `Passengers.BySize`。
- `rules/native_processing/pass_references.rs` —— 每个 Rules 层在类型体之前读取注册表。
- `rules/native_processing/pass_techno.rs` —— 用同一层的注册表状态读取每层军衔。
- `app/presentation/ui_overlays.rs` —— 可见性、类型/武器/载员选择、形状/帧解析、偏移与最终军衔绘制。
- `render/selection_overlay.rs` —— 注册表/类型 SHP 加载与原版 PIPS 回退。

## 残留

- 未移植 Phobos `InsigniaPalette*`（基础、军衔、武器和载员调色板）。VERA 通过普通军衔条带的调色板绘制解析出的形状。
- `Passengers.BySize` 只从类型的基础规则节读取；场景层或后续层覆盖不会投影。
- 载员变体向量上限为 1024 项；Phobos 按 `Passengers + 1` 无上限读取。
- 类型激活时 `InsigniaType` 指针会保留直接键但不用于绘制；空值重置需要内存中的键，因为 VERA 原始 INI 解析器会丢弃空值。`none`/`<none>` 可重置普通 INI 加载的指针。
- 国家/HouseType 的 `DisguiseBlinkingVisibility` 覆盖已用于自定义军衔的闪烁判断；旧的 feature-gated 伪装所有者 helper 不在本功能改动范围内。
- 尚无原生视觉对照来锚定精确屏幕位置、调色板或 SHP 帧；测试地图是交互冒烟场景，不是像素级基准。
