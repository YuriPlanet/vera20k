---
layout: default
title: "Ares 泰伯利亚矿、矿石与收割机"
lang: zh-CN
---

# Ares 泰伯利亚矿、矿石与收割机

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

当游戏按 Ares 运行时（[Ares](ares.md)），每个构建都允许每个 `[Tiberiums]` 类型选择自己的伤害、治疗与连锁反应爆炸，让物体在泰伯利亚矿上受伤、在其中治疗、溢出并留下泰伯利亚矿（死亡时变成变异体），让 `ChainReaction=yes` 的矿石爆炸，按类型调整收割机的扫描，并让精炼厂把矿石存进筒仓（`Refinery.UseStorage`）。其他游戏保留原版的矿物 Anim.Start（`0x00424CE0`）、Apply_area_damage 的 Explodes 尾部（`0x0048A2D9`）、UnitClass::Death_Explosion（`0x00738680`）、Mission_Harvest 与奴隶矿工的扫描。

```ini
[General]
TiberiumDamageEnabled=yes      ; Foot 对象在泰伯利亚矿上受伤（no）
TiberiumHealEnabled=yes        ; 带 TiberiumHeal= 的类型在泰伯利亚矿中治疗（no）
OverlayExplodeThreshold=50     ; Explodes= 覆盖层需要这么多伤害（0）
RepairStopOnInsufficientFunds=no ; 人类资金不足时修理仍继续（yes）
SmallVisceroid=VISC_SML        ; 原版键：泰伯利亚矿致死变成什么
LargeVisceroid=VISC_LRG        ; 原版键：两个小的合并成什么
TiberiumTransmogrify=40        ; 原版键：其百分比概率
[CombatDamage]
TiberiumExplosive=yes          ; 原版键，现在是收割机爆炸（需要 Explosion=）
TiberiumExplosiveWarhead=HE    ; 爆炸的弹头（none）
[AudioVisual]
TiberiumExplosiveAnim=TWLT070  ; 在爆炸处播放（none）
[CrateRules]
RandomCrateMoney=900           ; 资金箱补充范围
[TIB01]                        ; 任意泰伯利亚矿 [OverlayTypes] 条目
ChainReaction=yes              ; 原版键，现在是会连锁反应的格子
; 地图 [Basic] 的 TiberiumDeathToVisceroid=no 关闭变异体（yes）

[Cruentus]                     ; 任意 [Tiberiums] 类型
Damage=7                       ; 否则 max(Power / 10, 1)
Warhead=TIBWH                  ; 否则 C4Warhead
Heal.Step=5                    ; 另有 Heal.IStep（步兵）、Heal.UStep
Heal.Delay=0.02                ;   （单位）；否则用修理步长、TiberiumHeal
ExplosionDamage=40             ; 矿物动画爆炸，否则
ExplosionWarhead=HE            ;   TiberiumExplosionDamage / C4Warhead
Debris.Chance=33               ; 产生 Debris 动画的百分比概率（33）

[HARV]                         ; 任意 TechnoType
TiberiumProof=no               ; 默认：除步兵外都免疫
TiberiumRemains=yes            ; 默认：HealEnabled 时的 TiberiumHeal=
TiberiumSpill=yes              ; 死亡的非建筑会溢出其载荷
TiberiumTransmogrify=40        ; 否则 [General]TiberiumTransmogrify
Harvester.LongScan=20          ; 格；另有 ShortScan、ScanCorrection
Harvester.TooFarDistance=8     ; 格
Harvester.KickDelay=200        ; 帧；负数永不踢出
[GAREFN]                       ; 任意精炼厂（或奴隶矿车）
Refinery.UseStorage=yes        ; 原矿进入该阵营的筒仓（no）
TiberiumSpill=yes              ; 它被摧毁时库存也会溢出
[General]
Message.SilosNeeded=MSG:Silos  ; 已读取；其打印是客户端残留
```

## VERA20K 中的归属

- `rules/ares_tiberium.rs`：TiberiumExt（`ExtMap.LoadFromINI @ 100508D0`，每个到达的 `TiberiumClass::ReadINI` 出口，按处理的类型在每一遍保留）、它的取值器（`100507A0..100508B0`）、RulesExt 全局量（`LoadBeforeTypeData @ 1002AB60`）与 TechnoTypeExt 键（`1003DFB0`）；弹头与动画只做 Find 读取。原版的 `Power=`、`[General]TiberiumHeal`、`TiberiumTransmogrify`（由 `1002C990` 清零）、`[CombatDamage]TiberiumExplosive` 与 TechnoType 的 `TiberiumHeal=`，只在以 Ares 方式读取规则的游戏中读取。`RandomCrateMoney` 与 `RepairStopOnInsufficientFunds` 与其他 RulesExt 开关一起放在 `rules/native_processing.rs`。
- `sim/anim_class.rs`：矿物 Start 的 `Debris.Chance` 抽取（`10050D50`，钩子 `424DD3`）及其 `ExplosionDamage`/`ExplosionWarhead`（`10050DA0`，钩子 `424EC5`）。
- `sim/combat/world_receiver.rs`：`OverlayExplodeThreshold`（`1002C8E0`，钩子 `48A2D9`）；ReceiveDamage 致死分支中的 `TiberiumSpill`（`1004AEC0`，钩子 `702200`）与 `TiberiumRemains`（`1004B050`，钩子 `702216`），经由 `sim/ares_tiberium.rs`。
- `sim/ares_tiberium.rs`：Foot 的伤害（`10049280`，钩子 `4D85E4`，来自 `FootClass::Per_Cell_Process`）、Foot 的治疗（`10014BA0`，钩子 `4DA53E`，来自 TechnoAI 之后的 Foot AI）与 TiberiumExplosive 爆炸（`1004BD90`，钩子 `738749`，位于 `Death_Explosion` 的 `Explosion=` 块内：没有 `Explosion=` 条目的单位永远不会爆炸）。泰伯利亚矿通过 `Simulation::increase_tiberium_cells` 放置，也就是实时地图的 `CellClass::IncreaseTiberium @ 0x00487190`，泰伯利亚矿箱也用它。
- `sim/miner/`：`Harvester.*` 替换 Mission_Harvest 中的规则扫描（`1004D640`、`1004D680`、`1004D6D0`、`1004D710`）与被跳过的 Dock= 循环（`1004D6C0`，钩子 `73E66D`）；`sim/slave_manager.rs` 是奴隶矿工的扫描与踢出延迟（`1004D3F0..1004D5F0`）。
- `sim/economy.rs`：房屋 `+0x314` 的杂草储存（`GiveWeed @ 0x004F9700`，总量与百分比在 `0x004F9750`）；`sim/miner/refinery_dock.rs` 由 `Weeder=` 卸载者（`0x0073E474`）填充，建筑的格条通过 `GetWeedStoragePercentage` 读取它（Phobos `Pips.Tiberiums.*`）。
- `sim/crates/effects.rs`：RandomCrateMoney（`1002C8A0`，钩子 `48248D`）；`sim/production/production_repair.rs`：RepairStopOnInsufficientFunds（`10014630`，钩子 `4509B4`）。
- `sim/ares_tiberium.rs`：泰伯利亚矿致死的变异体（`TechnoExt::SpawnVisceroid @ 100468B0`，从 `10049280` 调用）：一次 `RandomRanged(0, 99) < TiberiumTransmogrify` 抽取之后，在死亡 Foot 的 GetCoords 处为中立阵营生成一个已设置的 `[General] SmallVisceroid`（由 `RulesTypeReferences` 发布），除非有单位占据该格。它需要地图的 `[Basic] TiberiumDeathToVisceroid`（Scenario+0x34B3，`Read_INI_Basic @ 0x00689E90`），`Set_Defaults @ 0x00683610` 把它重置为 **true**；`ScenarioSession` 保留它（为 false 时保存并参与哈希）。原版的 `TiberiumTransmogrify=40` 与 `SmallVisceroid=VISC_SML`，只要 mod 设置 `TiberiumDamageEnabled=yes`，就让这条逻辑生效。
- `sim/visceroid.rs`：合并（`UnitClass_UpdatePosition_Visceroid @ 1004C530`，钩子 `0x739F21`，位于 Per_Cell_Process 的到达分支）。gamemd 的 UpdateVisceroid 把一个小变异体送到另一个那里，并让它进入对方的格子（[dormant-stock-rules.md](dormant-stock-rules.md#visceroids)）；到达后，追踪者离开游戏，另一个按裸 Type 存储变成满 Strength 的 `[General] LargeVisceroid`（由 `RulesTypeReferences` 发布）：与 Ares 一样，它所属阵营的类型计数不会转到新类型上。
- `sim/ares_tiberium.rs`：`CellChainReact`（`10050DD0`），即 `CellChainReaction__Request @ 0x00489270` 处原版 RET 的 Ares 实现体。密度 2+ 的 `ChainReaction=yes` 泰伯利亚矿格以 `RandomRanged(0, 99) < 5 * density` 反应，失去一半密度，按 `4 * Power * loss` 播放 ExplosionWarhead 的伤害动画，并以 Apply_area_damage 造成 `Power * loss`（泰伯利亚矿不受影响），在密集邻居上延迟播下 `INVISO` 动画（80%，`RandomRanged(15, 120)`），长满的格子还会重新登记生长（`AddToGrowthQueue @ 0x007235A0`）。调用者：Apply_area_damage 的扩散行走，在格子的 Reduce_Tiberium 之前（`DamageArea_ChainReaction`，`10051000`，钩子 `48964F`，`combat/world_receiver.rs` 的 collect_area）、SpawnsTiberium 的地形死亡（`0x0071BACD`，同一文件）与波段的格子尾部（`0x0075F44A..0x0075F45F`，`world/mod.rs`）。原版没有 `ChainReaction=yes` 的泰伯利亚矿覆盖层。
- `sim/ares_tiberium_storage.rs`：精炼厂储存。`AresTiberiumStorage` 保存在每个阵营的钱包（`sim/economy.rs`）里，拥有阵营储存（`+0x2FC`）以及它在局内每座建筑的储存（`+0x33C`）；Limbo 时建筑的储存交还给它的 `BuildingStorage`，后者的美术（精炼厂层级、`SiloDamage=` 帧）在阵营持有账本期间读取账本。`TechnoExt::DepositTiberium @ 10044230` 取代两处精炼厂付款（`miner::pay_refinery_owner`：单位卸载，钩子 `73E4A2`；奴隶的 `RefineTiberium @ 100461B0`，钩子 `522D75`）：净化加成，以及在没有 `Refinery.UseStorage` 时，原矿数量通过 Add_Credits 支付 `ftol(amount * Value * IncomeMult)` 现金，任何精炼厂都**不计分**；带 `UseStorage` 的精炼厂把原矿数量交给 `GiveTiberium`，由 Ares 的 `10024290`（钩子 `4F9610`）实现：得分 `ftol(amount * 5)`；战役或人类阵营按 House+68 顺序填充其地图上的 `Storage=` 建筑，直到空闲容量（`+0x310` 减去已存总量；超出部分丢失），其他阵营则收现金。一个开关让这些储存生效：游戏的资金采用 Ares 形式（`RuleSet::ares_form`），存款、出售结算、合并、提款、溢出与下面的筒仓提示都要询问它。每个构建也移植了读取储存的原版分支，它们在储存始终为空的游戏里不改变任何东西：Spend_Money 的扣减（`0x004F97DD..0x004F9925`，每个单位按 `ftol(Value * IncomeMult)`，超出部分退回为余额）、Available_Money 的 `GetTotalAsInt(+0x2FC) * IncomeMult`（`0x004F6990`、`0x006C9600`）、Added_To_Game 的合并（`0x00502B83`）、Removed_From_Game 的提款（`0x00502801..0x00502821`，由 Limbo 与 ChangeOwner 调用），以及出售时通过 GiveTiberium 的储存结算（`0x0044A232..0x0044A285`，`production/production_sell.rs`）。`[Basic] FillSilos=`（`Fill_In_Data 0x00684F02..0x00684F7C`，`sim/scenario_post_map.rs`）通过 GiveTiberium 每次给每个阵营一个单位，条件是它的起始资金（一个会失去第一种类型 `Value=` 一个单位的预算）超过该 Value，且 Available_Storage（`0x004F69D0`）仍为正：战役或人类阵营的筒仓会被填满，其他阵营收现金。每个 GiveTiberium 调用者都走 `Simulation::tiberium_gift`，它选择 Ares 的实现体或原版实现体（FillSilos 每个阵营读一次）。被摧毁的建筑会从自身储存与阵营储存中失去每个槽位的 `ceil`（`10023DA0`，钩子 `441B30`，`combat/destruction_effects.rs`）；开启 `TiberiumSpill` 时，每个单位抽取 `RandomRanged(256, 768)` 与一次方向抽取（`0x0049F420`，以格子为中心），并在那里生长一格它所属槽位的泰伯利亚矿。`UpdateAllSilos @ 0x004F9970` 只把 `SiloDamage=` 建筑标记为重绘。筒仓提示（`10024AE0`，钩子 `4F8C23`，`sim/house_eva.rs`）：当说话计时器到期、容量高于 50 且与已存总量相差不到 30 时，说出 `EVA_SilosNeeded` 并重新装设计时器。没有原版精炼厂设置 `Refinery.UseStorage`，但每个 Ares 构建的精炼厂存款现在都不计分。

## 钩子处置

| 钩子 | Ares.dll | 名称 | 处置 |
|---|---|---|---|
| `489270` | `10050DD0` | CellChainReact | 已移植（`ares_cell_chain_react`） |
| `48964F` | `10051000` | DamageArea_ChainReaction | 已移植（`ares_area_damage_chain_reaction`） |
| `739F21` | `1004C530` | UnitClass_UpdatePosition_Visceroid | 残留：需要原版变异体 AI |
| `4F9610` | `10024290` | HouseClass_GiveTiberium_Storage | 已移植（`give_tiberium`、`tiberium_gift`） |
| `73E4A2` | `10024BC0` | UnitClass_Mi_Unload_Storage | 已移植（`ares_deposit_tiberium`） |
| `522D75` | `10024B60` | InfantryClass_Slave_UnloadAt_Storage | 已移植（`ares_deposit_tiberium`） |
| `441B30` | `10023DA0` | BuildingClass_Destroy_Refinery | 已移植（`ares_destroy_refinery_storage`） |
| `4F8C23` | `10024AE0` | HouseClass_Update_SilosNeededEVA | EVA 台词已移植；消息打印是客户端残留 |
| `44D755` | `10013FD0` | BuildingClass_GetPipFillLevel_Tiberium | 残留：储量格（客户端） |
| `709B4E` | `100148B0` | TechnoClass_DrawPipscale_SkipSkipTiberium | 残留：储量格（客户端） |

## 未涵盖

- 变异体合并（`UnitClass_UpdatePosition_Visceroid`，`1004C530`，钩子 `739F21`，位于 `UnitClass::PerCellProcess @ 0x00739EC0`）：一个小变异体到达它正前往的那个小变异体所在格（其 Destination）时，把对方变成满 Strength 的 `[General] LargeVisceroid`，并 UnInit 自己。只有原版的 `UnitClass__UpdateVisceroid`（由 `UnitClass::AI @ 0x007360C0` 调用）会给变异体这样的 Destination，而 VERA 没有移植它，所以合并永远不会运行。原版也没有定义任何 `SmallVisceroid=yes` 的单位。
- 储量格（客户端）：`10013FD0`（钩子 `44D755`）按 `Storage=` 从储存填充建筑的泰伯利亚矿格，或者对没有 Storage 的类型用阵营的 `GetStoragePercentage @ 0x004F6E70`；`100148B0`（钩子 `709B4E`）只在 `Refinery.UseStorage` 时给带 `Storage=` 的精炼厂或 ResourceDestination 画泰伯利亚矿格条（其他建筑总是画）。VERA 的格绘制（`app/presentation/ui_overlays.rs`，原版 `0x00709B61`）除 Phobos 的 Weeder 建筑行外复现了这一建筑跳过（见 [phobos-pip-scale.md](phobos-pip-scale.md)）；普通 Ares 储量填充未移植，原版货包填充只用于非建筑行。
- `Message.SilosNeeded` 会被读取但不打印：提示需要一条 sim 事件，把一行阵营颜色的消息（MessageDelay）送到客户端的消息列表；实际只有 EVA 台词会播。
- Removed_From_Game 的 `keepTiberium` 分支（在不触碰阵营储存的情况下把储存兑现）没有 VERA 调用者。
- 超过 4 的槽位下标（第五种 `[Tiberiums]` 类型）在原生下会越界索引四槽储存；VERA 不存这些（现金阵营照常收款）。
- 低于一帧的治疗延迟在原版下会除以零（崩溃）；VERA 则什么都不治疗。
- SpawnVisceroid 会保留 Put 失败的对象（3.0 会泄漏它）；VERA 将其删除。显式写 `ExplosionWarhead=none` 时，原生会把空弹头交给 CellChainReact 的动画选择器与 Apply_area_damage；VERA 既不播放也不造成伤害。
