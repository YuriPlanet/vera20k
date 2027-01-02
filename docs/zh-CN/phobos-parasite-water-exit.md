---
layout: default
title: "寄生单位水中解除"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 寄生单位水中解除

每个 VERA20K 构建都带有这个 Phobos 功能。当游戏按 Phobos 规则运行时
（`RuleSet::phobos()`）它才生效：`[General] Phobos=yes` 会打开它，这两个键
本身也会打开它。它决定寄生单位在 victim 死于水面时能否在原地解除。

```ini
[General]
Parasite.AllowWaterExit=          ; 布尔值，不设置则保留原版 Naval= 规则

[SOMETECHNO]                      ; TechnoType
Parasite.AllowWaterExit=          ; 布尔值，默认继承 [General]
```

原版在 victim 所在格解除时会拒绝 `Water`、`Beach` 与 `Rock` 地块，除非该格
带有桥梁标志（`+0x140 & 0x100`）或桥梁覆盖物（`0x4A..0x63` 或
`0xCD..0xE6`）。`Naval=yes` 的持有者会跳过这个检查；`Naval=no` 的 Unit 持有
者还会更早一步被拒绝——如果该格上有一个 terrain object（`0x47C550`，
`AbstractType::Terrain`）。走到这一步的答案仍要求该格没有建筑
（`CellClass::GetBuilding 0x47C520`）；`no` 在此之前就已失败。

这两个键只替换 `Naval=` 给出的答案：类型自身的值优先，其次是 `[General]`，
最后才是类型的 `Naval=`。`yes` 跳过 terrain-object 检查以及地块与桥梁检查，
但保留建筑检查；`no` 在两条解除路径上都拒绝解除。`[General] Phobos=no` 与
玩家的 Phobos 设置会保留原版规则，没有这些键的游戏按原版运行。

## 原生位置

Phobos 的 `ParasiteClass_CanExistOnVictimCell_AllowWaterExit` 位于
`0x0062AB69`（`src/Ext/Techno/Hooks.cpp`，钩子长度 6）。它把持有者的
TechnoType 读入 `EAX`，然后选择：

- 类型自身的可空值，否则 `[General]` 的值；
- `yes` 跳到 `SkipChecks` `0x0062AC0F`；
- `no` 跳到 `ForceFail` `0x0062AB4B`（`xor al, al; ret`）；
- 未设置时，`Naval=no` 继续走 `0x0062AB77`，`Naval=yes` 跳到
  `0x0062AC0F`（`0x0062AB69` 的 `mov cl, byte ptr [eax+0xCCE]`）。

`SkipChecks` 跳过两段代码：`0x0062AB77..0x0062ABA4`，即非 Naval 的 Unit
持有者的 `0x47C550` terrain-object 检查；以及 `0x0062ABA5..0x0062AC04`，
即 Water/Beach/Rock 地块检查与桥梁标志、桥梁覆盖物检查。`0x0062AC0F` 随后
执行 `CellClass::GetBuilding 0x47C520`，只有该格没有建筑时才放行，所有答案
都一样。

两条解除路径都会调用这个函数：`ParasiteClass::ExitUnit` 在 `0x0062A6E4`
调用（被拒绝时进入 `0x0062A851` 的失败尾部）；victim 死亡时由
`PointerExpired 0x0062A2F3` 进入的 `ParasiteClass::GetReleaseCoords` 在
`0x0062AC53` 调用。

类型的值来自 `TechnoTypeExt::Parasite_AllowWaterExit`，全局值来自
`RulesExt::Parasite_AllowWaterExit`（均为 `Nullable<bool>`，分别在
`src/Ext/TechnoType/Body.cpp` 与 `src/Ext/Rules/Body.cpp` 读取）。

## VERA20K 的归属

- `rules/ruleset/general.rs` —— `[General]` 的可空值。
- `rules/object_type.rs`、`rules/object_type/reader.rs` —— 每类型的可空值。
- `rules/object_type/queries.rs` —— 取值顺序：类型值，否则全局值；Phobos
  关闭时返回 `None`。
- `sim/combat/parasite.rs` 的 `parasite_can_place_at_victim` —— 钩子的三种
  答案。`yes` 跳过 terrain-object 与地块/桥梁检查；最后的
  `first_building_on_layer` 检查对所有答案保留。
- `sim/combat/parasite.rs` 的 `parasite_release_coords` —— 相邻回退路径上的
  `no` 拒绝（见下面的残留）。
- `rules/ruleset/config_hash.rs` —— 游戏设置这两个键时，全局值与每类型值
  进入模拟配置哈希，未使用的游戏保持旧哈希。

## 兼容说明

- Phobos 的钩子只在 `CanExistOnVictimCell` 中。`GetReleaseCoords` 的相邻
  回退会在 `0x0062AD5A` 再次读取 `Naval=`，位置在该钩子之前；因此在
  Phobos 下，`Naval=yes` 的持有者设为 `no` 后仍可能在 victim 旁边解除。
  VERA 把文档所述的 `no` 同样应用到相邻回退，所以 `no` 在两条路径上都拒绝
  解除。
- `yes` 不会跳过建筑检查：victim 所在格有建筑时仍会拒绝原地解除，相邻回退
  随后按它自己的 `Naval=` 与地块规则处理。
- terrain-object 检查（`0x47C550`）与建筑检查（`0x47C520`）是两回事；被
  `yes` 跳过的只有前者。
