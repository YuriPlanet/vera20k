---
layout: default
title: "动画伤害接管"
lang: zh-CN
support:
  - extension: Kratos
    state: implemented
    optional: true
---

# 动画伤害接管

`[CombatDamage] AllowAnimDamageTakeOverByKratos=`（默认 `yes`）让 Kratos 的动画伤害逻辑接管原版／Ares 的动画伤害路径；`AllowDamageIfDebrisHitWater=`（默认 `yes`）允许弹跳碎片动画落水时造成 Kratos 伤害。与 Phobos 同用时，Phobos 的 `0x423CC7` 落水钩子会跳过 `0x423CD5`，因此该落水伤害不会生效。

```ini
[CombatDamage]
AllowAnimDamageTakeOverByKratos=yes
AllowDamageIfDebrisHitWater=yes

[KRATOS_ANIM]
Damage=20
Damage.Delay=4
Damage.InitDelay=1
Damage.KillByCreater=yes
Warhead=HE
Warhead.PlayAnim=yes
Weapon=KRATOS_GUN
Weapon.AllowDamage=yes
```

在 `[AnimType]` 段里：

- `Damage=` 是动画伤害；`Damage.InitDelay=` 是首次伤害前的延迟（默认等于 `Damage.Delay`，设为 `0` 可在第一帧造成伤害）；`Damage.Delay=` 是每次伤害后的冷却（默认 `0`）。`Damage.Delay=` 和 `Weapon=` 与 Ares 的 AnimType 读取器共用，它们本身不会开启 Kratos；只写这两个键的 Kratos 游戏需要设置 `[General] Kratos=yes`（或在别处使用另一个 Kratos 键）。
- `Damage.KillByCreater=yes` 会在预更新中检查动画的所属／附着 Techno 是否死亡，对应 Kratos 的 `OnUpdate_Damage`：该处局部变量 `pCreater` 遮蔽了保存的击杀者，因此仅由所属关系（而非子弹等 `SetAnimCreater` 路径）获得创作者的动画在造成伤害时没有攻击者；由子弹钩子等显式写入的击杀者仍会获得击杀并使所属阵营随伤害传递，击杀者死亡后会被清空，后续伤害没有攻击者。默认 `no` 时死亡锁存初始即为真，且不记录击杀者。
- `Warhead=` 指定存在的弹头段并按范围伤害结算；`Warhead.PlayAnim=yes` 还会在命中格用默认 `AnimClass` 构造参数（`drawFlags 0x600`、`ZAdjust 0`、无 owner）播放该弹头的伤害动画。
- 存在 `Weapon=` 时走武器分支，不再走弹头分支；`Weapon.AllowDamage=yes` 使用武器伤害而非 `Damage=`。武器必须已经存在于规则注册表中（Ares 规则读取方式下写在 `WeaponTypes` 中，或已被某个 TechnoType 武器槽引用）；找不到武器或武器没有弹头时会警告并且不造成伤害，没有 Projectile 时警告但仍会重新开始 `Damage.Delay` 计时。
- 子弹弹头动画与死亡碎片会继承子弹的来源阵营与创建者，因此它们造成的 Kratos 伤害保留攻击者。

帧伤害钩子为 `0x424513`（`AnimClass::AI`，返回 `0x42464C`），预更新钩子为 `0x423AC0`，弹跳落地钩子为 `0x423CD5`（水面）和 `0x423E7B`（干地）。实现位于 `src/sim/anim_class/kratos_damage.rs`；每个动画的计时器和创建者状态是持久存档字段，仅在非默认时写入哈希标记。

残差：与 Phobos 同用时，Phobos 的 `0x423CC7` 钩子会跳过 Kratos 的 `0x423CD5` 落水钩子，因此 Kratos 的自定义落水尾流／水花选择不会生效，VERA 退回原版落水表现（见[碎片落水、动画伤害与 VXL 碎片](kratos-debris-water-and-vxl.md)）。Kratos 开启时会跳过 Phobos 的子弹弹头多动画路径只创建一个动画，VERA 也是如此。预更新计时器／创建者状态只在动画类型是伤害候选时运行，因此通过 `Next=` 从非候选动画切换成候选动画时，该状态从新类型第一次更新才初始化，而不是从创建时开始。
