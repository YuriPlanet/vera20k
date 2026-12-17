---
layout: default
title: Kratos 扩展支持
lang: zh-CN
---

# Kratos 兼容

VERA20K 正在用 Rust 原生移植 [Kratos PP](https://github.com/ChrisLv-CN/KratosPP) ——
《尤里的复仇》的 C++ 扩展。和 Ares 一样，每个构建（包括发布构建）都内置此扩展。默认的 Auto 设置会根据游戏数据决定是否启用。

## Kratos 开关

当一局游戏的规则、美术（ART）、模式或地图里含有只有 Kratos 读取器才会读的键时，Kratos 在这局
游戏中生效（`src/rules/kratos_switch.rs`）。卧倒射击点取自规则、模式和地图覆盖后的最终步兵 Image，其 ART 键随处理后的规则一起保存；专属 AnimType ART 键（`Damage.InitDelay`、`Damage.KillByCreater`、`Warhead.PlayAnim`、`Weapon.AllowDamage`、`WakeAnimOnWater`、`ExpireAnimOnWater`）在规则投影之后安装 ART 注册表时读取，只要 `[General] Kratos=` 和启动设置没有直接决定开关，它们仍可让 Auto 启用；启动规则也会扫描固定的 ART 快照，使联机规则摘要和规则部件在对局安装 ART 注册表前就采用同一答案。开关结果存入规则集，所以存档、回放和联机中的每一方都能从
同一份文件得到同一答案。判定用的键会写入日志，例如
`Kratos plays in this game: [GI] PrimaryCrawlingFLH is a Kratos key`，模组作者据此能看出原因。

如果同一个键也被原版（stock）、Ares 或 Phobos 的读取器读过，它就不会开启 Kratos：Kratos 读取器
和 Phobos 一样复用这些读取器，而两个扩展都读的键对双方都不算数。原版数据里没有任何 Kratos 键，
所以原版对局的表现与原版游戏一致。

`RuleSet::kratos()` 就是 sim 和表现层读取的唯一答案。还没有任何已移植功能读取的 Kratos 键不会
开启开关，因此只往 INI 里加一个键本身不会改变游戏。

## Kratos 设置

Kratos PP 没有总开关：安装 `Kratos.dll` 就会启用它，连默认值一起。VERA 没有 DLL，因此开关沿用 NPatch 的三层：游戏数据总开关 `[General] Kratos=`、下方的启动设置，以及上面的自动键检测。

```ini
[General]
Kratos=yes
```

`[General] Kratos=` 是数据总开关。`yes` 即使没有 Kratos 键也按默认值启用 Kratos；`no` 即使有键也保持关闭；缺省时由键决定。该键只是普通读取，因此它本身的存在从不会开启 Kratos；当它作出决定时，日志会点名它。

选项界面的扩展页提供启动设置：VERA.INI 的 `[VERA] Kratos=Auto|On|Off`。

- **Auto**（默认）：由游戏数据决定（上面的键）。
- **On**：每局都启用 Kratos，因此只依赖 Kratos 默认值（比如卧倒时 `Z=20`）的模组，不写键也能拿到。
- **Off**：一律不启用；Kratos 键不生效，Kratos 模组按原版读。

模组也可以在 `mod.ini` 里写 `[Extensions] Kratos=yes`，让本次启动启用 Kratos，等同于模组自带该扩展；
玩家设置为 Off 时 VERA 会拒绝该模组，并提示如何重新开启。该设置和 Ares 的一样在启动时读取，
并随对局加载的规则一起保存，所以存档、回放和联机各方得到同一答案。

## 卧倒射击点

Kratos PP v0.2.4 会调整最终规则为 `Fearless=no` 的步兵的枪口坐标。下面三个键应写在步兵最终
`Image=` 对应的 ART 段中。任意一个都能让 Auto 启用 Kratos。

```ini
[GI]
PrimaryCrawlingFLH=20,0,20
ElitePrimaryCrawlingFLH=30,0,20
SecondaryCrawlingFLH=0,0,20
```

三个数依次表示前后、左右和高度偏移，单位是 lepton。站立时读取主武器或副武器对应的站姿坐标。
卧倒坐标省略时，沿用站姿的前后和左右偏移，高度取 20。达到精英等级后，即便仍在使用普通武器，
也会采用精英坐标。

精英副武器是个特例。v0.2.4 在两种姿态下都读取 `EliteSecondaryFireFLH`，显式填写的高度在卧倒时
仍然生效。省略该键时，卧倒采用 `SecondaryFireFLH` 的前后和左右偏移，高度取 20。
`EliteSecondaryCrawlingFLH` 在此版本中无效。这些设置只作用于武器槽 0 和 1。
[上游 ART 读取代码](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/TechnoType/CrawlingFLHData.h#L19-L39)

VERA 按射手自身的姿态计算枪口位置，弹丸起点、枪口动画和开火音效都使用这一坐标。
同类型步兵可以独立站立或卧倒。[上游姿态和等级判定](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/TechnoType/CrawlingFLH.cpp#L17-L90)

## 只打空中的抛射体

在 `[ProjectileType]`（抛射体类型）段写 `AAOnly=yes`，该抛射体就拒绝朝不在空中的目标开火：

```ini
[MissileAA]
AA=yes
AAOnly=yes
```

Kratos 把这个检查放在 `TechnoClass_CanFire` 钩子（`0x6FC339`，拒绝时返回 `0x6FCB7E` =
ILLEGAL）：三者同时成立才拒绝——目标不在空中；开火者的 `LandTargeting` 不为 `1`（即 `Land_Not_OK`，
原版对陆地目标本就拒绝）；抛射体带 `AA=yes`。没有 `AA=yes` 时该键不起作用，与 Kratos 一致
（[源码](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/TechnoType/Status/CanFireCheck.cpp)）。

VERA 把这个键读进 `ProjectileType::aa_only`，在 `sim::combat::fire_error` 里与同一个钩子的
Phobos、Ares 分支并列判定。它只是原版已有类型上的一个开关，所以放在该类型的读取器里，
而不是单独开一个模块。

## 武器金钱门控

在 `[WeaponType]` 写 `NoMoneyNoTalk`，开火阵营的资金不够就无法开火；写负数则是「钱太多就不
打」，超过该数值的绝对值时拒绝：

```ini
[GoldShell]
NoMoneyNoTalk=1000
```

同一段写 `DontNeedMoney=yes` 跳过该检查。数值在每次请求开火时读取，所以阵营攒够钱后下一次
尝试就能开火。

Kratos 在 `TechnoStatus::CanFire_CheckWeapon` 里做这件事，运行于 `TechnoClass::CanFire`
钩子（`0x6FC339`，拒绝返回 `0x6FCB7E` = ILLEGAL），并且它的 AE 也能提供该数值
（`src/Ext/TechnoType/Status/CanFireCheck.cpp`）。VERA 在 `kratos_read` 里读取这两个武器键，
并在 `sim::combat::fire_error` 中与同一钩子的其它分支并列判定。Kratos
AttachEffect 的 `NoMoneyNoTalk` 也会提供这一数值：武器自身未写 `NoMoneyNoTalk`
时，读取开火者 AE 折叠后的最大值。

## 动画伤害接管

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

残差：与 Phobos 同用时，Phobos 的 `0x423CC7` 钩子会跳过 Kratos 的 `0x423CD5` 落水钩子，因此 Kratos 的自定义落水尾流／水花选择不会生效，VERA 退回原版落水表现（见下方 Phobos 残差）。Kratos 开启时会跳过 Phobos 的子弹弹头多动画路径只创建一个动画，VERA 也是如此。预更新计时器／创建者状态只在动画类型是伤害候选时运行，因此通过 `Next=` 从非候选动画切换成候选动画时，该状态从新类型第一次更新才初始化，而不是从创建时开始。

## 允许 AI 攻击友军

`[CombatDamage] AllowAIAttackFriendlies=`（布尔值，默认 no）会让电脑阵营在
`TechnoClass::AI_Update` 中不再强制清掉友军目标。它不会让索敌扫描主动选择友军，只是让已经
选中的友军目标保留下来。

```ini
[CombatDamage]
AllowAIAttackFriendlies=yes
```

Kratos 在 `CombatDamageData` 中定义该值（`src/Ext/Common/CommonStatus.h`，默认 false），并在
`0x6FA45D` 钩住 `TechnoClass_Update_NotHuman_ClearTarget_Stand`
（`src/Hooks/StandExtHook.cpp`）。开关开启时跳到 `0x6FA472`，跳过电脑阵营友军目标丢弃末尾的
`Assign_Target(NULL)`（`0x006FA30C..0x006FA46C`）。VERA 在 `rules::kratos_ai_attack_friendlies`
中读取该键（位于 `kratos_read` 内，因此 Auto 下其存在会启用 Kratos），并在
`world::techno_ai::allied_target_drop_step` 中跳过丢弃步骤。同一钩子里的 Kratos Stand
条件尚未移植。

## 碎片落水、动画伤害与 VXL 碎片

Kratos 改变了弹跳动画落到水面时的行为，并用 `Explosion_Damage` 接管落地动画的伤害；它也改变了 VXL 碎片的产生方式。`[CombatDamage]` 的 `AllowDamageIfDebrisHitWater=`、`AllowAnimDamageTakeOverByKratos=`，`[AudioVisual]` 的 `AllowMakeVoxelDebrisByKratos=`，以及 ART 中的 `WakeAnimOnWater=`、`ExpireAnimOnWater=`、`Weapon.AllowDamage=`、`Warhead.PlayAnim=` 都能在 Auto 下启用 Kratos；`Weapon=` 和 `Damage.Delay=` 与 Ares 共用键名，单独出现不会选中 Kratos。

```ini
[CombatDamage]
AllowDamageIfDebrisHitWater=yes
AllowAnimDamageTakeOverByKratos=yes

[AudioVisual]
AllowMakeVoxelDebrisByKratos=yes

[MET]
WakeAnimOnWater=WAKE
ExpireAnimOnWater=SPLASH
Weapon=MYWEAPON
Weapon.AllowDamage=no
Warhead.PlayAnim=no
```

`AllowDamageIfDebrisHitWater=`（默认 yes）允许落水的动画按 `Explosion_Damage` 的规则造成伤害（默认用动画自身的 `Damage=` 和 `Warhead=`，也可以走下面的 `Weapon=` 路径），伤害来源为落地动画所属阵营，且不带弹头闪光。设为 `no` 时，Kratos 的落水分支仍会选择下方的水面与溅落动画，但不会调用伤害接管。`AllowAnimDamageTakeOverByKratos=`（默认 yes）控制 `Explosion_Damage` 接管：水面分支（`0x423CD5`）只有在它和 `AllowDamageIfDebrisHitWater=` 同时开启时才接管伤害；干燥地面分支（`0x423E7B`）只检查它，开启时接管，关闭时回到原版落地伤害逻辑。关闭任一开关都不影响水面 wake/splash 的生成。开启 Phobos 时，Phobos 的落水钩子先执行（`0x423CC7` 会跳过 Kratos 的 `0x423CD5`），因此这两个 Kratos 落水设置不生效。上游此时由 Phobos 的 `AnimType` 落水键（`ExplodeOnWater=`、`WakeAnim=`、`SplashAnims=`、`SplashAnims.PickRandom=`）接管，但 VERA 目前只移植了 `VoxelAnimType` 上的同名键，尚未移植 Phobos 的 `AnimType`/`AnimClass` 落水路径，所以在 VERA 中同时开启 Phobos 会退回原版落水表现；这是已知残差。

`WakeAnimOnWater=` 和 `ExpireAnimOnWater=` 写在 `[AnimType]` 的 ART 段中。`none` 或空值恢复原版回退（`[General] Wake=` 与 `[CombatDamage] SplashList=` 的对应项），未知动画名不播放动画，也不回退。Kratos 即使对 `IsMeteor=yes` 也会播放水面动画，两个生成的动画都继承落地动画的所属阵营，溅落动画抬高 3 lepton。这两个键仅凭 ART 也能在 Auto 下启用 Kratos。

Kratos 在 `0x469C46`（Phobos 关闭时）为弹头 `AnimList=`/`SplashList=` 选中的动画设置归属：`Owner=` 取弹丸保留的发射阵营；发射单位在引爆时仍存活时，还把该单位记为动画的 `pCreater`。后续落地 `Explosion_Damage` 会把这个仍存活的 `pCreater` 作为攻击者对象传给范围伤害或 `Weapon=` 弹丸（`pCreater` 已死亡时按 Kratos 的 `IsDead` 规则丢弃）；开火者已死亡但弹丸保留了发射阵营时，动画仍保留所属阵营。

`Explosion_Damage` 主要使用 ART 的 `Damage=`、`Warhead=`，并支持 Kratos 的 `Weapon=`、`Weapon.AllowDamage=` 与 `Warhead.PlayAnim=`：

- `Weapon=` 通过 `WeaponTypeClass::Find` 按名称查找**已注册**的武器，不会新建武器类型；找不到武器、缺少 `Warhead=` 或缺少 `Projectile=` 时会记录警告并直接返回，不回退到动画自身的 `Warhead=` 分支。
- 默认伤害来自动画的 `Damage=`；`Weapon.AllowDamage=yes` 时改用武器的 `Damage=`。初始伤害为 0 且没有启用 `Weapon.AllowDamage=` 时直接返回。武器路径以落地动画的所属阵营为来源，并以仍存活的 `pCreater` 作为攻击者对象，触发一次弹头引爆（`Bright` 取落地闪光与武器 `Bright` 的或），不执行动画自身的范围伤害分支。
- 没有 `Weapon=` 时，按动画的 `Warhead=` 和伤害执行范围伤害，来源为落地动画所属阵营、仍存活的 `pCreater` 为攻击者对象；水面落地的弹头闪光关闭，干燥地面开启。`Warhead.PlayAnim=yes` 时再按 `SelectDamageAnimation` 选择并生成弹头动画，该动画不带所属阵营。

`AllowMakeVoxelDebrisByKratos=`（默认 yes）让 Kratos 的 `PlayExpandDebirs` 接管单位死亡（`0x702299` 钩子）和弹头爆炸（`0x469D5C` 钩子，仅弹头有 `DebrisTypes=` 时）的 VXL 碎片。碎片总数为两端包含的 `RandomRanged(MinDebris, MaxDebris)`；负的最小值按 0 处理，最大值小于最小值时提升到最小值。`DebrisTypes[i]` 与 `DebrisMaximums[i]` 按较短列表配对：

- 最大值之和不超过总数时，先按每个类型的原始最大值（负值按 0 个生成）生成所有有类型的碎片，余量为 `总数 - 原始最大值之和`，从 `[General] MetallicDebris=` 中均匀抽取，生成金属动画并归属死亡或开火阵营；因此负上限会增大金属余量；
- 最大值之和大于总数时，每次按 `DebrisMaximums[i]` 作为权重（非正值按权重 1）抽取类型；某个索引第一次被抽中时无条件生成一个该类型碎片，即使其上限为 0 或负数；之后最多生成到该类型的原始上限，达到上限后的抽取重试同一轮。

单位钩子会带着同一份总数回到原版的 SHP 碎片分支，因此带 `DebrisAnims=` 的类型仍会播放这些动画。弹头路径仅在 Phobos 关闭且 `DebrisTypes=` 非空时接管，否则走 Phobos 或原版分支。开启 Phobos 时，其 `0x469D1A` 弹头钩子会跳过包含 Kratos `0x469D5C` 钩子的原版代码块；单位死亡仍由 Kratos 在共享的 `0x702299` 钩子处接管（位于 Phobos 的运输载具跳过之后）。源码：
[AnimExtHook.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Hooks/AnimExtHook.cpp)、
[AnimStatus.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/AnimType/AnimStatus.cpp)、
[AnimDamageData.h](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/AnimType/AnimDamageData.h)、
[ExpandAnimsManager.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/Common/ExpandAnimsManager.cpp)、
[TechnoExtHook.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Hooks/TechnoExtHook.cpp) 与
[BulletExtHook.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Hooks/BulletExtHook.cpp)。

未移植项：Kratos 的 SHP 碎片归属钩子（`0x7024B0`、`0x70256C`、`0x469EB4`）尚未接入，因此原版 SHP 碎片不带所属阵营。已接入的动画归属钩子包括 `0x423991`（BounceAnim）、`0x423E75`（ExpireAnim）、`0x423F8C`（Spawns）、`0x4242E1`（TrailerAnim）与 `0x469C46`（弹头动画的 Owner 与 `pCreater`）。若某个畸形列表的正上限之和不足以凑满总数，重试会在有限次数后停止，而不会无限循环；负上限造成的金属余量溢出也有有限上限。

## AttachEffectTypes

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
  `AffectShooter=` 与 `AffectInAir=` 在 `MapClass::DamageArea` 钩子（`0x489280`）按距离顺序处理；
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
距离排序与 `MaxAttachTechno` 上限）；`Teleport`（按 `MoveTo`/`Offset` 的朝向 FLH 偏移、`RangeMin`/`RangeMax`、`Distance`、`Delay`、`ClearTarget` 与 `TriggeredTimes` 直接传送宿主）、`Scatter`（首次把 `MoveToFLH` 换算为目标格，之后推送散射 follow-up）、`BlackHole`（按 `Range`/精英 `EliteRange`/过滤/距离排序把非宿主单位逐帧拉向宿主，支持 `CaptureSpeed`、`FullAirspace`/`ClearTarget`）、`GiftBox`（宿主死亡或血量降到 `OpenWhenHealthPercent` 时按 `Delay`/`RandomDelay` 延迟，按 `Types`/`RandomType`/权重、`Chances`、`Nums`、`Dynamic`/`DynamicFromSource` 生成礼物单位，支持 `OnlyOpenWhenMarks`、精英 `EliteTypes` 切换并在精英切换时重算延迟、`RandomRange` 随机格投送与 `RandomRange<=0` 强制宿主格、`Remove`/`Explodes` 销毁、`HealthNumber`/`InheritHealthNumber`/`IsTransform` 血量继承与变换强制继承、`InheritExp`/`InheritAmmo`/`InheritROF`/`InheritAE`（含 `RemoveEffects` 与幸存 AE 迁移）、`ForceMission`、`InheritTarget`（目标可攻击时同步目标与任务）、`RealCoords`（按宿主坐标即建筑地基中心投送）、`RandomToEmptyCell`/`EmptyCell` 的占格检查与无空闲格回退宿主格、无远程目标时散射、以及同步宿主选中状态）；`Host`（复用同一生成通道，并按 `HostData` 强制 `Remove=no`、`Destroy=no`、`EmptyCell=yes`、默认 `RandomRange=1` 且关闭乘员/ROF/弹药/AE 继承）和 `DestroyAnim`（宿主死亡时按 `Types`/`Random` 播放配置动画）和 `AttackBeacon`（按 `Rate`/`TriggeredTimes` 扫描范围内的待命/警戒单位，按基础或 `EliteData` 的 `Types`/`Nums`/`Rate`/`RangeMin`/`RangeMax`/`Force`/`Count`/`TargetToCell` 与总 `Count` 限制令其将攻击目标设为宿主或宿主格，给被招募单位写入 `AttackBeaconRecruited` 标记并在其下次开火后清除强制目标，缺省只招募同房屋且平民宿主停用；按 3D 距离 leptons 与空中单位 0.5 倍缩放判定范围，并用 `SelectWeapon` + 弹头护甲倍率 + `GetFireError` 的 `CanAttack` 精确筛选候选）和 `Animation`（开始时播放 `ActiveAnim`、受击时播放 `HitAnim`、持续播放 `IdleAnim` 并在效果结束时同步销毁、结束时播放 `DoneAnim`，支持 `Offset` 按宿主朝向旋转、`IsOnWorld` 固定世界轴、`IsOnTurret` 叠加 `TurretOffset` 并按炮塔朝向旋转，以及 `Anim.Idle.RemoveInCloak`（默认开启）在宿主进入隐形/隐显过程时终止闲置动画、恢复显形时重建，`Anim.Idle.TranslucentInCloak`（`RemoveInCloak=no` 时）在宿主隐形期间把闲置动画切为半透明并在显形后恢复，`Anim.Idle.Visibility` 按 `OWNER`/`ALLIES`/`ENEMIES`/`NONE` 关系限制该动画对本地观察者的绘制可见性），以及 `DamageSelf.WarheadAnim`（触发时按弹头播放命中动画）和 `DamageSelf.Decloak`（未开启时对隐形宿主直接扣血、不进入 `ReceiveDamage`，致死或显式开启时走正常受伤结算），`DamageSelf` 与 `BlackHole` 的 `Powered`/`DeactiveWhenCivilian` 停用门控（`BlackHole` 仍按上游先推进冷却再检查平民），以及 `GiftBox`/`Host` 的基础 `Dynamic`/`DynamicFromSource` 同时填充基础与精英礼物列表（`EliteTypes` 会被基础动态列表覆盖），`Feedback` 的 `DeactiveWhenCivilian` 平民射击者过滤，`FireSuper`（成功开火后按基础或精英 `WeaponIndex`、`Reload` 与 `ToTarget` 触发配置的超级武器，支持精英 `EliteTypes`/`EliteChances`/`EliteRealLaunch`、`Chances`/`RealLaunch`/`TriggeredTimes` 与平民停用，非 `RealLaunch` 会强制充满后按原版 `Launch` 结算）、`AutoWeapon`（`WeaponIndex` 存在时取射手主/副武器槽，否则按 `Types`/精英 `EliteTypes`、`RandomTypesNum` 与 `RandomWeights` 选武器，经 `AttachFire::FireCustomWeapon` 开火；`FireToTarget=yes` 使用宿主当前目标，默认 `FireToTarget=no` 以 `TargetFLH`（被非零 `MoveTo` 的 `FireFLH + MoveTo` 覆盖）换算出的精确世界坐标为假目标（不是格心），射程、瞄准与落点都使用该独立点目标；`FireFLH`（精英 `EliteFireFLH`）经 Kratos `AttachFire` 的 FLH 坐标解析覆盖自定义发射点，建筑只按 `PrimaryFacing` 旋转、其他单位叠加 locomotor 矩阵、ART `TurretOffset` 与炮塔差角；`IsOnTarget=yes` 改为按射手到目标方向绕目标坐标旋转该 FLH（精英 `EliteTargetFLH`/`EliteMoveTo` 覆盖目标 FLH）；`LaunchFromProjectile=yes` 且该效果由弹头（爆心坐标非零）附加时，以弹头爆心坐标作为自定义武器发射点并跳过 FLH 坐标解析（实例记录 `FromWarhead`/`WarheadLocation`）；`IsAttackerMark=yes` 时按 `ReceiverAttack` 在宿主攻击来源或来源攻击宿主之间切换射手，来源死亡则结束 AE；`ReceiverOwnBullet=no` 将弹头归属改到 AE 来源房屋而非射手房屋，`AttackFromSpawnOwner=yes` 在攻击对象存在存活母体时再以母体房屋覆盖该归属；并为每个 AE 实例按武器 ID 维护独立 ROF 计时器及 `FireOnce` 结束后移除）、`ExtraFire`（宿主成功开火时按 `ExtraFire.Primary`/`Secondary` 与 `WeaponCount>0` 的 `ExtraFire.WeaponN` 槽位映射触发额外武器，支持精英 `ElitePrimary`/`EliteSecondary`/`EliteWeaponN`、每实例每武器独立 ROF 计时器并读取武器的 `AttachFire.UseROF`/`CheckROF`、`AttachFire.CheckRange`、`AttachFire.OnlyFireInTransport`、`AttachFire.UseAlternateFLH` 与 `AttachFire.Feedback`（以自身为目标）；自定义武器开火前按 `AttachFireData` 过滤目标（`CheckAA`/`CheckAAOnly`/`CheckAG`/`CheckVersus`、`OnlyFireWhenHP`/`OnlyFireWhenTargetHP`、`AffectTerrain`/`AffectCell`、`AffectTypes`/`NotAffectTypes`、类别与所属/标记过滤），`CheckRange` 对空中目标叠加射手 `AirRangeBonus`；自定义武器仍走 `AttachFire::FireCustomWeapon` 并跳过 `TechnoClass::Fire`，因此不会递归触发 `ExtraFire`；`ExtraFire.PrimaryFLH`/`SecondaryFLH`/`WeaponNFLH` 按同一槽位规则覆盖自定义武器发射点，`PrimaryOnTarget`/`SecondaryOnTarget`/`WeaponNOnTarget` 将该 FLH 按射手到目标方向绕目标旋转，`PrimaryOnBody`/`SecondaryOnBody`/`WeaponNOnBody` 改为只沿车体朝向旋转并跳过 `TurretOffset` 与炮塔差角（`GetFLHAbsoluteCoords(..., isOnTurret = !isOnBody)`），`WeaponCount>0` 时仅使用配置的 `WeaponNFLH`；FLH 数据按上游在已启用基础 FLH 时同时初始化基础与精英并让精英覆盖精英，规则 FLH 未启用时回退到 `WhoIsShooter(pTechno)`（最外层运输载具）ART 段的 `ExtraFire.*FLH`；`UseAlternateFLH=yes` 时，运输载具内宿主按 `Passengers.IndexOf` 的 1-based 顺序（1–5）改用载具类型 ART 的 `AlternateFLH0..4` 覆盖发射 FLH，`OnTarget` 仍沿用原 FLH 选择；`AttachFire.RadialFire`/`AttachFire.RadialAngle`/`AttachFire.RadialZ` 按 `RadialFire::GetBulletVelocity` 为自定义武器的全部 `Burst` 弹生成围绕发射朝向的扇形速度（`RadialZ` 给各弹附加纵向抬升分量），未启用 `SimulateBurst` 时同帧发射全部 `Burst` 弹；启用 `SimulateBurst` 时把 `Burst>1` 的自定义武器按 `AttachFire.SimulateBurstDelay` 排队逐发释放，支持 `SimulateBurstMode` 0/1/2/3 的 FLH Y 镜像（模式 3 每步左右成对发射），每次释放前复查射手/目标存活、`CheckRange` 与 `CheckAA`）、`OverrideWeapon`（在宿主实际开火与 `Fire_Death_Weapon` 路径中，用最后一个生效 AE 的 `Types`（多候选按 `Weights` 加权并沿用 `MakeTargetPad`/`Hit` 的闭区间抽样细节）替换当前武器；支持 `Index` 限定武器槽、`Chance` 概率、精英 `EliteTypes`/`EliteWeights`/`EliteIndex`/`EliteChance` 覆盖，`UseToDeathWeapon` 仅允许死亡武器路径使用；`AttachFire::FireCustomWeapon` 的自定义武器不经 `TechnoClass::Fire`，不受替换影响）、`Broadcast`（按宿主精英状态选择基础/精英数据并受断电/平民门控）、`Deselect`（激活期间取消宿主选中并拒绝选择准入）、`Paintball`（折叠活跃状态的 `Color`/`IsHouseColor`/`ChangeColor`/`ChangeBright`/`BrightMultiplier` 与来源房屋，SHP 与 VXL 主体绘制在非狂暴、非铁幕/无敌时用其覆盖 RGB565 颜色词并按 `GetBright` 缩放亮度；`IsHouseColor` 优先使用来源房屋的激光色，缺失时退回宿主房屋）；附加前置检查实现 `PenetratesIronCurtain`（未穿透时拒绝处于生效铁幕/无敌状态的宿主）与 `AttachNeedMoney`/`ReceiverNeedMoney`（均读取来源房屋可用资金，正数要求不低于阈值、负数拒绝高于绝对值）；`Stand`（按 `Stand.Type` 在 AE 来源房屋创建替身单位，按 `Stand.Offset` 的 FLH 偏移与 `Stand.Direction` 的 16 分圆旋转放置，每帧跟随宿主实时位置与朝向并支持 `LockDirection`/`FreeDirection`；按 `SameHouse`（`ReceiverOwn` 或 `IsVirtualTurret`）同步宿主房屋，支持 `SameAmmo`、`PromoteFromMaster`/`PromoteFromSpawnOwner`；同步 `ForceAttackMaster`、`AttackSource`、`SameTarget`/`SameLoseTarget`、`Targeting` 的 LAND/AIR 限制与 `MobileFire` 的停止/警戒任务；按 `DamageFromMaster`/`DamageToMaster` 分摊来袭伤害或维修（`AllowShareRepair`），替身 `Immune` 会把伤害清零，并读取弹头 `IgnoreStandShareDamage` 跳过分摊，`UseMasterAmmo` 在替身开火时扣除宿主的 1 发弹药并重启宿主装填，`VirtualUnit` 使替身拒绝被选中，`SelectToMaster` 把对替身的选择重定向到宿主，`ExperienceToMaster` 把替身击杀所得经验按比例转给可训练宿主并跳过替身自身的原生经验结算，`ExperienceToSpawnOwner` 在宿主为生成单位及其生成者存活时把该经验（以及替身死亡武器的子弹归属）改给生成者；宿主的 `Guard`/`Stop` 命令会转发给未选中、同房屋且存活的替身（`Guard` 在替身自己的当前格下达 AreaGuard，`Stop` 下达 IDLE）；`SameTilter` 按双方朝向差旋转复制宿主俯仰/横滚角并清零替身角速度，`StickOnFloor` 在宿主贴地、替身非跳飞且未下沉/坠毁时把替身拉回自身格地面，`RemoveAtSinking` 在宿主下沉时移除替身，宿主下沉或坠毁时替身清空目标并进入 Sleep；`SameMoving`（`IsTrain` 也走该分支）在宿主移动且替身锚点位置变化时，把非火车替身车体朝向对齐宿主当前朝向、按替身 `WalkRate` 周期推进其体动画帧计数并置 `StandIsMoving`，Walk 写 `IsReallyMoving`、Mech 写 `IsMoving`，宿主停下时清零这些标志；SHP 车辆绘制读取 `StandIsMoving` 跳过运动门控；建筑与非建筑替身都在生成后及每帧同步时执行 `UpdatePlacement(Remove)` 脱离格子占用列表（建筑替身走建筑 `Mark(REMOVE)` 事务释放整个多格地基；不占格、不阻挡、不进入基于格子的索敌/溅射），`SamePassengers` 按上游被整段注释的源码保持无操作；支持 `AttachEffects`/`AttachEffectsFromMaster`/`AttachEffectsFromSource`/`AttachEffectsFromSpawnOwner` 初始附加，效果结束或暂停时移除替身，宿主死亡时按 `ExplodesWithMaster` 引爆或消失，宿主为 `MissileSpawn=yes` 的火箭并在其引信爆炸时立即移除替身（`ExplodesWithMaster=no` 且 `Explodes`/`ExplodesWithRocket` 为 yes 时引爆，否则和平消失）；`Stand.Offset` 复用 `IsOnWorld`/`IsOnTurret` 的旋转规则；`Stand.ZOffset` 在 Ground 层把替身 YSort 键替换为宿主渲染坐标加 `2×ZOffset`（宿主为建筑且 `ZOffset>=0` 时再加建筑动画最大 `YSort`+16），在 Air 层将负值替身排在宿主前、非负值排在宿主后；非 `IsTrain` 的 Drive/Walk/Mech/Hover/Ship 替身显示层跟随宿主当前层（宿主换层时随同步重提交），`IsTrain` 保持自身层与普通排序）；`FootClass::GetZAdjustment` 钩子让非 `IsTrain` 替身返回宿主的 ZAdjustment，建筑宿主在 `ZOffset<0` 时加 3，否则加 `-AdjustForZ(替身 Z)`、建筑动画最小 `ZAdjust`（含炮塔槽 9）与 -14；`IsTrain` 火车车厢支持：宿主按自身 `StandTrainCabinLength`（默认 512，非正数按 512 处理）决定车厢间距，每移动超过 `min(16, 间距)` leptons 在轨迹队头记录当前坐标与朝向，记录点数量超过 `(AE 实例数+1)×间距` 时弹出队尾且不累加总里程，火车替身同步时按子项顺序共享递增的轨迹游标，从记录点中选取累计路程至少一个车厢间距的点（无记录点时退回 `Stand.Offset`），并用该点的坐标与朝向更新替身；附加火车 AE 时按 `CabinHead`/`CabinGroup` 排序子项（`CabinHead=no` 默认插到最前，`CabinHead=yes` 追加到末尾，`CabinGroup>=0` 时 `CabinHead=no` 插到首个同组项位置、`CabinHead=yes` 插到最后一个同组项位置），使各节车厢按子项顺序分占后续记录点）。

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

## 原作者与项目

VERA20K 用 Rust 重新实现行为，不加载 `Kratos.dll`，也不重新分发 Kratos 二进制；每个已移植的
功能都按代码旁注明的 Kratos 源码翻译。

本产品包含 Kratos PP 作者开发的软件。

[Kratos PP](https://github.com/ChrisLv-CN/KratosPP) 是 **DPKratos** 的 C++ 移植版，作者
**双杀步枪（ChrisLv_CN）**（开发者），策划 **艾木魁（M.Kenosis）**，测试 **冲冲冲14782**。
它构建在 **Xkein** 的 [DynamicPatcher](https://github.com/Xkein/YRDynamicPatcher) 之上，
并鸣谢 Ares 与 Phobos 的开发者。Kratos PP 以 LGPLv3 授权
（[许可证](https://github.com/YuriPlanet/vera20k/blob/main/LICENSES/KratosPP.txt)），
VERA20K 的 GPLv3 组合作品保留该许可证。

本页所述功能对应的原作者：

- 卧倒射击点（`CrawlingFLH`）— **双杀步枪（ChrisLv_CN）**，
  `src/Ext/TechnoType/CrawlingFLH.cpp` 与 `CrawlingFLHData.h`。
- 只打空中的抛射体（`AAOnly`）— **双杀步枪（ChrisLv_CN）**，
  `src/Ext/TechnoType/Status/CanFireCheck.cpp`。
- 武器金钱门控（`NoMoneyNoTalk`）— **双杀步枪（ChrisLv_CN）**，
  `src/Ext/TechnoType/Status/CanFireCheck.cpp`。
- 动画伤害接管（`AllowAnimDamageTakeOverByKratos`、`Damage.*`、`Warhead.PlayAnim`、
  `Weapon.AllowDamage`）— **双杀步枪（ChrisLv_CN）**，`src/Ext/AnimType/AnimStatus.cpp`、
  `src/Ext/Helper/Status.cpp`、`src/Hooks/AnimExtHook.cpp` 与 `src/Hooks/BulletExtHook.cpp`。
- 允许 AI 攻击友军（`AllowAIAttackFriendlies`）— **双杀步枪（ChrisLv_CN）**，
  `src/Ext/Common/CommonStatus.h` 与 `src/Hooks/StandExtHook.cpp`。
- 碎片落水、动画伤害与 VXL 碎片（`AllowDamageIfDebrisHitWater`、`AllowAnimDamageTakeOverByKratos`、
  `WakeAnimOnWater`、`ExpireAnimOnWater`、`Weapon.AllowDamage`、`Warhead.PlayAnim`、
  `AllowMakeVoxelDebrisByKratos`）— **双杀步枪（ChrisLv_CN）**，
  `src/Hooks/AnimExtHook.cpp`、`src/Ext/AnimType/AnimStatus.cpp`、`src/Ext/AnimType/AnimDamageData.h`、
  `src/Hooks/TechnoExtHook.cpp`、`src/Hooks/BulletExtHook.cpp`
  与 `src/Ext/Common/ExpandAnimsManager.cpp`。
- AttachEffectTypes 核心与部分效果模块 — **双杀步枪（ChrisLv_CN）**，
  `src/Ext/EffectType/AttachEffectData.h`、`src/Ext/ObjectType/AttachEffect.cpp`、
  `src/Ext/Helper/Finder.cpp`、`src/Ext/Helper/Weapon.cpp`、
  `src/Ext/EffectType/Effect/ImmuneEffect.cpp`、`DamageSelfEffect.cpp` 与
  `src/Ext/StateType/State/DestroySelfState.cpp`。

## VERA20K 移植署名

各扩展功能的 Rust 移植由 VERA20K 贡献者以合并的 pull request 完成；下面用 GitHub 用户名
标注每个链条对应的合并 PR 作者：

- **1372704087** — Kratos 的逐局开关、卧倒射击点（`CrawlingFLH`）、只打空中的抛射体
  （`AAOnly`）、武器金钱门控（`NoMoneyNoTalk`）、动画伤害接管、允许 AI 攻击友军
  （`AllowAIAttackFriendlies`），以及碎片落水与 VXL 碎片
  （`AllowDamageIfDebrisHitWater`、`WakeAnimOnWater`、`ExpireAnimOnWater`、
  `AllowMakeVoxelDebrisByKratos`）。

## 添加一个功能

已移植的功能把它的键放在 `kratos_read` 里读取，这些读取会被标记为 Kratos 读取器；开关只统计没有
被其它读取器读到的键。键名、默认值和钳制值来自 Kratos PP 以及 Kratos 所钩子的 `gamemd.exe`，
不是凭清单猜的；原生地址写在 Rust 代码旁。没有该键的游戏保持原版路径。

### 一个功能一个模块

每项功能的键、默认值和判定都放在 `src/rules/<ext>_<feature>.rs`，测试放在同目录的
`<ext>_<feature>_tests.rs`。读取逻辑遵循 Kratos 对应的 `Read` 方法，模拟在用到该值时调用此模块的判定。

例如，`kratos_crawling_flh.rs` 对应 `Ext/TechnoType/CrawlingFLHData.h`。读取器把两组坐标写入
`WeaponOffsets.crawling` 和 `WeaponOffsets.elite_crawling`。`get_weapon_record` 通过借用这两个字段
的视图调用 `flh(slot, elite, prone)`。玩家存档的布局记录字段名、类型和顺序，因此这两个字段保留原来的
名称、类型和顺序。

类型数据保存在共享的 `RuleSet` 中，即使场上有两万个单位，同一类型的单位也共用一组偏移量。
