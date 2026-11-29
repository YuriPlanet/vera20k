---
layout: default
title: "Ares逆向工程、单位销售、产生现金和秘密实验室"
lang: zh-CN
---

# Ares逆向工程、单位销售、产生现金和秘密实验室 <a id="ares-reverse-engineering-unit-sale-produced-cash-and-the-secret-lab"></a>

[English](../ares-reverse-engineering.md) · **简体中文** · [Deutsch](../de/ares-reverse-engineering.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


当游戏玩 Ares ([Ares](ares.md)) 时，每个构建都会运行此链。其他游戏不使用它的任何键，并保持股票研磨，仅建筑销售活动，股票 ProduceCash 和股票秘密实验室抽奖。

## 逆向工程 <a id="reverse-engineering"></a>

`ReverseEngineersVictims=yes` 建筑物 (BuildingExt::ExtData::ReverseEngineer `10012E00`) 上的受害者地面，其类型在研磨机所有者的 HouseExt `ReverseEngineered` 列表（`+0x34`、HouseExt::ExtData::ReverseEngineer `10022360`）中具有 `CanBeReversed=yes`（默认）记录 `ReversedAs=`（或其自己的类型）：`sim/reverse_engineering.rs`，`HouseState::ares_reverse_engineered` 中的状态（在 `HouseState::ares_reverse_engineered` 中保存、散列）非空）。当类型之前不可构建时（PrereqValidate `10021B00`、`production::can_build`），将设置 House+1FC。这两个钩子首先在 PerCellProcess Grinding 臂 (`building_entry::foot_per_cell_eaten`) 中运行：

- `0x5198AD` / `100498D0`（步兵）和`0x73A1BC` / `1004C460`（车辆）：逆向工程；录制时，受害者所有者的玩家会听到`EVA_ReverseEngineeredInfantry`（或`...Vehicle`）和`EVA_NewTechnologyAcquired`，并且研磨机的标签引发事件80（来源受害者），然后是79。然后车辆臂将其劫持者（捕获者InfantryType，Techno `+0x338`）退还给研磨机的所有者（＃368）。
- 需求满足 (`10021FF0`) 答案 对于列出的类型被覆盖：该类型跳过其先决条件、技术级别和房屋列表，但仍然需要工厂和构建限制（`production::requirements_met`，`production::can_build` 询问）。
- 触发事件78询问触发者之家的列表（`trigger_runtime_ares`）； `SpyEffect.UndoReverseEngineer` (`10012000`) 清空它并设置 House+1FC (`spy_infiltration`)。

## 仓库单位销售 <a id="unit-sale-on-a-depot"></a>

- FootClass::CanBeSold (`0x004D9E70`) 是 `production::foot_can_be_sold`：一个单位或飞机，其第一个无线电联系是带有 `UnitSell.Get(UnitRepair)` 的建筑物，并且其类型缺少 `Unsellable.Get([General] UnitsUnsellable)`（钩子 `0x4D9EBD`，`10048FD0`），在该建筑物的停靠坐标的 0x80 lepton内（钩子 `0x4D9EE1`，`1005CA30`）。
- 这样一个自己的对象上的销售模式显示 SellUnit（钩子 `0x6929FC`、`10057E70`、`app/input/cursor.rs`），并且单击将 SELL 事件排队（`app/input/commands.rs`、BandBox_LeftUp 的操作 0xD 臂）。
- 当建筑物位于单元单元格中时，SELL 事件的单元臂（`0x004C6F5A..0x004C6F96`、`world_commands`）调用 On_Sold（`0x004D9F70`、`production::foot_on_sold`，与仓库的计算机销售共享）：`EVA_UnitSold` 和 `SellSound` 用于所有者的玩家、退款、Stun、Limbo、UnInit。

## 产生现金 <a id="produced-cash"></a>

两个 Stock ProduceCash 块均被替换 (`credit_income`)：

- `0x43FD2C` / `100146E0`：类型 (`+0x6D0`) 和每个已安装的升级（BuildingExt 计时器 `+0x54/+0x60/+0x6C`，保存，启动后进行散列），并使用正 `ProduceCashDelay` 重新启动计时器，并为 `delay + 1` 帧留下一帧或没有剩余帧，在剩下一帧时支付其 `ProduceCashAmount`。非零金额归运营建筑的非被动所有者所有。
- `0x4482BD` / `10013D40`：从`MultiplayPassive`房屋捕获时，通过启动或数量添加和重新启动计时器的类型和升级；非零的总和归非被动的新所有者所有。
- `ProduceCashDisplay` (`100117C0`) 将每笔付款添加到建筑物的浮动货币显示 (`sim::bounty`) 中。

## 秘密实验室 <a id="secret-lab"></a>

Place 挂钩（`0x445F80` / `100100B0`，`Simulation::grand_opening` 的入口处，包括捕获和重复调用）在授予工厂计划之前为 `SecretLab=` 类型运行 UpdateSecretLab (`10013700`, `sim::secret_lab`)：

- 对于国家为 `MultiplayPassive` 的 House、具有固定 `SecretInfantry=`/`SecretUnit=`/`SecretBuilding=` 的类型或已滚动的实验室（BuildingExt `+0x50`、`GameEntity::ares_secret_lab_placed`，设置后保存并散列），除非其类型具有 `SecretLab.GenerateOnCapture`，否则没有任何内容。
- 设置时，选项为 `SecretLab.PossibleBoons`（NullableVector、`1000EA30`、`<default>` 重置它），否则按顺序为 `[General]` SecretInfantry、SecretUnits 和 SecretBuildings； AddToOptions (`10011340`) 保留一个类型，其`SecretLab.RequiredHouses`（默认全部）具有且`SecretLab.ForbiddenHouses`（默认无）缺少所有者的国家/地区位 (ReadHouseTypesList `0x4750D0`)，并且其RequirementsMet（`10021FF0`、`production::requirements_met`，`can_build` 要求的资格）为禁止或不完整：所有者满足其要求（完整；不询问先决条件）或相反的类型由实验室设计、推翻或授予（这也是如此），就会退出。
- 一种场景 `RandomRanged(0, n - 1)` 选择 Building+6F4 并设置 `+0x50`（对于一个选项没有抽签；没有选项并且实验室在没有选项的情况下保持展开状态）。

股票启动抽奖（`68C050`，Post_Map_Init）没有被吸引，并且仍然覆盖每个实验室的福利； Ares 的 Buf_General 设置它需要的计数。因此，在零售地图上，中立（被动）实验室在首次捕获时会从捕获者尚无法构建的类型中滚动。

## 钩子和残差 <a id="hooks-and-residuals"></a>

|钩| Ares.dll |名称 |处置 |
|---|---|---|---|
| `0x5198AD` | `100498D0` | InfantryClass_UpdatePosition_EnteredGrinder | 步兵类别_UpdatePosition_EnteredGrinder |移植：`reverse_engineering` |
| `0x73A1BC` | `1004C460` | UnitClass_UpdatePosition_EnteredGrinder | UnitClass_UpdatePosition_EnteredGrinder |移植：`reverse_engineering` |
| `0x4D9EBD` | `10048FD0` | FootClass_CanBeSold_SellUnit |移植：`production::foot_can_be_sold` |
| `0x4D9EE1` | `1005CA30` | FootClass_CanBeSold_Dock | 脚类_CanBeSold_Dock |移植：`production::foot_can_be_sold` |
| `0x6929FC` | `10057E70` | DisplayClass_ChooseAction_CanSell | DisplayClass_ChooseAction_CanSell |移植：单位/飞机臂；建筑分支就是标准答案|
| `0x43FD2C` | `100146E0` | BuildingClass_Update_ProduceCash |移植：`credit_income::produce_cash_step` |
| `0x4482BD` | `10013D40` | BuildingClass_ChangeOwnership_ProduceCash | 建筑类别_更改所有权_ProduceCash |移植：`credit_income::produce_cash_on_owner_change` |
| `0x445F80` | `100100B0` | BuildingClass_Place (UpdateSecretLab `10013700`) |移植：`secret_lab::ares_update_secret_lab` |

残差：

- 移植了RequirementsMet的不可构建（`Prerequisite.RequiredTheaters`）、`Prerequisite.Negative`（禁止）和`Prerequisite.StolenTechs`（不完整）答案（`docs/ares-prerequisites.md`）；逆向工程复查现在会在记录后询问RequirementsMet，并跳过Incomplete 下面的House+1FC，就像`10022360` 所做的那样。
- UpdateSecretLab 的三个调试日志行未移植。
- `ReverseEngineered` 保存类型标识作为类别和规则 ID； Ares 持有类型指针。相当于一个规则注册表中的内容。
- UpdateSecretLab 是该链的一次 RNG 抽签（上图）；没有分支脱离。 ProduceCash 计时器是链的计时器写入，并且grinder 的标签事件可以运行触发操作。
