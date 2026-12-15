---
layout: default
title: "按类型的空降仓"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 按类型的空降仓

所有 VERA20K 构建都包含这个 Phobos 功能。规则、模式或地图写出其中任意一个键，或写出 `[General] Phobos=yes`，本局就会启用 Phobos；零售数据不含这些键，因此仍只按 Ares/原版的全局空降仓设置运行。

Ares 的 `Type=DropPod` 超武会用空降仓投送步兵。非建筑 `TechnoType` 可以覆盖空降仓的飞行、落地、武器和外观；未写的键沿用上一层并最终回退到 Ares/原版全局值，`<default>` 重置该类型的值以使用全局值，`none` 清除该类型自己的值。

```ini
[InfantryTypes]
0=E1
[E1]
DropPod.Height=900
DropPod.Speed=40
DropPod.Angle=1.2
DropPod.Trailer=SMOKEY
DropPod.Trailer.SpawnDelay=4
DropPod.Trailer.Attached=yes
DropPod.Weapon=CRAPOD
DropPod.Weapon.HitLandOnly=yes
```

- `[TechnoType] DropPod.Angle=`（double，默认 `[General] DropPodAngle=`）：下降角度，单位为弧度。入场点在落点侧面 `height / tan(angle)` 处。
- `[TechnoType] DropPod.AtmosphereEntry=`（Animation，默认 `[AudioVisual] AtmosphereEntry=`）：空降仓起始坐标处的入场动画。`none` 清除。
- `[TechnoType] DropPod.GroundAnim=`（Animation 列表）：落地动画。第 0 项用于正常落地，第 1 项用于出界落地；只写一项时两项都用第 0 项。读到空列表时保留上一次的值，与 Phobos 一致。默认取 `[General] DropPod=`。
- `[TechnoType] DropPod.AirImage=`（SHP，默认 `POD`）：空降仓载着步兵时步兵绘制的图像。`none` 表示不绘制本体，`<default>` 使用 `POD`。只有步兵类型有效：空降仓本质上替换了步兵的本体绘制，这一点与 Phobos 相同。
- `[TechnoType] DropPod.Height=`（整数，默认 `[General] DropPodHeight=`）：入场高度，单位为 leptons。
- `[TechnoType] DropPod.Puff=`（Animation，默认 `[AudioVisual] DropPodPuff=`）：落地烟尘动画。
- `[TechnoType] DropPod.Speed=`（整数，默认 `[General] DropPodSpeed=`）：下降速度。实际速度至少为 `height / 10 + 2`，因此过小的值不会让空降仓停住。
- `[TechnoType] DropPod.Trailer=`（Animation，默认 `[General] DropPodTrailer=`；未设置且存在 `SMOKEY` 时用 `SMOKEY`）：飞行尾迹，绘制在空降仓移动前的坐标。
- `[TechnoType] DropPod.Trailer.SpawnDelay=`（整数，单位帧，默认 6）：尾迹间隔。空降仓开始移动后的帧数满足 `% 间隔 == 1` 时生成一次。非正值会被夹到 1，避免除零。
- `[TechnoType] DropPod.Trailer.Attached=`（布尔，默认 no）：把尾迹绑定到空降仓，使其跟随移动。
- `[TechnoType] DropPod.Weapon=`（Weapon，默认 `[General] DropPodWeapon=`）：空降仓扫射落点使用的武器。`none` 清除。
- `[TechnoType] DropPod.Weapon.HitLandOnly=`（布尔，默认 no）：下降途中不扫射，只在落地坐标开火一次。爆炸在落地动画之后、`Mark(DOWN)` 与落地散开之前结算，与 Phobos 的 `DetonateAt` 一致。

只有游戏中写出这些键、写出 `[General] Phobos=yes`，或从选项界面启用 Phobos 时，开关才会打开。原版数据因此不会读到任何覆盖值，仍按既有的 Ares/原版空降仓运行。

## 原生位置

- 键读取：Phobos `DroppodTypeClass::LoadFromINI`（`src/New/Type/Affiliated/DroppodTypeClass.cpp`）按顺序读取 `DropPod.Angle`、`AtmosphereEntry`、`GroundAnim`、`AirImage`、`Height`、`Puff`、`Speed`、`Trailer`、`Trailer.SpawnDelay`、`Trailer.Attached`、`Weapon` 和 `Weapon.HitLandOnly`。非建筑 `TechnoTypeExt::LoadFromINI` 创建该类型；建筑会重置它。
- 默认值：`DroppodTypeClass.h` 中 `Trailer_SpawnDelay = 6`、`Trailer_Attached = false`、`Weapon_HitLandOnly = false`；其余字段都是 `Nullable`，通过 `Get` 回退到对应的原版/Ares 全局值。
- 飞行：`DEFINE_HOOK(0x4B5B70, DroppodLocomotionClass_ILoco_Process, 0x5)` 计算角度、`max(Speed, height / 10 + 2)`，在 `timeSinceCreation % delay == 1` 生成尾迹，在 `timeSinceCreation % max(ROF, 3) == 1` 扫射。
- Move_To：`DEFINE_HOOK(0x4B607D, DroppodLocomotionClass_ILoco_MoveTo, 0x8)` 先按落点设置出界标志（原版按偏移后的入场点判定），再把入场点移动 `height / tan(angle)`，以朝南方向 Unlimbo，并在该入场点创建 `AtmosphereEntry`。
- 落地：同一个 Process hook 生成 `Puff` 与 `GroundAnim[OutOfMap]`，`HitLandOnly` 时调用 `WeaponTypeExt::DetonateAt`，删除 `DroppodOnly` 的 `LaserTrail`，然后 Mark(DOWN) 并散开。
- 绘制：`DEFINE_HOOK(0x519168, InfantryClass_Draw_Droppod, 0x5)` 把绘制 SHP 换成 `AirImage.Get([General] PodImage)`，即原版 `POD.SHP`。
- 源码：`src/New/Type/Affiliated/DroppodTypeClass.cpp`、`DroppodTypeClass.h` 和 `src/Ext/TechnoType/Body.cpp`。

## VERA20K 归属

- `rules/object_type/phobos_drop_pod.rs`：`PhobosDropPod` 保存原始键值，`ResolvedDropPod` 把它们叠加到 `AresDropPodGlobalRules`。`DropPod.GroundAnim` 保留原始名称，因为 ART 在规则各遍之后才加载；`DropPod.Trailer.SpawnDelay`、`Trailer.Attached`、`Weapon.HitLandOnly` 使用非 Nullable 的 `Valueable` 读取语义。
- `rules/native_processing/pass_techno.rs`：所有非建筑 TechnoType 在 `phobos_read` 中读取这一块，因此这些键本身就会启用 Phobos。
- `rules/native_processing/processed_type.rs`、`type_projections.rs`、`ruleset/loading.rs`：值随处理后的规则保存，并投影到 `ObjectType`。
- `sim/superweapon/drop_pod.rs`：`resolve_drop_pod` 选择该类型的值；Move_To、飞行、尾迹、扫射和落地都走既有路径，`HitLandOnly` 在 `Mark(DOWN)` 与散开之前开火。
- `app/presentation/instances/helpers.rs`、`shp.rs`、`render/sprite_atlas*.rs`：空降仓本体是独立的 SHP，按第 0 帧、步兵本体的 Legacy 色盘绘制；atlas 会接纳该图像，显式 `none` 则不绘制。
- `rules/ruleset/config_hash.rs`：`phobos-drop-pod-v1`，仅当 Phobos 开启且至少一个类型写出了值时加入。

## 残差

- 未实现 Phobos 的 `LaserTrail` 列表及其 `DroppodOnly` 清除：VERA20K 没有 LaserTrail 运行时，`LaserTrail.Type=` 仍只是 ART 原始文本，空降仓仍绘制原本的尾迹动画。
- `DropPod.AirImage` 只对步兵类型生效。Phobos 文档也写明了同样的限制。
- 空降仓的 `AtmosphereEntry`、`Puff`、`GroundAnim`、`Trailer` 名称通过既有动画路径生成；不存在的动画会被跳过。Phobos 的 `AnimTypeClass::Find` 对未知名称同样返回 null。