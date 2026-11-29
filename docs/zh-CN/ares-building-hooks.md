---
layout: default
title: "可选的Ares门、墙壁、沟渠、隧道和基础挂钩"
lang: zh-CN
---

# 可选的Ares门、墙壁、沟渠、隧道和基础挂钩 <a id="optional-ares-gate-wall-trench-tunnel-and-foundation-hooks"></a>

[English](../ares-building-hooks.md) · **简体中文** · [Deutsch](../de/ares-building-hooks.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


当游戏玩 Ares 时，每个构建都会采用这些钩子 ([Ares](ares.md))；其他游戏保留下面指定的每个库存路径。此页面涵盖了其他页面未引用的`Ext/Building/Hooks.Gates.cpp`、`Hooks.Infiltrate.cpp`（侧边栏和AllyWith）、`Hooks.Sensor.cpp`（重绘）、`Hooks.Trenches.cpp`、`Hooks.Tunnels.cpp` 和`Ext/BuildingType/Hooks.cpp`（点、大纲、取消部署）的钩子。最后的表格给出了每个人的性格。

```ini
[SANDTRCH]                ; BuildingType
IsTrench=Sand             ; a trench kind (case-sensitive name); placement
GuardRange=4              ;   links it to a trench of the same kind

[TunnelTypes]
0=Subway                  ; each value names a tunnel type (any case)

[Subway]
Passengers=8              ; each House's network holds this many (-1: any)
MaxSize=0                 ; read, used by nothing in 3.0

[GATUNNEL]                ; BuildingType
Tunnel=Subway             ; an entrance of the Subway network
SizeLimit=15              ; the largest Size= that may enter
```

## 它的作用 <a id="what-it-does"></a>

- **Walls.** `CellClass::IsWallConnectableInDirection`（类型为-1 的`0x00480510`）的任意墙查询回答任何索引的OverlayType 的`Wall=`，而不是普通的GAWALL、NAWALL 和GAFWLL 文字（Ares `10015740`、hook `0x480534`；`sim::cell_kernel::wall_connection_step`）。零售沙袋 (GASAND)、民用围栏 (CAFNCB、CAFNCW、CAFNCP) 和克里姆林宫围墙 (CAKRMW) 现在都算在内：`Wall=yes` 弹头可能会向其后面的目标发射 (`combat::line_of_fire`)，直弹会停在其上 (`world::projectile_collision`)，弹跳会停在其上 (`world::bounce_terrain`)。 Sparks 保留文字：Ares 模拟 Spark 系统，无需 LineTrail 或 AlphaImage 本身 (ParticleSystemExt)，VERA 不会移植 ([ares-anim-particles.md](ares-anim-particles.md))。
- **墙上的门。** `CellClass::Is_Clear_To_Build` (`0x0047C620`) 仅当放置房屋拥有墙时才承认墙上覆盖物上的建筑物；那么任何`Gate=`类型都站在任何`Wall=yes`覆盖层上，并且一个类型在任何索引处的损坏阶段上都站在其自己的`ToOverlay=`覆盖层上，而不仅仅是GASAND、GAWALL和NAWALL。否则，`[General]` WallTower 和门列表将像以前一样决定（Ares `10015780`、钩子`0x47C8AB`；`sim::build_site`）。然后，放置的门会出售其所有者在其基础下的任何 `Wall=yes` 覆盖层的墙（Ares`100156F0`、钩子`0x440709`；`world_spawn::wall_unlimbo`）。每个登机门的零售名称均为 GADUMY； GAGATE_A 是 `Gate=yes` 类型，技术级别为 -1。
- **战壕线。** `IsTrench=` (BuildingTypeExt `+0x84`) 使类型像风暴部分一样可链接：放置它可以填充最多 `GuardRange` 单元到同一房屋或同类战壕的间隙，并且放置光标标记这些单元（buildLines `100113D0`、IsLinkable `1000D770`；`sim::ares_firestorm`、[ares-firestorm.md](ares-firestorm.md)）。
- **战壕穿越。** 选择可以容纳居住者的战壕后，将光标悬停在另一座建筑物上，该建筑物是`CanBeOccupied=`，具有相同的战壕类型，并且其位置位于 256 个lepton（直接邻居）内，在任何库存操作之前显示 Enter（`100171B0`，钩子 `0x44725F`，canTraverseTo `10011690`）； Ares 没有测试所有者，而 Shift 的 ToggleSelect 紧随其后。单击引发 TrenchRedirectClick 事件（0x60，十个字节：目标建筑物的 Cell 和源建筑物；`10016F60`、hook `0x443414`、RaiseTrenchRedirectClick `1006A170`），其处理程序 (`1006A540`) 再次请求 canTraverseTo 获取 Cell 的建筑物，并首先移动 `min(free slots, occupants)` 占用者，重新启动源的发射索引超过计数，并将空的突袭源返回到它的前所有者（doTraverseTo `100130E0`；`sim::ares_garrison`，`app::input::context_order`，`app::input::cursor`）。
- **乘客过滤器。** `Passengers.Allowed` 和 `Passengers.Disallowed`（TechnoTypeExt `+0x4AC`/`+0x4B8`，仅查找 TechnoType 列表）通过发送者的类型 (IsPassengerAllowed `1003DD60`) 来控制承运人的 CAN_LOAD：空的“允许”列表允许任何类型，而“不允许”则拒绝。每座建筑物在其功率测试后都回答否定（`100174E0`，钩子`0x43C326`：隧道，吸收器，掩体，研磨机，仓库，医院等），以及其 ROGER 上的单位运输（`1004C270`，钩子`0x73769E`；`sim::radio::receive`）。要塞没有门禁：占领者通过`CanBeOccupiedBy` (`sim::ares_garrison`) 进入。
- **隧道。** 具有 `Tunnel=` 的建筑物是其所有者该类型网络的入口（HouseExt `+0x64`、`sim::ares_tunnel`，已保存并散列）。当网络在`Passengers=`下有空间并且其`Size=`在建筑物的`SizeLimit=`内时，CAN_LOAD允许英尺，跳过接触容量门，并拒绝控制器或具有捕获管理器的精神控制发送器（`100174E0`）； DOCK_NOW 回答 ROGER (`100176B0`)。步兵可以点击任意入口(`100176E0`)；一个单元的命令将其停放为待处理入口，其牢房入口可像 `UnitAbsorb=` 建筑（`10017830`、`100177F0`）一样进入建筑物。到达后，步兵进入建筑物所有者的网络并单位他们自己的房屋（`10017760`，`10017870`）：集中，加特林和捕获者下降，`EnterTransportSound=`播放，边缘（进入隧道`10009000`）。自点击网络持有脚的入口将其卸载（`100173A0`）：点击是`BuildingClass::ClickedAction_Object`，`ClickedMission(Unload)`在建筑物（vt+0x378，`0x443534`）上的吸收器分支，Ares将其打开到隧道入口（`100172F0`，钩子`0x44351A`；VERA的自点击`UnloadPassengers`）。卸载任务将成员置于后进先出的位置，每次派遣一名成员（UnloadOne `100098A0`、`sim::transport_unload`）。 `PipScale=Passengers` 入口的乘客点显示网络，与 GetPipMax 和隧道的 MaxCap 允许的数量一样多（GetPassengerPips `10044C90`：步兵的 `Pip=`，其他帧 4；`ui_overlays::scale_pip_draws`）。当最后一个入口（没有其他活着的、没有生命的、既没有建造也没有出售的建筑）死亡或被擦除时，网络也随之死亡，归功于 C4 种植者或橡皮擦（`100093C0`）；当它被出售时，每个成员都被放在自己的牢房里并分散(PlaceOne `10009810`)。
- **自定义基础点。** `Foundation=Custom` 基础上的建筑物使用其 `Foundation.X` 作为库存 BuildingType GetPipMax 中的基础宽度（Ares `10010150`、钩 `0x45ECE0`、在 `0x45ECED` 处恢复；`ObjectType::pip_max`）：其泰伯利亚矿和能量点的上限为 `width * 60 / 8`，任何其他 `PipScale=` 保留 TechnoType 答案。

## 不包括在内 <a id="not-included"></a>

- 壕沟遍历：光标和点击行仅是选定建筑物的行；带有战壕的混合选择不会提供它们，并且在友方战壕上按 Ctrl+Alt 会保持其库存空答案。占用者的 TechnoExt `GarrisonedIn` 不会被保留（3.0 中没有任何内容读取它）； VERA 改为移动乘员的载体链接。在网上，VERA 的网络门拒绝源建筑是Ares信任的另一座房屋的事件。
- 隧道：EnterTunnel 在 Limbo 之后而不是之前清除 OnBridge（如`board_passenger` 所做的那样）； UnloadOne 保留最近单元搜索或 Unlimbo 失败的成员，其中本机将车辆放置在单元 (0, 0) 上或将其丢弃。
- `Passengers.Allowed`/`.Disallowed` 还可以控制飞机的货舱（`10048D10`、钩子`0x41949F`），VERA 并不代表这些（没有零售飞机载客）。

## 挂钩 <a id="hooks"></a>

|钩| Ares.dll |名称 |处置 |
|---|---|---|---|
| `0x440709` | `100156F0` | BuildingClass_Put |移植：在`BuildingClass::Unlimbo`的`Gate=`臂中，放置的门出售其所有者在其基础下的任何`Wall=yes`覆盖层的墙壁，放置钩`0x47C8AB`让它站立的墙壁，不仅覆盖0、2和0x1A（`world_spawn::wall_unlimbo`）|
| `0x47C8AB` | `10015780` | CellClass_CanThisExistHere_GateOnWall | CellClass_CanThisExistHere_GateOnWall |移植：`sim::build_site::overlay_admits` |
| `0x480534` | `10015740` | CellClass_AttachesToNeighbourOverlay | CellClass_AttachesToNeighbourOverlay移植：`sim::cell_kernel::wall_connection_step` |
| `0x4574D2` | `10015E70` |建筑等级_渗透_标准 |不适用：侧边栏重新绘制； VERA 每帧重绘侧边栏 |
| `0x457533` | `10015E70` |建筑等级_渗透_标准 |不适用：同上|
| `0x509303` | `10015EE0` | HouseClass_AllyWith_unused | HouseClass_AllyWith_unused |不适用：gamemd `0x005092F0` 没有调用者 |
| `0x4557BC` | `10016DF0` | BuildingClass_SensorArray_BuildingRedraw |不适用：标记隐藏的敌方建筑以进行重绘； VERA 重绘每一帧 |
| `0x455923` | `10016DF0` | BuildingClass_SensorArray_BuildingRedraw |不适用：同上|
| `0x443414` | `10016F60` | BuildingClass_ActionOnObject | 建筑类移植：`app::input::context_order::building_object_orders`引发事件0x60（`AresTrenchRedirectRecord`；处理程序`Simulation::ares_respond_to_trench_redirect`）；它的停用臂是 `Simulation::click_order_receivers` ([ares-techno-hooks.md](ares-techno-hooks.md)) |
| `0x44725F` | `100171B0` | BuildingClass_GetActionOnObject_TargetABuilding | BuildingClass_GetActionOnObject_TargetABuilding | BuildingClass_GetActionOnObject_TargetABuilding移植：`app::input::cursor::capability_cursor_for_hover` 和点击释放，通过`Simulation::ares_can_traverse_to` |
| `0x4C6CCD` | `1006A540` |网络_响应事件 |移植为 0x60：`decode_native_command_record` 保持原始记录，`apply_command` 运行 `Simulation::ares_respond_to_trench_redirect`； 0x61 FirewallToggle 臂没有提升器 ([ares-firestorm.md](ares-firestorm.md)) |
| `0x64B704` | `1006A5F0` | sub_64B660_PayloadSize | sub_64B660_PayloadSize移植：`sim::command::event_body_len` 为 0x60 回答 10 (GetEventPayloadSize `1006A130`)； 0x61 没有加注者 |
| `0x64BE83` | `1006A620` | sub_64BDD0_PayloadSize1 |移植：如上所述，一个有效负载表服务于两个方向 |
| `0x64C314` | `1006A660` | sub_64BDD0_PayloadSize2 |移植：如上所述 |
| `0x4586CA` | `10017220` | BuildingClass_KillOccupiers_EachOccupierKilled | BuildingClass_KillOccupiers_EachOccupierKilled移植：`passenger::garrison_eject::kill_building_occupants` 在每个被攻击的占领者被杀之前运行 evalRaidStatus；向量仍然将它们全部保留在那里，因此只有全部被杀死的钩子`0x458729`才能返回被袭击的建筑物|
| `0x43C326` | `100174E0` | BuildingClass_ReceivedRadioCommand_QueryCanEnter_Tunnel | BuildingClass_ReceivedRadioCommand_QueryCanEnter_Tunnel |移植：`sim::radio::receive::can_load`，包含 IsPassengerAllowed |
| `0x43C716` | `100176B0` | BuildingClass_ReceivedRadioCommand_RequestCompleteEnter_Tunnel | BuildingClass_ReceivedRadioCommand_RequestCompleteEnter_Tunnel | BuildingClass_ReceivedRadioCommand_RequestCompleteEnter_Tunnel |移植：`sim::radio::receive` DOCK_NOW |
| `0x44351A` | `100172F0` | BuildingClass_ActionOnObject_Tunnel |移植：自点击`UnloadPassengers`（`app::input::context_order::self_click`），建筑物上的卸载巨型任务|
| `0x44731C` | `100173A0` | BuildingClass_GetActionOnObject_Tunnel | BuildingClass_GetActionOnObject_Tunnel |移植：`app::input::context_order`自点击，`Command::UnloadPassengers`入场|
| `0x44D8A7` | `100174A0` | BuildingClass_Mi_Unload_Tunnel | BuildingClass_Mi_Unload_Tunnel |移植：`transport_unload::ares_tunnel_mission_unload` |
| `0x442DF2` | `10017350` |建筑类_拆除_隧道 |移植：`crew_survival::spawn_building_survivors` |
| `0x44A37F` | `100173E0` | BuildingClass_Mi_Selling_Tunnel |移植：`production_sell::sale_survivors` |
| `0x71A995` | `100177B0` | TemporalClass_Update_Tunnel | 时间类更新隧道移植：`temporal`擦除|
| `0x73A23F` | `10017870` | UnitClass_UpdatePosition_Tunnel | UnitClass_UpdatePosition_Tunnel |移植：`movement::per_cell::unit_per_cell_absorber` |
| `0x73F606` | `100177F0` | UnitClass_IsCellOccupied_Tunnel | 单元类_IsCellOccupied_Tunnel移植：`world::object_entry` |
| `0x741CE5` | `10017830` | | UnitClass_SetDestination_Tunnel |移植：`movement::track_path` |
| `0x51ED8E` | `100176E0` | InfantryClass_GetActionOnObject_Tunnel | 步兵类_GetActionOnObject_Tunnel |移植：`world::world_orders::entry_click_action` |
| `0x51A2AD` | `10017760` |步兵类_更新位置_隧道 |移植：`movement::per_cell::infantry_per_cell_enter` |
| `0x45ECE0` | `10010150` | BuildingTypeClass_GetMaxPips |移植：`ObjectType::pip_max` |
| `0x465550` | `10010120` | BuildingTypeClass_GetFoundationOutline | BuildingTypeClass_GetFoundationOutline |等效：gamemd `0x00465550` 没有调用者；消费者阅读大纲`Foundation::custom_outline` (`docking::building_dock`) |
| `0x465D4A` | `100101D0` | BuildingTypeClass_IsUndeployable | BuildingTypeClass_IsUndeployable等效：`ObjectType::is_1x1_with_undeploy` 读取 `Foundation::dimensions`，自定义宽度和高度 |
| `0x483D94` | `10014B70` | CellClass_UpdatePassability | CellClass_UpdatePassability移植：SetFirestormState 区域批次中的 `map::resolved_terrain::recalc_zone_type_with_buildings` (`Simulation::ares_firestorm_update_pathfinding`)；其他 Recalc 编写者残差 ([ares-firestorm.md](ares-firestorm.md)) |
