---
layout: default
title: "可选的Ares伊万炸弹、绑架者和武器附加件"
lang: zh-CN
---

# 可选的Ares伊万炸弹、绑架者和武器附加件 <a id="optional-ares-ivan-bombs-abductors-and-weapon-extras"></a>

[English](../ares-ivan-bomb-abductor.md) · **简体中文** · [Deutsch](../de/ares-ivan-bomb-abductor.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


当游戏玩 Ares ([Ares](ares.md)) 时，每个版本都会按下下面的键。其他游戏会忽略它们并保留常规的 Crazy Ivan 炸弹、捕获和 FireAt 行为。

```ini
[MyBomber]                       ; rulesmd.ini WeaponType, Warhead with IvanBomb=yes
IvanBomb.Delay=200               ; fuse frames, else [CombatDamage]IvanTimedDelay
IvanBomb.Damage=300              ; else IvanDamage
IvanBomb.Warhead=SuperWH         ; else IvanWarhead; none blasts nothing
IvanBomb.DeathBomb=yes           ; on an enemy: no fuse, goes off with its carrier
IvanBomb.DeathBombOnAllies=no    ; the same on an ally of the planter
IvanBomb.DestroysBridges=yes     ; a bombed bridge-repair hut drops its bridge
IvanBomb.Detachable=yes          ; no: Engineers cannot defuse it
IvanBomb.DetonateOnSell=yes      ; a sold carrier's bomb goes off
IvanBomb.TickingSound=MyTick     ; else [AudioVisual]BombTickingSound; none silences
IvanBomb.AttachSound=MyAttach    ; else BombAttachSound
IvanBomb.Image=MYCLOCK           ; MYCLOCK.shp in place of BOMBCURS.SHP
IvanBomb.FlickerRate=8           ; else IvanIconFlickerRate
IvanBomb.CanDetonateTimeBomb=yes ; else [CombatDamage]CanDetonateTimeBomb
IvanBomb.CanDetonateDeathBomb=no ; else [CombatDamage]CanDetonateDeathBomb

[MyGrabber]                      ; WeaponType
Abductor=yes                     ; the target goes into the firer's hold
Abductor.ChangeOwner=no          ; yes: it joins the firer's house
Abductor.Temporal=no             ; yes: abduct when a warp erases it instead
Abductor.AbductBelowPercent=1.0  ; health ratio at or below which it is taken
Abductor.MaxHealth=0             ; positive: at most this much health
Abductor.Anim=WARPOUT            ; an AnimType played at the abductee

[MyGun]                          ; WeaponType
ProjectileRange=10               ; cells a Ranged= bullet may fly
ApplyDamage=                     ; yes/no: the shot carries Damage=; default
                                 ; unless IsSonic= or UseFireParticles=

[MyTank]                         ; TechnoType
ImmuneToAbduction=no
Passengers.BySize=yes            ; the hold counts Size= (abduction only here)
```

## Ares游戏中的伊万炸弹 <a id="ivan-bombs-in-ares-games"></a>

`PlantBomb` (Ares.dll 10055AE0) 会记住其炸弹上放置的武器，并且每个炸弹钩都会读取该武器的密钥而不是规则的密钥。任何 Techno 植物 (0x438E86)，以及目标单元 `(int)CellSpread` 环内每个 Techno 上的 `CellSpread` 0.5 或更多植物的弹头，但种植者 (10056AF0) 除外。Ares还更改了每种炸弹的三个库存规则：建筑物在被捕获时保留其炸弹（0x448277 在拆除后恢复），部署 MCV 或取消部署建筑物将其炸弹交给它原来的样子（10045A80），隐形播种机保留其炸弹的信用（0x725961）。飞机在第十六帧检查（0x6FA4C6）上保留非法目标。

玩家在其自身上方的单独选定载体上的引爆是 gamemd 的 ([dormant-stock-rules.md](dormant-stock-rules.md#detonating-a-bomb-on-a-click))； Ares 在 What_Action 的入口处询问它（IvanBombsA 10056D30，钩子 0x6FFEC0），所以狂暴或扭曲的载体也会回答它，跳过库存梯级（IvanBombsB 10056D70，钩子 0x6FFF9E），并且`TechnoExt::CanDetonateAttachedBomb`（100433A0）读取种植武器的`IvanBomb.CanDetonate*` 规则键。点击的狂暴和停用拒绝让它通过（0x51F1D8、0x7388EB、0x4D74EC）； VERA 的点击直接发送事件。

## 绑架者 <a id="abductors"></a>

`conductAbduction` (Ares.dll 10054A80) 运行将子弹捕捉到脚目标 (0x46920B)，然后将其子弹中和，或者运行擦除其目标 (0x71AAAC) 的扭曲。它检查类型、弹头的 CanAffectHouse、铁幕、生命值和控制点 (CanHoldPassenger 100448E0)，停止目标并将其从其团队、捕获者、俘虏、扭曲链、生成和奴隶中释放，播放动画，可能会更改其所有者，将其从地图上删除并将其添加到控制点。敞篷绑架者的盟友绑架者作为骑手登机，其命令重置为警卫（SetInOpenTransport 0x710470）。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/ares_weapon.rs`：`AresIvanBomb`和`AresAbductor`（读取器10055520，构造器100548B0）； `rules/weapon_type.rs`：`ApplyDamage` 和`ProjectileRange`； `rules/object_type.rs`：两个 TechnoType 键。 `IvanBomb.Warhead` 和 `Abductor.Anim` 在有序处理器中解析；这两个提示与其他规则声音绑定。
- `sim/bomb.rs`：植物、引信、爆炸、销售引爆、转移、时钟框架（100568C0）和引爆谓词（`bomb_detonate_action`）。 `sim/combat/fire_error.rs` 和工程师的光标并单击读取`Simulation::bomb_detachable`。
- `sim/abduction.rs`：进行绑架； `sim/passenger.rs`：它的尾巴。
- `sim/projectile.rs`：FireAt 子弹携带和消耗的射程。
- `render/selection_overlay.rs` 和 `app/presentation/ui_overlays.rs`：`IvanBomb.Image` 艺术 (0x6F523C)。

## 未涵盖 <a id="not-covered"></a>

- 在航空母舰或建筑母舰上引爆：它们的等级梯子无法到达 VERA (`app::input::context_order::self_detonates`) 中的梯级。
- 绑架生成或被奴役的单位、奴隶主的经理、运动重置和建筑物绑架者的被吸收旗帜（参见`sim/abduction.rs`）。触发事件 0x47..0x4A 位于 [ares-triggers.md](ares-triggers.md) 中。
- `Cursor.Attack`/`Cursor.AttackOutOfRange`：没有 Ares `[MouseCursors]` 表来命名游标。
- 当销售的炸弹摧毁了所售物品时，销售就停止了。
