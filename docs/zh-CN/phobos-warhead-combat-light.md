---
layout: default
title: "弹头闪光规则与战斗光照"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 弹头闪光规则与战斗光照

这些 Phobos 键控制弹头生成的战斗光照：最低游戏细节等级、带颜色禁用标记的闪光是否受该等级限制、随机生成概率，以及黑色闪光。所有构建都会读取这些键，并通过 Phobos 开关启用。

```ini
[AudioVisual]                 ; rulesmd.ini
CombatLightDetailLevel=0      ; integer, default 0
CombatLightDetailLevel.CheckColored=no ; boolean, default no

[YOURWARHEAD]                 ; a [Warheads] entry
CombatLightDetailLevel=       ; integer, defaults to [AudioVisual]
CombatLightDetailLevel.CheckColored= ; boolean, defaults to [AudioVisual]
CombatLightChance=1.0         ; float or percent, default 1.0
CLIsBlack=no                  ; boolean, default no
```

| 键 | 默认值 | 作用 |
| --- | --- | --- |
| `[AudioVisual] CombatLightDetailLevel` | `0` | 允许创建 `Bright=yes` 闪光的最低游戏细节等级 |
| `[AudioVisual] CombatLightDetailLevel.CheckColored` | `no` | 带有颜色禁用标记的闪光是否同样受该细节等级限制 |
| `[Warhead] CombatLightDetailLevel` | 继承 | 按弹头覆盖；`none` 或空值继承全局 |
| `[Warhead] CombatLightDetailLevel.CheckColored` | 继承 | 按弹头覆盖；`none` 或空值继承全局 |
| `[Warhead] CombatLightChance` | `1.0` | 创建闪光的概率比例；`50%` 与 `0.5` 等价 |
| `[Warhead] CLIsBlack` | `no` | 将闪光的颜色标记替换为 `SpotlightFlags::NoColor`（铁幕的黑色闪光） |

## Phobos 钩子与 VERA20K 归属

Phobos `DoFlash_CombatLightOptions` 钩住 `Flash`（`0x48A620`）内的 `0x48A62E`，继续于 `0x48A668`，跳过闪光于 `0x48A6FA`（`src/Misc/Hooks.LightEffects.cpp`）。该钩子替换原版的 FPS／细节判断：

- 每次闪光都会查询 FPS 门槛：Ares 开启时，Ares `DetailsCurrentlyEnabled` 在 `current >= 60 / clamp(GameSpeed, 1, 6)` 时放行，否则询问原生最低值；Ares 关闭时，`!Detail::ReduceEffects()` 只询问原生最低值。Ares 分支满足游戏速度门槛时会短路，不再查询原生最低值。Phobos 关闭时原版门槛不变（`detail_level == 0` 短路且不查询最低值）。
- 当 `detailThreshold <= detailLevel && fpsOK`，或 `!CheckColored && (originalFlags & 0xF) != 0` 时通过细节准入；之后仍要求 `Bright=yes` 或强制创建。
- `CLIsBlack=yes` 在细节准入后把最终颜色标记设为 `1`（`SpotlightFlags::NoColor`）；上面的颜色旁路仍读取原始标记。
- `CombatLightChance` 在 FPS／细节查询之前抽取：Phobos 开启且弹头非空时，每次闪光消耗一次 `Randomizer::Global`（`main_rng::random_double`），当 `CombatLightChance < roll` 时跳过。默认 `1.0` 也会消耗这次抽取；弹头为空或 Phobos 关闭时不抽取。

VERA20K 归属：

- `rules/phobos_globals.rs`（`PhobosVisuals`）：两个 `[AudioVisual]` 键。
- `rules/warhead_type.rs`：四个弹头键，经 `phobos_read` 读取。
- `sim/combat/state.rs`：`CombatLightRequest::phobos_flash_chance_passes`；抽取本身在每个发出闪光的模拟路径中执行，使它留在确定性的 Main RNG 流中，而不是在表现层抽取。
- `sim/combat/world_receiver.rs`、`sim/world/trigger_explosion.rs`、`sim/superweapon/`、`sim/world/disk_laser.rs`、`sim/world/ion_blast.rs`、`sim/world/voxel_anim_effects.rs`、`sim/anim_class/bounce.rs`、`sim/crates/effects.rs`、`sim/movement/per_cell.rs`、`sim/trigger_runtime/actions.rs`、`sim/hunter_seeker.rs`：每次发出冲击光照请求前的概率闸门。
- `app/presentation/combat_lights.rs`：Phobos 细节／颜色／黑色准入与物化。

概率抽取只影响表现结果，但按闪光在模拟调用顺序中的位置消耗模拟 Main RNG（包括猎杀者 `CallFollowUp::Light` 在已排队的伤害调用之后提交的位置），以匹配 Phobos 在 `Flash` 中的调用位置；表现层只读取请求结果。`CombatLightChance`、`CLIsBlack`、细节等级键以及两个 `[AudioVisual]` 全局默认值在 Phobos 开启且有效值偏离构造默认值时会进入多人规则摘要：全局偏离使用 `phobos-warhead-combat-light-globals-v1`，按弹头的偏离使用 `phobos-warhead-combat-light-v1`（`CombatLightChance` 按其 `f64` 位模式哈希）。未设置这些键的 Phobos 对局与原版对局保留原有摘要。