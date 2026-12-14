---
layout: default
title: "建筑连发、路径点与克隆电力"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 建筑连发、路径点与克隆电力

VERA20K 实现三项 Phobos 建筑控制：连发中后续炮弹可跳过充能动画、建筑可进入规划模式、克隆缸低电力时仍可克隆。所有构建都包含代码；`BuildingWaypoints`、`Cloning.Powered` 与 `IsAnimDelayedBurst` 都是 Phobos 输入，任意一个单独出现即可开启 Phobos，而 `[General] Phobos=no` 会让三者全部保持关闭。

## 连发后续射击不充能

`IsAnimDelayedFire=` 会让建筑在播放 `SpecialAnim` 后才发射。`IsAnimDelayedBurst=` 决定这一充能是否在连发的每一发都播放，而不仅是第一发。

```ini
[BuildingType]                  ; artmd.ini
IsAnimDelayedFire=yes
DelayedFireDelay=15
IsAnimDelayedBurst=true         ; 布尔值，默认 true
```

`true` 是原版行为：连发每一发都充能。设为 `false` 时，第一发（`CurrentBurstIndex == 0`）仍然充能；之后每发在连发索引推进后立即发射。没有 `IsAnimDelayedFire=yes` 时本键不产生作用。光棱塔的递光延迟是另一段硬编码，不经过这个分支，因此不受影响。Phobos 在构建开关时扫描固定 ART 文件，所以本键单独出现也会开启 Phobos；`[General] Phobos=no` 时 ART 注册表仍保留解析值，但实际行为保持原版逐发充能。

Phobos 在 `BuildingClass::Mission_Attack_AnimDelayedFire`（`0x0044B630`）挂钩：当 `CurrentBurstIndex != 0` 且开关为 false 时跳至 `FireAt`（`0x0044B6C4`），不进入原版等待。VERA 从建筑的 `weapon_burst` 读取原版连发索引，在 `sim/world/techno_ai/building_missions.rs` 中直接排入 `CallFollowUp::BuildingFireAt`；第一发和默认 `true` 仍走原有 `arm_delayed_fire`。

## 建筑路径点

```ini
[General]                       ; rulesmd.ini
BuildingWaypoints=false         ; 布尔值，默认 false
```

原版建筑类型的 `CanUseWaypoint` 返回 false。开启后，建筑可在规划模式中被选中并保留普通攻击节点。只有攻击命令会被派发，这对应 Phobos 的 Display 点击钩子 `0x4AE95E`：规划中的移动、区域警戒或其他非攻击命令会被拒绝，而不是排给无法执行它的建筑。`0x4AE95E` 在规划激活时对非攻击动作跳过点击处理器剩余部分。

VERA 在 `planning_selection_refusal` 中同时检查 Phobos 开关与 `rules.general.building_waypoints`，把同一个值传给 `ObjectType::can_use_waypoint`，并在 `planning_append` 中拒绝给结构记录的非 `MegaMissionOrder::Attack` 命令。该键通过 `phobos_read` 读取，单独出现即可开启 Phobos。

## 低电力克隆

```ini
[BuildingType]                  ; rulesmd.ini
Cloning=yes
Cloning.Powered=true            ; 布尔值，默认 true
```

Ares 2.0 要求 `Cloning=yes` 的克隆源检查 `IsPowerOnline`；原版游戏在电力不足时仍会克隆。`Cloning.Powered=false` 恢复原版行为，只去掉电力/运行状态门槛：克隆源仍须存活、血量大于 0、不在 Limbo、且没有被超时空抹除。`true` 保留 Ares 的门槛。没有 Ares 时原版克隆循环从不检查电力，所以该键在这种游戏中没有可见效果。

Phobos 在 `BuildingTypeExt` 上读取该键，并在 `BuildingExt::KickOutClone` 中使用。VERA 在 `ObjectCategory::Building` 上通过 `phobos_read` 读取 `Cloning.Powered`，并在 `kick_out_ares_clones` 中应用：关闭时只保留存活/正血量/Limbo/超时空检查；开启时还要求 `building_operational_state` 为 true。

## VERA20K 中的归属

- `rules/art_data.rs` 持有 `is_anim_delayed_burst`，默认 `true`。
- `rules/object_type.rs` 持有 `cloning_powered`，默认 `true`；读取器只在建筑类型上读取该键。
- `rules/ruleset/general.rs` 持有 `building_waypoints`，默认 `false`。
- `rules/ruleset/config_hash.rs` 把每个非默认选择写入多人规则摘要；原版数据不添加标记。
