---
layout: default
title: "Phobos 弹头碎片动画与数量限制"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos 弹头碎片动画与数量限制

每个 VERA20K 构建都包含此 Phobos 功能。弹头或 `[General] Debris.Conventional=` 上出现 Phobos 键，或设置 `[General] Phobos=yes`，都会打开本局的 Phobos 开关。开关关闭时，爆炸碎片代码块保持 gamemd 原版行为，新键不会生效。

```ini
[General]                          ; rulesmd.ini
Debris.Conventional=false          ; boolean, default no

[SOMEWARHEAD]                      ; a [Warheads] entry
DebrisAnims=                       ; AnimType 列表；缺失/空值/<default> 保留 [General] MetallicDebris
Debris.Conventional=               ; 可空布尔，默认取 [General]
DebrisTypes.Limit=                 ; 可空布尔；min(DebrisTypes, DebrisMaximums)>1 时默认 yes
DebrisMinimums=                    ; 整数列表，与 DebrisTypes / DebrisMaximums 对应
```

`DebrisAnims` 是 Phobos 的可空类型列表：缺失、空值或字面量 `<default>` 会回落到 `[General] MetallicDebris=`；其他值会替换该弹头的动画碎片列表。名字不在 `[Animations]` 中的条目会被丢弃；解析后为空的列表不生成任何碎片，也不抽取碎片选择的 RNG。解析出的动画通过 Phobos 的 `SetAnimOwnerHouseKind` 获得所属方：`CreateUnit.Owner` 和 `MakeInfantryOwner` 按其选择器取所属方，取不到时回落到开火方；当动画类型可重映射且该所属方未被击败时，应用对应的色盘重映射。

`Debris.Conventional` 在弹头或 `[General]` 上生效为 yes 时，如果子弹所在格子的 `LandType=Water`，会跳过整个碎片代码块，包括 `MinDebris..=MaxDebris` 的数量抽取。弹头键覆盖全局值。`MaxDebris <= 0` 仍会像 gamemd 一样先跳过整个代码块。

打开 Phobos 后，碎片块按 Phobos 的 `DebrisTypes` 规则分派：

- 条目数为 `count = min(DebrisTypes.Count, DebrisMaximums.Count)`。因此 `DebrisTypes` 非空但没有 `DebrisMaximums` 时会走动画分支，而原版只判断 `DebrisTypes.Count`。
- `count > 0` 时，每个条目在最小值和最大值之间抽取数量并生成对应数量的 VoxelAnim 碎片。最大值至少按 1 处理；最小值至少按 0 处理，取自 `DebrisMinimums`。`DebrisMinimums` 较短时越界索引重复最后一项，空列表按 0 处理。每次抽取结果会被剩余预算截断。`DebrisTypes.Limit=yes`（`count > 1` 时默认，否则默认 no）在一轮条目后停止，剩余预算不再使用，也不会回落到动画分支；为 no 时回到第 0 项继续，直到预算耗尽。
- `count <= 0` 时执行动画分支：每个预算点从 `DebrisAnims`（或 `MetallicDebris` 回落列表）中抽取 `RandomRanged(0, 列表长度 - 1)`，在子弹坐标处生成动画并应用上述所属方设置。

Phobos 的数量池抽取为场景 RNG 上的 `RandomRanged(MinDebris, MaxDebris)`（上限包含在内）；原版抽取 `MinDebris..=(MaxDebris - 1)`。

## 原生位置

- gamemd `BulletClass::DetonateAtCoord`（`0x004690B0`）：碎片代码块在 `0x00469D0C..0x00469EBA`；`0x00469D12` 判断 `MaxDebris <= 0` 并跳到 `0x00469EBA`，位于 Phobos hook 之前。原版预算会把上限减一为 `MaxDebris - 1`。
- Phobos `Hooks.DetonateLogics.cpp:218-296`（`DEFINE_HOOK(0x469D1A, BulletClass_Logics_Debris, 0x6)`，`SkipGameCode=0x469EBA`）负责水面跳过、数量池抽取、带限制/最小值的 Voxel 循环，以及 `DebrisAnims`/`MetallicDebris` 动画分支。
- Phobos `src/Ext/WarheadType/Body.cpp:327-330` 读取 `DebrisAnims`、`Debris.Conventional`、`DebrisTypes.Limit` 和 `DebrisMinimums`；`src/Ext/Rules/Body.cpp:501` 读取 `[General] Debris.Conventional`。
- Phobos `src/Ext/Anim/Body.cpp:108-146`（`SetAnimOwnerHouseKind`）选择动画所属方及重映射；`src/Utilities/Template.h:351-375` 实现可空列表的 `<default>`/空值解析。

## VERA20K 的归属

- `rules/warhead_type.rs`：按弹头的可空键及 `DebrisMinimums` 读取，受 Phobos 开关约束。
- `rules/ruleset/general.rs`：`[General] Debris.Conventional`。
- `rules/ruleset/country_side.rs`：`RuleSet::debris_conventional_for`。
- `rules/ruleset/config_hash.rs`：这些新设置的 Phobos 专用摘要块；原版和关闭 Phobos 的局保持旧摘要。
- `sim/combat/world_receiver.rs`：`emit_warhead_debris` 负责水面判断、数量抽取、分派和所属方传递。
- `sim/voxel_anim.rs`：`debris_budget_phobos`、`throw_typed_debris_phobos`、`typed_debris_count` 和 `ShpDebrisSource::WarheadDebrisAnims`。
- `sim/combat/destruction_effects.rs`：
  `DeathAnimFollowUp::SetAnimOwnerHouseKind` 在动画进入世界后应用 Phobos 的所属方/重映射调用。
- `sim/combat/phobos_warhead_debris_tests.rs`：通过生产爆炸路径覆盖动画分支、水面判断、类型限制/最小值和原版兼容性。