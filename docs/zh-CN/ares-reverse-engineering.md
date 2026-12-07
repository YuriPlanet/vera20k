---
layout: default
title: "Ares 逆向工程、单位出售、产出资金与秘密实验室"
lang: zh-CN
---

# Ares 逆向工程、单位出售、产出资金与秘密实验室

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

游戏按 Ares 规则运行时（[Ares](ares.md)），每个构建都会执行这条链。其他游戏不使用其中任何键，只保留原版粉碎机、仅对建筑生效的 SELL 事件、原版 ProduceCash 与原版秘密实验室抽取。

## 逆向工程

在 `ReverseEngineersVictims=yes` 的建筑里被粉碎的受害者（BuildingExt::ExtData::ReverseEngineer `10012E00`），若其类型带 `CanBeReversed=yes`（默认），就把 `ReversedAs=`（或它自己的类型）记入粉碎机所属阵营的 HouseExt `ReverseEngineered` 列表（`+0x34`，HouseExt::ExtData::ReverseEngineer `10022360`）：实现在 `sim/reverse_engineering.rs`，状态存于 `HouseState::ares_reverse_engineered`（存档保存，非空时参与哈希）。若该类型此前不可建造（PrereqValidate `10021B00`、`production::can_build`），则置 House+1FC。两个钩子在 PerCellProcess 的 Grinding 分支（`building_entry::foot_per_cell_eaten`）中最先运行：

- `0x5198AD` / `100498D0`（步兵）与 `0x73A1BC` / `1004C460`（载具）：执行逆向工程；记录成功后，受害者所属玩家会听到 `EVA_ReverseEngineeredInfantry`（或 `...Vehicle`）与 `EVA_NewTechnologyAcquired`，粉碎机的 Tag 触发事件 80（来源为受害者），随后是 79。载具分支还会把它的劫持者（捕获者 InfantryType，Techno `+0x338`）退还给粉碎机的所有者（#368）。
- RequirementsMet（`10021FF0`）对列出的类型回答 Overridden：该类型跳过先决条件、科技等级与阵营列表，但仍需要工厂与建造上限（由 `production::can_build` 询问的 `production::requirements_met`）。
- 触发事件 78 查询触发器所属阵营的列表（`trigger_runtime_ares`）；`SpyEffect.UndoReverseEngineer`（`10012000`）清空该列表并置 House+1FC（`spy_infiltration`）。

## 在维修厂出售单位

- FootClass::CanBeSold（`0x004D9E70`）即 `production::foot_can_be_sold`：一个 Unit 或 Aircraft，其第一个无线电接触是带 `UnitSell.Get(UnitRepair)` 的建筑，且其类型没有 `Unsellable.Get([General] UnitsUnsellable)`（钩子 `0x4D9EBD`、`10048FD0`），并位于该建筑对应停靠坐标的 0x80 轻子之内（钩子 `0x4D9EE1`、`1005CA30`）。
- 对这类己方对象进入出售模式会显示 SellUnit（钩子 `0x6929FC`、`10057E70`、`app/input/cursor.rs`），点击则把 SELL 事件入队（`app/input/commands.rs`，BandBox_LeftUp 的 action 0xD 分支）。
- SELL 事件的单位分支（`0x004C6F5A..0x004C6F96`、`world_commands`）在单位所在格子上有建筑时调用 On_Sold（`0x004D9F70`、`production::foot_on_sold`，与维修厂的电脑出售共用）：为所有者玩家播放 `EVA_UnitSold` 与 `SellSound`，并执行退款、Stun、Limbo、UnInit。

## 产出资金

原版两处 ProduceCash 代码块都被替换（`credit_income`）：

- `0x43FD2C` / `100146E0`：类型本身（`+0x6D0`）与每个已装升级（BuildingExt 计时器 `+0x54/+0x60/+0x6C`，存档保存，启动后参与哈希）只要 `ProduceCashDelay` 为正，就在剩余一帧或零帧时以 `delay + 1` 帧重启计时器，并在原本剩一帧时支付其 `ProduceCashAmount`。总和不为零时付给运转中建筑的非被动所有者。
- `0x4482BD` / `10013D40`：从 `MultiplayPassive` 阵营被占领时，带有启动值或金额的类型与升级会加上其启动值并重启计时器；总和不为零时付给非被动的新所有者。
- `ProduceCashDisplay`（`100117C0`）把每笔付款加到建筑的浮动金额显示上（`sim::bounty`）。

## 秘密实验室

Place 钩子（`0x445F80` / `100100B0`，位于 `Simulation::grand_opening` 入口，含占领与重复调用）在授予工厂计划之前，为 `SecretLab=` 类型运行 UpdateSecretLab（`10013700`、`sim::secret_lab`）：

- 以下情况什么都不做：Country 为 `MultiplayPassive` 的 House；带固定 `SecretInfantry=`/`SecretUnit=`/`SecretBuilding=` 的类型；已经摇过的实验室（BuildingExt `+0x50`、`GameEntity::ares_secret_lab_placed`，设置后存档保存并参与哈希）——除非其类型带 `SecretLab.GenerateOnCapture`。
- 候选来自 `SecretLab.PossibleBoons`（NullableVector，`1000EA30`，`<default>` 会重置它），设置时用它，否则依次取 `[General]` 的 SecretInfantry、SecretUnits、SecretBuildings；AddToOptions（`10011340`）保留这样的类型：其 `SecretLab.RequiredHouses`（默认全部）包含、`SecretLab.ForbiddenHouses`（默认无）不包含所有者的 Country 位（ReadHouseTypesList `0x4750D0`），且其 RequirementsMet（`10021FF0`、`production::requirements_met`，即 `can_build` 询问的资格）为 Forbidden 或 Incomplete。所有者已满足其要求的类型（Complete；不问先决条件），以及已被逆向工程、被覆盖或被实验室授予的类型（包括本实验室），都会被排除。
- 一次场景内 `RandomRanged(0, n - 1)` 抽取决定 Building+6F4 并置 `+0x50`（只有一个选项时不抽取；一个选项都没有则保持未摇取）。

原版的开局抽取（`68C050`，Post_Map_Init）没有被钩住，仍会覆写每个实验室的奖励；Ares 的 Buf_General 会设定它需要的数量。因此在原版地图上，中立（被动）实验室会在首次被占领时，从占领者当时还造不了的类型中摇出结果。

## 钩子与残留

| 钩子 | Ares.dll | 名称 | 处置 |
|---|---|---|---|
| `0x5198AD` | `100498D0` | InfantryClass_UpdatePosition_EnteredGrinder | 已移植：`reverse_engineering` |
| `0x73A1BC` | `1004C460` | UnitClass_UpdatePosition_EnteredGrinder | 已移植：`reverse_engineering` |
| `0x4D9EBD` | `10048FD0` | FootClass_CanBeSold_SellUnit | 已移植：`production::foot_can_be_sold` |
| `0x4D9EE1` | `1005CA30` | FootClass_CanBeSold_Dock | 已移植：`production::foot_can_be_sold` |
| `0x6929FC` | `10057E70` | DisplayClass_ChooseAction_CanSell | 已移植：单位/飞机分支；建筑分支即原版答案 |
| `0x43FD2C` | `100146E0` | BuildingClass_Update_ProduceCash | 已移植：`credit_income::produce_cash_step` |
| `0x4482BD` | `10013D40` | BuildingClass_ChangeOwnership_ProduceCash | 已移植：`credit_income::produce_cash_on_owner_change` |
| `0x445F80` | `100100B0` | BuildingClass_Place（UpdateSecretLab `10013700`） | 已移植：`secret_lab::ares_update_secret_lab` |

残留：

- RequirementsMet 的 Unbuildable（`Prerequisite.RequiredTheaters`）、`Prerequisite.Negative`（Forbidden）与 `Prerequisite.StolenTechs`（Incomplete）答案已移植（`docs/en/ares-prerequisites.md`）；逆向工程复查现在会在记录之后询问 RequirementsMet，并在低于 Incomplete 时跳过 House+1FC，与 `10022360` 一致。
- UpdateSecretLab 的三行调试日志未移植。
- `ReverseEngineered` 以类别与 Rules ID 保存类型标识；Ares 保存的是类型指针。在同一个 Rules 注册表内等价。
- UpdateSecretLab 是本链唯一一次 RNG 抽取（见上）；没有分支会解除附着。ProduceCash 计时器是本链的计时器写入，粉碎机的 Tag 事件还可能执行触发动作。
