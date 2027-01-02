# 主动攻击无威胁建筑

`[General] AutoTarget.NoThreatBuildings=`（默认 `no`）和 `[General] AutoTargetAI.NoThreatBuildings=`（默认 `yes`）分别决定玩家和 AI 的扫描单位是否可以主动攻击无武装或不构成威胁的敌方建筑。`[Weapon] AttackNoThreatBuildings=` 可覆盖全局值：`yes` 允许，`no` 拒绝，未设置时回退到扫描单位对应的人类/AI 全局键。

```ini
[General]
AutoTarget.NoThreatBuildings=yes
AutoTargetAI.NoThreatBuildings=yes

[SomeWeapon]
AttackNoThreatBuildings=yes
```

读取位置为 Phobos `Ext/Rules/Body.cpp:517-518`（`Ext/Rules/Body.h:931-932`）与 `Ext/WeaponType/Body.cpp:206`（`Nullable<bool>`）。在 `0x6F85CF`（`Ext/Techno/Hooks.cpp:1848-1858`）处，被允许的建筑会跳过 `0x6F85AB..0x6F8601` 的整个人类攻击者建筑拒绝分支，直接到达 `0x006F8604` 的接受尾部，即使该建筑当前没有武器。关闭 Phobos 开关时保持原版拒绝逻辑。

## VERA20K 中的归属

- `rules::phobos_globals::PhobosGlobals::{auto_target_no_threat_buildings, auto_target_ai_no_threat_buildings}`，从 `[General]` 读取。
- `rules::weapon_type::WeaponType::phobos_attack_no_threat_buildings` 按人类/AI 全局值解析武器覆盖；Phobos 关闭时恒为 `false`。
- `sim::combat::greatest_threat::admit_candidate` 使用已选武器（无武器时使用全局对）解析该门，`admit_target_policy_and_layer_gates` 在允许时跳过 G24 的人类建筑拒绝分支。
- 仅当 Phobos 生效且某个值偏离默认值时，通过 `phobos-no-threat-buildings-v1` 部分进入规则摘要。
