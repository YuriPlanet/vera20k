---
layout: default
title: "动画武器、伤害与附着"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 动画武器、伤害与附着

这些 Phobos 功能在每个构建中都会运行，并在 Phobos 参与对局时读取相关键
（`[General] Phobos=yes`、选项设置，或游戏数据中的 Phobos 专属键）。
`Animation.Weapon=` 与 `Damage.Delay=` 在 Ares 或 Kratos 参与时也会读取；
当 Phobos 开启时，以下 Phobos 语义优先。原版对局保持原有的动画伤害规则和
地面图层。

在 `artmd.ini` 中：

```ini
[Animation]                        ; AnimationType
Weapon=                            ; WeaponType；不设置或 none 时使用 Warhead=
Damage.Delay=0                     ; 整数，动画帧
Damage.DealtByInvoker=             ; 布尔；缺省时回退到 [CombatDamage]
Damage.ApplyOncePerLoop=no         ; 布尔
Damage.ApplyFirepowerMult=         ; 布尔；缺省时回退到 [CombatDamage]
AttachedAnimPosition=default       ; default | center | ground
Layer.UseObjectLayer=              ; 布尔；不设置时使用 Ground 图层
```

在 `rulesmd.ini` 中：

```ini
[CombatDamage]
AnimDamage.DealtByInvoker=no       ; 布尔
AnimDamage.ApplyFirepowerMult=no   ; 布尔
```

## 动画武器

动画造成伤害时，如果 `Weapon=` 指定了存在的武器，则在动画位置引爆该武器的
抛射体来施加伤害，而不是只用动画自身的 `Warhead=`。伤害值取自动画的
`Damage=`，不使用武器自身的 `Damage=`；武器的抛射体、弹头、亮光标记和溅射
行为会生效。未知武器名不会造成伤害，也不会回退到 `Warhead=`；不设置或
`Weapon=none` 时仍和以前一样使用动画弹头。

## 动画伤害

`Damage.Delay=` 以**动画帧**为单位，而不是游戏帧。`Rate=300` 的动画在游戏帧
边界推进到下一动画帧，因此延迟随动画播放推进。只有动画伤害至少为 `1.0` 时
延迟才生效；设为 `0` 会禁用延迟。延迟为 `N` 时，首次伤害落在动画帧 `N - 1`
（至少为第 1 帧），后续伤害每隔 `N` 个动画帧触发。伤害小于 `1.0` 时保持原有
的小数累加行为。

`Damage.ApplyOncePerLoop=yes` 时每个动画循环只造成一次伤害，而不是每帧或按
`Damage.Delay` 间隔造成伤害。每次循环在首个伤害帧按四舍五入后的伤害值命中。

`Damage.DealtByInvoker=` 和 `Damage.ApplyFirepowerMult=` 是可空值：显式值覆盖
该动画的 `[CombatDamage] AnimDamage.DealtByInvoker=` 与
`AnimDamage.ApplyFirepowerMult=`；缺省或 `<default>` 继承全局值。两个全局键
默认均为 `no`。

当伤害记为调用者所造成时：弹头 `AnimList`/`SplashList` 生成的动画调用者为
开火单位，`DestroyAnim` 调用者为被摧毁单位，暴击动画（`Crit.AnimList`、
`Crit.AnimOnAffectedTargets` 与 `Crit.ActiveChanceAnims`）使用攻击单位作为
调用者，并把其所属方缓存为 `InvokerHouse`（即使来源 id 为空也会保留）。
调用者所属方参与目标资格判定——例如 `AffectsAllies=no` 与 Ares 的所属方检查
都会与它比较——也参与伤害归属，因此调用者所属方与动画所属方不同时可能命中
不同的目标集合。使用 `Weapon=` 时，合成引爆遵循 Phobos `BulletClass_Detonate`：
调用者存活期间始终使用其当前所属方，即使它在动画缓存 `InvokerHouse` 后改属；
只有调用者不存在或死亡时才回退到缓存的调用者所属方（调用者已无存活 owner 时，
Kratos 保留显式来源所属方，包括显式空值）。如果调用者已死亡或不存在（包括存档
中指向实体表里已无对象的调用者），仍使用其原所属方结算伤害并施加 Phobos 弹头
效果——包括 Ares EMP、AttachEffect 与永久心灵控制回调；失效的调用者指针会被
清除，而缓存的所属方保留。调用者会依次回退到存活的所属对象，再到建筑所属对象的
父建筑。没有调用者时，伤害使用动画所属方的阵营；动画没有所属方时，使用被附着
对象（或其建筑）的所属方。

`ApplyFirepowerMult` 会用调用者当前的火力加成系数乘算动画伤害。仅在伤害记为
调用者所造成且存在火力加成时生效。该系数在首个伤害帧缓存，同一动画后续的
伤害沿用该值。

## 附着动画位置

`AttachedAnimPosition=` 决定附着动画的位置：

- `default` —— 父对象的逻辑位置；对建筑而言是其最左上角 `#0` 号格。
- `center` —— 父对象的视觉中心。
- `ground` —— 父对象的视觉中心，但高度固定为父对象所在格的地面高度。动画
  仍视为附着于该对象，并跟随其水平移动。

解除附着时位置模式重置为 `default`。未开启 Phobos 时始终保持 `default`。

## 附着动画图层

`Layer.UseObjectLayer=` 选择附着动画的绘制图层：

- 不设置 —— 使用 Ground 图层，与原版附着动画一致。
- `yes` —— 使用被附着对象的图层（按对象类型与状态，例如飞行单位使用空中
  图层）；附着于地形的动画仍使用 Ground 图层。
- `no` —— 使用动画类型自身的 `Layer=`。

未附着的动画继续使用动画类型的 `Layer=`。未附着动画的 `Next=` 或开火动画
类型切换仅在解析出的图层与当前注册图层不同时更新显示项；图层未变时保持同层
绘制顺序与提交序号。开启 Phobos 时，只有 Jumpjet 与 Fly 的 `DisplayClass::Submit`
包装调用且持有者已设置 `HasParachute`（`Object+84`）时才刷新附着动画图层；
`Next=` 或开火动画类型切换不会绕过这道门控。普通显示提交——包括
`ObjectClass::AI` 中的降落伞落地——不刷新附着动画图层，与 Phobos 的
`UpdateAttachedAnimLayers` 一致。

## 存档

Phobos 不逐动画保存附着位置：其钩子读取当前动画类型的
`AttachedAnimPosition=`，`AnimExt` 只保存缓存火力系数。读档时，在 Phobos
开启的情况下，附着中的动画按当前类型重新推导位置模式；未附着或关闭 Phobos
加载的动画使用 `default`。缓存火力系数在 Phobos 开启时保留，关闭时归一化为
`1.0`。旧存档缺少字段时按默认值（`default` 与 `1.0`）加载。冻结的玩家存档
`phobos-anim-weapon-attach.sav` 固定了此布局以验证存档兼容性。

## 限制

未知 `Weapon=` 名称不会分配 Phobos 的空白武器类型，而是直接 no-op；与
Phobos 分配出的空武器类型一样，它不造成伤害，也不会回退到 `Warhead=`。