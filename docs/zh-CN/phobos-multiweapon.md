---
layout: default
title: "多武器、武器语音与传送武器"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 多武器、武器语音与传送武器

这些 TechnoType 键允许单位使用多于两件武器、按武器选择攻击语音，并在传送
动画时让武器开火。它们属于 Phobos 扩展：`[General] Phobos=` 未设置（自动模式）时，
规则中出现这些键会让 Phobos 自动开启；显式 `[General] Phobos=no` 或启动项关闭
Phobos 时保持原版读取逻辑，不读取这些键，传送武器字段也会在规则处理阶段被清除。

```ini
[TechnoType]
MultiWeapon=yes                  ; 布尔值，默认 no
MultiWeapon.SelectCount=3        ; 整数，默认 2；仅在 MultiWeapon=yes 时读取
MultiWeapon.IsSecondary=1,2      ; 从 0 开始的武器序号列表，默认空；仅在 MultiWeapon=yes 时读取
VoiceWeaponNAttack=               ; 声音条目，N 从 1 开始
VoiceEliteWeaponNAttack=          ; 缺省在创建槽位时继承 VoiceWeaponNAttack
VoiceIFVRepair=                   ; 每类型维修武器语音；FV 缺省回退 [General]
WarpInWeapon=                     ; 武器
WarpInMinRangeWeapon=             ; 默认同 WarpInWeapon
WarpInWeapon.UseDistanceAsDamage=no
WarpOutWeapon=                    ; 武器
ForceWeapon.Buildings=0           ; 强制武器序号；-1=未设置（下同）
ForceWeapon.Cloaked=2             ; 目标隐形状态触发
ForceWeapon.Disguised=            ; 目标伪装触发
ForceWeapon.UnderEMP=             ; 目标 EMP 触发
ForceWeapon.Naval.Decloaked=      ; 未隐形的可隐形海军单位触发
ForceWeapon.Infantry=             ; 按目标类别触发；Naval.Units、Units、Aircraft 同理
ForceAAWeapon.Infantry=           ; 目标在空中时的 ForceWeapon.Infantry 覆盖
ForceAAWeapon.Units=              ; 目标在空中时的 ForceWeapon.Units 覆盖
ForceAAWeapon.Aircraft=           ; 目标在空中时的 ForceWeapon.Aircraft 覆盖
ForceWeapon.InRange=              ; 整数列表，-1 为停止标记
ForceWeapon.InRange.Overrides=    ; 浮点列表，单位为格；<=0 不覆盖
ForceWeapon.InRange.TechnoOnly=   ; 默认 [General]，默认 yes
ForceWeapon.InRange.ApplyRangeModifiers= ; 默认 [General]，默认 no
ForceAAWeapon.InRange=            ; 空中目标优先于 ForceWeapon.InRange
ForceAAWeapon.InRange.Overrides=
ForceAAWeapon.InRange.ApplyRangeModifiers=
NoSecondaryWeaponFallback=no      ; 禁止主武器回退到副武器
NoSecondaryWeaponFallback.AllowAA=no ; 允许因对空弹道回退到副武器
AllowWeaponSelectAgainstWalls=    ; 可空布尔值，默认继承 [CombatDamage]
NoAmmoWeapons=                    ; 武器序号列表，默认空
NoAmmoWeapons.IgnoreNeverUse=yes  ; 布尔值，默认 yes
NoAmmoAmount=0                    ; 整数，低弹药阈值
NoAmmoWeapon=-1                   ; 低弹药回退武器序号，默认 -1
VeteranRange=                     ; 可空浮点数，默认继承 [General]

[CombatDamage]
AllowWeaponSelectAgainstWalls=no  ; 全局默认 no

[General]
VeteranRange=1.0                  ; 全局默认 1.0
```

`MultiWeapon.SelectCount` 和 `MultiWeapon.IsSecondary` 依赖 `MultiWeapon=yes`；
语音键在 `ReadMultiWeapon` 生效（`TurretCount > 0` 或 `MultiWeapon=yes`）且
`WeaponCount > 0` 时读取；`VoiceIFVRepair` 会对所有类型读取并单独开启 Phobos。
语音状态按 Phobos 每轮 `ParseVoiceWeaponAttacks` 保留：`ReadMultiWeapon` 关闭
时清空，按 `WeaponCount` 截断，缺少的键保留上一层值，只有新建槽位才会把本轮
普通语音继承进精英语音（已有槽位的精英语音保持不变）。

## 多武器系统

`MultiWeapon=yes` 会让类型读取 `Weapon1..WeaponCount`（以及对应的
`EliteWeaponN`）而不是 `Primary`/`Secondary`，不需要炮塔。Phobos 在
`0x7128B2` 的钩子同样会让 `TurretCount > 0` 的类型走编号武器路径，因此
`Gunner=no` 的带炮塔单位也能使用额外槽位。

武器选择遵循 `SelectMultiWeapon`（`0x6F3428`）：候选数量为
`min(WeaponCount, MultiWeapon.SelectCount)`。候选少于 2 时直接返回槽位 0；
等于 2 时在 `NoSecondaryWeaponFallback=no` 下回落到原版选择链（开启时继续
走多武器选择）；三个及以上时进入多武器选择：先检查副武器候选
（有 `MultiWeapon.IsSecondary` 列表时按列表序号，否则从槽位 1 开始），对有
对空、反潜、吸取、电击等优先条件的武器调用 `MultiWeaponCanFire`，否则记录
为后续候选；随后从槽位 0 开始按序号检查剩余武器并选择第一件能开火的武器。
带有 `NeverUse=yes`、不符合对空要求、`Verses` 为零或不允许该目标类型的武器
会被跳过；全部不可用时返回槽位 0。不在 `SelectCount` 内的武器仍可通过显式
武器序号路径（如 `DeployFireWeapon`）调用；警戒范围
（`GetMultiWeaponRange`）覆盖可选槽位，威胁位覆盖所有已启用槽位。

`0x6F3428` 在两个原版分支之前依次执行 Phobos 的 `SelectForceWeapon`
（`Ext/TechnoType/Body.cpp:66`）和 `SelectMultiWeapon`。`ForceWeapon*` 按
以下优先级返回首个非负武器序号：目标技术状态键（`Naval.Decloaked`、
`Cloaked`、`Disguised`、`UnderEMP`），`ForceWeapon.InRange` /
`ForceAAWeapon.InRange`（目标在空中时后者优先于前者，受
`TechnoOnly` 限制），最后是目标类别键（`Buildings`/`Defenses` 按
`BuildCat=Combat` 区分，`Infantry`/`Units`/`Aircraft` 及对应的
`ForceAAWeapon` 空中覆盖、`Naval.Units` 海军覆盖）。InRange 列表按顺序检查，
正数项使用 `Overrides` 的格数（或开启 `ApplyRangeModifiers=yes` 后使用武器
`Range` 并套用范围修正），负数项只要当前距离在给定/修正范围内就停止且不强制；
`ApplyRangeModifiers` 在 VERA 中复用 `range_with_modifiers`（升级箱、
`VeteranRange`/`RANGE`、AttachEffects、WASM 模块与运输体范围来源）。没有
`Overrides` 且未开启 `ApplyRangeModifiers` 时，参考 Phobos 源码的范围保持为 0。

Phobos 的 `GetWeaponIndexAgainstWall`（`Ext/Techno/WeaponHelpers.cpp:198..230`）
通过 `0x6F33CD` 钩子在 OpenTransportWeapon 之前执行；同一套墙体武器选择也用于
WhatAction 墙光标（`0x70095A`）、步兵与单位进入格判定（`0x51C1F1` / `0x73F495`）
以及最大威胁评估（`0x6F8C9D`、`0x6F8CE3`、`0x6F8DD2`）。对单元格目标，副武器
存在且主武器未 `SkipWeaponPicking` 时，如果主武器对单元格不合格或主武器的
`AttachEffect.CheckOnFirer` 在发射者身上不满足，并且 `NoSecondaryWeaponFallback`
关闭或 `CanFireNoAmmoWeapon(this, 1)` 成立，则选择槽位 1。对完整的墙体覆盖物，
非 Gattling 炮塔类型、无墙体或 `AllowWeaponSelectAgainstWalls=no`（类型值覆盖
`[CombatDamage]` 全局值）保持当前武器；否则当主武器无法打该墙（`Wall`，或木墙
上的 `Wood`）、`CanFireNoAmmoWeapon(this, 1)` 成立，或主武器被其 AttachEffect
条件禁止时，若副武器能打墙、未被禁止且 `NoSecondaryWeaponFallback` 关闭或主武器
被 AttachEffect 禁止，则选择副武器；否则保持当前武器。

`NoAmmoWeapons` 是 OpenTransportWeapon 之后、原版槽位分支之前的 `0x6F3415`
钩子（在 Phobos 下取代 Ares 的 `0x6F3410` 钩子）。当类型 `Ammo >= 0` 且对象
当前弹药不高于 `NoAmmoAmount` 时，按顺序通过 `MultiWeaponCanFire` 检查列表中的
序号，返回第一个能开火的序号；若都不能开火且 `NoAmmoWeapon >= 0`，则返回该
序号；否则继续原版选择链。`NoAmmoAmount` 与 `NoAmmoWeapon` 与 Ares 共用键名，
Phobos 开启时读入 Phobos 自己的状态。

`VeteranRange` 由 `GetRangeWithModifiers`（`Ext/WeaponType/Body.cpp:424..468`）
在 Phobos 开启且发射者拥有 `RANGE` 升级能力时应用：老兵需要
`VeteranAbilities` 含 `RANGE`，精英在 `VeteranAbilities` 或 `EliteAbilities`
任一含 `RANGE` 即可，新兵永不生效。类型的 `VeteranRange` 覆盖
`[General] VeteranRange`（默认 `1.0`），乘数下限为 0。VERA 的顺序为：开放式
运输体范围来源、升级箱、`VeteranRange` 乘数，然后 AttachEffects、WASM 模块与
运输体范围来源，最终结果浮点下限为 0。

`NoSecondaryWeaponFallback=yes` 会在原版 `PickWeaponIndex` 钩子
（`0x6F36DB`）中阻止主武器可用时回退到副武器；`NoSecondaryWeaponFallback.AllowAA=yes`
保留目标在空中且副武器弹道 `AA=yes` 时的回退（以及无弹药武器的既有特例）。
在 `SelectMultiWeapon` 中，`AllowAA=yes` 会关闭空中目标的副武器优先扫描，改为
从槽位 0 起按顺序选择（槽位 0 也不能开火时仍会回退到副武器）。

`MultiWeapon.IsSecondary` 是从 0 开始的武器序号列表。某一规则层给出非空列表时，
会按当前 `WeaponCount` 调整槽位标志向量长度，保留该长度内此前已置位的标志，忽略越界
序号并置位列表中的序号；`MultiWeapon=no` 会清空标志。未设置标志时按 Phobos 源码
`IsSecondary(index)` 的默认规则 `index != 0`：槽位 0 是主武器，槽位 1 及以上是
副武器；Gattling 类型和 `TurretCount > 0 && Gunner=yes` 保持原版选择。

Phobos `MultiWeaponCanFire` 的实时世界检查也已接入运行期选择入口：非
`SkipWeaponPicking` 武器会检查目标地形/类别资格、`CanTargetHouses`、
`MinHealth`/`MaxHealth`、AttachEffects 限制；对存活目标还会检查附着炸弹与
拆弹武器、Temporal 移出、寄生/心控/吸收状态。已升级建筑或
`CanOccupyFire=yes` 建筑在威胁位和平均伤害中保留原版的槽位 0/1 路径。

## 多武器攻击语音

当 `ReadMultiWeapon` 生效（有炮塔或 `MultiWeapon=yes`）且类型有武器时，类型会
为每个槽位读取 `VoiceWeaponNAttack` 和 `VoiceEliteWeaponNAttack`。攻击语音
钩子 `0x7090A0` 依次尝试维修武器语音、当前武器的专属语音、由 `IsSecondary`
选择的主/副武器语音覆盖，最后才是随机 `VoiceAttack` 列表。精英级语音未设置
时在创建槽位时继承普通语音；显式写 `none` 或 `<none>` 则表示该槽位精英级没有
攻击语音，不会回退到普通语音。Phobos 下维修武器语音读取类型自己的
`VoiceIFVRepair`，`FV` 未设置时回退 `[General] VoiceIFVRepair`，不再读取
Ares 的 `VoiceRepair`。

## 传送开火武器

普通传送移动（`process_teleport_locomotor`）会在 WarpOut 动画之后立刻在出发点
引爆 `WarpOutWeapon`。随后计算传送穿过的距离，在 WarpIn 动画之后引爆
`WarpInWeapon`；当穿过的距离（lepton）小于 `ChronoRangeMinimum` 时改用
`WarpInMinRangeWeapon`。`WarpInWeapon.UseDistanceAsDamage=yes` 会用穿过的完整
单元格数（距离除以每格 lepton 数）替代所选 WarpIn 武器的伤害。两件武器都以
传送者自身为调用者并作用于自身；即使弹头保持默认的 `AllowDamageOnSelf=no`，
伤害被排除时 `AttachEffect` 等逐目标效果仍会施加到传送者自身。Phobos
DevBuild #28 已移除 `WarpInWeapon.FireAsSelf` / `WarpOutWeapon.FireAsSelf`，
不再读取。超时空传送球路径保持不变。

## VERA20K 实现位置

- `rules/object_type`、`rules/native_processing/pass_techno.rs`：键读取、槽位
  存储、`IsSecondary`、`ForceWeapon*`/`NoSecondaryWeaponFallback`、
  `AllowWeaponSelectAgainstWalls`、`NoAmmoWeapons*`、`VeteranRange`、语音、
  传送武器引用和规则摘要。
- `sim/combat/combat_weapon.rs`、`fire_error.rs`、`greatest_threat.rs`、
  `threat_range.rs`：武器选择、强制武器、`PickWeaponIndex`、墙体武器选择、
  `NoAmmoWeapons` 与 `NoAmmoWeapon`、伤害平均、威胁位和警戒范围。
- `sim/attach_effect_state.rs`：`range_with_modifiers` 与 `RANGE` 升级能力的
  `VeteranRange` 乘数。
- `sim/combat/phobos_multiweapon.rs`：`MultiWeaponCanFire` 与强制武器距离/范围/AttachEffects 的运行期世界检查。
- `sim/world/object_entry.rs`、`sim/world/move_cell_input.rs`、
  `sim/movement/path_batch.rs`：地形对象的世界敏感武器选择、墙体光标判定，
  以及世界敏感类型的批处理缓存旁路。
- `sim/world/selection_voice.rs`：武器语音优先级。
- `sim/world/object_turn.rs`：传送武器引爆。
- `sim/world/sim_combat_commit.rs`：共用的立即引爆辅助函数。

## 残留差异

- Phobos `Ext/Techno/Hooks.Firing.cpp:110..117` 通过逗号表达式传入
  `ignoreNeverUse`，该标志实际上不会进入 `MultiWeaponCanFire` 的第四个参数。
  VERA 按文档语义和函数签名传入 `NoAmmoWeapons.IgnoreNeverUse`；默认 `yes`
  时两者一致，只有 `IgnoreNeverUse=no` 时存在差异。