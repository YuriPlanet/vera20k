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
等于 2 时回落到原版选择链；三个及以上时进入多武器选择：先检查副武器候选
（有 `MultiWeapon.IsSecondary` 列表时按列表序号，否则从槽位 1 开始），对有
对空、反潜、吸取、电击等优先条件的武器调用 `MultiWeaponCanFire`，否则记录
为后续候选；随后从槽位 0 开始按序号检查剩余武器并选择第一件能开火的武器。
带有 `NeverUse=yes`、不符合对空要求、`Verses` 为零或不允许该目标类型的武器
会被跳过；全部不可用时返回槽位 0。不在 `SelectCount` 内的武器仍可通过显式
武器序号路径（如 `DeployFireWeapon`）调用；警戒范围
（`GetMultiWeaponRange`）覆盖可选槽位，威胁位覆盖所有已启用槽位。
`ForceWeapon*` 尚未实现（见残留差异）。

`MultiWeapon.IsSecondary` 是从 0 开始的武器序号列表。未设置时按 Phobos 源码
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
传送者自身为调用者并作用于自身；Phobos DevBuild #28 已移除
`WarpInWeapon.FireAsSelf` / `WarpOutWeapon.FireAsSelf`，不再读取。超时空传送球
路径保持不变。

## VERA20K 实现位置

- `rules/object_type`、`rules/native_processing/pass_techno.rs`：键读取、槽位
  存储、`IsSecondary`、语音、传送武器引用和规则摘要。
- `sim/combat/combat_weapon.rs`、`fire_error.rs`、`greatest_threat.rs`、
  `threat_range.rs`：武器选择、伤害平均、威胁位和警戒范围。
- `sim/combat/phobos_multiweapon.rs`：`MultiWeaponCanFire` 的运行期世界检查。
- `sim/world/selection_voice.rs`：武器语音优先级。
- `sim/world/object_turn.rs`：传送武器引爆。
- `sim/world/sim_combat_commit.rs`：共用的立即引爆辅助函数。

## 残留差异

- 未实现 `ForceWeapon*`、`MultiWeapon.NoSecondaryWeaponFallback` 和
  `MultiWeapon.NoSecondaryWeaponFallback.AllowAA`，保持构造默认值（关闭）。
- 批处理寻路缓存沿用其几何/所有权失效键；炸弹挂载等不改变这些键的实时
  `MultiWeaponCanFire` 状态可能沿用上一轮缓存的选择结果。