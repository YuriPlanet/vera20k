# 空爆、分裂与碎片

这些 Phobos 抛射体扩展替换原版空爆尾部
（`0x00469EBA..0x0046A290`），并扩展
`BulletClass::SpawnShrapnel @ 0x0046A310` 的碎片流程。它们编进每个构建，
只在游戏的 Phobos 开关打开时生效（`rules.phobos()`）；原版数据不含这些键。

## 分裂与空爆

```ini
[SOMEPROJECTILE]
Splits=no                         ; Phobos 分裂分支；Ares 也读同一个键
Splits.TargetingDistance=5.0      ; 格
Splits.TargetingDistance.Cylindrical=no
Splits.TargetCellRange=3          ; 格；负值禁用单元格目标
Splits.AllowRepeatTargets=no
Splits.UseWeaponTargeting=no
RetargetAccuracy=0.0              ; 保留原目标的概率
RetargetSelf=yes
RetargetSelf.Probability=0.5
AroundTarget=                     ; 默认取 Splits 的值

AirburstSpread=1.5                ; 格
Airburst.UseCluster=no
Airburst.RandomClusters=no
Airburst.TargetAsSource=no
Airburst.TargetAsSource.SkipHeight=no
AirburstWeapon.ApplyFirepowerMult=no
AirburstWeapon.SourceScatterMin=0.0
AirburstWeapon.SourceScatterMax=0.0
AirburstWeapon.UseFiringEffects=no
AirburstWeapon.HeadToTarget=no
AirburstWeapon.RadialFireSegments=0
```

`Airburst=` 或 `Splits=` 会走 `BulletClass::Explodes` 的空爆分支和 Phobos
发射器，因此原版外层 Cluster 循环不再抽取坐标。Phobos 生效时，Phobos 的
`Splits=` 覆盖 Ares 的同名键；Phobos 关闭时仍保留 Ares 的分裂分支。

## 散布

```ini
[SOMEPROJECTILE]
ClusterScatter.Min=1.0            ; 格；原版 RandomRanged(0x100,0x200) 默认
ClusterScatter.Max=2.0

BallisticScatter.Min=0.0          ; 格；仅 FlakScatter= 且 Inviso=
BallisticScatter.Max=              ; 默认 [CombatDamage] BallisticScatter
Gravity=6.5                       ; 弹道重力；Phobos 关闭时忽略
```

`ClusterScatter` 替换每次 Cluster 后的原版 `RandomRanged(0x100, 0x200)`。
`BallisticScatter` 替换 Fire 的 flak 放置范围 `0..[CombatDamage]
BallisticScatter`；两个边界之后仍按原版乘 2。

`Gravity=` 是 Phobos 专用的抛射体弹道重力覆盖。Phobos 关闭时该键仍会读入，
但实际走原版 `[General] Gravity=`；只有 `rules.phobos()` 打开时才应用覆盖值。

## 碎片

```ini
[CombatDamage]
Shrapnel.AffectsGround=no
Shrapnel.AffectsBuildings=no
Shrapnel.IgnoreHitBuildings=no
Shrapnel.UseWeaponTargeting=no
Shrapnel.ObeyWarheadTriggerConditions=yes
IgnoreInvokerState=yes

[SOMEPROJECTILE]
Shrapnel.AffectsGround=
Shrapnel.AffectsBuildings=
Shrapnel.IgnoreHitBuildings=
Shrapnel.UseWeaponTargeting=
Shrapnel.ObeyWarheadTriggerConditions=
```

抛射体上的可空键覆盖 `[CombatDamage]` 的值。
`AffectsGround` 允许没有地面物体的落点；`AffectsBuildings` 允许建筑头部，
并把它记为本次发射的初始建筑，后续环上的碎片会跳过它。
`IgnoreHitBuildings` 阻止后续碎片重复瞄准本次发射已命中的多格建筑。
`UseWeaponTargeting` 用碎片武器自身的 `LegalTarget`、`Verses`、
`CanTargetHouses`、`CanTarget` 生命/老练度和 AttachEffect 过滤替换原版盟友
判断。Phobos 会为满足以下条件的武器派生 `SkipWeaponPicking`：`CanTarget`、
`CanTargetHouses`、生命范围、`CanTargetVeterancy` 和 AttachEffect 列表都保持
默认值；此时保留 `LegalTarget` 和 `Verses`，跳过其余检查（包括单元格准入）。
Terrain 也走同一分支：它没有 Techno，所以房屋、类别、生命、老练度和
AttachEffect 检查不会执行。`ObeyWarheadTriggerConditions` 在震屏抽取和弹头
主体之前，对 Techno 目标检查弹头的 `AffectsAbovePercent`/`AffectsBelowPercent`、
`AffectsVeterancy`、中立和 `AffectsInvokerOnly` 条件；不通过时跳到落点附加
效果（`0x469AA4`）。

## 残留

- 碎片的随机单元格阶段选择的是单元格而不是对象，因此即使
  `Shrapnel.IgnoreHitBuildings=yes`，占据该格的建筑仍可能吃到落点伤害。
  Phobos 的回退也没有对象过滤，这是原版/Phobos 的既有行为，不是额外漏掉的筛选。
- `Splits.UseWeaponTargeting` 在武器自身过滤之后应用子抛射体的
  `AA`/`AAOnly`；碎片分支只读子武器。
