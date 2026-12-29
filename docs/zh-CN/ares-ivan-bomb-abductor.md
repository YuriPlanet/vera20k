---
layout: default
title: "可选的 Ares 伊万炸弹、绑架者与武器附加项"
lang: zh-CN
---

# 可选的 Ares 伊万炸弹、绑架者与武器附加项

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

当一局游戏启用 Ares（[Ares](ares.md)）时，下面的键在每个构建里都生效。其他游戏会忽略它们，保留原版的疯狂伊文炸弹、占领与 FireAt 行为。

```ini
[MyBomber]                       ; rulesmd.ini 的 WeaponType；Warhead 带 IvanBomb=yes
IvanBomb.Delay=200               ; 引信帧数，否则取 [CombatDamage]IvanTimedDelay
IvanBomb.Damage=300              ; 否则 IvanDamage
IvanBomb.Warhead=SuperWH         ; 否则 IvanWarhead；none 则什么都不炸
IvanBomb.DeathBomb=yes           ; 对敌人：不设引信，随载体一起起爆
IvanBomb.DeathBombOnAllies=no    ; 对安放者的盟友同样处理
IvanBomb.DestroysBridges=yes     ; 被装炸弹的修桥小屋会放下它那座桥
IvanBomb.Detachable=yes          ; no：工程师无法拆除
IvanBomb.DetonateOnSell=yes      ; 卖掉载体时炸弹起爆
IvanBomb.TickingSound=MyTick     ; 否则 [AudioVisual]BombTickingSound；none 静音
IvanBomb.AttachSound=MyAttach    ; 否则 BombAttachSound
IvanBomb.Image=MYCLOCK           ; 用 MYCLOCK.shp 代替 BOMBCURS.SHP
IvanBomb.FlickerRate=8           ; 否则 IvanIconFlickerRate
IvanBomb.CanDetonateTimeBomb=yes ; 否则 [CombatDamage]CanDetonateTimeBomb
IvanBomb.CanDetonateDeathBomb=no ; 否则 [CombatDamage]CanDetonateDeathBomb

[MyGrabber]                      ; WeaponType
Abductor=yes                     ; 目标进入开火者的货舱
Abductor.ChangeOwner=no          ; yes：加入开火者的阵营
Abductor.Temporal=no             ; yes：改为在传送抹除目标时实施绑架
Abductor.AbductBelowPercent=1.0  ; 生命比例低于或等于该值时被劫走
Abductor.MaxHealth=0             ; 正数：生命至多这么多
Abductor.Anim=WARPOUT            ; 在被绑架者处播放的 AnimType

[MyGun]                          ; WeaponType
ProjectileRange=10               ; Ranged= 子弹最多可飞行的格数
ApplyDamage=                     ; yes/no：射击是否携带 Damage=；取默认
                                 ; 除非 IsSonic= 或 UseFireParticles=

[MyTank]                         ; TechnoType
ImmuneToAbduction=no
Passengers.BySize=yes            ; 货舱按 Size= 计数（只有绑架走这里）
```

## Ares 游戏里的伊万炸弹

`PlantBomb`（Ares.dll 10055AE0）会把安放时用的武器记在炸弹上，之后每个炸弹钩子都优先读该武器的键，而不是规则里的键。任何科技对象都能安放（0x438E86）；而 `CellSpread` 不小于 0.5 的弹头，会在目标格 `(int)CellSpread` 环内除安放者以外的每个科技对象上安放一枚（10056AF0）。Ares 还改了与炸弹有关的三条原版规则：建筑被占领时保留其炸弹（0x448277 跳过拆除继续执行），部署中的 MCV 或取消部署的建筑会把炸弹交给它变成的对象（10045A80），隐形的安放者仍保留炸弹的击杀记功（0x725961）。Phobos 还让登上运输工具的安放者保留它（0x5F530B）：只有他死亡才会失去。飞机在第十六帧的那次检查中保留非法目标（0x6FA4C6）。

玩家对单独选中、位于自身之上的载体执行引爆，走的是 gamemd 的流程（[dormant-stock-rules.md](dormant-stock-rules.md#detonating-a-bomb-on-a-click)）；Ares 在 What_Action 入口处就询问此事（IvanBombsA 10056D30，钩子 0x6FFEC0），所以狂暴中或被传送的载体也会有这个回答，并跳过原版的检查档位（IvanBombsB 10056D70，钩子 0x6FFF9E）；同时 `TechnoExt::CanDetonateAttachedBomb`（100433A0）读的是安放武器的 `IvanBomb.CanDetonate*`，而不是规则键。点击流程中针对狂暴与停用状态的拒绝会让它放行（0x51F1D8、0x7388EB、0x4D74EC）；VERA 的点击则直接发送事件。

## 绑架者

`conductAbduction`（Ares.dll 10054A80）在两种情况下运行：子弹被弹开到 Foot 目标上（0x46920B），随后该子弹被中和；或者传送抹除了它的目标（0x71AAAC）。它会检查类型、弹头的 CanAffectHouse、铁幕、生命值与货舱（CanHoldPassenger 100448E0），停住目标并把它从小队、捕获者、俘虏、传送链、生成物与奴隶关系中释放，播放动画，可能改变其所有者，再把它移出地图并放进货舱。敞篷绑架者劫走的盟友会作为乘骑登车，其命令重置为 Guard（警戒，SetInOpenTransport 0x710470）。

## VERA20K 的归属

- `rules/ares_weapon.rs`：`AresIvanBomb` 与 `AresAbductor`（读取器 10055520，构造函数 100548B0）；`rules/weapon_type.rs`：`ApplyDamage` 与 `ProjectileRange`；`rules/object_type.rs`：两个 TechnoType 键。`IvanBomb.Warhead` 与 `Abductor.Anim` 在有序处理器里解析；两个提示音与其他规则音效一起绑定。
- `sim/bomb.rs`：安放、引信、爆炸、出售时起爆、转移、时钟帧（100568C0）以及引爆判定（`bomb_detonate_action`）。`sim/combat/fire_error.rs` 与工程师的光标和点击都会读 `Simulation::bomb_detachable`。
- `sim/abduction.rs`：conductAbduction；`sim/passenger.rs`：它的货舱收尾部分。
- `sim/projectile.rs`：FireAt 子弹携带并消耗的射程。
- `render/selection_overlay.rs` 与 `app/presentation/ui_overlays.rs`：`IvanBomb.Image` 的美术（0x6F523C）。

## 未涵盖

- 对飞机或建筑载体执行引爆：它们的类继承链在 VERA 里到不了那个档位（`app::input::context_order::self_detonates`）。
- 对生成物或被奴役单位的绑架、奴隶主的管理器、移动器重置，以及建筑绑架者的 Absorbed 标志（见 `sim/abduction.rs`）。触发事件 0x47..0x4A 在 [ares-triggers.md](ares-triggers.md)。
- `Cursor.Attack`/`Cursor.AttackOutOfRange`：没有 Ares 的 `[MouseCursors]` 表可供光标取名。
- 出售时炸弹若炸毁了被出售对象，出售就到此为止。
