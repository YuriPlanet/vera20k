---
layout: default
title: "可选的 Ares TechnoType 战斗和移动键"
lang: zh-CN
---

# 可选的 Ares TechnoType 战斗和移动键 <a id="optional-ares-technotype-combat-and-movement-keys"></a>

[English](../ares-techno-types.md) · **简体中文** · [Deutsch](../de/ares-techno-types.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


当游戏玩 Ares ([Ares](ares.md)) 时，每个版本都会按下下面的键。其他游戏会忽略它们，并保留常规的火箭、重新加载、粉碎、瞄准、烟雾和碰撞路径。

```ini
[MyRocket]                       ; rulesmd.ini AircraftType
Missile.Custom=yes               ; fly by the Missile.* block below
Missile.PauseFrames=0            ; the RocketStruct keys, all 0 by default
Missile.TiltFrames=60
Missile.PitchInitial=0.21        ; quarter turns
Missile.PitchFinal=0.5
Missile.TurnRate=0.05
Missile.RaiseRate=1              ; read as a float, truncated
Missile.Acceleration=0.4
Missile.Altitude=768
Missile.Damage=300
Missile.EliteDamage=400
Missile.BodyLength=256
Missile.LazyCurve=yes
Missile.Warhead=MyWH             ; else null: no explosion
Missile.EliteWarhead=MyEliteWH
Missile.Weapon=MyBlast           ; detonate this weapon instead of the warhead
Missile.EliteWeapon=MyEliteBlast
Missile.TakeOffAnim=V3TAKOFF     ; every AircraftType; none puffs nothing
Missile.TrailerAnim=V3TRAIL
Missile.TrailerSeparation=3      ; frames between trailer puffs

[MyTank]                         ; TechnoType
ReloadAmount=1                   ; rounds per Reload
EmptyReloadAmount=               ; rounds when empty, else ReloadAmount
NoAmmoAmount=0                   ; at or below this Ammo ...
NoAmmoWeapon=-1                  ; ... fire this weapon index
Gattling.Cycle=no                ; at the cap, restart at stage 0
CrushDamage=0                    ; what crushing this type costs the crusher
CrushDamage.Rookie=              ; .Veteran, .Elite by the victim's rank
CrushDamage.Warhead=             ; else [CombatDamage] C4Warhead
OmniCrusher.Aggressive=yes       ; no: no OmniCrusher charge
Berserk.ROFMultiplier=           ; else [CombatDamage] BerserkROFMultiplier
CanPassiveAquire.Guard=yes       ; no: a player's guarding unit never scans
CanPassiveAquire.Cloak=yes       ; no: not while it can cloak
CivilianEnemy=no                 ; yes: always a target, even Insignificant
Smoke.Anim=SGRYSMK1              ; damaged aircraft smoke (aircraft default)
Smoke.ChanceRed=10               ; percent per frame alive below red
Smoke.ChanceDead=80              ; percent per frame at zero health
DamageSparks=                    ; yes/no over the type's own (Cyborg) flag
CrashSpin=yes                    ; no: crash without the spin
PassengerTurret=no               ; yes: turret index = passenger count

[CombatDamage]
BerserkROFMultiplier=0.5
AutoRepel=no                     ; computer: attack whoever attacks an ally
PlayerAutoRepel=no               ; the same for a human player
```

## 火箭队 <a id="rockets"></a>

`Missile.Custom` 为 AircraftType 提供其自己的 RocketStruct（TechnoTypeExt +0x330，由构造函数 1003C710 归零并由 10040740 读取），Rocket Process、Move_To、Detonate 和 Draw_Matrix 使用它来代替规则 V3、DMisl 或 CMisl 块（挂钩 0x6622E0、0x6632F2、 0x66305A、0x6634F6）。使用`Missile.Weapon`时，撞击会引爆该武器的子弹，拥有者并瞄准火箭，而不是爆炸、光和区域伤害（0x663218）。自定义类型的生成池插槽是等待其自己的 PauseFrames 和 TiltFrames 的导弹（0x6B6D60、0x6B78F8、0x6B7A72）。每个 AircraftType 都命名自己的起飞和拖车喷口（0x66238A、0x662512、0x6627E5、0x662D85、0x6B752E）；初始化 (1003DEC0) 在第一次读取类型时按名称查找 V3TAKOFF 和 V3TRAIL，因此未注册的类型不会产生任何影响。

## 弹药、加特林机枪和战斗 <a id="ammo-gattlings-and-combat"></a>

重新加载将`ReloadAmount`（或`EmptyReloadAmount`到空计数）添加到零和`Ammo=`（10047A70，挂钩0x6FB05B），用于单位和步兵重新加载。 `NoAmmoWeapon` 在其顶部开口的手臂（10047AE0，0x6F3410）之后立即回答What_Weapon_Should_I_Use。 Ares 的加特林钩子（1004B6C0，0x70DEBA）使阶段测试读取充电值，因此在玩Ares的游戏中，每个加特林都会提前一次充电，并在上限处重新启动 `Gattling.Cycle` 类型。粉碎 Techno 会使粉碎机收到 `CrushDamage` (1004BCE0, 0x7418AA)。狂暴射击者的重新武装是`ftol(ROF * multiplier)`（1004A3D0，0x6FF28F）。对于人类玩家的 Foot on Guard，`CanPassiveAquire.*` 未从 Foot 的 Greatest_Threat 条目返回任何目标（100491E0，0x4D9920）； `CivilianEnemy` 和`AutoRepel` 跳过Evaluate_Candidate 的passive-house 和Insignificant 门（10049D00、0x6F826E）。飞机烟雾（10047B60，0x415085），损坏火花（1004B760，0x6FACD9），坠毁旋转（10049050，0x4DECAE）和乘客炮塔（1004B320，0x6F9E50）跟随他们的钥匙。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/ares_techno_type.rs`：上面的每个键和 RulesExt 全局变量，由有序规则处理器 (`native_processing`) 读取并投影到 `ObjectType::techno_combat` 上； `rules/missile_spawn.rs`：RocketStruct 阅读器和`RocketTypeExt`； `RuleSet::rocket_block`、`rocket_type_ext` 和`spawn_missile_wait_frames` 选择块。
- `sim/movement/rocket_movement.rs`和`sim/world/rocket_flight.rs`：烟雾和武器爆炸； `sim/spawn_manager.rs`：导弹槽。
- `sim/ammo.rs`、`sim/game_entity.rs`：重新加载； `sim/combat/combat_weapon.rs`：无弹药武器； `sim/combat/gattling.rs`：循环。
- `sim/movement/per_cell.rs`：挤压损坏； `sim/movement/foot_approach.rs`：OmniCrusher； `sim/combat/world_fire.rs`：狂暴的ROF； `sim/combat/greatest_threat.rs`：被动获取和CivilianEnemy，带有`sim/world/techno_ai_cloak.rs`' FootClass::IsCloakable。
- `sim/world/crash.rs`：冒烟并旋转； `sim/particles/spawn.rs`：火花； `sim/game_entity/gunner.rs`：乘客炮塔。

## 未涵盖 <a id="not-covered"></a>

- `DamageSparksParticleSystems`；其余部分在下面的第 2 部分。
- 没有 `Projectile=` 的 `Missile.Weapon`：Ares 取消引用 null BulletType；维拉没有引爆它就引爆了它。
- 零`Strength=` 类型：Ares 的烟雾和火花门将 NaN 健康比率比较为未损坏，而库存测试 VERA 一直将其计为已损坏。

## 第 2 部分：自我治疗、跌倒、运输和类型角色 <a id="part-2-self-heal-falls-transports-and-type-roles"></a>

```ini
[MyTank]                         ; TechnoType
SelfHealing.Rate=                ; minutes, else [General] RepairRate
SelfHealing.Amount=1             ; .RookieAmount, .VeteranAmount, .EliteAmount
SelfHealing.Max=100%             ; .RookieMax ...; heals up to Strength * Max + 1
SelfHealing.CombatDelay=0        ; frames a damaging hit holds the pulse off
FallRate.Parachute=1             ; FallRate step under a canopy
FallRate.NoParachute=1           ; free-fall step (stock gravity is 1.4)
FallRate.ParachuteMax=           ; else [General] ParachuteMaxFallRate
FallRate.NoParachuteMax=         ; else [General] NoParachuteMaxFallRate
AirRate=0                        ; airborne body frame every AirRate frames
NoManualUnload=no                ; the player cannot unload it
NoManualEnter=no                 ; the player cannot order passengers in
IsDesolator=                     ; DESO: yes; the deployed radiation shim
IsDesolator.RadDependant=        ; DESO: yes; read, no 3.0 consumer
IsCow=                           ; COW: yes; the biased idle roll
IsBomb=no                        ; a paradropped Foot lands as a bomb
Drain.Local=no                   ; a drained plant loses only Drain.Amount
Drain.Amount=0                   ; > 0 caps the drain, <= 0 floors it at -n
ReloadAmount=1                   ; now also a building's, on its reload clock
```

## 自愈 <a id="self-heal"></a>

GetSelfHealAmount (10044E80) 替换了 AI_Update 中的资格虚拟（钩子 0x70BE80）及其 `+1`（钩子 0x6FA743）：战斗计时器（TechnoExt+0x5C）运行时没有任何操作，库存 SelfHealing/SELF_HEAL 门，全局 `Frame % max(ftol(rate * 900), 1)`（因此每帧零速率脉冲而不是故障），最高为`SelfHealing.%sAmount`，而生命值低于`clamp(ftol(Strength * SelfHealing.%sMax) + 1, 1, Strength)`。崩溃或下沉的 techno 会跳过它自己的脉冲和 House 脉冲 (1004B820)。 ReceiveDamage 后果（1004AB50，挂钩 0x702819）启动计时器，以获得初始正命中的非零结果。股票脉冲的治疗效果高于力量，因此其原生回放（`signed_health_tests`）仅在没有Ares的情况下运行。

## 跌倒和运输 <a id="falls-and-transports"></a>

ObjectClass_Update_MaxFallRate（10049BA0，钩子 0x5F3FB2）通过 `FallRate.*`（默认 1，也是自由落体）步进每个下落的 Techno，并通过降落伞指针 (+0x88) 而不是 +84 选择手臂；一个没有 TechnoType 的对象（一个燃烧的家伙）无论哪种方式都步骤 1；股票自由落体回放（`drop_as_bomb_oracle_tests`）仅在没有Ares的情况下运行。 `AirRate`单独决定一个空中Foot的身体计数器（100493D0，钩子0x4DA8B2）。 `NoManualUnload` 使单位运输和飞机的自点击不执行任何操作（1004BEF0，0x740031；10048A90，0x417DD2），并拒绝 CanDeploySlashUnload 中的未掩埋运输（10049E70，0x700EEC）； `NoManualEnter` 拒绝乘客行（1004BEA0，0x74031A；100176E0，0x51ED8E）。

## 类型角色 <a id="type-roles"></a>

`IsDesolator` 替换部署的 Guard shim 中的`ImmuneToRadiation=`（100497C0/100497F0，钩子 0x5215F9/0x52138C）和步兵 Mission_Unload 中的 `DESO` ID（10049790，0x51F76D）； `IsCow` 替换了空闲卷中的 `COW` ID（10049740，0x51CE9A），其 EMP 臂不采取任何偏置，并让卷寄存器保持框架。 `IsBomb` 在伞降座舱盖上引发 IsABomb（10047C60，0x5F5ADD）。 `Drain.Local` 植物或排水器从 House 输出中减去有限排水量，而不是将其归零，然后永远不会保持负值（10024690/10024760，挂钩 0x508D32/0x508D4A）。医院或军械库以外的建筑物通过 TechnoClass::Reload（100478E0，钩子 0x43FE8E）重新加载，因此 `ReloadAmount` 和重新加载时钟到达库存访问立即重新填充空弹匣的位置。

## VERA20K 拥有第 2 部分 <a id="where-vera20k-owns-part-2"></a>

- `rules/ares_techno_type.rs`：上面的每个键（`self_healing`、`fall_rate`、`movement`、`roles`）。
- `sim/combat/veterancy.rs` (`ares_self_heal_amount`)、`sim/world/techno_ai.rs` (脉冲)、`sim/vehicle_theft/driver_kill.rs` (战斗计时器)。
- `sim/object_fall.rs`、`sim/game_entity.rs`、`sim/movement/parachute_descent.rs`：秋季步骤和I​​sBomb。
- `sim/animation.rs`：AirRate； `sim/deploy.rs`、`app/input/context_order.rs`：无手动卸载； `sim/world/world_orders.rs`：无需手动输入。
- `sim/world/techno_ai/mission_handlers.rs`、`sim/deploy.rs`：IsDesolator； `sim/infantry.rs`：是牛； `sim/power_system.rs`：Drain.Local； `sim/world/techno_ai/building_missions.rs`：建筑物重新加载。

## 演示键 <a id="presentation-keys"></a>

- `VoiceAirstrikeAttack`、`VoiceAirstrikeAbort` (NullableIdx<VocClass>)：第一架飞机的，然后是指示符的，替换规则空袭声音（`sim/airstrike.rs`、10048D60/10048DE0、挂钩 0x41D940/0x41D5AE）。
- `EnemyUIName`：建筑物的工具提示名称为其所有者的玩家不算作盟友，除非它监视了该建筑物（`app/input/tooltips.rs`，10015DA0，钩子0x459ED0）。
- `RadialIndicatorRadius`：建筑物的 GetSensorRange 答案（`ObjectType::building_sensor_range`，10048E60，挂钩 0x4566B0）。
- 艺术`CameoPalette`：加载时SHP浮雕的调色板（`render/sidebar_cameo_atlas.rs`，1005E390，挂钩0x6A9A2A）。

## 第 2 部分中未涵盖 <a id="not-covered-in-part-2"></a>

这些键被读取（`ResidualTypeRules` in `rules/ares_techno_type.rs`）并且没有任何东西消耗它们：

- `Carryall.Allowed`、`Carryall.SizeLimit`：VERA 没有 Carryall 手提包（挂钩 0x417D75、0x416E37）；零售没有手提包。
- `DigIn`、`DigOut`、`DigInSound`、`DigOutSound` 现已消耗 ([ares-subterranean.md](ares-subterranean.md))。
- `Convert.Deploy` 和 `InitialPayload.Types`/`.Nums` 现已被消耗 ([ares-transports.md](ares-transports.md))。
- `CanBeReversed`、`ReversedAs` 和 `Unsellable` 现已被消耗 ([ares-reverse-engineering.md](ares-reverse-engineering.md))。
- `FakeOf`：只有选择的值读出器读取它（TacticalSelection 0x731D90，钩子0x731E08），VERA不会绘制。
- `EVA.Lost` 被单位丢失提示消耗（FootClass_Destroyed 10049080，钩子 0x4D98C0；建筑物 10013F10，钩子 0x44D760；[ares-warhead-residuals.md](ares-warhead-residuals.md)）。
- `NoSelfGuardArea` 被治疗步兵自身上方的 GuardArea 消耗（10049710，钩子 0x51E748；[ares-techno-hooks.md](ares-techno-hooks.md)）。
- 非建筑技术 (0x41BE80) 的 `RadialIndicatorRadius` 和 `CameoPalette` 中的 `~~~` 剧院占位符（客串图集不是为每个剧院构建的）。
- 步兵`NoManualEnter`钩也允许Ares隧道，但未移植。
- `HunterSeeker.*` 速度和接近度以及 RulesExt `HunterSeeker*` 默认值，需要未移植的猎人飞行（挂钩 0x4CCB84..0x4D8D95）。
