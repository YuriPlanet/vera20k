---
layout: default
title: "超时空传送与移动"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 超时空传送与移动

Phobos 把超时空的动画节奏、传送前后的硬直从 `[General]` 扩展到每个单位，
允许建筑选择播放哪些闪光位置，并把动画名从单个改成列表。

```ini
[General]
ChronoSparkleDisplayDelay=24          ; 闪光间隔帧
ChronoSparkleBuildingDisplayPositions=occupantslots
ChronoSpherePreDelay=60               ; 传送前硬直
ChronoSphereDelay=0                   ; 传送后额外硬直

[VehicleTypes]
0=HTNK
[HTNK]
ChronoSpherePreDelay=12
ChronoSphereDelay=3
WarpOut=WOUT1,WOUT2                   ; 随机选一个
WarpIn=WIN1
Chronoshift.WarpOut=COUT
Chronoshift.WarpIn=CIN
WarpAway=AWAY
ChronoTrigger=no
ChronoDistanceFactor=10
ChronoMinimumDelay=4
ChronoRangeMinimum=2
```

## 行为

`ChronoSparkleDisplayDelay` 替换单位、步兵、飞机和建筑在传送前后的 24 帧
闪光周期。VERA 会把非正值钳到 1 帧，于是每帧都闪光而不会除零。

`ChronoSparkleBuildingDisplayPositions` 是逗号列表：`building` 建筑本体、
`occupants` 当前驻军、`occupantslots` 全部驻军槽位、`all` 以上全部。
默认 `occupantslots` 按 `MaxNumberOccupants` 逐个槽位闪光；`occupants`
使用当前驻军数量；`building` 额外在建筑中心闪光。未知词会让整次读取失败并
保留旧值。没有驻军的建筑仍在中心闪光。Phobos 关闭时保持原版：有驻军槽位
就闪每个槽位，否则闪建筑本体。

`MuzzleFlashX` 现在读取到 64 号索引，支持高于 10 的驻军槽位；
`MaxNumberOccupants` 超过 64 时只保留前 64 个槽位。

`ChronoSpherePreDelay` 替换原版 state 0 的 60 帧计时（`0x7197E4`）。
`ChronoSphereDelay` 是状态机结束后的额外硬直（`0x719BD9`），每帧在对象
AI 之前减一。单位键覆盖全局值；Phobos 关闭时使用原版 60 和 0。只有通过
超时空增援进入的对象不计这段硬直，且新值取 `max(已有剩余, 设置值)`，不缩短
尚未走完的延迟。

传送动画键都是列表。`WarpOut` 用于普通 Teleport 出发，`WarpIn` 用于到达，
`Chronoshift.WarpOut`/`.WarpIn` 在超时空超武传送时优先，`WarpAway` 覆盖
Ares 弹头上的抹除动画。非空列表从中选一项；只有一项时上下界相等，不消耗随机数。空列表回退到
全局动画且不抽随机，不在 `[Animations]` 中的动画名会在随机抽取前被丢弃，与 Phobos `AnimTypeClass::Find` 一致。Phobos 开启时，到达没有类型列表则使用
`[General] WarpIn=`；关闭时仍是原版的 `WarpOut=`。

`ChronoTrigger`、`ChronoDistanceFactor`、`ChronoMinimumDelay`、
`ChronoRangeMinimum`、`ChronoDelay` 是这些 `[General]` 键的单位级覆盖，
只对 Teleport 移动生效，且只在 Phobos 开启时读取。

## 原生位置

- `TeleportLocomotionClass::Process @ 0x007192F0`：state 0 计时
  （`0x7197E4`，ECX `0x3C`）、state 3 的 `ChronoDelay` 写入
  （`0x719973`）、state 5 的到达动画（`0x719B1E`）、state 7 的 warp
  latch（`0x719BD9`）。
- `0x7193F6`/`0x719742` 是普通 `WarpOut`/`WarpIn` 动画点；
  `0x719827`/`0x719B1E` 是 Chronoshift 变体；`0x71A8BD` 是 WarpAway。
- 建筑闪光 `0x4403D4..0x44055D`（槽位循环、`MuzzleFlash` 查询和中心
  坐标）；单位/步兵/飞机闪光周期 `0x736234`、`0x51BAFB`、`0x414C0B`。
- Phobos `src/Ext/Building/Hooks.cpp` 实现位置枚举；
  `src/Ext/TechnoType/Hooks.Teleport.cpp` 实现延迟钩子。

## VERA20K 中的归属

- `src/rules/ruleset/general.rs` — 四个 `[General]` 键和枚举解析。
- `src/rules/object_type.rs`、`src/rules/object_type/reader.rs` — 类型覆盖
  和动画列表。
- `src/rules/object_type/queries.rs` — `chrono_*` 与 `warp_*_anims` 查询，
  全部由 `rules.phobos()` 门控。
- `src/rules/art_data.rs` — `MuzzleFlash0..63`。
- `src/sim/temporal.rs` — `sparkle_period`、单位/建筑闪光、WarpAway。
- `src/sim/movement/teleport_movement.rs` — `ChronoDelay`、
  `teleport_warp_anim`。
- `src/sim/movement/teleport_chrono.rs` — 前后硬直与类型 `ChronoDelay`。
- `src/sim/game_entity.rs` — `seldom.warp_in_extra_delay` 槽位，其 owner
  类型 `WarpInExtraDelay` 定义在 `src/sim/movement/teleport_state.rs`。
- `src/rules/ruleset/config_hash.rs` — `phobos-chrono-teleport-v1` 覆盖以上
  全部输入。
- `src/sim/snapshot/migration.rs`、`src/sim/snapshot/early_columns.rs` —
  `PHOBOS_CHRONO_TELEPORT`（`0xCC1705D7`）迁移为所有更早的存档补零硬直
  计数，也就是那些对局重载后应处的状态。

回归测试：`phobos_type_chrono_keys_override_general`、
`phobos_warp_animation_lists_and_chrono_sparkle_positions`、
`phobos_type_warp_anim_lists_drive_both_ends_of_a_relocation`、
`phobos_extra_warp_in_delay_freezes_then_releases`、
`nonpositive_chrono_sparkle_delay_is_one_frame`、
`muzzle_flash_positions_read_past_the_stock_ten_slots`，以及冻结玩家存档
`phobos-chrono-teleport.sav`。

## 兼容说明

- state 5 在到达动画之后还会构造一次独立的 `WarpOut`（`0x719B7C`），VERA
  仍只画一次出发或到达动画。
- 高于 63 的 `MuzzleFlashX` 会被忽略。原版和 Phobos 文档中的类型都没有
  这么大的 `MaxNumberOccupants`。
- 建筑中心闪光统一使用 foundation 中心；Phobos 的 `GetCenterCoords` 虚函数
  没有整体移植。
- `ChronoSphereDelay` 期间对象通过 `ai_frozen` 冻结 AI、通过 `is_warping_out`
  阻止伤害吸收/免疫，并在共享的射击错误世界门中无法被瞄准或开火；这些路径
  之外的读取者仍只看到原版 `is_warped_out` 状态。
