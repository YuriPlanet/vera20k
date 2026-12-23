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

`Airburst.RandomClusters=yes` 时，每个簇按 `RandomRanged(0, Count)` 抽取，
包含上界 `Count`；抽到该值即 `ProjectileTarget::None` 哨兵并跳过这一簇，
与 Phobos 的越界抽取一致，而不是去重随机洗牌。

## 散布

```ini
[SOMEPROJECTILE]
ClusterScatter.Min=1.0            ; 格；原版 RandomRanged(0x100,0x200) 默认
ClusterScatter.Max=2.0

BallisticScatter.Min=0.0          ; 格；仅 FlakScatter= 且 Inviso=
BallisticScatter.Max=              ; 默认 [CombatDamage] BallisticScatter
Gravity=6.5                       ; 弹道重力；仅显式 Phobos=no 时忽略
```

`ClusterScatter` 替换每次 Cluster 后的原版 `RandomRanged(0x100, 0x200)`。
`BallisticScatter` 替换 Fire 的 flak 放置范围 `0..[CombatDamage]
BallisticScatter`；两个边界之后仍按原版乘 2。Phobos 的 `0x4687F8` hook
先保留原版 `0x4687C9` 丢弃的那次 Scenario 抽取，再抽取自定义范围并用未截断
的 float 距离计算幅度，最后抽取角度，因此共 3 次抽取。Ares `BulletTypeExt`
与 Phobos 的同名边界各自使用自己的 `Nullable<Leptons>` 语义解析，供 FireAt
与 Phobos flak hook 分别读取。

`Gravity=` 是 Phobos 专用的抛射体弹道重力覆盖。该键会打开 Phobos；显式写
`[General] Phobos=no` 时才关闭，并改走原版 `[AudioVisual] Gravity=`。只有
`rules.phobos()` 打开时才应用覆盖值。Phobos 会先经 binary32 解析，因此
`1e39` 变成无穷大并被接受。VERA 会为配置身份保留该原始位模式，但运行时把
非有限值当作未设置，因为确定性的 x87 子集没有无穷大；此时回退到原版
`[AudioVisual] Gravity=`。

## 激光跟踪

```ini
[AudioVisual]
LaserPositionUpdate.StopOnFirerConvert=no   ; 全局默认

[SOMEWEAPON]
LaserPositionUpdate=none                    ; none | firer | target | all
LaserPositionUpdate.StopOnFirerConvert=     ; 武器级可空覆盖
```

`LaserPositionUpdate=` 让存活激光每帧重读端点。`firer` 跟随开火物体的世界
FLH 加上创建时保存的偏移，`target` 跟随目标对象，`all` 同时跟随两者。类型
`MaxNumberOccupants > 0` 的建筑永远不跟踪开火者，与 Phobos 的乘员分支一致。
`LaserPositionUpdate.StopOnFirerConvert=yes` 在开火者射击后换型时清除该端点；
武器级键覆盖 `[AudioVisual]` 全局值。对象消失时只清除对应端点，保留最后
绘制坐标。碎片激光和空爆/分裂子激光传入 `IgnoreShooter=true`，因此只跟踪
目标。`DiskLaser` 激活的主光束使用同一跟踪数据；旋转分段光束保持固定端点。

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
`CanTargetHouses`、`CanTarget` 生命/老练度和 AttachEffect 过滤替换原版盟友判断。
`IsStrange` 建筑（`ConsideredVehicle=yes` 或 1x1 `UndeploysInto` 建筑）按
`units` 位判定，普通建筑按 `buildings` 位判定。
Phobos 会为满足以下条件的武器派生 `SkipWeaponPicking`：`CanTarget`、
`CanTargetHouses`、生命范围、`CanTargetVeterancy`、`CanTarget.DriverKilled` 和
AttachEffect 列表都保持默认值；此时保留 `LegalTarget` 和 `Verses`，跳过其余检查
（包括单元格准入）。`CanTarget.DriverKilled` 默认为 yes，只有显式 `no` 才会关闭
这条快速路径；碎片和分裂钩子自身不检查驾驶员死亡状态。（Phobos 的
`CanFire`/`PickWeaponIndex` 钩子会拒绝这类目标，但那些武器选择钩子不在本链路内。）
Terrain 也走同一分支：它没有 Techno，所以房屋、类别、生命、老练度、
驾驶员死亡和 AttachEffect 检查不会执行。`ObeyWarheadTriggerConditions` 在
震屏抽取和弹头主体之前，对 Techno 目标检查弹头的
`AffectsAbovePercent`/`AffectsBelowPercent`、`AffectsVeterancy`、中立和
`AffectsInvokerOnly` 条件；不通过时跳到落点附加效果（`0x469AA4`）。

## 行为与数值策略

- 碎片的随机单元格阶段选择的是单元格而不是对象，因此即使
  `Shrapnel.IgnoreHitBuildings=yes`，占据该格的建筑仍可能吃到落点伤害。
  Phobos 的回退也没有对象过滤，这是原版/Phobos 的既有行为，VERA 保持该行为。
- `SplitsProjectileCheck` 在 `IsAllowedSplitsTarget` 之前运行，与 Phobos
  一致；碎片分支只读子武器。两者都是纯 `&&` 门槛。
- 经 binary32 转换后为无穷大的 `Gravity=`（例如 `1e39`）会按作者值读入并参与
  配置哈希。VERA 在有限 x87 路径中把它钳制为 `i32::MAX`
  （`2147483647`，binary64 `0x41df_ffff_ffc0_0000`），而不是回退到
  `[AudioVisual] Gravity=`；Phobos 会把该无穷大带入发射计算，钳制则让作者值
  保持有限且确定。
