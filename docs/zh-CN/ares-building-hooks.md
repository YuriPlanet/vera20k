---
layout: default
title: "可选的 Ares 大门、墙体、战壕、隧道与地基钩子"
lang: zh-CN
---

# 可选的 Ares 大门、墙体、战壕、隧道与地基钩子

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

游戏按 Ares 运行时（[Ares](ares.md)），每个构建都会接上这些钩子；其他游戏保留下文点名的每一条原版路径。本页覆盖 `Ext/Building/Hooks.Gates.cpp`、`Hooks.Infiltrate.cpp`（侧边栏与 AllyWith 部分）、`Hooks.Sensor.cpp`（重绘）、`Hooks.Trenches.cpp`、`Hooks.Tunnels.cpp` 与 `Ext/BuildingType/Hooks.cpp`（格、轮廓、取消部署）中其他页面未引用的钩子。末尾表格给出每个钩子的处置。

```ini
[SANDTRCH]                ; BuildingType
IsTrench=Sand             ; 一种战壕（名称区分大小写）；放置时
GuardRange=4              ;   把它链到同类型的战壕

[TunnelTypes]
0=Subway                  ; 每个值命名一种隧道类型（不区分大小写）

[Subway]
Passengers=8              ; 每个阵营的网络容纳这么多（-1：不限）
MaxSize=0                 ; 已读取，3.0 中没有任何东西使用

[GATUNNEL]                ; BuildingType
Tunnel=Subway             ; Subway 网络的一个入口
SizeLimit=15              ; 允许进入的最大 Size=
```

## 具体行为

- **墙体。** `CellClass::IsWallConnectableInDirection`（`0x00480510`，类型传 -1）的任意墙查询，对任意索引都返回覆盖物的 `Wall=`，而不再只认原版写死的 GAWALL、NAWALL 与 GAFWLL（Ares `10015740`，钩子 `0x480534`；`sim::cell_kernel::wall_connection_step`）。原版沙袋（GASAND）、民用围栏（CAFNCB、CAFNCW、CAFNCP）与克里姆林宫墙（CAKRMW）现在都算数：`Wall=yes` 弹头可以打它们后面的目标（`combat::line_of_fire`），直线弹丸会停在它们身上（`world::projectile_collision`），弹跳也会停在它们身上（`world::bounce_terrain`）。火花仍保留写死的名称：Ares 自行模拟不带 LineTrail 或 AlphaImage 的火花系统（ParticleSystemExt），VERA 没有移植（[ares-anim-particles.md](ares-anim-particles.md)）。
- **墙上的大门。** `CellClass::Is_Clear_To_Build`（`0x0047C620`）只有在放置阵营拥有该墙时，才允许在墙体覆盖物上建建筑；此后任何 `Gate=` 类型都能站在任何 `Wall=yes` 覆盖物上，某类型也能在其受损阶段站在自己的 `ToOverlay=` 覆盖物的任意索引上，而不只限于 GASAND、GAWALL 与 NAWALL。其余情况仍由 `[General]` 的 WallTower 与大门列表决定（Ares `10015780`，钩子 `0x47C8AB`；`sim::build_site`）。放置后的大门会卖掉其所有者地基下方任意 `Wall=yes` 覆盖物的墙（Ares `100156F0`，钩子 `0x440709`；`world_spawn::wall_unlimbo`）。原版给每种大门都起的名字是 GADUMY；GAGATE_A 是 `Gate=yes` 类型，TechLevel 为 -1。
- **战壕线。** `IsTrench=`（BuildingTypeExt `+0x84`）让类型像风暴段那样可链接：放置时会填平到同阵营或盟友同类型战壕之间最多 `GuardRange` 格的空隙，放置光标会标出这些格（buildLines `100113D0`，IsLinkable `1000D770`；`sim::ares_firestorm`，[ares-firestorm.md](ares-firestorm.md)）。
- **战壕穿越。** 选中一条乘员装得下的战壕后，把光标移到另一座建筑上——它必须是 `CanBeOccupied=` 且有空位、战壕类型相同、其 Location 在 256 leptons 内（正相邻）——会在任何原版操作之前显示 Enter（`100171B0`，钩子 `0x44725F`，canTraverseTo `10011690`）；Ares 不测所有者，Shift 的 ToggleSelect 排在其后。点击会引发 TrenchRedirectClick 事件（0x60，十字节：目标建筑的 Cell 与源建筑；`10016F60`，钩子 `0x443414`，RaiseTrenchRedirectClick `1006A170`），其处理函数（`1006A540`）对 Cell 上的建筑再次询问 canTraverseTo，把 `min(空位, 乘员数)` 名乘员以队首优先移过去，把源的射击索引推进到超过该人数，并把被清空的被袭源建筑交还给原所有者（doTraverseTo `100130E0`；`sim::ares_garrison`、`app::input::context_order`、`app::input::cursor`）。
- **乘客过滤。** `Passengers.Allowed` 与 `Passengers.Disallowed`（TechnoTypeExt `+0x4AC`/`+0x4B8`，仅查找的 TechnoType 列表）按发送者类型决定运载载具的 CAN_LOAD（IsPassengerAllowed `1003DD60`）：Allowed 为空则任何类型都放行，Disallowed 则拒绝。所有建筑在通过电力测试后都回答 NEGATORY（`100174E0`，钩子 `0x43C326`：隧道、吸收器、掩体、粉碎机、补给站、医院都一样），单位运输载具在其 ROGER 处回答（`1004C270`，钩子 `0x73769E`；`sim::radio::receive`）。驻军不设门槛：其乘员经 `CanBeOccupiedBy` 进入（`sim::ares_garrison`）。
- **隧道。** 带 `Tunnel=` 的建筑是其所有者该类型网络的一个入口（HouseExt `+0x64`，`sim::ares_tunnel`，存档并参与哈希）。当网络在 `Passengers=` 下仍有空位、且其 `Size=` 不超过建筑的 `SizeLimit=` 时，CAN_LOAD 放行 Foot，跳过接触容量门槛，并以捕获管理器拒绝控制者或被精神控制的发送者（`100174E0`）；DOCK_NOW 回答 ROGER（`100176B0`）。步兵可以点击任意入口（`100176E0`）；单位的命令会把它停成待进入状态，其单元格进入逻辑像 `UnitAbsorb=` 建筑那样接收该建筑（`10017830`、`100177F0`）。到达后，步兵进入建筑所有者的网络，单位进入自己阵营的网络（`10017760`、`10017870`）：清除聚焦、加特林与捕获者，播放 `EnterTransportSound=`，并置入 Limbo（EnterTunnel `10009000`）。自点击一个网络里还有 Foot 的入口会将其卸下（`100173A0`）：这次点击属于吸收器的 `BuildingClass::ClickedAction_Object` 分支，对建筑下达 `ClickedMission(Unload)`（vt+0x378，`0x443534`），Ares 把该分支开放给隧道入口（`100172F0`，钩子 `0x44351A`；VERA 的自点击 `UnloadPassengers`）。Unload 任务按后进先出放人，每次派出一名（UnloadOne `100098A0`，`sim::transport_unload`）。`PipScale=Passengers` 入口的乘客格显示的是网络，数量受 GetPipMax 与隧道 MaxCap 限制（GetPassengerPips `10044C90`：步兵用其 `Pip=`，否则第 4 帧；`ui_overlays::scale_pip_draws`）。当最后一个入口（该类型没有其他存活、已脱离 Limbo、既未在建也未出售的建筑）死亡或被擦除时，网络随之消亡，归功于 C4 安放者或擦除者（`100093C0`）；出售时，每名成员被放到其单元格上并散开（PlaceOne `10009810`）。
- **自定义地基格。** `Foundation=Custom` 地基上的建筑，在原版 BuildingType GetPipMax 里用其 `Foundation.X` 作为地基宽度（Ares `10010150`，钩子 `0x45ECE0`，于 `0x45ECED` 恢复；`ObjectType::pip_max`）：其泰伯利亚与电力格上限为 `width * 60 / 8`，其他 `PipScale=` 仍用 TechnoType 的答案。

## 未涵盖

- 战壕穿越：光标与点击行只属于纯建筑选择；带战壕的混合选择不提供它们，在友方战壕上按 Ctrl+Alt 仍保留原版的空答案。乘员的 TechnoExt `GarrisonedIn` 不保留（3.0 中没有任何东西读取它）；VERA 改为移动乘员的载具链接。联机时，VERA 的网络门槛会拒绝源建筑属于另一阵营的事件，而 Ares 会信任它。
- 隧道：EnterTunnel 在 Limbo 之后而不是之前清除 OnBridge（与 `board_passenger` 一致）；UnloadOne 会保留最近单元格搜索或 Unlimbo 失败的成员，而原生会把载具放到单元格 (0, 0) 或直接丢下它。
- `Passengers.Allowed`/`.Disallowed` 也限制飞机的货舱（`10048D10`，钩子 `0x41949F`），VERA 不表示这一项（没有原版飞机载客）。

## 钩子

| 钩子 | Ares.dll | 名称 | 处置 |
|---|---|---|---|
| `0x440709` | `100156F0` | BuildingClass_Put | 已移植：在 `BuildingClass::Unlimbo` 的 `Gate=` 分支中，已放置的大门会卖掉其所有者地基下方任意 `Wall=yes` 覆盖物的墙，也就是放置钩子 `0x47C8AB` 允许它站立的那些墙，而不只是覆盖物 0、2 与 0x1A（`world_spawn::wall_unlimbo`） |
| `0x47C8AB` | `10015780` | CellClass_CanThisExistHere_GateOnWall | 已移植：`sim::build_site::overlay_admits` |
| `0x480534` | `10015740` | CellClass_AttachesToNeighbourOverlay | 已移植：`sim::cell_kernel::wall_connection_step` |
| `0x4574D2` | `10015E70` | BuildingClass_Infiltrate_Standard | 不适用：侧边栏重绘；VERA 每帧重绘侧边栏 |
| `0x457533` | `10015E70` | BuildingClass_Infiltrate_Standard | 不适用：同上 |
| `0x509303` | `10015EE0` | HouseClass_AllyWith_unused | 不适用：gamemd `0x005092F0` 没有调用者 |
| `0x4557BC` | `10016DF0` | BuildingClass_SensorArray_BuildingRedraw | 不适用：标记隐身敌方建筑以便重绘；VERA 每帧重绘 |
| `0x455923` | `10016DF0` | BuildingClass_SensorArray_BuildingRedraw | 不适用：同上 |
| `0x443414` | `10016F60` | BuildingClass_ActionOnObject | 已移植：`app::input::context_order::building_object_orders` 引发事件 0x60（`AresTrenchRedirectRecord`；处理函数 `Simulation::ares_respond_to_trench_redirect`）；其停用分支是 `Simulation::click_order_receivers`（[ares-techno-hooks.md](ares-techno-hooks.md)） |
| `0x44725F` | `100171B0` | BuildingClass_GetActionOnObject_TargetABuilding | 已移植：`app::input::cursor::capability_cursor_for_hover` 与点击松开，经 `Simulation::ares_can_traverse_to` |
| `0x4C6CCD` | `1006A540` | Networking_RespondToEvent | 已为 0x60 移植：`decode_native_command_record` 保留原始记录，`apply_command` 运行 `Simulation::ares_respond_to_trench_redirect`；0x61 FirewallToggle 分支没有引发者（[ares-firestorm.md](ares-firestorm.md)） |
| `0x64B704` | `1006A5F0` | sub_64B660_PayloadSize | 已移植：`sim::command::event_body_len` 对 0x60 回答 10（GetEventPayloadSize `1006A130`）；0x61 没有引发者 |
| `0x64BE83` | `1006A620` | sub_64BDD0_PayloadSize1 | 已移植：同上，一张载荷表同时服务两个方向 |
| `0x64C314` | `1006A660` | sub_64BDD0_PayloadSize2 | 已移植：同上 |
| `0x4586CA` | `10017220` | BuildingClass_KillOccupiers_EachOccupierKilled | 已移植：`passenger::garrison_eject::kill_building_occupants` 在每个被攻击驻军的击杀前运行 evalRaidStatus；此时向量里仍保留全部驻军，所以只有全灭钩子 `0x458729` 能让被袭建筑返回 |
| `0x43C326` | `100174E0` | BuildingClass_ReceivedRadioCommand_QueryCanEnter_Tunnel | 已移植：`sim::radio::receive::can_load`，含 IsPassengerAllowed |
| `0x43C716` | `100176B0` | BuildingClass_ReceivedRadioCommand_RequestCompleteEnter_Tunnel | 已移植：`sim::radio::receive` 的 DOCK_NOW |
| `0x44351A` | `100172F0` | BuildingClass_ActionOnObject_Tunnel | 已移植：自点击 `UnloadPassengers`（`app::input::context_order::self_click`），对建筑下达 Unload MegaMission |
| `0x44731C` | `100173A0` | BuildingClass_GetActionOnObject_Tunnel | 已移植：`app::input::context_order` 自点击，`Command::UnloadPassengers` 准入 |
| `0x44D8A7` | `100174A0` | BuildingClass_Mi_Unload_Tunnel | 已移植：`transport_unload::ares_tunnel_mission_unload` |
| `0x442DF2` | `10017350` | BuildingClass_Demolish_Tunnel | 已移植：`crew_survival::spawn_building_survivors` |
| `0x44A37F` | `100173E0` | BuildingClass_Mi_Selling_Tunnel | 已移植：`production_sell::sale_survivors` |
| `0x71A995` | `100177B0` | TemporalClass_Update_Tunnel | 已移植：`temporal` 擦除 |
| `0x73A23F` | `10017870` | UnitClass_UpdatePosition_Tunnel | 已移植：`movement::per_cell::unit_per_cell_absorber` |
| `0x73F606` | `100177F0` | UnitClass_IsCellOccupied_Tunnel | 已移植：`world::object_entry` |
| `0x741CE5` | `10017830` | UnitClass_SetDestination_Tunnel | 已移植：`movement::track_path` |
| `0x51ED8E` | `100176E0` | InfantryClass_GetActionOnObject_Tunnel | 已移植：`world::world_orders::entry_click_action` |
| `0x51A2AD` | `10017760` | InfantryClass_UpdatePosition_Tunnel | 已移植：`movement::per_cell::infantry_per_cell_enter` |
| `0x45ECE0` | `10010150` | BuildingTypeClass_GetMaxPips | 已移植：`ObjectType::pip_max` |
| `0x465550` | `10010120` | BuildingTypeClass_GetFoundationOutline | 等效：gamemd `0x00465550` 没有调用者；轮廓消费方读取 `Foundation::custom_outline`（`docking::building_dock`） |
| `0x465D4A` | `100101D0` | BuildingTypeClass_IsUndeployable | 等效：`ObjectType::is_1x1_with_undeploy` 读取 `Foundation::dimensions`，即自定义宽高 |
| `0x483D94` | `10014B70` | CellClass_UpdatePassability | 已移植：`map::resolved_terrain::recalc_zone_type_with_buildings` 位于 SetFirestormState 的区域批处理（`Simulation::ares_firestorm_update_pathfinding`）；其他 Recalc 写入者仍是残留（[ares-firestorm.md](ares-firestorm.md)） |
