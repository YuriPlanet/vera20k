---
layout: default
title: "AttachEffectTypes"
lang: zh-CN
support:
  - extension: Kratos
    state: implemented
    optional: true
---

# AttachEffectTypes

Kratos 的 AttachEffectTypes 没有独立的类型注册表：规则中任意段只要 `Duration` 非零并带有
效果键，就可以作为 AttachEffect 定义。VERA 在 `src/rules/kratos_attach_effect.rs` 中按
`AttachEffectData.h`、`EffectData.h` 和 `AttachEffectScript.cpp` 读取核心字段（`Duration`、
`HoldDuration`、`Delay`、`RandomDelay`、`InitialDelay`、`InitialRandomDelay`、`Next`、
`Group`、`Cumulative`、`MaxStack`、`ResetDurationOnReapply`、`AttachWithOutTypes`、
`AttachOnceInTechnoType`、`Inheritable`/`DiscardOnTransform` 等），并在
`src/sim/kratos_attach_effect.rs` 维护每个实体的实例列表、延迟、寿命、分组与状态折叠。

附着来源：

- `[TechnoType]` 的 `AttachEffectTypes=` 与 `AttachEffectTypeN` 分组在实体首次 Kratos 帧播种一次；
- 弹头 `AttachEffectTypes=`、`AttachToSource=`、`GetEffectTypes=`、`CellSpread.MaxAttachTechno=`、
  `AffectShooter=`、`AffectInAir=` 与 `AffectStand=` 在 `MapClass::DamageArea` 钩子（`0x489280`）
  按距离顺序处理；`AffectStand=no` 跳过替身，`CanDamageMe` 按 `AllowZeroDamage=`、
  `EffectsRequireVerses=` 与 `EffectsRequireDamage=` 判定（最大伤害预览与实际距离伤害）；
  Kratos 浮点/百分比列表按 `Parser<double>` 的单精度 `%` 解析（如 `50%` 为 0.5）；
- 武器 `Feedback.AttachEffects=` / `Feedback.AttachChances=` / `Feedback.AttachToTransporter=`
  在开火时把效果反馈给射手或其运输载具；
- `Status.RangeCell`/`RangeMultiplier` 叠加到 `In_WeaponRange`/`In_Range` 的范围计算。

已接入的效果/状态模块：`Status.FirepowerMultiplier`、`ArmorMultiplier`、`SpeedMultiplier`、
`ROFMultiplier`、`RangeMultiplier`、`RangeCell`、`Cloakable`、`ForceDecloak`；`Weapon.Disable`；
`NoMoneyNoTalk` 供给值；`Freeze.Enable`；`DamageSelf`（`Damage`、`ROF`、`Warhead`、
`IgnoreArmor`、`FirepowerMultiplier`、`Peaceful`、`TriggeredTimes`）；`DestroySelf`
（`Delay`、`Peaceful`、`InTransport`）；`Immune`（`AntiWarheads`、`AcceptWarheads`、
`Radiation`、`Poison`、`PsionicWeapons`、`EMP`，以及 `MindControl`/`Berserk`、`Psychic`、
`Chrono`、`EMP` 与寄生免疫检查；目标的 `AntiWarheads`/`AcceptWarheads` 以及 `Temporal`/`IsLocomotor` 免疫还会在 `CanFire` 中拒绝武器索敌与开火——“对开火者同方无效”的免疫粒子等尚未接入）；
顶层健康百分比激活带（`ActiveWhenHealthPercent`/`DeactiveWhenHealthPercent` 暂停/恢复并跳过状态折叠）；
`Transform`（`Transform.Type` 激活切换单位类型，结束或死亡时还原原类型）；
`Counter`/`CountTrigger`（`Mark`、`Num`/`Max`/`Min`、`RemoveWhenNums`，以及伤害接收处的
`ReactionMode`/`Reaction.*` 护盾与扣点数反应）；`Stack`（`Watch`、`WatchMission`、
`Level`/`Condition`、附着/来源获取与移除动作）；`Ammo`/`AmmoTrigger`（`Num`/`NumType`/
`NumFromSource`、`Action`、`ResetNum`、`RemoveWhenNums` 与受击反应）；`Copy`（`From`、
`Watch`、`AttachTo`、`AttachFrom`、`Cut`、`Delay`、`TriggeredTimes`）与 `Trace`
（观察过滤、附着列表、目标/来源/初始来源移除、`AttachTo`/`AttachFrom`、`Delay`、
`TriggeredTimes`）；`Vampire`（按实际伤害与概率/过滤/次数为攻击者回血）、`BodySpin`
（`Speed`、`SweepPeriod` 旋转车体朝向）、`DamageReaction`（闪避/减伤/刚毅/免死，含概率、延迟、
次数与触发附加 AE，并播放 `Anim`/`AnimFLH`/`AnimDelay` 响应动画）和 `DamageControl`（按优先级结算的加算/乘算闪避、减伤/刚毅段、免死与强制剩 1 血，
含每帧次数、触发附加 AE 与 `Anim`/`AnimFLH`/`AnimDelay` 响应动画），在护甲/弹头修正前改写入射伤害；`Revenge`（`DamageSelfPercent`、
`DamageEnemyPercent`、`DamageSourcePercent`、`Realtime`/致死触发、`FromSource`/`ToSource`、`ActiveOnce`、
弹头过滤、对报复目标附加 AE，以及 `WeaponIndex` 与自定义武器列表 `Types` 在伤害结束后以 follow-up 向报复目标开火）在真实伤害阶段生效；`TurretSpin`（`Speed`/`SweepPeriod`
转动炮塔朝向）和 `Broadcast`（按 `Rate` 对范围内候选附加 `Types`/`GetTypes`，含过滤、
距离排序与 `MaxAttachTechno` 上限）；`Teleport`（按 `MoveTo`/`Offset` 的朝向 FLH 偏移、`RangeMin`/`RangeMax`、`Distance`、`Delay`、`ClearTarget` 与 `TriggeredTimes` 直接传送宿主）、`Scatter`（首次把 `MoveToFLH` 换算为目标格，之后推送散射 follow-up）、`BlackHole`（按 `Range`/精英 `EliteRange`/过滤/距离排序把非宿主单位逐帧拉向宿主，支持 `CaptureSpeed`、`FullAirspace`/`ClearTarget`）、`GiftBox`（宿主死亡或血量降到 `OpenWhenHealthPercent` 时按 `Delay`/`RandomDelay` 延迟，按 `Types`/`RandomType`/权重、`Chances`、`Nums`、`Dynamic`/`DynamicFromSource` 生成礼物单位，支持 `OnlyOpenWhenMarks`、精英 `EliteTypes` 切换并在精英切换时重算延迟、`RandomRange` 随机格投送与 `RandomRange<=0` 强制宿主格、`Remove`/`Explodes` 销毁、`HealthNumber`/`InheritHealthNumber`/`IsTransform` 血量继承与变换强制继承、`InheritExp`/`InheritAmmo`/`InheritROF`/`InheritAE`（含 `RemoveEffects` 与幸存 AE 迁移）、`ForceMission`、`InheritTarget`（目标可攻击时同步目标与任务）、`RealCoords`（按宿主坐标即建筑地基中心投送）、`RandomToEmptyCell`/`EmptyCell` 的占格检查与无空闲格回退宿主格、无远程目标时散射、以及同步宿主选中状态）；`Host`（复用同一生成通道，并按 `HostData` 强制 `Remove=no`、`Destroy=no`、`EmptyCell=yes`、默认 `RandomRange=1` 且关闭乘员/ROF/弹药/AE 继承）和 `DestroyAnim`（宿主死亡时按 `Types`/`Random` 播放配置动画）和 `AttackBeacon`（按 `Rate`/`TriggeredTimes` 扫描范围内的待命/警戒单位，按基础或 `EliteData` 的 `Types`/`Nums`/`Rate`/`RangeMin`/`RangeMax`/`Force`/`Count`/`TargetToCell` 与总 `Count` 限制令其将攻击目标设为宿主或宿主格，给被招募单位写入 `AttackBeaconRecruited` 标记并在其下次开火后清除强制目标，缺省只招募同房屋且平民宿主停用；按 3D 距离 leptons 与空中单位 0.5 倍缩放判定范围，并用 `SelectWeapon` + 弹头护甲倍率 + `GetFireError` 的 `CanAttack` 精确筛选候选）和 `Animation`（开始时播放 `ActiveAnim`、受击时播放 `HitAnim`、持续播放 `IdleAnim` 并在效果结束时同步销毁、结束时播放 `DoneAnim`，支持 `Offset` 按宿主朝向旋转、`IsOnWorld` 固定世界轴、`IsOnTurret` 叠加 `TurretOffset` 并按炮塔朝向旋转，以及 `Anim.Idle.RemoveInCloak`（默认开启）在宿主进入隐形/隐显过程时终止闲置动画、恢复显形时重建，`Anim.Idle.TranslucentInCloak`（`RemoveInCloak=no` 时）在宿主隐形期间把闲置动画切为半透明并在显形后恢复，`Anim.Idle.Visibility` 按 `OWNER`/`ALLIES`/`ENEMIES`/`NONE` 关系限制该动画对本地观察者的绘制可见性），以及 `DamageSelf.WarheadAnim`（触发时按弹头播放命中动画）和 `DamageSelf.Decloak`（未开启时对隐形宿主直接扣血、不进入 `ReceiveDamage`，致死或显式开启时走正常受伤结算），`DamageSelf` 与 `BlackHole` 的 `Powered`/`DeactiveWhenCivilian` 停用门控（`BlackHole` 仍按上游先推进冷却再检查平民），以及 `GiftBox`/`Host` 的基础 `Dynamic`/`DynamicFromSource` 同时填充基础与精英礼物列表（`EliteTypes` 会被基础动态列表覆盖），`Feedback` 的 `DeactiveWhenCivilian` 平民射击者过滤，`FireSuper`（成功开火后按基础或精英 `WeaponIndex`、`Reload` 与 `ToTarget` 触发配置的超级武器，支持精英 `EliteTypes`/`EliteChances`/`EliteRealLaunch`、`Chances`/`RealLaunch`/`TriggeredTimes` 与平民停用，非 `RealLaunch` 会强制充满后按原版 `Launch` 结算）、`AutoWeapon`（`WeaponIndex` 存在时取射手主/副武器槽，否则按 `Types`/精英 `EliteTypes`、`RandomTypesNum` 与 `RandomWeights` 选武器，经 `AttachFire::FireCustomWeapon` 开火；`FireToTarget=yes` 使用宿主当前目标，默认 `FireToTarget=no` 以 `TargetFLH`（被非零 `MoveTo` 的 `FireFLH + MoveTo` 覆盖）换算出的精确世界坐标为假目标（不是格心），射程、瞄准与落点都使用该独立点目标；`FireFLH`（精英 `EliteFireFLH`）经 Kratos `AttachFire` 的 FLH 坐标解析覆盖自定义发射点，建筑只按 `PrimaryFacing` 旋转、其他单位叠加 locomotor 矩阵、ART `TurretOffset` 与炮塔差角；`IsOnTarget=yes` 改为按射手到目标方向绕目标坐标旋转该 FLH（精英 `EliteTargetFLH`/`EliteMoveTo` 覆盖目标 FLH）；`LaunchFromProjectile=yes` 且该效果由弹头（爆心坐标非零）附加时，以弹头爆心坐标作为自定义武器发射点并跳过 FLH 坐标解析（实例记录 `FromWarhead`/`WarheadLocation`）；`IsAttackerMark=yes` 时按 `ReceiverAttack` 在宿主攻击来源或来源攻击宿主之间切换射手，来源死亡则结束 AE；`ReceiverOwnBullet=no` 将弹头归属改到 AE 来源房屋而非射手房屋，`AttackFromSpawnOwner=yes` 在攻击对象存在存活母体时再以母体房屋覆盖该归属；并为每个 AE 实例按武器 ID 维护独立 ROF 计时器及 `FireOnce` 结束后移除）、`ExtraFire`（宿主成功开火时按 `ExtraFire.Primary`/`Secondary` 与 `WeaponCount>0` 的 `ExtraFire.WeaponN` 槽位映射触发额外武器，支持精英 `ElitePrimary`/`EliteSecondary`/`EliteWeaponN`、每实例每武器独立 ROF 计时器并读取武器的 `AttachFire.UseROF`/`CheckROF`、`AttachFire.CheckRange`、`AttachFire.OnlyFireInTransport`、`AttachFire.UseAlternateFLH` 与 `AttachFire.Feedback`（以自身为目标）；自定义武器开火前按 `AttachFireData` 过滤目标（`CheckAA`/`CheckAAOnly`/`CheckAG`/`CheckVersus`、`OnlyFireWhenHP`/`OnlyFireWhenTargetHP`、`AffectTerrain`/`AffectCell`、`AffectTypes`/`NotAffectTypes`、类别与所属/标记过滤），`CheckRange` 对空中目标叠加射手 `AirRangeBonus`；自定义武器仍走 `AttachFire::FireCustomWeapon` 并跳过 `TechnoClass::Fire`，因此不会递归触发 `ExtraFire`；`ExtraFire.PrimaryFLH`/`SecondaryFLH`/`WeaponNFLH` 按同一槽位规则覆盖自定义武器发射点，`PrimaryOnTarget`/`SecondaryOnTarget`/`WeaponNOnTarget` 将该 FLH 按射手到目标方向绕目标旋转，`PrimaryOnBody`/`SecondaryOnBody`/`WeaponNOnBody` 改为只沿车体朝向旋转并跳过 `TurretOffset` 与炮塔差角（`GetFLHAbsoluteCoords(..., isOnTurret = !isOnBody)`），`WeaponCount>0` 时仅使用配置的 `WeaponNFLH`；FLH 数据按上游在已启用基础 FLH 时同时初始化基础与精英并让精英覆盖精英，规则 FLH 未启用时回退到 `WhoIsShooter(pTechno)`（最外层运输载具）ART 段的 `ExtraFire.*FLH`；`UseAlternateFLH=yes` 时，运输载具内宿主按 `Passengers.IndexOf` 的 1-based 顺序（1–5）改用载具类型 ART 的 `AlternateFLH0..4` 覆盖发射 FLH，`OnTarget` 仍沿用原 FLH 选择；`AttachFire.RadialFire`/`AttachFire.RadialAngle`/`AttachFire.RadialZ` 按 `RadialFire::GetBulletVelocity` 为自定义武器的全部 `Burst` 弹生成围绕发射朝向的扇形速度（`RadialZ` 给各弹附加纵向抬升分量），未启用 `SimulateBurst` 时同帧发射全部 `Burst` 弹；启用 `SimulateBurst` 时把 `Burst>1` 的自定义武器按 `AttachFire.SimulateBurstDelay` 排队逐发释放，支持 `SimulateBurstMode` 0/1/2/3 的 FLH Y 镜像（模式 3 每步左右成对发射），每次释放前复查射手/目标存活、`CheckRange` 与 `CheckAA`）、`OverrideWeapon`（在宿主实际开火与 `Fire_Death_Weapon` 路径中，用最后一个生效 AE 的 `Types`（多候选按 `Weights` 加权并沿用 `MakeTargetPad`/`Hit` 的闭区间抽样细节）替换当前武器；支持 `Index` 限定武器槽、`Chance` 概率、精英 `EliteTypes`/`EliteWeights`/`EliteIndex`/`EliteChance` 覆盖，`UseToDeathWeapon` 仅允许死亡武器路径使用；`AttachFire::FireCustomWeapon` 的自定义武器不经 `TechnoClass::Fire`，不受替换影响）、`Broadcast`（按宿主精英状态选择基础/精英数据并受断电/平民门控）、`Deselect`（激活期间取消宿主选中并拒绝选择准入）、`Paintball`（折叠活跃状态的 `Color`/`IsHouseColor`/`ChangeColor`/`ChangeBright`/`BrightMultiplier` 与来源房屋，SHP 与 VXL 主体绘制在非狂暴、非铁幕/无敌时用其覆盖 RGB565 颜色词并按 `GetBright` 缩放亮度；`IsHouseColor` 优先使用来源房屋的激光色，缺失时退回宿主房屋）；附加前置检查实现 `PenetratesIronCurtain`（未穿透时拒绝处于生效铁幕/无敌状态的宿主）与 `AttachNeedMoney`/`ReceiverNeedMoney`（均读取来源房屋可用资金，正数要求不低于阈值、负数拒绝高于绝对值）；`Stand`（按 `Stand.Type` 在 AE 来源房屋创建替身单位，按 `Stand.Offset` 的 FLH 偏移与 `Stand.Direction` 的 16 分圆旋转放置，每帧跟随宿主实时位置与朝向并支持 `LockDirection`/`FreeDirection`；按 `SameHouse`（`ReceiverOwn` 或 `IsVirtualTurret`）同步宿主房屋，支持 `SameAmmo`、`PromoteFromMaster`/`PromoteFromSpawnOwner`；同步 `ForceAttackMaster`、`AttackSource`、`SameTarget`/`SameLoseTarget`、`Targeting` 的 LAND/AIR 限制与 `MobileFire` 的停止/警戒任务；按 `DamageFromMaster`/`DamageToMaster` 分摊来袭伤害或维修（`AllowShareRepair`），替身 `Immune` 会把伤害清零，并读取弹头 `IgnoreStandShareDamage` 跳过分摊，`UseMasterAmmo` 在替身开火时扣除宿主的 1 发弹药并重启宿主装填，`VirtualUnit` 使替身拒绝被选中，`SelectToMaster` 把对替身的选择重定向到宿主，`ExperienceToMaster` 把替身击杀所得经验按比例转给可训练宿主并跳过替身自身的原生经验结算，`ExperienceToSpawnOwner` 在宿主为生成单位及其生成者存活时把该经验（以及替身死亡武器的子弹归属）改给生成者；对选中的宿主按下 `Guard`/`Stop` 键时，其未选中、同房屋且存活的替身以及这些替身自己的替身也会各收到一条命令（`Guard` 在替身自己的当前格下达 AreaGuard，`Stop` 下达 IDLE）；`SameTilter` 按双方朝向差旋转复制宿主俯仰/横滚角并清零替身角速度，`StickOnFloor` 在宿主贴地、替身非跳飞且未下沉/坠毁时把替身拉回自身格地面，`RemoveAtSinking` 在宿主下沉时移除替身，宿主下沉或坠毁时替身清空目标并进入 Sleep；`SameMoving`（`IsTrain` 也走该分支）在宿主移动且替身锚点位置变化时，把非火车替身车体朝向对齐宿主当前朝向、按替身 `WalkRate` 周期推进其体动画帧计数并置 `StandIsMoving`，Walk 写 `IsReallyMoving`、Mech 写 `IsMoving`，宿主停下时清零这些标志；SHP 车辆绘制读取 `StandIsMoving` 跳过运动门控；建筑与非建筑替身都在生成后及每帧同步时执行 `UpdatePlacement(Remove)` 脱离格子占用列表（建筑替身走建筑 `Mark(REMOVE)` 事务释放整个多格地基；不占格、不阻挡、不进入基于格子的索敌/溅射），`SamePassengers` 按上游被整段注释的源码保持无操作；支持 `AttachEffects`/`AttachEffectsFromMaster`/`AttachEffectsFromSource`/`AttachEffectsFromSpawnOwner` 初始附加，效果结束或暂停时移除替身，宿主死亡时按 `ExplodesWithMaster` 引爆或消失，宿主为 `MissileSpawn=yes` 的火箭并在其引信爆炸时立即移除替身（`ExplodesWithMaster=no` 且 `Explodes`/`ExplodesWithRocket` 为 yes 时引爆，否则和平消失）；`Stand.Offset` 复用 `IsOnWorld`/`IsOnTurret` 的旋转规则；`Stand.ZOffset` 在 Ground 层把替身 YSort 键替换为宿主渲染坐标加 `2×ZOffset`（宿主为建筑且 `ZOffset>=0` 时再加建筑动画最大 `YSort`+16），在 Air 层将负值替身排在宿主前、非负值排在宿主后；非 `IsTrain` 的 Drive/Walk/Mech/Hover/Ship 替身显示层跟随宿主当前层（宿主换层时随同步重提交），`IsTrain` 保持自身层与普通排序）；`FootClass::GetZAdjustment` 钩子让非 `IsTrain` 替身返回宿主的 ZAdjustment，建筑宿主在 `ZOffset<0` 时加 3，否则加 `-AdjustForZ(替身 Z)`、建筑动画最小 `ZAdjust`（含炮塔槽 9）与 -14；`IsTrain` 火车车厢支持：宿主按自身 `StandTrainCabinLength`（默认 512，非正数按 512 处理）决定车厢间距，每移动超过 `min(16, 间距)` leptons 在轨迹队头记录当前坐标与朝向，记录点数量超过 `(AE 实例数+1)×间距` 时弹出队尾且不累加总里程，火车替身同步时按子项顺序共享递增的轨迹游标，从记录点中选取累计路程至少一个车厢间距的点（无记录点时退回 `Stand.Offset`），并用该点的坐标与朝向更新替身；附加火车 AE 时按 `CabinHead`/`CabinGroup` 排序子项（`CabinHead=no` 默认插到最前，`CabinHead=yes` 追加到末尾，`CabinGroup>=0` 时 `CabinHead=no` 插到首个同组项位置、`CabinHead=yes` 插到最后一个同组项位置），使各节车厢按子项顺序分占后续记录点）。

残差：其余 Kratos 效果/状态模块的键已解析进 `KratosAeType`，但运行时消费者尚未接线：
`ECM`、`Info`、`Pump`、`AntiBullet`、`Vector`、
`Immune` 的“对开火者同方无效”粒子免疫、Bullet 目标附着及 `EffectData` 的动态激活条件
（`AffectWho` 以及尚未接线模块上的 `Powered`/`DeactiveWhenCivilian` 等）；`AttachFire.SimulateBurst` 已接入，但 Kratos `TrajectoryData.ReverseVelocity`（决定初始 `FlipY` 符号）尚未解析，初始镜像恒为 `+1`；
`GiftBox` 的 `InheritPassenger`（上游 v0.2.4 仅解析/序列化并在 Host 默认值中使用，没有运行时消费者）；
`DamageReaction`/`DamageControl` 的伤害文字界面尚未接线（响应动画已按 `Anim`/`AnimFLH`/`AnimDelay` 播放）；`Revenge` 的反伤走直接伤害 follow-up 且使用 C4 弹头与忽略防御，
而非原版无弹头的 `TakeDamage(amount, crewed)`；规则键大多已读入结构但未消费，这些是后续链条。

源码：
[AttachEffectData.h](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/EffectType/AttachEffectData.h)、
[AttachEffectScript.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/EffectType/AttachEffectScript.cpp)、
[AttachEffect.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/ObjectType/AttachEffect.cpp)、
[Finder.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/Helper/Finder.cpp)、
[Weapon.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/Helper/Weapon.cpp)、
[ImmuneEffect.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/EffectType/Effect/ImmuneEffect.cpp)、
[DamageSelfEffect.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/EffectType/Effect/DamageSelfEffect.cpp)
与
[DestroySelfState.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/StateType/State/DestroySelfState.cpp)。
