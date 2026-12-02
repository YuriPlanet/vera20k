---
layout: default
title: "可选的 Ares TechnoType 战斗与移动键"
lang: zh-CN
---

# 可选的 Ares TechnoType 战斗与移动键

对局按 Ares 运行时（[Ares](ares.md)），每个构建都会使用下面的键。其他对局忽略它们，保留原版火箭、装填、碾压、瞄准、烟雾与坠毁路径。

```ini
[MyRocket]                       ; rulesmd.ini 的 AircraftType
Missile.Custom=yes               ; 按下面的 Missile.* 块飞行
Missile.PauseFrames=0            ; RocketStruct 的键，默认全为 0
Missile.TiltFrames=60
Missile.PitchInitial=0.21        ; 四分之一圈
Missile.PitchFinal=0.5
Missile.TurnRate=0.05
Missile.RaiseRate=1              ; 按浮点读取，取整
Missile.Acceleration=0.4
Missile.Altitude=768
Missile.Damage=300
Missile.EliteDamage=400
Missile.BodyLength=256
Missile.LazyCurve=yes
Missile.Warhead=MyWH             ; 否则为空：不爆炸
Missile.EliteWarhead=MyEliteWH
Missile.Weapon=MyBlast           ; 改为引爆该武器，而非弹头
Missile.EliteWeapon=MyEliteBlast
Missile.TakeOffAnim=V3TAKOFF     ; 任意 AircraftType；none 则不喷烟
Missile.TrailerAnim=V3TRAIL
Missile.TrailerSeparation=3      ; 尾迹烟团之间的帧数

[MyTank]                         ; TechnoType
ReloadAmount=1                   ; 每次装填的发数
EmptyReloadAmount=               ; 空弹时的发数，否则用 ReloadAmount
NoAmmoAmount=0                   ; 等于或低于此 Ammo 时……
NoAmmoWeapon=-1                  ; ……发射该索引的武器
Gattling.Cycle=no                ; 到顶后从第 0 档重新开始
CrushDamage=0                    ; 碾压该类型时碾压者承受多少
CrushDamage.Rookie=              ; 按受害者等级取 .Veteran、.Elite
CrushDamage.Warhead=             ; 否则用 [CombatDamage] C4Warhead
OmniCrusher.Aggressive=yes       ; no：不发起 OmniCrusher 冲锋
Berserk.ROFMultiplier=           ; 否则用 [CombatDamage] BerserkROFMultiplier
CanPassiveAquire.Guard=yes       ; no：玩家处于警戒的单位永不扫描
CanPassiveAquire.Cloak=yes       ; no：可隐形时不扫描
CivilianEnemy=no                 ; yes：即使 Insignificant 也总是目标
Smoke.Anim=SGRYSMK1              ; 受损飞行器的烟雾（飞行器默认）
Smoke.ChanceRed=10               ; 红血时每帧存活的百分比
Smoke.ChanceDead=80              ; 生命为零时每帧的百分比
DamageSparks=                    ; yes/no，覆盖类型自身的（Cyborg）标志
CrashSpin=yes                    ; no：坠毁时不旋转
PassengerTurret=no               ; yes：炮塔索引 = 乘员数

[CombatDamage]
BerserkROFMultiplier=0.5
AutoRepel=no                     ; 电脑：攻击任何攻击盟友者
PlayerAutoRepel=no               ; 人类玩家同样
```

## 火箭

`Missile.Custom` 让某个 AircraftType 拥有自己的 RocketStruct（TechnoTypeExt +0x330，由构造函数 `1003C710` 清零、由 `10040740` 读取），`Rocket Process`、`Move_To`、`Detonate` 与 `Draw_Matrix` 用它代替规则里的 V3、DMisl 或 CMisl 块（钩子 `0x6622E0`、`0x6632F2`、`0x66305A`、`0x6634F6`）。带 `Missile.Weapon` 时，命中会引爆该武器的一发子弹，其所有者与目标就是这枚火箭，而不是原来的爆炸、光照与范围伤害（`0x663218`）。自定义类型的生成池槽位，是等待自身 `PauseFrames` 加 `TiltFrames` 的导弹（`0x6B6D60`、`0x6B78F8`、`0x6B7A72`）。每个 AircraftType 都自己命名起飞与尾迹烟团（`0x66238A`、`0x662512`、`0x6627E5`、`0x662D85`、`0x6B752E`）；`Initialize`（`1003DEC0`）在该类型首次读取时按名查找 `V3TAKOFF` 与 `V3TRAIL`，因此没有注册名字的类型不喷烟。

## 弹药、加特林与战斗

每次装填给 `ReloadAmount`（空弹时给 `EmptyReloadAmount`），结果被夹在零与 `Ammo=` 之间（`10047A70`，钩子 `0x6FB05B`），作用于单位与步兵的装填。`NoAmmoWeapon` 在其敞篷分支之后紧接着回答 `What_Weapon_Should_I_Use`（`10047AE0`，`0x6F3410`）。Ares 的加特林钩子（`1004B6C0`，`0x70DEBA`）让档位判定读取充能值，因此在运行 Ares 的对局里，每门加特林都会早一次充能升档，`Gattling.Cycle` 类型到顶后从第 0 档重开。碾压一个科技对象时，碾压者会承受它的 `CrushDamage`（`1004BCE0`，`0x7418AA`）。狂暴发射者的重新武装是 `ftol(ROF * multiplier)`（`1004A3D0`，`0x6FF28F`）。对处于警戒的人类玩家步兵，`CanPassiveAquire.*` 会让步兵的 `Greatest_Threat` 入口不返回目标（`100491E0`，`0x4D9920`）；`CivilianEnemy` 与 `AutoRepel` 会跳过 `Evaluate_Candidate` 的被动阵营门与 Insignificant 门（`10049D00`，`0x6F826E`）。飞行器烟雾（`10047B60`，`0x415085`）、受击火花（`1004B760`，`0x6FACD9`）、坠毁旋转（`10049050`，`0x4DECAE`）与乘员炮塔（`1004B320`，`0x6F9E50`）各自按对应键行事。

## VERA20K 的归属

- `rules/ares_techno_type.rs`：上面所有键与 RulesExt 全局值，由有序规则处理器（`native_processing`）读取，并投影到 `ObjectType::techno_combat`；`rules/missile_spawn.rs`：RocketStruct 读取器与 `RocketTypeExt`；`RuleSet::rocket_block`、`rocket_type_ext` 与 `spawn_missile_wait_frames` 负责选择块。
- `sim/movement/rocket_movement.rs` 与 `sim/world/rocket_flight.rs`：烟团与武器引爆；`sim/spawn_manager.rs`：导弹槽位。
- `sim/ammo.rs`、`sim/game_entity.rs`：装填；`sim/combat/combat_weapon.rs`：NoAmmoWeapon；`sim/combat/gattling.rs`：循环档位。
- `sim/movement/per_cell.rs`：碾压伤害；`sim/movement/foot_approach.rs`：OmniCrusher；`sim/combat/world_fire.rs`：狂暴射速；`sim/combat/greatest_threat.rs`：被动索敌与 CivilianEnemy，配合 `sim/world/techno_ai_cloak.rs` 的 `FootClass::IsCloakable`。
- `sim/world/crash.rs`：烟雾与旋转；`sim/particles/spawn.rs`：火花；`sim/game_entity/gunner.rs`：乘员炮塔。

## 未涵盖

- `DamageSparksParticleSystems`；其余见下面的第 2 部分。
- 带 `Missile.Weapon` 但没有 `Projectile=`：Ares 会解引用空的 BulletType；VERA 在没有它的情况下引爆。
- `Strength=` 为零的类型：Ares 的烟雾与火花门把 NaN 生命比当作未受损，而 VERA 保留的原版判定把它算作受损。

## 第 2 部分：自愈、坠落、运输与类型角色

```ini
[MyTank]                         ; TechnoType
SelfHealing.Rate=                ; 分钟，否则用 [General] RepairRate
SelfHealing.Amount=1             ; .RookieAmount、.VeteranAmount、.EliteAmount
SelfHealing.Max=100%             ; .RookieMax ……；最多回复到 Strength * Max + 1
SelfHealing.CombatDelay=0        ; 一次致伤命中后压制脉冲的帧数
FallRate.Parachute=1             ; 伞盖下的 FallRate 步长
FallRate.NoParachute=1           ; 自由落体步长（原版重力为 1.4）
FallRate.ParachuteMax=           ; 否则用 [General] ParachuteMaxFallRate
FallRate.NoParachuteMax=         ; 否则用 [General] NoParachuteMaxFallRate
AirRate=0                        ; 每 AirRate 帧换一次空中体帧
NoManualUnload=no                ; 玩家不能手动卸载它
NoManualEnter=no                 ; 玩家不能命令乘员进入
IsDesolator=                     ; DESO：yes；部署后的辐射垫片
IsDesolator.RadDependant=        ; DESO：yes；已读取，3.0 无消费者
IsCow=                           ; COW：yes；带偏置的待机抽取
IsBomb=no                        ; 伞降的步兵落地时视为炸弹
Drain.Local=no                   ; 被抽干的电厂只损失 Drain.Amount
Drain.Amount=0                   ; > 0 时给抽干封顶，<= 0 时以 -n 为下限
ReloadAmount=1                   ; 现在建筑也用它，按自身的装填时钟
```

## 自愈

`GetSelfHealAmount`（`10044E80`）替换了资格虚函数（钩子 `0x70BE80`）以及它在 `AI_Update` 里的 `+1`（钩子 `0x6FA743`）：战斗计时器（TechnoExt+0x5C）运行时完全不回复；先过原版的 `SelfHealing`/`SELF_HEAL` 门；再按全局 `Frame % max(ftol(rate * 900), 1)` 触发（因此速率取零时每帧都触发，而不是出错）；生命低于 `clamp(ftol(Strength * SelfHealing.%sMax) + 1, 1, Strength)` 时，最多回复 `SelfHealing.%sAmount`。正在坠毁或下沉的科技对象会同时跳过自身与阵营的脉冲（`1004B820`）。`ReceiveDamage` 的后续处理（`1004AB50`，钩子 `0x702819`）在初始为正的命中产生非零结果时启动计时器。原版脉冲会把生命治到超过 `Strength`，因此它的原生回放（`signed_health_tests`）只在没有 Ares 时运行。

## 坠落与运输

`ObjectClass_Update_MaxFallRate`（`10049BA0`，钩子 `0x5F3FB2`）按 `FallRate.*`（默认 1，自由落体亦然）推进每个下落的科技对象，并按降落伞指针（+0x88）而不是 +84 选择分支；没有 TechnoType 的对象（例如着火的步兵）两种情况下都按 1 推进；原版自由落体回放（`drop_as_bomb_oracle_tests`）只在没有 Ares 时运行。`AirRate` 单独决定空中步兵的躯体计数（`100493D0`，钩子 `0x4DA8B2`）。`NoManualUnload` 让单位运输载具与飞行器的自身点击不产生动作（`1004BEF0`，`0x740031`；`10048A90`，`0x417DD2`），并在 `CanDeploySlashUnload` 里拒绝未进掩体的运输载具（`10049E70`，`0x700EEC`）；`NoManualEnter` 拒绝乘员行（`1004BEA0`，`0x74031A`；`100176E0`，`0x51ED8E`）。

## 类型角色

`IsDesolator` 在部署后的 Guard 垫片中替换 `ImmuneToRadiation=`（`100497C0`/`100497F0`，钩子 `0x5215F9`/`0x52138C`），并在步兵 `Mission_Unload` 中替换 `DESO` ID（`10049790`，`0x51F76D`）；`IsCow` 在待机抽取中替换 `COW` ID（`10049740`，`0x51CE9A`），其 EMP 分支不加偏置，并让抽取寄存器保留帧号。`IsBomb` 在伞降伞盖处置起 IsABomb（`10047C60`，`0x5F5ADD`）。带 `Drain.Local` 的电厂或耗电器会从阵营输出中减去受限的耗电，而不是把它归零，因此输出不再停留在负值（`10024690`/`10024760`，钩子 `0x508D32`/`0x508D4A`）。医院与军械库之外的建筑通过 `TechnoClass::Reload` 装填（`100478E0`，钩子 `0x43FE8E`），因此 `ReloadAmount` 与装填时钟也会作用到它；原版的访问会立刻补满空弹匣。

## VERA20K 拥有第 2 部分

- `rules/ares_techno_type.rs`：上面所有键（`self_healing`、`fall_rate`、`movement`、`roles`）。
- `sim/combat/veterancy.rs`（`ares_self_heal_amount`）、`sim/world/techno_ai.rs`（脉冲）、`sim/vehicle_theft/driver_kill.rs`（战斗计时器）。
- `sim/object_fall.rs`、`sim/game_entity.rs`、`sim/movement/parachute_descent.rs`：坠落步长与 IsBomb。
- `sim/animation.rs`：AirRate；`sim/deploy.rs`、`app/input/context_order.rs`：NoManualUnload；`sim/world/world_orders.rs`：NoManualEnter。
- `sim/world/techno_ai/mission_handlers.rs`、`sim/deploy.rs`：IsDesolator；`sim/infantry.rs`：IsCow；`sim/power_system.rs`：Drain.Local；`sim/world/techno_ai/building_missions.rs`：建筑装填。

<a id="presentation-keys"></a>
## 表现层键

- `VoiceAirstrikeAttack`、`VoiceAirstrikeAbort`（`NullableIdx<VocClass>`）：先用第一架飞行器的，再用指示者的，替换规则里的空袭语音（`sim/airstrike.rs`，`10048D60`/`10048DE0`，钩子 `0x41D940`/`0x41D5AE`）。
- `EnemyUIName`：当建筑的所有者不把某玩家视为盟友时，该玩家看到的建筑提示名；除非他渗透过该建筑（`app/input/tooltips.rs`，`10015DA0`，钩子 `0x459ED0`）。
- `RadialIndicatorRadius`：建筑的 `GetSensorRange` 返回值（`ObjectType::building_sensor_range`，`10048E60`，钩子 `0x4566B0`）。
- 美术 `CameoPalette`：SHP 建造图标加载时使用的调色板（`render/sidebar_cameo_atlas.rs`，`1005E390`，钩子 `0x6A9A2A`）。

## 第 2 部分未涵盖

这些键会被读取（`rules/ares_techno_type.rs` 中的 `ResidualTypeRules`），但没有任何消费者：

- `Carryall.Allowed`、`Carryall.SizeLimit`：VERA 没有 Carryall 吊运（钩子 `0x417D75`、`0x416E37`）；原版没有 Carryall。
- `DigIn`、`DigOut`、`DigInSound`、`DigOutSound` 现已被消费（[ares-subterranean.md](ares-subterranean.md)）。
- `Convert.Deploy` 与 `InitialPayload.Types`/`.Nums` 现已被消费（[ares-transports.md](ares-transports.md)）。
- `CanBeReversed`、`ReversedAs` 与 `Unsellable` 现已被消费（[ares-reverse-engineering.md](ares-reverse-engineering.md)）。
- `FakeOf`：只有选中项的数值读出会读它（`TacticalSelection` `0x731D90`，钩子 `0x731E08`），而 VERA 不绘制该读出。
- `EVA.Lost` 由单位损失提示消费（`FootClass_Destroyed` `10049080`，钩子 `0x4D98C0`；建筑 `10013F10`，钩子 `0x44D760`；[ares-warhead-residuals.md](ares-warhead-residuals.md)）。
- `NoSelfGuardArea` 由治疗步兵对自身的 `GuardArea` 消费（`10049710`，钩子 `0x51E748`；[ares-techno-hooks.md](ares-techno-hooks.md)）。
- 非建筑科技对象的 `RadialIndicatorRadius`（`0x41BE80`），以及 `CameoPalette` 里的 `~~~` 地形占位符（建造图标图集不按地形分别构建）。
- 步兵的 `NoManualEnter` 钩子还会放行 Ares 隧道，尚未移植。
- `HunterSeeker.*` 的速度与接近距离，以及 RulesExt 的 `HunterSeeker*` 默认值，需要尚未移植的猎手飞行（钩子 `0x4CCB84..0x4D8D95`）。
