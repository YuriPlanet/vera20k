---
layout: default
title: "可选的 Phobos 部队回收站扩展"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 可选的 Phobos 部队回收站扩展

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

这些 BuildingType 键扩展 `Grinding=yes` 的部队回收站：放宽或收紧准入、替换音效，并让回收站按累计退款向自身开火。它们写在 `rules.ini`：

```ini
[GRINDER]                            ; rules.ini，BuildingType
Grinding.AllowAllies=false           ; 布尔值
Grinding.AllowOwner=true             ; 布尔值
Grinding.AllowTypes=CIV,E1           ; 类型列表
Grinding.DisallowTypes=TANK          ; 类型列表
Grinding.PlayDieSound=true           ; 布尔值
Grinding.Sound=GrinderSound          ; 音效名
Grinding.Weapon=GrinderWeapon        ; 武器名
Grinding.Weapon.RequiredCredits=0    ; 整数
```

## 准入

`Grinding.AllowOwner` 控制同阵营单位能否进入，默认 true。`Grinding.AllowAllies` 控制友军能否进入，默认 false；在 `CanGrindTechno` 的准入判定本身中，敌军不经过这两个归属开关，但单位点击回收站仍保留原版的敌对关系门槛。`Grinding.AllowTypes` 一旦列出类型，所有未列出的单位都不能进入；`Grinding.DisallowTypes` 则拒绝列出的类型。两个列表都按单位类型名匹配，不区分大小写，覆盖步兵和载具。

判定顺序与 Phobos 的 `BuildingExt::CanGrindTechno`（`Ext/Building/Body.cpp:228..262`）一致：先要求目标是 Infantry 或 Unit、建筑带 `Grinding=yes`，再检查 `InfantryAbsorb`/`UnitAbsorb` 的类别门槛，然后检查归属、友军开关和两张类型名单。自动寻找回收站、单位点击回收站以及工程师的目标动作都使用同一个判定；被拒绝的目标不会再让单位把回收站当作可进入的 destination。

## 音效

`Grinding.PlayDieSound=false` 跳过被回收单位原本的两段死亡音效，即 `VoiceDie` 和 `DieSound`，不只是静音其中一段。`Grinding.Sound` 设置后，在受害者坐标播放这个音效，并替代原版建筑回收时的 `[AudioVisual] EnterGrinderSound`；未设置，或名称不在音效表中时，继续使用之前绑定的音效或原版音效。

## 武器

`Grinding.Weapon` 指定一个武器，回收站按 Phobos 的 `DoGrindingExtras`（`Ext/Building/Body.cpp:264..290`）在每次回收后退款累计到阈值时向自身位置开火。`Grinding.Weapon.RequiredCredits` 是开火所需累计退款，默认 0；退款会一直累计，开火后清零。开火间隔取该武器的 `ROF`，从第 0 帧开始计时；首次开火需要同时通过 ROF 间隔和资金门槛。武器没有 `Warhead` 时不产生伤害。

这些行为沿用 Phobos 的钩子位置：`0x5198B3`、`0x73A1C3` 附近处理回收后的额外行为，`0x519790` 和 `0x739FBC` 附近处理音效替换。原版 `EnterGrinderSound` 在自定义音效播放后不再播放。

## Build #36 已移除的退款显示

Phobos Build #36 移除了 `Grinding.DisplayRefund`、`Grinding.DisplayRefund.Houses` 和 `Grinding.DisplayRefund.Offset`。VERA20K 不读取这三个键，也不显示回收资金的浮动文本；本页列出的八个键是当前生效的全部 `Grinding.*` 设置。

## VERA20K 的实现位置

- `rules/object_type.rs`、`rules/object_type/reader.rs` —— 八个键的按类型字段和 `phobos_read` 读取。
- `rules/phobos_switch.rs` —— 这些键加入 Phobos 键清单，单独写入即可开启 Phobos。
- `rules/ruleset/config_hash.rs` —— 非默认值进入 `phobos-grinding-extras-v1` 摘要。
- `sim/building_entry.rs` —— `can_grind_techno`、退款累计、`grinding_extras` 和武器自伤。
- `sim/world/world_orders.rs`、`sim/mission/eaten.rs` —— 点击准入与拒绝后的 destination 清理。

## 兼容说明

- 回收站的开火状态（上次开火帧和累计退款）随建筑存档保存；读入没有这些状态的旧存档时，两者从 0 开始。
- 武器判定所用的退款是回收站所有者余额的实际增量，包含 Ares 劫持者退款；不足 `RequiredCredits` 时不会开火，累计值不会丢失。
