---
layout: default
title: "可选的Ares泰矿、矿石和收割机"
lang: zh-CN
---

# 可选的Ares泰矿、矿石和收割机 <a id="optional-ares-tiberium-ore-and-harvesters"></a>

[English](../ares-tiberium.md) · **简体中文** · [Deutsch](../de/ares-tiberium.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


当游戏玩Ares ([Ares](ares.md)) 时，每个构建都会让每个 `[Tiberiums]` 类型选择其伤害、治疗和连锁反应爆炸，使物体受到伤害、治愈、溢出并留下泰矿（并死成内脏），使 `ChainReaction=yes` 矿石爆炸，调整每种类型的收割机扫描，并让精炼厂将矿石存储在筒仓 (`Refinery.UseStorage`) 中。其他游戏保留库存矿物 Anim.Start (`0x00424CE0`)、Apply_area_damage Explodes tail (`0x0048A2D9`)、UnitClass::Death_Explosion (`0x00738680`)、Mission_Harvest 和奴隶矿工扫描。

```ini
[General]
TiberiumDamageEnabled=yes      ; Foot objects take damage on tiberium (no)
TiberiumHealEnabled=yes        ; TiberiumHeal= types heal in tiberium (no)
OverlayExplodeThreshold=50     ; Explodes= overlays need this damage (0)
RepairStopOnInsufficientFunds=no ; a broke human repair stays on (yes)
SmallVisceroid=VISC_SML        ; stock key: what a tiberium death becomes
LargeVisceroid=VISC_LRG        ; stock key: what two small ones merge into
TiberiumTransmogrify=40        ; stock key: its percent chance
[CombatDamage]
TiberiumExplosive=yes          ; stock key, now a harvester blast (needs Explosion=)
TiberiumExplosiveWarhead=HE    ; the blast's warhead (none)
[AudioVisual]
TiberiumExplosiveAnim=TWLT070  ; played at the blast (none)
[CrateRules]
RandomCrateMoney=900           ; Money crate top-up range
[TIB01]                        ; any tiberium [OverlayTypes] entry
ChainReaction=yes              ; stock key, now a chain-reacting cell
; map [Basic] TiberiumDeathToVisceroid=no turns the visceroid off (yes)

[Cruentus]                     ; any [Tiberiums] type
Damage=7                       ; else max(Power / 10, 1)
Warhead=TIBWH                  ; else C4Warhead
Heal.Step=5                    ; also Heal.IStep (infantry), Heal.UStep
Heal.Delay=0.02                ;   (units); else repair step, TiberiumHeal
ExplosionDamage=40             ; mineral anim blast, else
ExplosionWarhead=HE            ;   TiberiumExplosionDamage / C4Warhead
Debris.Chance=33               ; percent chance of a Debris anim (33)

[HARV]                         ; any TechnoType
TiberiumProof=no               ; default: all but infantry are proof
TiberiumRemains=yes            ; default: TiberiumHeal= with HealEnabled
TiberiumSpill=yes              ; a dying non-building spills its load
TiberiumTransmogrify=40        ; else [General]TiberiumTransmogrify
Harvester.LongScan=20          ; cells; also ShortScan, ScanCorrection
Harvester.TooFarDistance=8     ; cells
Harvester.KickDelay=200        ; frames; negative never kicks
[GAREFN]                       ; any refinery (or slave miner)
Refinery.UseStorage=yes        ; raw ore goes into the House's silos (no)
TiberiumSpill=yes              ; its destruction spills the store too
[General]
Message.SilosNeeded=MSG:Silos  ; read; its print is a client residual
```

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/ares_tiberium.rs`：TiberiumExt（`ExtMap.LoadFromINI @ 100508D0`，每个到达`TiberiumClass::ReadINI`出口，在处理类型的每次传递中保留），它的getter（`100507A0..100508B0`），RulesExt全局变量（`LoadBeforeTypeData @ 1002AB60`）和TechnoTypeExt键（`1003DFB0`）；弹头和动画只能查找读取。库存`Power=`、`[General]TiberiumHeal`、`TiberiumTransmogrify`（由`1002C990`清零）、`[CombatDamage]TiberiumExplosive`和TechnoType `TiberiumHeal=`在游戏中以Ares方式读取。 `RandomCrateMoney` 和`RepairStopOnInsufficientFunds` 与`rules/native_processing.rs` 中的其他RulesExt 控件一起使用。
- `sim/anim_class.rs`：矿物Start的`Debris.Chance`抽签（`10050D50`，钩`424DD3`）及其`ExplosionDamage`/`ExplosionWarhead`（`10050DA0`，钩`424EC5`）。
- `sim/combat/world_receiver.rs`：`OverlayExplodeThreshold`（`1002C8E0`，钩`48A2D9`）； ReceiveDamage 杀伤臂中的`TiberiumSpill`（`1004AEC0`、钩子`702200`）和`TiberiumRemains`（`1004B050`、钩子`702216`）通过`sim/ares_tiberium.rs`。
- `sim/ares_tiberium.rs`：脚部伤害（`10049280`，钩子`4D85E4`，来自`FootClass::Per_Cell_Process`），脚部治疗（`10014BA0`，钩子`4DA53E`，来自TechnoAI之后的脚部AI）和泰矿爆炸（`1004BD90`，钩子`738749`，`Death_Explosion`的`Explosion=`块内：一个单位没有`Explosion=`条目永远不会爆炸）。泰矿是通过 `Simulation::increase_tiberium_cells` 放置的，实时地图的 `CellClass::IncreaseTiberium @ 0x00487190` 泰矿箱也使用。
- `sim/miner/`：`Harvester.*` 替换 Mission_Harvest 中的规则扫描（`1004D640`、`1004D680`、`1004D6D0`、`1004D710`）和跳过的 Dock= 循环（`1004D6C0`、hook `73E66D`）； `sim/slave_manager.rs`从属矿工扫描并启动延迟（`1004D3F0..1004D5F0`）。
- `sim/crates/effects.rs`：RandomCrateMoney（`1002C8A0`，钩`48248D`）； `sim/production/production_repair.rs`：修复资金不足时停止（`10014630`，挂钩`4509B4`）。
- `sim/ares_tiberium.rs`：泰矿死亡内脏（`TechnoExt::SpawnVisceroid @ 100468B0`，来自`10049280`）：一组`[General] SmallVisceroid`（由`RulesTypeReferences`发布）在一次`RandomRanged(0, 99) < TiberiumTransmogrify`抽签后在死者脚的GetCoords处为中立国的房屋生成，除非有一个单位持有该牢房。它需要地图的`[Basic] TiberiumDeathToVisceroid`（场景+0x34B3，`Read_INI_Basic @ 0x00689E90`），`Set_Defaults @ 0x00683610`重置为**true**； `ScenarioSession` 保留它（当 false 时保存并散列）。 Retail 的 `TiberiumTransmogrify=40` 和 `SmallVisceroid=VISC_SML` 在 mod 设置 `TiberiumDamageEnabled=yes` 后就可以实现此功能。
- `sim/visceroid.rs`：合并（`UnitClass_UpdatePosition_Visceroid @ 1004C530`，钩`0x739F21`，在Per_Cell_Process的到达臂中）。 gamemd 的 UpdateVisceroid 将一个小内脏发送到另一个，并让它进入那个人的单元格 ([dormant-stock-rules.md](dormant-stock-rules.md#visceroids))；到达那里后，探索者离开游戏，而另一个则通过裸露的类型商店变成全力的`[General] LargeVisceroid`（由`RulesTypeReferences`发布）：就像在Ares中一样，其房屋的类型计数不会转移到新类型。
- `sim/ares_tiberium.rs`：`CellChainReact` (`10050DD0`)，`CellChainReaction__Request @ 0x00489270` 处库存 RET 的Ares身体。密度为 2+ 的 `ChainReaction=yes` 泰伯利亚细胞与 `RandomRanged(0, 99) < 5 * density` 发生反应，失去一半的密度，为 `4 * Power * loss` 播放 ExplosionWarhead 的伤害动画，并将 `Power * loss` 处理为 Apply_area_damage（泰伯利亚未受影响），在密集邻居上延迟种子 `INVISO` 动画（80%，`RandomRanged(15, 120)`），以及一个完全生长的细胞重新注册以实现增长（`AddToGrowthQueue @ 0x007235A0`）。调用者：Apply_area_damage 的散布走在单元的 Reduce_Tiberium（`DamageArea_ChainReaction`、`10051000`、hook `48964F`、`combat/world_receiver.rs collect_area`）、SpawnsTiberium 地形死亡（`0x0071BACD`，同一文件）和波浪单元尾部（`0x0075F44A..0x0075F45F`、`world/mod.rs`）之前。零售没有`ChainReaction=yes`泰伯利亚覆盖层。

- `sim/ares_tiberium_storage.rs`：炼油厂储存。 `AresTiberiumStorage`，保存在每个House的钱包（`sim/economy.rs`）中，拥有House商店（`+0x2FC`）和每个游戏内建筑物的商店（`+0x33C`）； Limbo 将建筑物的商店交还给`BuildingStorage`，其艺术（炼油厂层，`SiloDamage=` 框架）在众议院持有账本时读取账本。 `TechnoExt::DepositTiberium @ 10044230` 取代了炼油厂付款（`miner::pay_refinery_owner`：单位卸载，挂钩`73E4A2`，以及从机的`RefineTiberium @ 100461B0`，挂钩`522D75`）：净化器奖金，没有`Refinery.UseStorage`，通过Add_Credits 支付`ftol(amount * Value * IncomeMult)` 现金的原始金额，任何炼油厂**无分数**； `UseStorage` 精炼厂将原始金额交给 `GiveTiberium`，Ares 的 `10024290`（钩子 `4F9610`）使：得分 `ftol(amount * 5)`；一个战役或人类House将其地图上的`Storage=`建筑物按House+68顺序填充至可用容量（`+0x310`减去存储的总数；其余部分丢失），任何其他House都需要现金。一个开关就可以让商店活跃起来：游戏的金钱采用Ares形式（`RuleSet::ares_form`），存款、销售支出、合并、提款、溢出和下面的筒仓小马都要求它。每个版本还移植读取商店的库存武器，这在商店保持空的游戏中没有任何改变：Spend_Money 的流失（`0x004F97DD..0x004F9925`，每个 `ftol(Value * IncomeMult)` 的单个单位，多余的部分作为余额），Available_Money 的 `GetTotalAsInt(+0x2FC) * IncomeMult`（`0x004F6990`，`0x006C9600`），Added_To_Game 合并（`0x00502B83`）， Removed_From_Game 提款（`0x00502801..0x00502821`，由 Limbo 和 ChangeOwner 调用），以及通过 GiveTiberium 进行销售的商店付款（`0x0044A232..0x0044A285`、`production/production_sell.rs`）。 `[Basic] FillSilos=` (`Fill_In_Data 0x00684F02..0x00684F7C`, `sim/scenario_post_map.rs`) 通过 GiveTiberium 一次为每个 House 提供一个单位，而其起始资金（失去第一种类型的 `Value=` 一个单位的预算）超过该值，并且可用存储 (`0x004F69D0`) 保持正值：一场活动或人类 House 的筒仓已填满，任何其他 House 都将支付现金。每个 GiveTiberium 调用者都需要`Simulation::tiberium_gift`，它会选择Ares的尸体或库存尸体（FillSilos 每个 House 读取一次）。被摧毁的建筑物会失去其商店和房屋的每个插槽的`ceil`（`10023DA0`，钩子`441B30`，`combat/destruction_effects.rs`）；对于`TiberiumSpill`，每个单元都会绘制`RandomRanged(256, 768)`和一个方向绘制（`0x0049F420`，单元居中），并在那里生长一个槽位的泰矿。 `UpdateAllSilos @ 0x004F9970`仅标记`SiloDamage=`建筑物以进行重绘。筒仓老马（`10024AE0`、钩子`4F8C23`、`sim/house_eva.rs`）：当发言计时器到期时，在其存储总数的30内超过50个容量发言`EVA_SilosNeeded`并重新启动计时器。没有零售精炼厂设置`Refinery.UseStorage`，但是每个Ares建造的精炼厂存款现在都没有得分。

## 钩子配置 <a id="hook-dispositions"></a>

|钩| Ares.dll |名称 |处置 |
|---|---|---|---|
| `489270` | `10050DD0` | CellChainReact |移植 (`ares_cell_chain_react`) |
| `48964F` | `10051000` | DamageArea_ChainReaction |移植 (`ares_area_damage_chain_reaction`) |
| `739F21` | `1004C530` | UnitClass_UpdatePosition_Visceroid | UnitClass_UpdatePosition_Visceroid |残差：需要库存内脏AI |
| `4F9610` | `10024290` | HouseClass_GiveTiberium_Storage | 住宅类_GiveTiberium_Storage |移植（`give_tiberium`，`tiberium_gift`）|
| `73E4A2` | `10024BC0` | UnitClass_Mi_Unload_Storage | UnitClass_Mi_Unload_Storage |移植 (`ares_deposit_tiberium`) |
| `522D75` | `10024B60` | InfantryClass_Slave_UnloadAt_Storage | 步兵类_Slave_UnloadAt_Storage |移植 (`ares_deposit_tiberium`) |
| `441B30` | `10023DA0` | BuildingClass_Destroy_Refinery | 建筑类_销毁_炼油厂移植 (`ares_destroy_refinery_storage`) |
| `4F8C23` | `10024AE0` | HouseClass_Update_SilosNeededEVA |插口EVA线；消息打印剩余（客户端）|
| `44D755` | `10013FD0` | BuildingClass_GetPipFillLevel_Tiberium | BuildingClass_GetPipFillLevel_Tiberium | BuildingClass_GetPipFillLevel_Tiberium剩余：存储点数（客户端）|
| `709B4E` | `100148B0` | TechnoClass_DrawPipscale_SkipSkipTiberium | TechnoClass_DrawPipscale_SkipSkipTiberium |剩余：存储点数（客户端）|

## 未涵盖 <a id="not-covered"></a>

- 内脏合并（`UnitClass_UpdatePosition_Visceroid`，`1004C530`，在`UnitClass::PerCellProcess @ 0x00739EC0`中钩住`739F21`）：一个小内脏到达它正在前往的小内脏的单元格（其目的地），将其变成完全强度的`[General] LargeVisceroid`并UnInits本身。只有stock`UnitClass__UpdateVisceroid`（从`UnitClass::AI @ 0x007360C0`调用）给出了这样一个Destination的visceroid，而VERA没有它的端口，因此合并永远无法运行。零售业没有定义`SmallVisceroid=yes` 单位。
- 存储点数（客户端）：`10013FD0`（钩子`44D755`）从`Storage=`上的商店填充建筑物的泰伯利亚矿点，或者从房屋的`GetStoragePercentage @ 0x004F6E70`填充没有存储的类型； `100148B0`（钩子`709B4E`）仅在带有`Storage=`的炼油厂或资源目的地上绘制泰伯利亚点刻度和`Refinery.UseStorage`（始终是其他建筑物）。 VERA 的点图（`app/presentation/ ui_overlays.rs`，库存`0x00709B61`）跳过构建泰矿点，并且底部填充读取货物包。仅对 UseStorage 可见。
- `Message.SilosNeeded` 被读取但未打印：nag 需要一个 sim 事件，将 House 颜色的消息行 (MessageDelay) 传送到客户端的消息列表；只有EVA线播放。
- Removed_From_Game 的 `keepTiberium` 手臂（在不接触 House 商店的情况下将商店兑现）没有 VERA 呼叫者； `Weeder=` 存储（`+0x314`、`0x004F9700`）未移植。
- 超过 4 的槽索引（第五种 `[Tiberiums]` 类型）本机索引超过四槽存储； VERA 不存储任何内容（现金房屋已支付）。
- 低于一帧的治疗延迟本身除以零（崩溃）；维拉没有治愈任何东西。
- SpawnVisceroid 保留一个 Put 失败的对象（3.0 泄漏它）；维拉将其删除。显式的 `ExplosionWarhead=none` 为 CellChainReact 的动画选择器和 Apply_area_damage 提供了一个原生的空弹头；维拉不玩也不发牌。
