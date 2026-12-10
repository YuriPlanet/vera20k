---
layout: default
title: "可选的 Phobos 目标扫描与警戒范围"
lang: zh-CN
---

# Phobos 目标扫描与警戒范围

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

两个可选的 `[TechnoType]` 键会改变单位搜索目标的距离。单位处于区域警戒任务（Area Guard）时，`AreaGuardRange=` 覆盖其显式设置的 `GuardRange=`；`MaxGuardRange=` 则在原版将范围加倍之后为其封顶。两者都存在于每个构建中：游戏规则、模式或地图含有其中任一键时，就会为该游戏开启 Phobos（[Phobos 开关](phobos.md#the-phobos-switch)）。

```ini
[TechnoType]
MaxGuardRange=16  ; 浮点数，单位为格，默认 16
AreaGuardRange=   ; 浮点数，单位为格；未设置时沿用 GuardRange
```

`GuardRange=` 仍是原有的键。它缺省或为 0 时，原版回退到槽位 0 和 1 中较大的射程。开启 Phobos 后，它的替代实现改为对非盖特林且 `TurretCount>0` 的类型取 `GetWeaponRange(CurrentWeaponNumber)`，即当前开火的炮塔；没有 Phobos 的游戏保持原版形态。因此 `AreaGuardRange=0` 不会保留非零的 `GuardRange`：它是显式的零值，同样走武器射程回退。覆盖只在物体当前任务为区域警戒时生效，所以同一类型在普通警戒、巡逻、移动或狩猎时仍使用原版值。Phobos 未开启时两个键都不生效：开关决定之后它们会被清除，`GetGuardRange` 保留原版形态与 0x1000 lepton 上限。

原版会先加倍生效的区域警戒范围，再应用上限。因此 8 格的 `AreaGuardRange` 已经达到默认的 `MaxGuardRange=16`；`GuardRange=9` 会变成 18 格，然后被限制为 16。`MaxGuardRange` 也作用于威胁扫描使用的模式 1 范围，以及巡逻：巡逻的 7 格下限（1792 leptons）先应用，随后再封顶。回答 `ThreatType=Range` 查询的未加倍模式 0 结果会原样返回，所以该上限并不是这个查询上的通用上限。两个键都和 Phobos 一样按有符号 lepton 值读取。负值会保持为负：control 0 查询原样返回它，该掩码上的扫描不会走任何环；加倍的控制值则把它归零（control 2 上巡逻下限仍然优先）。负的 `MaxGuardRange` 同样会把加倍后的范围压到那个负值。

来源：Phobos 在 `0x00707E63` 处挂钩替换 `TechnoClass::GetGuardRange @ 0x00707E60`，并在 `0x00707F4B` 处恢复（`src/Ext/Techno/Hooks.cpp`）。它的 `GetGuardRange` 在读取控制参数之前读取 `AreaGuardRange`，对覆盖值和 `GuardRange`/武器回退值都执行加倍，再用 `MaxGuardRange` 限制加倍后的值。`AreaGuardRange` 是 `Nullable<Leptons>`，`MaxGuardRange` 是构造值 `Leptons(4096)`（16 格）的 `Valueable<Leptons>`，二者都在 `src/Ext/TechnoType/Body.h` 中声明，并在 `src/Ext/TechnoType/Body.cpp` 中读取。

## VERA20K 中的归属

- `rules/object_type.rs` — 每类型的 `area_guard_range`、`max_guard_range` lepton 值，以及 16 格的构造默认值。
- `rules/object_type/reader.rs` — 两个 Phobos 读取，包括 `AreaGuardRange` 的 `<default>` 清除。
- `rules/ini_value.rs` — `read_phobos_nullable_leptons`，即 `Nullable<Leptons>` 读取器及其 `ReadDouble`/F2I 转换。
- `rules/ruleset/config_hash.rs` — Phobos 配置哈希中的非默认类型值。
- `sim/combat/threat_range.rs` — `guard_range_leptons`（覆盖与零值决策）、`guard_weapon_range`（按开关选择武器回退形态）、`stock_guard_weapon_range`/`turret_guard_weapon_range`（原版的槽位 0/1 较大值与 Phobos 的当前炮塔）和 `threat_range_leptons`（加倍、巡逻下限与封顶）。
- `sim/combat/greatest_threat.rs` — 用同一个生效警戒值决定是否需要读取实时武器射程；Phobos 的 `AreaThreats` 目标类型也向同一个所有者询问 `GetGuardRange(1)`。
- `sim/world/techno_ai/foot_patrol.rs` — 巡逻把自身任务传给同一个范围归属者。

## 残留差异

- Phobos 的 `MultiWeapon` 扩展增加了第二种武器回退形态：对于没有多炮塔的类型，`GetMultiWeaponRange` 取 `MultiWeapon.SelectCount` 个槽位中最大的射程，同一最大值还会在 `0x6F90DE` 处替换零半径巡走边界（`src/Ext/Techno/Hooks.MultiWeapon.cpp`）。VERA 尚未移植 `MultiWeapon`、`MultiWeapon.SelectCount` 和 `MultiWeapon.IsSecondary`，因此该分支保持休眠，这类类型仍取槽位 0 和 1 中较大的一个。触发条件：没有显式 `GuardRange=` 的 mod `MultiWeapon` 类型；原版数据不会设置任何 `MultiWeapon` 键。
- `AreaGuardRange=` 写成纯空白值时尚未验证：Phobos 的 `Nullable::Read` 对它有一个 `INIClass::IsBlank` 清除分支（`src/Utilities/TemplateDef.h`），而 VERA 把空白值当作缺省、保留下一层的值。要定论需要核对 native 的 `INIClass::ReadString`；原版数据和 Phobos 自己的文档都没有这种写法。
