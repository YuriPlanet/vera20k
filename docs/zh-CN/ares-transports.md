---
layout: default
title: "可选的 Ares 运输、载荷与转换"
lang: zh-CN
---

# 可选的 Ares 运输、载荷与转换

当对局按 Ares 运行时（[Ares](ares.md)），每个构建都会运行这些扩展；其他对局不运行。

```ini
[APC]
Passengers=5
InitialPayload.Types=E1,ENGINEER
InitialPayload.Nums=4,1

[DEPLOYER]
IsSimpleDeployer=yes
Convert.Deploy=DEPLOYED
```

## 已移植

- `InitialPayload.Types`（TechnoTypeExt +0x104，`ValueableVector<TechnoTypeClass*>` `1000EDD0`，只做 Find）与 `InitialPayload.Nums`（+0x110，`ValueableVector<int>` `1000ED00`），在 `Operator` 之后读取（`rules/ares_techno_type.rs`）。对象只生成一次载荷，由 `TechnoExt::ExtData::CreateInitialPayload` `10043C10` 完成（`sim/ares_transports.rs`）：
  - `FootClass::Unlimbo` 为单位或飞行器生成（`FootClass_Put_InitialPayload` `100491B0`，钩子 `0x4D718C`，`world/lifecycle.rs`）；建筑则由 `BuildingClass::Place` 在免费单位之后生成（`BuildingClass_Place_InitialPayload` `10048EB0`，钩子 `0x446EE2`，`building_art.rs`）。
  - `PayloadCreated`（TechnoExt +0x9E）是逐对象状态（`InitialPayloadState`，参与存档，待命期间计入哈希）。`TechnoClass_Init_1`（`1004A530`，钩子 `0x6F407D`）会为第 0 帧之后在 A8E7AC 作用域内构造的对象置位（`world/world_spawn/construction.rs`）。
  - 空闲槽位、每个条目的数量（最后一个数量重复，缺省为 1，带符号上限）、BuildingType/AircraftType 跳过与“建筑只收步兵”规则，都随 DLL。进驻会追加乘员并刷新其威胁；吸收者会把该步兵标记为已吸收；另一座建筑先收到 HELLO，再经 CargoClass 以 AbortMotion 接收；步兵运输载具会设定乘员的 Location，把乘员做成 OpenTopped（`SetInOpenTransport` `0x710470`，会把其命令重置为 Guard），然后设 Transporter 并 `AddPassenger`，同时清掉 VoicesEnabled（不播 EnterTransportSound；Gunner 运输载具会带走其炮手）。
- `Convert.Deploy`（+0x60C）：`UnitClass_Mi_Unload_SimpleDeployer` `1004C070`（钩子 `0x73DE90`）把已部署的简易部署单位就地转换（`ConvertToType` `10043650`，`Simulation::convert_techno_type`）并清除 Deployed；此后每个简易部署单位的 Unload 都会在移动器仍在移动时等待（在 `0x73E5B1` 返回 1）（`sim/unit_simple_deploy.rs`）。
- 医院/军械库驱逐：`BuildingExt::KickOutHospitalArmory` `10012920` 只有一个所有者（`Simulation::ares_kick_out_hospital_armory`），由 `Mission_Unload`（`100145B0`，钩子 `0x44D8A1`，早前已移植）、每次 `Sell_Back`（`10016970`，钩子 `0x447113`，`production/production_sell.rs`）以及 `ChangeOwner` 在归属变更前（`100163B0`，钩子 `0x448277`，`world/mod.rs`）调用。后两处的棱镜与炸弹部分属于 [ares-prism-forwarding.md](ares-prism-forwarding.md)。

- Carryall 吊运接在原版 Carryall 链上（`sim/aircraft/carryall.rs`）：`Carryall.Allowed`（TechnoTypeExt +0x2F8，`Nullable<bool>`）与 `Carryall.SizeLimit`（+0x2FC，`Nullable<int>`）在 `ClonedAs` 之后读取，决定 `TechnoTypeExt::ExtData::CarryallCanLift` `1003D9E0`（`Simulation::ares_carryall_can_lift`）：单位没有寄生体，其 `Carryall.Allowed` 为真，或既无 `Organic=` 也无 `NonVehicle=`，且 `Size=` 不超过非负上限。被拒绝的单位保留原有动作（`AircraftClass_GetActionOnObject_CanTote` `10048A60`，钩子 `0x417D75`），并直接飞过去、不做无线电协商（`AircraftClass_Mi_MoveCarryall_CanTote` `10048B00`，钩子 `0x416E37`）。
- `Carryall_Unload` `0x416AF0` 上的 3.0 钩子：货物降下时朝向 Carryall 的炮塔，并按自身类型的 `ROT=`/`TurretROT=` 回转（`Facing` `10048920`，`0x416C3A`）；它会播完到达动作，并在被 Deactivate 时断电（`UpdateCargo` `10048A10`，`0x416C94`）；随后失去 Transporter、转为 Guard 并重新归队（`Guard` `100489D0`，`0x416CF4`）；被拒绝的投放会摧毁 Carryall（`DestroyCargo` `100488C0`，`0x416C4D`）。伞降的乘客会失去 Transporter 与 IsOnCarryall（`Paradrop_Carryall` `10048B80`，`0x415DF6`）。
- 飞行器乘客接在原版 CAN_LOAD 分支上（`aircraft_can_enter_radio`，`sim/radio/receive.rs`）：无人驾驶的运输机会回答 0（`QueryEnterAsPassenger_KillDriver` `10048CF0`，`0x41946B`），而 `Passengers.Allowed`/`.Disallowed` 拒绝该发送者的回答 NEGATORY（`SpecificPassengers` `10048D10`，`0x41949F`）。被飞行器卸下的乘客会失去 Transporter（`Mi_Unload_Blocked` `10048B30`，`0x415544`；其拒绝分支已由 VERA 的卸载处理）。

测试：`sim::ares_transports::tests`（运输与进驻载荷、军械库占领与出售）、`sim::unit_simple_deploy::tests::ares_simple_deployer_converts_to_its_convert_deploy_type`、`sim::aircraft::carryall::tests::ares_carryall_keys_gate_the_tote`、`sim::radio::receive::tests::ares_aircraft_transport_refuses_a_disallowed_passenger`，以及 `rules::ares_techno_type` 中的读取器测试。

## 其余钩子与键

| 钩子 | Ares.dll | 名称 | 处置 |
|---|---|---|---|
| `457DB7` | `10016FD0` | BuildingClass_CanBeOccupied_SpecificAssaulters | 已移植：`passenger::can_dock_occupier_garrison` 的突击者分支还会问建筑类型的 `Assaulter.Level`（不为负，且不超过步兵类型的值）；原版分支与突击见 [dormant-stock-rules.md](dormant-stock-rules.md#assaulters) |
| `728EF0` | `10047DD0` | TunnelLocomotionClass_ILocomotion_Process_Dig | 已移植（[ares-subterranean.md](ares-subterranean.md)） |
| `7292CF` | `10047DF0` | TunnelLocomotionClass_sub_7291F0_Dig | 已移植（[ares-subterranean.md](ares-subterranean.md)） |
| `7293DA` | `10047E20` | TunnelLocomotionClass_sub_729370_Dig | 已移植：位于 `ProcessDiggingIn`（0x00729370）中，而后者无人调用（[ares-subterranean.md](ares-subterranean.md)） |
| `7297C4` | `10047E40` | TunnelLocomotionClass_sub_729580_Dig | 已移植（[ares-subterranean.md](ares-subterranean.md)） |
| `7299A9` | `10047E60` | TunnelLocomotionClass_sub_7298F0_Dig | 已移植（[ares-subterranean.md](ares-subterranean.md)） |

Carryall 与飞行器乘客的钩子列在 [ares-techno-hooks.md](ares-techno-hooks.md)。

已移植机制内部的残留：

- `CreateInitialPayload` 会写入乘员的 TechnoExt `GarrisonedIn`，而 VERA 不保留它（见 `sim/ares_garrison.rs`）；被占建筑的 `UpdatePlacement(Redraw)` 属于表现层。
- `DestroyCargo` 只伤害 Carryall；其死亡会杀死被放回货舱的货物，因此货物没有自己的受击接收者（`ares_destroy_refused_carryall` 上的残留）。
- `Convert.Deploy` 走共用的转换所有者，它不会刷新载客量与其余只在建造时设定的状态（`game_entity/type_conversion.rs` 中的残留）。
