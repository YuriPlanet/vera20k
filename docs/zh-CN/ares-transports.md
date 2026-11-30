---
layout: default
title: "可选的 Ares 传输、有效负载和转换"
lang: zh-CN
---

# 可选的 Ares 传输、有效负载和转换 <a id="optional-ares-transports-payloads-and-conversions"></a>

[English](../ares-transports.md) · **简体中文** · [Deutsch](../de/ares-transports.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


当游戏玩 Ares 时，每个版本都会运行这些扩展 ([Ares](ares.md))；其他游戏没有。

```ini
[APC]
Passengers=5
InitialPayload.Types=E1,ENGINEER
InitialPayload.Nums=4,1

[DEPLOYER]
IsSimpleDeployer=yes
Convert.Deploy=DEPLOYED
```

## 移植 <a id="ported"></a>

- `InitialPayload.Types`（TechnoTypeExt +0x104，ValueableVector<TechnoTypeClass*> 1000EDD0，仅查找）和`InitialPayload.Nums`（+0x110，ValueableVector<int> 1000ED00），在`Operator`（`rules/ares_techno_type.rs`）之后读取。一个对象产生一次有效负载，`TechnoExt::ExtData::CreateInitialPayload` 10043C10 (`sim/ares_transports.rs`)：
  - FootClass::Unlimbo 使其适用于单位或飞机（FootClass_Put_InitialPayload 100491B0，钩子 0x4D718C，`world/lifecycle.rs`），BuildingClass::Place 超过建筑物的空闲单位（BuildingClass_Place_InitialPayload 10048EB0，钩子 0x446EE2，`building_art.rs`）。
  - PayloadCreated (TechnoExt +0x9E) 是每个对象的状态（`InitialPayloadState`，保存，在挂起时进行散列）。 TechnoClass_Init_1（1004A530，钩子0x6F407D）将其设置为在帧0（`world/world_spawn/construction.rs`）之后在A8E7AC范围内构造的对象。
  - 空闲槽位、每个条目计数（最后一次计数重复、1 没有任何、签名上限）、建筑类型/飞机类型跳过和仅限步兵的建筑规则遵循 DLL。驻军追加驻扎者并刷新其威胁；吸收器标志着被吸收的步兵；另一栋建筑听到 HELLO，然后使用 AbortMotion 将其通过 CargoClass；步行运输设置骑手的位置，创建一个 OpenToppped 骑手（SetInOpenTransport 0x710470，将其命令重置为 Guard），然后清除 VoicesEnabled 的 Transporter 和 AddPassenger（无 EnterTransportSound；炮手运输带走其炮手）。
- `Convert.Deploy` (+0x60C)：UnitClass_Mi_Unload_SimpleDeployer 1004C070（挂钩0x73DE90）将已部署的简单部署程序就地转换（ConvertToType 10043650，`Simulation::convert_techno_type`）并清除已部署；然后，每个简单部署器的 Unload 在其运动电机移动时等待（在 0x73E5B1 返回 1）（`sim/unit_simple_deploy.rs`）。
- 医院/军械库驱逐：`BuildingExt::KickOutHospitalArmory` 10012920 有一个所有者 (`Simulation::ares_kick_out_hospital_armory`)，在所有者更改之前从 Mission_Unload (100145B0，钩子 0x44D8A1，之前移植)、每个 Sell_Back (10016970，钩子 0x447113，`production/production_sell.rs`) 和 ChangeOwner 调用（100163B0，钩子0x448277，`world/mod.rs`）。后两个的棱镜和炸弹部分属于[ares-prism-forwarding.md](ares-prism-forwarding.md)。

- 库存包链上的包包 (`sim/aircraft/carryall.rs`)：`Carryall.Allowed` (TechnoTypeExt +0x2F8, Nullable<bool>) 和 `Carryall.SizeLimit` (+0x2FC, Nullable<int>)，在 `ClonedAs` 之后读取，决定 `TechnoTypeExt::ExtData::CarryallCanLift` 1003D9E0 (`Simulation::ares_carryall_can_lift`)：装置上无寄生虫，它的`Carryall.Allowed`既不是`Organic=`也不是`NonVehicle=`，并且它的`Size=`在设定的非负限制内。被拒绝的单位保留基本动作（AircraftClass_GetActionOnObject_CanTote 10048A60，挂钩 0x417D75），并且在没有无线电交换的情况下飞行（AircraftClass_Mi_MoveCarryall_CanTote 10048B00，挂钩 0x416E37）。
- `Carryall_Unload` 0x416AF0 上的 3.0 钩子：货物面向 Carryall 的炮塔下降，其类型为 `ROT=`/`TurretROT=` 背面（面向 10048920，0x416C3A），运行其到达并在停用时关闭电源（UpdateCargo 10048A10， 0x416C94），失去其运输车，采取守卫并重新加入其团队（守卫100489D0，0x416CF4）；拒绝掉落会毁坏 Carryall（DestroyCargo 100488C0，0x416C4D）。伞降乘客失去 Transporter 和 IsOnCarryall (Paradrop_Carryall 10048B80, 0x415DF6)。
- 库存 CAN_LOAD 臂上的飞机乘客（`aircraft_can_enter_radio`、`sim/radio/receive.rs`）：无人驾驶运输工具回答 0（QueryEnterAsPassenger_KillDriver 10048CF0、0x41946B），其 `Passengers.Allowed`/`.Disallowed` 拒绝发送者 NEGATORY（SpecificPassengers 10048D10、 0x41949F）。飞机卸载的乘客失去了其运输机（Mi_Unload_Blocked 10048B30，0x415544，其拒绝臂 VERA 的卸载已占用）。

测试：`sim::ares_transports::tests`（运输和驻军有效载荷、军械库捕获和销售）、`sim::unit_simple_deploy::tests::ares_simple_deployer_converts_to_its_convert_deploy_type`、`sim::aircraft::carryall::tests::ares_carryall_keys_gate_the_tote`、`sim::radio::receive::tests::ares_aircraft_transport_refuses_a_disallowed_passenger` 和 `rules::ares_techno_type` 中的阅读器测试。

## 剩下挂钩和钥匙 <a id="hooks-and-keys-left"></a>

| 钩 | Ares.dll | 名称 |处置 |
|---|---|---|---|
| `457DB7` | `10016FD0` | BuildingClass_CanBeOccupied_SpecificAssaulters | ported: `passenger::can_dock_occupier_garrison`'s assaulter arm also asks the building type's `Assaulter.Level` (not negative, at most the infantry type's); the stock arm and the assault are in [dormant-stock-rules.md](dormant-stock-rules.md#assaulters) |
| `728EF0` | `10047DD0` | TunnelLocomotionClass_ILocomotion_Process_Dig | 移植 ([ares-subterranean.md](ares-subterranean.md)) |
| `7292CF` | `10047DF0` | TunnelLocomotionClass_sub_7291F0_Dig | 移植 ([ares-subterranean.md](ares-subterranean.md)) |
| `7293DA` | `10047E20` | TunnelLocomotionClass_sub_729370_Dig | 移植：位于 ProcessDiggingIn (0x00729370) 中，没有任何调用 ([ares-subterranean.md](ares-subterranean.md)) |
| `7297C4` | `10047E40` | TunnelLocomotionClass_sub_729580_Dig | 移植 ([ares-subterranean.md](ares-subterranean.md)) |
| `7299A9` | `10047E60` | TunnelLocomotionClass_sub_7298F0_Dig | 移植 ([ares-subterranean.md](ares-subterranean.md)) |

[ares-techno-hooks.md](ares-techno-hooks.md) 中列出了手提包和飞机乘客挂钩。

移植机制内的残差：
- CreateInitialPayload写入占用者的TechnoExt `GarrisonedIn`，VERA不保留该值（参见`sim/ares_garrison.rs`）；占用建筑物的UpdatePlacement(Redraw)正在呈现。
- DestroyCargo 仅损坏手提包；它的死亡会杀死它放回货舱的货物，因此货物不会携带自己的接收器（`ares_destroy_refused_carryall`上的RESIDUAL）。
- Convert.Deploy 通过共享转换所有者，这不会刷新载客量和其他仅构建状态（`game_entity/type_conversion.rs` 中的 RESIDUAL）。
