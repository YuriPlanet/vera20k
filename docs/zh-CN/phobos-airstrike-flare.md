---
layout: default
title: "可选的 Phobos 空袭目标线配色"
lang: zh-CN
---

# 可选的 Phobos 空袭目标线配色

> **支持状态：已实现，可选开启。** 标题里的“可选”指运行时可由 Phobos 开关关闭，不表示未移植。

该 Phobos 功能存在于每个构建中（发布构建也不例外），当游戏规则、模式或地图含有它的键时参与。它可按科技对象类型为空袭的目标线、目标点以及目标着色；目标线还会应用 Phobos 的深度修复。

当 `[General] Phobos=yes`、选项界面中的设置为“开”，或存在这些键且没有被上述设置关闭时，Phobos 参与；`[General] Phobos=no` 或选项界面设为“关”会保持关闭。游戏日志会像其他 Phobos 功能一样写明决定来源（[Phobos](phobos.md)、[Networking](Networking.md)）。`[AudioVisual] LaserTargetColor` 是原版键，本身不会开启 Phobos。

```ini
[AudioVisual]                 ; rulesmd.ini
AirstrikeLineColor=255,0,0    ; R,G,B, 默认 255,0,0
AirstrikeLineZAdjust=0        ; 整数，默认 0
ColorAddUse8BitRGB=no         ; 布尔值，默认 no
AircraftLevelLightMultiplier=1.0 ; 浮点，默认 1.0；普通飞机等级光照
JumpjetLevelLightMultiplier=0.0 ; 浮点，默认 0.0；普通与部署 Jumpjet 光照

[SOMETECHNO]                  ; a TechnoType
LaserTargetColor=             ; [ColorAdd] 索引，默认取 [AudioVisual] LaserTargetColor
AirstrikeLineColor=           ; R,G,B, 默认取 [AudioVisual]
```

颜色需要三段以逗号分隔的 0–255 通道值；其他任何文本都会保留原值。科技对象上的键是 Phobos 的 `Nullable`：空值、`<default>` 或 `none` 都回落到 `[AudioVisual]`。`ColorAddUse8BitRGB=yes` 会让 `[ColorAdd]` 的通道按 8 位 RGB 读取；默认 `no` 保留原版 RGB565 量级条目。

## 科技对象颜色字

### 建筑、槽位动画与载具部署

Phobos `BuildingClass_Draw_TintColor`（`0x0043D386`，在 `0x0043D4EB` 续接）与 `BuildingClass_Draw2_TintColor`（`0x0043DC1C`，在 `0x0043DD8E` 续接）调用 `TechnoExt::GetTintColor(pThis, true, true, false)`，再或上 `TechnoExt::GetCustomTintColor`。`GetTintColor` 在 `ForceShielded` 时或上 `TintColorForceShield`，否则或上 `TintColorIronCurtain`；随后或上空袭发起者类型的 `TintColorAirstrike`。建筑不取狂暴字。`AnimClass_Draw_TintColor`（`0x00423420`，在 `0x004235D3` 续接）先检查 `OwnerObject` 是否为 `DeployAnim` 指向本动画的载具；该载具分支取 `GetTintColor(unit, true, true, true)`（含狂暴），且 `UseNormalLight=no` 时还用 `GetDeployingAnimIntensity` 替换动画强度。否则把同一个字用于建筑的槽位动画，不含狂暴部分。未开启 Phobos 时仍保留原版的字：力场护盾生效期间取 `ForceShieldColor`，没有铁幕部分。

### 载具部署光照

`GetDeployingAnimIntensity`（`src/Ext/Techno/Hooks.Tint.cpp` 47–65）先按 `pThis->Locomotor` 分两路：

- `JumpjetLocomotionClass` 走 `GetJumpjetIntensity`。等级取 `ScenarioClass::NormalLighting.Level`，并依次被闪电风暴、PsyDom、核弹闪光替换为对应光照档位。`GetLevelIntensity` 用 `GetHeight() / Unsorted::LevelHeight`（`Unsorted::LevelHeight=104` leptons）折算高度等级；`IsOnBridge` 为真时再减 4 个等级，并把 `4 * level` 加到格子强度。格子项取 `GetMapCoords()->Intensity_Normal`。`[AudioVisual] JumpjetLevelLightMultiplier=` 是 `Valueable<double>`，默认 `0.0`，也可写成百分数；它只缩放 `level * currentLevel` 这一项。
- 其他 locomotor 只取 `GetCell()->Intensity_Normal`，没有高度等级项。

`IsOnBridge` 检查的是格标志，不是对象的 `OnBridge` 标志：自身格的 `BridgeHead`（`0x100`）或 `BridgeDir`（`0x800`）成立，或北侧邻居的 `BridgeHead` 成立，就认为在桥上；但自身 `BridgeHead` 成立时，还要求西侧邻居也是 `BridgeHead`。随后依次套用原版闪光、铁幕/力场、空袭与 custom 强度。

### 普通飞机与 Jumpjet 等级光照

另外三个 Phobos 钩子在普通绘制中替换同一个等级项，不只作用于载具部署动画：

- `AircraftClass_DrawIt_LevelIntensity`（`0x4148F4`，在 `0x414925` 续接）对所有飞机生效。等级先取 `NormalLighting.Level`；闪电风暴生效时取 `Ion`；PsyDom 生效时改为 `Dominator`，否则核弹闪光淡入时改为 `Nuke`。`GetLevelIntensity` 使用 `GetHeight() / 104 * level * [AudioVisual] AircraftLevelLightMultiplier`（默认 `1.0`），没有桥加成。原生绘制续接后仍会加 `ExtraAircraftLight`。
- `InfantryClass_DrawIt_LevelIntensity`（`0x51933B`，在 `0x51944D` 续接）只对 Jumpjet 步兵生效。它使用 `GetLevelIntensity`，乘 `JumpjetLevelLightMultiplier`，按 `GetHeight() / 104` 折算，`IsOnBridge` 时减四级并加 `4 * level` 桥加成；原生随后加 `ExtraInfantryLight`。格子项取 `GetMapCoords()->Intensity_Normal`，因此 VERA 对 Jumpjet 步兵的调色板顶值使用物理 Location 格，而不是导航格。
- `UnitClass_DrawIt_LevelIntensity`（`0x73CFA7`，在 `0x73D0C3` 续接）只对 Jumpjet 载具生效，取 `GetJumpjetIntensity`，其中包含场景档位等级、桥项和物理格强度；原生随后加 `ExtraUnitLight`。

这些钩子生效时，载具/步兵分支不再走原版的桥、侧格与高度分支。非 Jumpjet 步兵/载具以及未开启 Phobos 的游戏保留原有等级光照。普通绘制的本体调色板把结果加到所在格的 `Intensity_Normal` 上；原生 shroud 清零仍在所有 tint 钩子之后执行，会清空整个颜色字。

### 步兵与 SHP 科技对象

`InfantryClass_Draw_TintColor`（`0x518FC8`，在 `0x519082` 续接）与 `TechnoClass_DrawObject_TintColor`（`0x706389`）调用同一个 `GetTintColor`。步兵与 SHP 载具取狂暴字（`GetTintColor(..., true)`）；SHP 飞机不取（`GetTintColor(..., false)`）。SHP 钩子还应用 `GetCustomTintValues`，其 custom 字在类字之后或入。未开启 Phobos 时，步兵保留原版 `BerserkColor` 字，SHP 载具与飞机不产生类字。

SHP 载具或飞机绘制伪装时，`TechnoClass_DrawShapeTemp::DisableTint`（`0x7060D6`）令强度钩子（`0x70632E`）跳过铁幕与空袭阶段，颜色钩子（`0x706389`）清掉类字和 custom 字；原版闪光阶段仍然执行。该上下文只属于 SHP 绘制：voxel 与步兵走各自的钩子，水图或 UnloadingClass 替换出的图像也不是伪装本体。

### Voxel 科技对象

`UnitClass_DrawAsVoxel_Tint`（`0x73BF95`，在 `0x73C141` 续接）给 voxel 载具同样的字并含狂暴；`TechnoClass_DrawVoxel_TintColor`（`0x706786`，在 `0x7067E4` 续接）给 voxel 飞机铁幕/力场与空袭字但不含狂暴，载具则回到前一个钩子。未开启 Phobos 时，voxel 载具保留原版 `IronCurtainColor` 与 `BerserkColor` 字；voxel 飞机不产生类字。四种情况都会加上 custom 颜色字。

`RulesExt::InitializeAfterAllLoaded` 通过 `GeneralUtils::GetColorFromColorAdd` 缓存这三个 `TintColor*` 字。`[AudioVisual] ColorAddUse8BitRGB=yes` 时，该函数改用 `Drawing::RGB_To_Int`；在原版 RGB565 表面上 `[ColorAdd]` 通道为 0–255，字为 `R>>3<<11 | G>>2<<5 | B>>3`。默认 `no` 保留原版 RGB565 量级（`R<<11 | G<<5 | B`）。

## 测试地图

已提交的回归夹具是 `tests/maps/airstrike.map`；布局、失败记录和启动命令见 `tests/maps/airstrike.md`。快速运行：

```powershell
python -m tools.run_test_map airstrike --interactive
```

`python -m tools.run_test_map list` 会把它和其他测试地图一起列出。地图保留简短的场景名 `airstrike`；本页的 `phobos-airstrike-flare` 是文档 URL，不是测试地图名。

## 原生位置

- `TechnoClass::DrawAirstrikeFlare @ 0x00705860` 的红—橙色调取自 `0x00705905` 处主随机流的 `RandomRanged(190,270)`。Phobos 的 `TechnoClass_DrawAirstrikeFlare_LineColor`（`0x007058F6`）在 `0x00705976` 续接，绕过那次绘制：改用同一随机流的 `RandomRanged(745,1000)`，用它缩放绘制方科技对象类型的 `AirstrikeLineColor` 作为线条颜色，目标点则保留未缩放的颜色。它还给整条线取两端深度中较小者再加 `AirstrikeLineZAdjust`，因此指向较低目标的线不再被裁掉。
- 原版只在目标端为较高一端时才画目标点（`0x0070597E`）；Phobos 的 `TechnoClass_DrawAirstrikeFlare_DotColor`（`0x0070597A`）总是画。
- 被空袭瞄准的建筑会把空袭发起者类型的 `TintColorAirstrike` 或进自己的颜色字（`BuildingClass_Draw_TintColor`，`0x0043D386`）。Phobos 用 `GeneralUtils::GetColorFromColorAdd` 解析 `LaserTargetColor`，该函数只保留原版 fall-through 分支里的 RGB565 情形：`31,0,0` 得到 `0xF800`，而不是原版的 `0xFC00`。`ColorAddUse8BitRGB=yes` 时，`GeneralUtils::GetColorFromColorAdd` 改用 `Drawing::RGB_To_Int` 的 RGB565 移位。

来源：`src/Ext/Techno/Hooks.Airstrike.cpp`、`src/Ext/Techno/Hooks.Tint.cpp`、`src/Ext/TechnoType/Body.cpp`、`src/Ext/Rules/Body.cpp` 与 `src/Utilities/GeneralUtils.cpp`，作者 Starkku。

## VERA20K 的归属

- `rules/object_type.rs` 与 `rules/ruleset.rs`：这些键。
- `rules/ruleset/general.rs`：`ColorAddUse8BitRGB`、`AircraftLevelLightMultiplier` 与 `JumpjetLevelLightMultiplier` 的 Phobos 读取，以及 `[AudioVisual]` 颜色索引。
- `sim/airstrike.rs`：`Simulation::airstrike_line_color` 与 `Simulation::airstrike_laser_target_color`，负责从类型回落到 `[AudioVisual]`。
- `app/presentation/airstrike_lines.rs`：目标线与目标点。
- `app/presentation/lighting.rs`：目标的完整建筑字，以及所有非建筑科技对象的字：步兵、SHP 载具/飞机、voxel 载具/飞机、载具部署分支和伪装 SHP 的清零字；只有钩子允许时才含狂暴部分。普通等级光照含飞机、Jumpjet 步兵与 Jumpjet 载具三个钩子；载具部署光照含 Jumpjet 的等级项、所在格 `Intensity_Normal` 与 `IsOnBridge` 桥加成。
- `app/presentation/instances/overlays.rs`：普通 Anim 路径，为载具 `DeployAnim` 提供字与部署光照。
- `app/presentation/instances/shp.rs`：SHP 伪装本体的判定、Jumpjet 步兵的物理 Location 光照格与 `DisableTint` 绘制路径。
- `rules/color_add.rs`：`ColorAddTable::phobos_word`，包括 8 位 RGB 转换。

建筑、步兵、SHP、voxel、普通等级光照（飞机、Jumpjet 步兵与 Jumpjet 载具）、载具部署（含 Jumpjet 等级/桥光照）与伪装 SHP 的颜色字、铁幕/力场护盾选择以及 `ColorAddUse8BitRGB` 均已实现；本页不再为它们保留残留。`ColorAddUse8BitRGB`、`AircraftLevelLightMultiplier` 与 `JumpjetLevelLightMultiplier` 不进入单独的多方规则部分，因为它们是表现设置，且读取自已经参与摘要的 `[AudioVisual]` rules INI。
