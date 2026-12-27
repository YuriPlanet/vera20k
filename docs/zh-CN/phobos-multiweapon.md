---
layout: default
title: "多武器系统与多武器攻击语音"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 多武器系统与多武器攻击语音

这些 TechnoType 键允许单位使用多于两件武器，并为选中的武器槽位指定攻击语音。
它们属于 Phobos 扩展：`[General] Phobos=` 未设置（自动模式）时，规则中出现这些键
会让 Phobos 自动开启；显式 `[General] Phobos=no` 或启动项关闭 Phobos 时保持原版
读取逻辑，不读取这些键。

```ini
[TechnoType]
MultiWeapon=yes                  ; 布尔值，默认 no
MultiWeapon.SelectCount=3        ; 整数，默认 2；仅在 MultiWeapon=yes 时读取
MultiWeapon.IsSecondary=1,2      ; 从 0 开始的武器序号列表，默认空；仅在 MultiWeapon=yes 且 WeaponCount > 0 时读取
VoiceWeaponNAttack=              ; 声音条目，N 从 1 开始
VoiceEliteWeaponNAttack=         ; 缺省时在创建槽位时继承 VoiceWeaponNAttack
VoiceIFVRepair=                  ; 声音条目，任意 TechnoType 的维修武器攻击语音
```

`MultiWeapon.SelectCount` 和 `MultiWeapon.IsSecondary` 依赖 `MultiWeapon=yes`。
`MultiWeapon=no` 时清空副武器索引列表，但保留 `MultiWeapon.SelectCount` 之前的值；
`MultiWeapon.IsSecondary` 仅在 `WeaponCount > 0` 时读取，非空列表会把其中的有效槽位
并入已有副武器索引，并按当前 `WeaponCount` 截断。编号语音键在类型走编号武器读取
（`TurretCount > 0` 或 `MultiWeapon=yes`）且 `WeaponCount > 0` 时读取。语音状态按
Phobos 每轮 `ParseVoiceWeaponAttacks` 保留：编号读取关闭时清空，按 `WeaponCount`
截断，后续规则层缺少该键时保留槽位上一层值，只有新建槽位才会把本轮普通语音继承进
精英语音；显式写 `none` 或 `<none>` 表示没有语音，并阻止这次继承，随后继续走主/副武器
覆盖与 `VoiceAttack` 列表回退。

## 多武器系统

`MultiWeapon=yes` 会让类型读取 `Weapon1..WeaponCount`（以及对应的 `EliteWeaponN`）
而不是 `Primary`/`Secondary`，不需要炮塔。Phobos 在 `0x7128B2` 的钩子同样会让
`TurretCount > 0` 的类型走编号武器路径，因此未设置 `Gunner=yes` 的带炮塔单位也能
使用额外槽位。

武器选择遵循 `SelectMultiWeapon`（`0x6F3428`）：候选数量为
`min(WeaponCount, MultiWeapon.SelectCount)`。候选少于 2 时直接返回槽位 0；等于 2
时回落到原版选择链；三个及以上时进入多武器选择：先检查副武器候选（有
`MultiWeapon.IsSecondary` 列表时按列表序号，否则从槽位 1 开始），对具有对空、反潜、
吸取、电击等优先条件的武器优先考虑，随后从槽位 0 开始按序号检查剩余武器并选择第一件
能开火的武器。不在 `SelectCount` 内的武器仍可通过显式武器序号路径（如 `ForceWeapon`、
`DeployFireWeapon`）调用；警戒范围（`GetMultiWeaponRange`）和威胁位覆盖当前可选的
活动槽位。

`MultiWeapon.IsSecondary` 是从 0 开始的武器序号列表。未设置时按 Phobos 源码
`IsSecondary(index)` 的默认规则 `index != 0`：槽位 0 是主武器，槽位 1 及以上是副武器；
Gattling 类型把非零奇数槽位视为副武器。Gattling 类型和
`TurretCount > 0 && Gunner=yes` 保持原版选择。

## 多武器攻击语音

在编号武器生效且 `WeaponCount > 0` 时，类型会为每个槽位读取 `VoiceWeaponNAttack`
和 `VoiceEliteWeaponNAttack`。钩子 `0x7090A0`（Phobos `GetVoiceAttack`）先处理
维修武器（`Damage < 0`）：任意 TechnoType 的 `VoiceIFVRepair=` 优先；若未设置或为
`none`/`<none>`，仅大小写精确的 `FV` 类型回退到全局 `[AudioVisual] VoiceIFVRepair=`。
随后依次尝试当前选中槽位的编号语音、由 `IsSecondary` 选择的主/副武器语音覆盖
（未设置的精英覆盖会回退到普通覆盖），最后才是随机 `VoiceAttack` 列表。精英级语音未
设置或名称无效时在创建槽位时继承普通语音；显式写 `none` 或 `<none>` 表示该槽位精英级
没有编号攻击语音，不会继承普通编号语音，之后仍走主/副武器覆盖与 `VoiceAttack` 列表
回退。语音状态按规则阶段保留：
`VoiceIFVRepair=` 缺省、空或无效名称时保留上一规则层值，`none`/`<none>` 清除；编号
语音的每个槽位也按规则阶段保留，因此后续地图或模式缺少某个语音键时会继续沿用前面
阶段的值。同时启用 Ares 时，Ares 的类型级 `VoiceRepair=` 仍保持最高优先级，其次才是
Phobos `VoiceIFVRepair=`；Ares `VoiceRepair=` 缺失时按上面顺序继续回退。

## VERA20K 实现位置

- `rules/native_processing/pass_techno.rs` — `ReadMultiWeapon` 与每轮
  `ParseVoiceWeaponAttacks` 的槽位状态。
- `rules/object_type`、`rules/ruleset/loading.rs` — 安装编号语音、`IsSecondary`
  分类、主/副武器语音覆盖以及声音名称表。
- `sim/combat/combat_weapon.rs` 与 `sim/combat/threat_range.rs` — 多武器选择、平均
  伤害、威胁位与警戒范围。
- `sim/world/selection_voice.rs` — 编号语音、覆盖回退与 `VoiceAttack` 列表优先级。