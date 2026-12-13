---
layout: default
title: "自定义水域尾迹"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 自定义水域尾迹

所有构建都包含此 Phobos 功能，并通过 Phobos 开关启用：它决定单位在水面移动时留下的动画，并允许单位类型为移动尾迹、被寄生和沉没分别指定动画。

```ini
[General]                         ; rulesmd.ini
Wake.Grapple=                     ; AnimationType，默认取该类型的 Wake
Wake.Sinking=                     ; AnimationType，默认取该类型的 Wake

[AudioVisual]                     ; rulesmd.ini
WalkLocomotorMakesWake=false      ; 布尔，默认否
HoverLocomotorMakesWake=true      ; 布尔，默认是
DriveLocomotorMakesWake=true      ; 布尔，默认是
ShipLocomotorMakesWake=true       ; 布尔，默认是

[TechnoType]                      ; 移动尾迹取 [VehicleTypes] 或
                                  ; [InfantryTypes] 的一项；寄生受害者可为任意 TechnoType
MakesWake=                        ; 布尔，默认取当前 Locomotor 对应的全局开关
Wake=                             ; AnimationType，默认取 [General] Wake
Wake.Grapple=                     ; AnimationType，默认取 [General]
                                  ; Wake.Grapple，再取该类型的 Wake
Wake.Sinking=                     ; AnimationType，默认取 [General]
                                  ; Wake.Sinking，再取该类型的 Wake
```

`MakesWake` 是 Phobos 的 `Nullable<bool>`：缺失、空值或无效值按单位当前使用的 Locomotor 取 `[AudioVisual]` 开关；`yes` 让四种受支持的 Locomotor 都产生尾迹；`no` 即使全局开关打开也会压掉尾迹。三个动画键都是 `Nullable` 动画名：`<default>`、`none` 和 `<none>` 清空本层并落到下一层；空值保留上一层。

移动尾迹只为 Unit 与 Infantry 生成。Aircraft 不产生移动尾迹，但作为寄生受害者时会读取其 `Wake.Grapple`。`Wake.Sinking` 只作用于 Unit 船体；Aircraft 沉没仍使用 `[General] Wake`。

回退链如下：

- 移动：`[TechnoType] Wake` → `[General] Wake`；
- 寄生：`[TechnoType] Wake.Grapple` → `[General] Wake.Grapple` → `[TechnoType] Wake` → `[General] Wake`；
- 沉没：`[TechnoType] Wake.Sinking` → `[General] Wake.Sinking` → `[TechnoType] Wake` → `[General] Wake`。

读取其中任一键都算 Phobos 输入，会为本局打开 Phobos。`[General] Phobos=no` 会让这些功能全部保持关闭，即使各段仍写着这些键；启动设置是更外层的答案。存档、回放和联机中的每一名玩家都会随规则携带同一份解析结果。

## 原版行为

Phobos 关闭时，`Drive`、`Hover` 和 `Ship` 仍产生 `[General] Wake`；`Walk` 不产生。`Underwater=yes` 的 `Ship` 不产生；桥上的单位、当前未移动的单位以及进入管道的 `Hover` 也不产生。寄生和沉没仍使用 `[General] Wake`，新增的全局 `Wake.Grapple`、`Wake.Sinking` 不生效。

Phobos 开启时，四个 `[AudioVisual]` 开关按上面的默认值读取，因此原版数据仍保持 Drive/Hover/Ship 的尾迹，也不会新增 Walk 尾迹。按类型的键只覆盖当前 Locomotor 原本的行为。

在《尤里的复仇》1.001 中，巨型乌贼也能缠住水面上没有设置 `Naval=yes` 的目标。缠绕动画使用原版的 `SQDG` 素材和乌贼所属玩家的颜色。乌贼发动攻击离开地图时，`SQDG_N` 等按方向选取的开火动画随即结束。`Wake.Grapple` 调整目标周围的水波。

## 原生位置

- Drive：`0x4B079D` 读取 `MakesWake`，`0x4B0828` 是不产生尾迹的分支，`0x4B0814` 读取尾迹动画。
- Hover：`0x514A32`，不产生尾迹 `0x514AC8`，动画 `0x514AB4`。
- Ship：`0x69FE4A`，不产生尾迹 `0x69FEF0`，动画 `0x69FEDC`。
- Walk：`WalkLocomotionClass_Process_Wake` 位于 `0x75AC93`；它检查 `Is_Really_Moving_Now`（`0x0075CB20`）、`CurrentFrame % 10 == 0`、桥上标志和 Water 地形，然后构造尾迹。
- 寄生：受害者在 `0x629E9B` 存入指针，动画在 `0x629FA3` 选择，hook 在 `0x629FA9` 返回。
- 沉没：`0x7365AD`（Unit AI）与 `0x737F05`（ReceiveDamage），分别在 `0x7365B3`、`0x737F0B` 返回。

来源：`src/Ext/Techno/Hooks.Misc.cpp`、`src/Ext/TechnoType/Body.cpp` 与 `src/Ext/Rules/Body.cpp`（作者 Noble Fish）。

## VERA20K 的归属

- `rules/ruleset/general.rs`：`[General] Wake.Grapple`、`Wake.Sinking` 与四个 `[AudioVisual]` 开关，经 `phobos_switch::phobos_read` 读取。
- `rules/object_type.rs` 与 `rules/object_type/reader.rs`：TechnoType 的 `MakesWake`、`Wake`、`Wake.Grapple`、`Wake.Sinking`，作为可空覆盖。
- `rules/object_type/queries.rs`：`makes_wake` 按当前 Locomotor 给出答案；`wake_name`、`grapple_wake_name`、`sinking_wake_name` 走回退链。
- `sim/world/mod.rs`：`wake_anchor_for` 保留原生的帧节奏与水格判断，然后返回该类型的动画名；Walk 用 `is_really_moving_now`，其余三种用 `is_moving_now`。
- `sim/world/sim_frame_upkeep.rs`：`spawn_wakes_for_frame` 为每个船体解析类型，并 intern 它自己的动画名。
- `sim/combat/parasite_grapple.rs`：`grapple_wakes` 使用受害者的 `Wake.Grapple` 链。
- `sim/world/sinking.rs`：`tick_ship_sinking` 使用沉没船体的 `Wake.Sinking` 链。
- `rules/effect_asset_catalog.rs`：即使没有其他生产者引用，也会把全局和按类型的尾迹名绑定到 ART。
- `rules/ruleset/config_hash.rs`：Phobos 开启时，全局开关与类型写出的值进入多人规则摘要。

## 残留差异

- 只有 Drive、Hover、Ship 和 Walk 有 Phobos 尾迹 hook。使用 Mech、Fly、Jumpjet、Rocket、Teleport 或 Tunnel 的类型即使写 `MakesWake=yes` 也不会产生移动尾迹；`makes_wake` 对这些类型返回 false。
- Walk 的节奏是二进制帧的 `% 10 == 0`，对应原生 Walk hook 读取的帧判断；Drive 与 Hover 为 `% 10`，Ship 为 `% 8`。
- 其他原本使用 `[General] Wake` 的路径（落水碎片、流星撞击等）继续使用该动画。`Wake.Grapple` 与 `Wake.Sinking` 只影响 Phobos hook 的寄生受害者和船只沉没路径。
- `Wake.Sinking` 只作用于 Unit 船体。Aircraft 的沉没仍使用 `[General] Wake`：本功能的原生 hook 是 UnitClass 的 `0x7365AD` 与 `0x737F05`，而 `0x414DB6` 的 Aircraft 沉没后缀不在其中。
- `Hover` 单位进入管道后不再产生尾迹；管道的其余转向逻辑已经会压掉该动画。
