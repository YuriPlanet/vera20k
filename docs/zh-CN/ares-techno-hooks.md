---
layout: default
title: "可选的 Ares TechnoClass 挂钩：治疗者、部署面、间隙等"
lang: zh-CN
---

# 可选的 Ares TechnoClass 挂钩：治疗者、部署面、间隙等 <a id="optional-ares-technoclass-hooks-healers-deploy-facing-gaps-and-more"></a>

[English](../ares-techno-hooks.md) · **简体中文** · [Deutsch](../de/ares-techno-hooks.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


当游戏玩 Ares 时，每个构建都会采用这些钩子 ([Ares](ares.md))；其他游戏保留下面指定的每个库存路径。本页涵盖`Ext/Techno/Hooks.cpp`、`Hooks.Deactivated.cpp`、`Hooks.Gap.cpp`、`Hooks.Mechanical.cpp`、`Hooks.Spotlights.cpp` 和`Ext/TechnoType/Hooks.Weapons.cpp` 的钩子；最后的表格给出了每个人的性格。 `ares-techno-types.md`、`ares-cloak-power.md`、`ares-veterancy.md` 和其他页面已描述的挂钩显示为“较早移植”。

```ini
[MyTank]                     ; TechnoType
TurretROT=4                  ; secondary (turret) turn rate, else ROT
Passengers.BySize=no         ; the hold counts heads, not Size=
ImmuneToBerserk=yes          ; overrides ImmuneToPsionics vs Psychedelic
VeteranAbilities=RADIMMUNE   ; also POISONIMMUNE, PSIONICWEAPONIMMUNE
DeployDir=2                  ; 0..7, the facing a DeployingAnim deployer takes
VoiceRepair=MyRepairVoice    ; attack voice of a repairing weapon
GapRadiusInCells=10          ; read as a whole int
SuperGapRadiusInCells=12     ; read as a whole int
HasSpotlight=yes             ; any Techno, made at Unlimbo
```

## 治疗师 <a id="healers"></a>

每个治疗武器（`GetWeaponDamageValue` 低于零）扫描步兵、车辆和飞机类别（`or ebx,403Ch`、1004E4A0、钩子 0x6F8EE3/0x6F8F1F），治疗车辆接受 Evaluate_Candidate 中的任何受损盟友（1004E490、0x6F7FC5），计算机房的治疗者保留一个盟友目标并让非同盟一键（1004E4C0，0x6FA361）。火灾错误接受任何损坏的技术（单元 1004E540，0x741113；步兵 1004E270，0x51C913），非法射击状态保留它（1004E6E0，0x736E8E；1004E420，0x520731）。持有 TemporalClass 的移动炮塔单位除非其 SelectWeapon(NULL) 武器是 Temporal (1004BC80, 0x741206)，否则会开火，因此带有 Chrono 炮手的 IFV 仍会移动并开火其其他模式。

## 战斗、运输和声音 <a id="combat-transports-and-voices"></a>

ReceiveDamage 的报复会开启骑乘攻击者的敞篷运输机（1004AD10，0x702A38）。等级能力 RADIMMUNE、POISONIMMUNE、PSIONICWEAPONIMMUNE 和 PSIONICSIMMUNE 加入接收器中的类型标志（1004A950、0x701BFE）； RADIMMUNE 还会跳过 Foot 辐射脉冲（10049490、0x4DA584）； `ImmuneToBerserk` 覆盖接收器中的迷幻免疫和火灾错误（10049EF0，0x6FC417）。 `Passengers.BySize=no` 单元保持在其三个房间测试中将头与 `Passengers=` 进行比较，保留 SizeLimit 测试 (1004C150/1004C1D0/1004C210)。隐身航母自身的 Detach_All 不再杀死其停靠的生成体（1004A910、0x707B19）。临时更新释放了目标的 JammerClass（1004BB60、0x71A84E）。 MindControl 点刻度计算第一个 MindControl 武器的伤害（1004B910，0x7162B0）。攻击语音采用`VoiceRepair`，然后是区分大小写的`FV` VoiceIFVRepair，然后是精英到新秀后备的排名覆盖，然后是`RandomRanged` VoiceAttack（1004B1D0，0x7090A8）的主要抽签。

## 移动、部署和聚光灯 <a id="movement-deploy-and-spotlights"></a>

`TurretROT` 在单位和飞机构造中设置次要面的速率（1004BC40，0x735584；10048AC0，0x413FFA）。带有 `DeployingAnim=` 的简单部署器在动画开始前的第八个回合中面对其 `DeployDir`（否则 `[AudioVisual]`）（1004C2D0，0x739B8A），着陆跳跃式喷气机仅使用 DeployingAnim（100499F0，0x54C767）转弯，而没有 DeployToLand 的机载部署器部署在它所在的位置（1004C380，0x739ADA）。每个`HasSpotlight=` Techno 都会在 TechnoClass::Unlimbo (1004EDE0, 0x6F6D0E/0x6F6F20) 处获得其 BuildingLight，替换建筑物自身的构造 (1004EA10, 0x441163)。间隙半径是整个 TechnoTypeExt 整数（1004D330、1004D250、1004D170、1004D1B0）。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `sim/combat/threat_mask.rs`、`greatest_threat.rs`：治疗师类别和候选人； `sim/world/techno_ai.rs`：盟军目标掉落。
- `sim/combat/fire_error.rs`和`fire_error_world.rs`：U6、U10、I2和T26/T27； `sim/combat/world_fire.rs`：非法射击状态。
- `sim/combat/world_receiver.rs`：报复源和足部辐射； `sim/combat/receiver_call.rs`：接收器免疫。
- `rules/ares_techno_type.rs`：`ImmuneToBerserk`、`DeployDir`； `rules/ares_abilities.rs`：等级豁免； `rules/object_type.rs`：间隙半径、最大点、`VoiceRepair`。
- `sim/radio/receive.rs`：按尺寸； `sim/world/lifecycle.rs`：聚光灯构造和生成管理器转发； `sim/temporal.rs`：干扰器。
- `sim/unit_simple_deploy.rs`、`sim/world/jumpjet_cruise.rs`：部署目录； `sim/world/selection_voice.rs`：开火声音； `sim/world/world_spawn/construction.rs`：炮塔ROT。

## 残差 <a id="residuals"></a>

- 停用的光标和单击操作 (`Hooks.Deactivated.cpp`)：单元格 What_Action 在其一个条目处回答 0 (`Simulation::cell_move_action`)，ClickedAction 拒绝从单击接收器中删除停用的对象 (`Simulation::click_order_receivers`)，并且 GetDeactivatedAction 10044AD0 决定拥有该对象的对象 (`capability_cursor_for_hover`) 的悬停光标。点击路径不需要每个接收器梯级：发布询问每个选定对象自己的 What_Action 并将其交给其 ClickedAction（`0x4AE83A`、`0x4AE844`），其 Deactivated 拒绝仅通过 Detonate (0x37)，并且 GetDeactivatedAction 仅针对自点击生成器发送的单个选定对象回答 Detonate。因此，丢弃停用的接收器是等效的。当光标所有者被停用时，它的答案决定整个释放，因此没有对象接收命令（`ares_head_hook_selection_click`），在 Shift 下也是如此：类钩子在 Techno 的 ToggleSelect（0x700107）之前，并且它们的 Select 或 0 在选择之前清除选择（BandBox_LeftUp 0x4ABE4A）。 SelectBestObjectForAction 将 EMP 对象排名为 1。
- 治疗兵种：单位的（1004E5A0，钩子 0x73FDBD）取代了 `Simulation::unit_repair_action` 中的库存兵种，步兵（1004E2E0，钩子 0x51E710）在 `Simulation::infantry_heal_action` 中的盟友测试后取代了库存行。与Ares一起，除非持有ForceMove，否则都可以治愈所选武器诗篇到达的任何受损盟友，并设置InfantryHeal/UnitRepair；普通步兵只能治愈 SetCursorFromAction 行 0x3C 下的受伤步兵 (0x51E73C)。单击会发送相同的攻击（`healer_object_action`，它首先询问手臂前面的步兵行）。在与它不结盟的房屋物体上，包括地形物体，治疗步兵回答AttackSupport（0x51E797）：箭头，而Foot的箱子0x3B（0x4D74E0）将其放在其自身的区域守卫上。它选择的任何其他盟友（0x51E78B），但传输继续到后面的行，Alt 的移动和 Ctrl+Alt 的 GuardArea 站立。除非它的类型设置`NoSelfGuardArea=yes`（10049710；`Simulation::infantry_healer_guards_itself`），或者除非它是多个选定对象中的工程师，它首先拒绝Ctrl的攻击（0x51E6B4），否则它会在0x51E748，GuardArea处进行自我武装。 Foot的情况0x3B从武器0的伤害中选择任务（0x4D7C93）：武器0无法治愈的治疗者会自行守卫（`attack_support_command`）。在 Terrain 对象上，手臂的 AttackSupport 取代了 Alt 的 Move 和 Ctrl+Alt 的 GuardArea，但不是 Shift 的 ToggleSelect（`healer_supports_over_terrain`、`healer_terrain_key_order`）。在战役中，尾巴保持移动脚的遮盖横档覆盖遮盖盟友（0x51E77F，`heal_arm_keys`）。只有模组才能达到这些，因为没有零售步兵可以治愈。在每个构建中，手臂都会跟随游戏的 Ares 开关 (`RuleSet::ares`)，它们的光标也会跟随 Ares 光标所有者 (`app::input::ares_cursor`)。
- Init_1 的任何武器槽的捕获管理器和寄生虫以及寄生虫槽挂钩（0x629804、0x62A020、0x62A7B1）；炮手时间交换（0x74642C，0x74653C）；悬停部署到陆地（0x513EAA、0x514A21、0x514DFE）； Occupier+VehicleThief 到期 (0x4D9A83)。
- 零售业休眠：飞行运营商（0x414338、0x6B783B）。
- 演示和音频：损坏火花和烟雾粒子系统列表（0x6FAD49、0x702894）、移动声音（0x4DAA68、0x7101CF）。空袭声音（0x41D5AE、0x41D940）移植到`sim/airstrike.rs`。
- Temporal hook 的 AttachEffect 动画隐藏。

## RulesExt 通用键 <a id="rulesext-general-keys"></a>

在玩 Ares 的游戏中，下面的 RulesExt `[General]` 和 `[AudioVisual]` 键由 LoadBeforeTypeData (`1002AB60`) 或 LoadAfterTypeData (`1002A800`) 中的 `AresGeneralRules` (`rules/native_processing.rs`) 读取，并使用构造函数的 (`1002A360`) 默认值。没有Ares的游戏不会使用它们。

```ini
[General]
TeamRetaliate=no              ; read, not consumed (see below)
AIFriendlyDistance=           ; unset: AISafeDistance
StartInMultiplayerUnitCost=   ; unset: the average cost
EnemyWrench=yes
[AudioVisual]
DiskLaserAnimEnabled=no
InfantryElectrocuted=         ; Find only; unset: ELECTRO, else AnimTypes[1]
```

### VERA20K 拥有它们的地方 <a id="where-vera20k-owns-them"></a>

- `rules/ruleset.rs`：InfDeath=5 动画（InfantryClass_ReceiveDamage_ ElectricDeath `1002C930`，挂钩`0x518744`），根据最终的 AnimType 注册表进行解析。
- `sim/team_script_vm/actions.rs`：脚本操作 54 重新组合其参数加上来自基础单元的`AIFriendlyDistance`（否则`AISafeDistance`）单元格（`1003A2A0`，钩子`0x6EFB69`）；动作 53 收集其参数以及来自敌方基地的`AISafeDistance`（`1003A270`，钩子`0x6EF8A1`）。
- `sim/scenario_bootstrap.rs`：一组`StartInMultiplayerUnitCost`每个起始单位的价格（`1001EE10`，钩`0x5D6D9A`）。
- `sim/world/disk_laser.rs`：盘状激光器的命中使其弹头闪烁，并与`DiskLaserAnimEnabled`一起播放其伤害动画（`1004CFF0`，钩`0x4A76ED`）。
- `app/presentation/ui_overlays.rs`：`EnemyWrench`，扭曲测试，修理扳手的框架和偏移，以及所有者将其关闭的建筑物上的断电标记，供该玩家和观察者使用（`10049FE0`，钩`0x6F526C`；它仅覆盖建筑物，不包括停用的单位）。乘客点（`1004A280`，钩`0x709D38`）采用TechnoExt::GetPassengerPips（`10044C90`）：只有`PipScale=Passengers`类型，最后一位乘客在前，每个人都夹在左边的点上，在枪手的第一个点之后一个间隙步骤，`Passengers.BySize`，以及隧道网络；另一个 PipScale 则绘制自己的比例。

### 未涵盖 <a id="not-covered"></a>

- `TeamRetaliate`（`1003A180`，钩子`0x6EB432`）被`team_ai::ares_team_retaliate`（[ares-warhead-residuals.md](ares-warhead-residuals.md)）消耗。
- `CanMakeStuffUp` (`100677B0`, hook `0x687C16`; `100680F0`, hook `0x55AFB3`)：Ares 的随机 VeteranRatio/BuildSpeed/BuildupTime 编写了不可变规则，其 90 帧步兵恐慌未移植。
- `Message.SilosNeeded` (`10024AE0`, hook `0x4F8C23`) 被读取但未打印：筒仓 nag 的 EVA 线播放 (`sim/house_eva.rs`)，其消息线需要客户端消息事件 ([ares-tiberium.md](ares-tiberium.md))。
- `UnitsUnsellable`：仓库的单位销售 ([ares-reverse-engineering.md](ares-reverse-engineering.md))。
- `HunterSeeker*` 默认值：[ares-hunter-seeker.md](ares-hunter-seeker.md)。

## 挂钩桌 <a id="hook-table"></a>

移植：在此链中移植。等效：VERA 已经这样做了；代码现在引用了该钩子。不适用：不存在 VERA 对应项。未列出 3.0 DLL 删除的挂钩（这些文件中的 34 个）。

### 钩子.cpp <a id="hookscpp"></a>

|钩|名称 | Ares.dll |处置 |
|---|---|---|---|
| `413FFA` | AircraftClass_Init_TurretROT | `10048AC0` |移植：飞机二次面向 TurretROT |
| `414338` | AircraftClass_Put_SpawnHigh | 飞机等级`10048C10` |剩余：生成的飞机保持其发射 Z（飞行航母）|
| `415544` | AircraftClass_Mi_Unload_Blocked | AircraftClass_Mi_Unload_Blocked | AircraftClass_Mi_Unload_Blocked `10048B30` |移植：[ares-transports.md](ares-transports.md) |
| `415CA6` | AircraftClass_Paradrop_Units | 飞机类别_Paradrop_Units `10048BA0` |移植：`sim::aircraft::drop_payload` ([ares-country-paradrop.md](ares-country-paradrop.md)) |
| `415DF6` |飞机类_Paradrop_Carryall | `10048B80` |移植：[ares-transports.md](ares-transports.md) |
| `41668B` | AircraftClass_ReceiveDamage | 飞机类别_接收损坏`10048C50` |较早移植 |
| `416C3A` | AircraftClass_Carryall_Unload_Facing | 飞机类_Carryall_Unload_Facing | `10048920` |移植：[ares-transports.md](ares-transports.md) |
| `416C4D` | AircraftClass_Carryall_Unload_DestroyCargo | 飞机类_携带_卸载_销毁货物`100488C0` |移植有残差：[ares-transports.md](ares-transports.md) |
| `416C94` | AircraftClass_Carryall_Unload_UpdateCargo | 飞机类别_Carryall_Unload_UpdateCargo | `10048A10` |移植：[ares-transports.md](ares-transports.md) |
| `416CF4` | AircraftClass_Carryall_Unload_Guard | 飞机类_Carryall_Unload_Guard | `100489D0` |移植：[ares-transports.md](ares-transports.md) |
| `416E37` | AircraftClass_Mi_MoveCarryall_CanTote | 飞机类别_Mi_MoveCarryall_CanTote `10048B00` |移植：[ares-transports.md](ares-transports.md) |
| `417D75` | AircraftClass_GetActionOnObject_CanTote | AircraftClass_GetActionOnObject_CanTote | `10048A60` |移植：[ares-transports.md](ares-transports.md) |
| `417DD2` | AircraftClass_GetActionOnObject_NoManualUnload | AircraftClass_GetActionOnObject_NoManualUnload `10048A90` |较早移植 |
| `41946B` | AircraftClass_ReceivedRadioCommand_QueryEnterAsPassenger_KillDriver | AircraftClass_ReceivedRadioCommand_QueryEnterAsPassenger_KillDriver | `10048CF0` |移植：[ares-transports.md](ares-transports.md) |
| `41949F` | AircraftClass_ReceivedRadioCommand_SpecificPassengers | AircraftClass_ReceivedRadioCommand_SpecificPassengers | AircraftClass_ReceivedRadioCommand_SpecificPassengers `10048D10` |移植：[ares-transports.md](ares-transports.md) |
| `41BE80` | | ObjectClass_DrawRadialIndicator | `10049A70` |移植：`app::presentation::radial_indicators` 和 `ObjectType::ares_techno_radial_radius`，对于选定的非建筑物 |
| `41D5AE` | AirstrikeClass_PointerGotInvalid_AirstrikeAbortSound | AirstrikeClass_PointerGotInvalid_AirstrikeAbortSound | `10048DE0` |移植：`sim::airstrike` |
| `41D940` | AirstrikeClass_Fire_AirstrikeAttackVoice | 空袭类_Fire_AirstrikeAttackVoice | `10048D60` |移植：`sim::airstrike` |
| `446EE2` | BuildingClass_Place_InitialPayload | BuildingClass_Place_InitialPayload `10048EB0` |移植：[ares-transports.md](ares-transports.md) |
| `44A03C` | BuildingClass_Mi_Selling_Transfer | 建筑类_Mi_Selling_Transfer | `10048E90` |较早移植 |
| `4566B0` | BuildingClass_GetRangeOfRadial_Radius | BuildingClass_GetRangeOfRadial_Radius `10048E60` |移植：建筑物半径（`rules::object_type`）；其他technos的指标是0x41BE80，移植|
| `471C96` | CaptureManagerClass_CanCapture | CaptureManagerClass_CanCapture `10048ED0` |较早移植 |
| `4D718C` | FootClass_Put_InitialPayload | FootClass_Put_InitialPayload | `100491B0` |移植：[ares-transports.md](ares-transports.md) |
| `4D85E4` | FootClass_UpdatePosition_TiberiumDamage | FootClass_UpdatePosition_TiberiumDamage | `10049280` |较早移植 |
| `4D98C0` | FootClass_Destroyed | 脚类_毁坏`10049080` |移植：DontScore/Insignificant 门和`EVA.Lost` ([ares-warhead-residuals.md](ares-warhead-residuals.md)) |
| `4D9920` | FootClass_SelectAutoTarget_Cloaked | FootClass_SelectAutoTarget_Cloaked | `100491E0` |较早移植 |
| `4D9A83` | FootClass_PointerGotInvalid_OccupierVehicleThief | FootClass_PointerGotInvalid_OccupierVehicleThief | `10049180` |剩余：Occupier+VehicleThief 目的地到期 |
| `4D9EBD` | FootClass_CanBeSold_SellUnit | `10048FD0` |较早移植 |
| `4DA584` | FootClass_Update_RadImmune | FootClass_Update_RadImmune | `10049490` |移植：RADIMMUNE 跳过足部辐射 |
| `4DA8B2` | FootClass_Update_AnimRate | FootClass_Update_AnimRate | `100493D0` |较早移植 |
| `4DAA68` | FootClass_Update_MoveSound | FootClass_Update_MoveSound | `10049460` |残余：在磁控管下移动声音（音频）|
| `4DECAE` | FootClass_Crash_Spin | 脚类_崩溃_旋转`10049050` |较早移植 |
| `4DFE00` | FootClass_GarrisonStructure_TakeVehicle | `10049130` |较早移植 |
| `513EAA` | HoverLocomotionClass_UpdateHover_DeployToLand | HoverLocomotionClass_UpdateHover_DeployToLand `10049670` |残差：Hover DeployToLand 登陆 |
| `514A21` | | HoverLocomotionClass_ILocomotion_Process_DeployToLand | HoverLocomotionClass_ILocomotion_Process_DeployToLand `10049550` |残差：Hover DeployToLand 登陆 |
| `514DFE` | | HoverLocomotionClass_ILocomotion_MoveTo_DeployToLand | HoverLocomotionClass_ILocomotion_MoveTo_DeployToLand `10049510` |残差：Hover DeployToLand 登陆 |
| `519675` | InfantryClass_UpdatePosition_BeforeInfantrySpecific | 步兵类别_UpdatePosition_BeforeInfantrySpecific | `10049820` |较早移植 |
| `5198AD` | InfantryClass_UpdatePosition_EnteredGrinder | 步兵类别_UpdatePosition_EnteredGrinder | `100498D0` |移植：`sim::reverse_engineering` (ares-reverse-engineering.md) |
| `51CE9A` |步兵类_空闲 | `10049740` |较早移植 |
| `51E748` | InfantryClass_GetActionOnObject_NoSelfGuardArea | 步兵类_GetActionOnObject_NoSelfGuardArea | `10049710` |移植：`Simulation::infantry_healer_guards_itself` |
| `51E7BF` | InfantryClass_GetActionOnObject_CanCapture | InfantryClass_GetActionOnObject_CanCapture | InfantryClass_GetActionOnObject_CanCapture `10049690` |较早移植 |
| `51F76D` |步兵类_卸载 | `10049790` |较早移植 |
| `5202F9` | InfantryClass_UpdateVehicleThief_Check | 步兵等级_更新车辆小偷_检查`10049970` |等效：VehicleThief 或 CanDrive 承认以下内容 |
| `5203F7` | InfantryClass_UpdateVehicleThief_Hijack | 步兵类_更新车辆盗贼_劫持 | `100499A0` |较早移植 |
| `52138C` |步兵类_更新部署_Deso2 | `100497F0` |较早移植 |
| `5215F9` | InfantryClass_UpdateDeployment_Deso1 | `100497C0` |较早移植 |
| `5240BD` | InfantryTypeClass_LoadFromINI_DamageSparks | InfantryTypeClass_LoadFromINI_DamageSparks | InfantryTypeClass_LoadFromINI_DamageSparks `100499E0` |移植：跳过步兵火花旗的每次清除（`RulesPassProcessor::process_techno_family`）|
| `53C450` |技术课_CanBePermaMC | `10049DA0` |较早移植 |
| `54C767` | JumpjetLocomotionClass_State4_54C550_DeployDir | JumpjetLocomotionClass_State4_54C550_DeployDir | JumpjetLocomotionClass_State4_54C550_DeployDir `100499F0` |移植：jumpjet DeployDir 仅带有 DeployingAnim |
| `5F3FB2` | ObjectClass_Update_MaxFallRate | ObjectClass_Update_MaxFallRate | `10049BA0` |较早移植 |
| `629804` | ParasiteClass_UpdateSquiddy | `10049C60` |剩余：寄生武器槽（Init_1寄生部分）|
| `62A020` | ParasiteClass_更新 | `10049C30` |剩余：寄生武器槽（Init_1寄生部分）|
| `62A7B1` | Parasite_ExitUnit | `10049C90` |剩余：寄生武器槽（Init_1寄生部分）|
| `6B783B` | SpawnManagerClass_Update_SpawnHigh | SpawnManagerClass_Update_SpawnHigh | `10049CC0` |剩余：飞行载体瞄准其细胞生成|
| `6F3283` | TechnoClass_CanScatter_KillDriver | TechnoClass_CanScatter_KillDriver | `10049F90` |较早移植 |
| `6F407D` | TechnoClass_Init_1 | `1004A530` |较早移植：颞槽；捕获管理器和任何插槽的寄生虫都是残留的|
| `6F4103` | TechnoClass_Init_2 | `1004A870` |等效：跳过股票经理； Init_1 取代了它们 |
| `6F526C` | TechnoClass_DrawExtras_PowerOff | `10049FE0` |移植：扳手门、框架和偏移以及断电标记 (`app/presentation/ui_overlays.rs`) |
| `6F6A58` | TechnoClass_DrawHealthBar_HidePips_KillDriver | TechnoClass_DrawHealthBar_HidePips_KillDriver | `1004A260` |较早移植 |
| `6F6AC9` | TechnoClass_删除 | `1004B140` |较早移植 |
| `6F826E` | TechnoClass_CanAutoTargetObject_CivilianEnemy | `10049D00` |较早移植 |
| `6F9E50` |技术类_更新 | `1004B320` |较早移植 |
| `6FA743` | TechnoClass_Update_SelfHeal | 技术类_更新_SelfHeal | `1004B820` |较早移植 |
| `6FACD9` | TechnoClass_Update_DamageSparks | `1004B760` |较早移植 |
| `6FAD49` | TechnoClass_Update_SparkParticles | `1004B870` |残差： DamageSparksParticleSystems |
| `6FC0D3` | TechnoClass_CanFire_DisableWeapons | TechnoClass_CanFire_DisableWeapons | `10049EA0` |较早移植 |
| `6FC417` | TechnoClass_CanFire_PsionicsImmune | `10049EF0` |移植：PSIONICSIMMUNE 和 ImmuneToBerserk vs Psychedelic |
| `6FE31C` | TechnoClass_Fire_AllowDamage | TechnoClass_Fire_AllowDamage | `1004A370` |较早移植 |
| `6FF28F` | TechnoClass_Fire_BerserkROFMultiplier | TechnoClass_Fire_BerserkROFMultiplier | `1004A3D0` |较早移植 |
| `700536` | TechnoClass_GetActionOnObject_NoManualFire | `1004A460` |较早移植 |
| `7008D4` | TechnoClass_GetActionOnCell_NoManualFire | TechnoClass_GetActionOnCell_NoManualFire | `1004A430` |较早移植 |
| `700EEC` | TechnoClass_CanDeploySlashUnload_NoManualUnload | TechnoClass_CanDeploySlashUnload_NoManualUnload | TechnoClass_CanDeploySlashUnload_NoManualUnload `10049E70` |较早移植 |
| `7014D5` | TechnoClass_ChangeOwnership_RadarJammer | `10049FB0` |较早移植 |
| `701914` | TechnoClass_ReceiveDamage_Damaging | TechnoClass_ReceiveDamage_Damaging | `1004ACF0` |之前移植：Aftermath 钩子读取的损坏标志 |
| `701BFE` | TechnoClass_ReceiveDamage_Abilities | TechnoClass_ReceiveDamage_Abilities | `1004A950` |移植：等级免疫和 ImmuneToBerserk 在此完成；早点进门|
| `702050` | TechnoClass_ReceiveDamage_SuppressUnitLost | TechnoClass_ReceiveDamage_SuppressUnitLost | `1004B020` |较早移植 |
| `702185` | TechnoClass_ReceiveDamage_OverrideVoiceDie | TechnoClass_ReceiveDamage_OverrideVoiceDie | `1004ADA0` |较早移植 |
| `7021F5` | TechnoClass_ReceiveDamage_OverrideDieSound | `1004AD60` |较早移植 |
| `702200` | TechnoClass_ReceiveDamage_SpillTiberium | TechnoClass_ReceiveDamage_SpillTiberium | TechnoClass_ReceiveDamage_SpillTiberium | TechnoClass_ReceiveDamage_SpillTiberium `1004AEC0` |较早移植 |
| `702216` | TechnoClass_ReceiveDamage_TiberiumHeal | TechnoClass_ReceiveDamage_TiberiumHeal | `1004B050` |较早移植 |
| `702819` | TechnoClass_ReceiveDamage_Aftermath | TechnoClass_ReceiveDamage_Aftermath | `1004AB50` |较早移植 |
| `702894` | TechnoClass_ReceiveDamage_SmokeParticles | `1004AE20` |残差： DamageSmokeParticleSystems |
| `702A38` | TechnoClass_ReceiveDamage_OpenToppped | `1004AD10` |移植：报复开启敞篷运输|
| `702CFE` | TechnoClass_ReceiveDamage_PreventScatter | TechnoClass_ReceiveDamage_PreventScatter | `1004ADE0` |较早移植：PreventScatter |
| `702E64` | TechnoClass_RegisterDestruction_Bounty | 技术类_RegisterDestruction_Bounty | `1004B100` |较早移植 |
| `707B19` | TechnoClass_PointerGotInvalid_SpawnCloakOwner | TechnoClass_PointerGotInvalid_SpawnCloakOwner | `1004A910` |移植：隐形航母保留其产卵|
| `7087EB` | TechnoClass_ShouldRetaliate_KillDriver | TechnoClass_ShouldRetaliate_KillDriver | `1004B2D0` |较早移植 |
| `7090A8` | TechnoClass_SelectFiringVoice | `1004B1D0` |移植：`sim::world::selection_voice` |
| `7091D6`| TechnoClass_CanPassiveAquire_KillDriver | TechnoClass_CanPassiveAquire_KillDriver | `10049F70` |较早移植 |
| `709D38` | TechnoClass_DrawPipscale_Passengers | `1004A280` |移植：`scale_pip_draws` 与 GetPassengerPips `10044C90` (`app/presentation/ui_overlays.rs`) |
| `70BE80` | TechnoClass_ShouldSelfHealOneStep | TechnoClass_ShouldSelfHealOneStep | `1004B2F0` |较早移植 |
| `70DEBA` | TechnoClass_UpdateGattling_Cycle | `1004B6C0` |较早移植 |
| `70E2B0` |技术课_铁幕 | `1004A880` |较早移植 |
| `7101CF` | FootClass_ImbueLocomotor | `10049160` |残余：在磁控管下移动声音（音频）|
| `7162B0` | TechnoTypeClass_GetPipMax_MindControl | TechnoTypeClass_GetPipMax_MindControl | `1004B910` |移植：MindControl 武器中的 MindControl pips |
| `718275` |传送LocomotionClass_MakeRoom | `1004B980` |较早移植 |
| `71A84E` | TemporalClass_UpdateA | `1004BB60` |移植：Temporal 释放目标雷达干扰器 |
| `71A917` | TemporalClass_Update_Erase | TemporalClass_Update_Erase | `1004BBC0` |较早移植 |
| `732C30` | TechnoClass_IDMatches | `1004A490` |较早移植 |
| `735584` |单位类别_CTOR_TurretROT | `1004BC40` |移植：单元二次面向 TurretROT |
| `73758A` | | UnitClass_ReceivedRadioCommand_QueryEnterAsPassenger_KillDriver | UnitClass_ReceivedRadioCommand_QueryEnterAsPassenger_KillDriver | `1004C250` |较早移植 |
| `73762B` | UnitClass_ReceivedRadioCommand_BySize1 | `1004C150` |移植：Passengers.BySize=no counts head |
| `73769E` | | UnitClass_ReceivedRadioCommand_SpecificPassengers | UnitClass_ReceivedRadioCommand_SpecificPassengers | `1004C270` |移植：`sim::radio::receive::unit_can_enter_radio`（乘客.允许/禁止，[ares-building-hooks.md](ares-building-hooks.md)）|
| `73778F` | | UnitClass_ReceivedRadioCommand_BySize2 | `1004C190` |不适用：未表示单位 DockNow (0x15) 臂 |
| `73782F` | | UnitClass_ReceivedRadioCommand_BySize3 | `1004C1D0` |移植：Passengers.BySize=no counts head |
| `737994` | UnitClass_ReceivedRadioCommand_BySize4 | `1004C210` |移植：Passengers.BySize=no counts head |
| `737F97` | UnitClass_ReceiveDamage | UnitClass_ReceiveDamage | `1004C0E0` |较早移植 |
| `738749` | UnitClass_Destroy_TiberiumExplosive | UnitClass_Destroy_TiberiumExplosive | UnitClass_Destroy_TiberiumExplosive | UnitClass_Destroy_TiberiumExplosive `1004BD90` |较早移植 |
| `739956` |单元类_部署_传输 | `10048E90` |较早移植 |
| `739ADA` | UnitClass_SimpleDeploy_Height | 单元类_简单部署_高度`1004C380` |移植：机载简单部署器部署； InAir 仅适用于 DeployToLand |
| `739B8A` | UnitClass_SimpleDeploy_Facing | UnitClass_SimpleDeploy_Facing `1004C2D0` |移植：简单的部署程序首先转向 DeployDir |
| `739F21` | UnitClass_UpdatePosition_Visceroid | UnitClass_UpdatePosition_Visceroid | `1004C530` |移植：`Simulation::ares_visceroid_merge`，将原始类型存储到`[General] LargeVisceroid` ([ares-tiberium.md](ares-tiberium.md)) |
| `73A1BC` | UnitClass_UpdatePosition_EnteredGrinder | UnitClass_UpdatePosition_EnteredGrinder | `1004C460` |移植：`sim::reverse_engineering`，劫持者退款 (ares-reverse-engineering.md) |
| `73DE90` | | UnitClass_Mi_Unload_SimpleDeployer | `1004C070` |移植：[ares-transports.md](ares-transports.md) |
| `740031` | UnitClass_GetActionOnObject_NoManualUnload | UnitClass_GetActionOnObject_NoManualUnload | `1004BEF0` |较早移植 |
| `74031A` | UnitClass_GetActionOnObject_NoManualEnter | UnitClass_GetActionOnObject_NoManualEnter | `1004BEA0` |较早移植 |
| `741206` | UnitClass_CanFire | `1004BC80` |移植：移动步兵战车除非其炮手武器是时间武器否则会开火
| `741613` | UnitClass_ApproachTarget_OmniCrusher | UnitClass_ApproachTarget_OmniCrusher | `1004BC10` |较早移植 |
| `7418AA` | | UnitClass_CrushCell_CrushDamage | `1004BCE0` |较早移植 |
| `7441B6` | UnitClass_MarkOccupationBits | 单位类别_标记职业位`1004BFF0` |移植：`track_host::track_raw_mark_at` 记录标记的平面 (`GameEntity::ares_alt_occupation`) |
| `744216` | | UnitClass_UnmarkOccupationBits | `1004C3E0` |移植：`track_host::track_raw_mark_at` 也会清除记录的平面； VERA 的零售桥穿越和倒塌标记并清除一个平面，因此仅对于没有桥位的单元上方的甲板高单元很重要 |
| `74642C` | UnitClass_接收枪手 | `1004C110` |残差：炮手时间交换 |
| `74653C` | UnitClass_RemoveGunner | UnitClass_RemoveGunner | `1004C2A0` |残差：炮手时间交换 |
| `746B89` | UnitClass_GetUIName | `1004BF20` |较早移植 |
| `746C55` | UnitClass_GetUIName_Space | UnitClass_GetUIName_Space | `1004BF90` |较早移植 |
| `747BCF` | UnitTypeClass_LoadFromINI_Turrets | UnitTypeClass_LoadFromINI_Turrets | UnitTypeClass_LoadFromINI_Turrets `1004C620` |较早移植 |

### Hooks.Deactivated.cpp <a id="hooksdeactivatedcpp"></a>

|钩|名称 | Ares.dll |处置 |
|---|---|---|---|
| `417CCB` | AircraftClass_GetActionOnObject_Deactivated | AircraftClass_GetActionOnObject_Deactivated `1004CB00` |移植：停用的梯级（请参阅残差）|
| `417F83` | AircraftClass_GetActionOnCell_Deactivated | AircraftClass_GetActionOnCell_Deactivated | `1004CAE0` |移植：停用的梯级（请参阅残差）|
| `4436F7` | BuildingClass_ActionOnCell_Deactivated | BuildingClass_ActionOnCell_Deactivated | `1004CB30` |移植：停用的梯级（请参阅残差）|
| `447218` | BuildingClass_GetActionOnObject_Deactivated | BuildingClass_GetActionOnObject_Deactivated | `1004CB70` |移植：停用的梯级（请参阅残差）|
| `447548` | BuildingClass_GetActionOnCell_Deactivated | BuildingClass_GetActionOnCell_Deactivated | `1004CB50` |移植：停用的梯级（请参阅残差）|
| `4D74EC` | FootClass_ActionOnObject_Deactivated | FootClass_ActionOnObject_Deactivated | `1004CBC0` |移植：停用的梯级（请参阅残差）|
| `4D7D58` | FootClass_ActionOnCell_Deactivated | FootClass_ActionOnCell_Deactivated | `1004CBA0` |移植：停用的梯级（请参阅残差）|
| `51D0DD` |步兵类别_分散| `1004CC60` |较早移植 |
| `51E440` | InfantryClass_GetActionOnObject_Deactivated | InfantryClass_GetActionOnObject_Deactivated | `1004CC30` |移植：停用的梯级（请参阅残差）|
| `51F808` | InfantryClass_GetActionOnCell_Deactivated | InfantryClass_GetActionOnCell_Deactivated | `1004CC10` |移植：停用的梯级（请参阅残差）|
| `5200B3` | InfantryClass_UpdatePanic | 步兵等级更新`1004CC80` |较早移植 |
| `70FBE0` | TechnoClass_激活| `1004CCB0` |移植：`Simulation::techno_reactivate`，带有工厂队列刷新和声音互斥 |
| `70FC90` | TechnoClass_停用 | `1004CDC0` |移植：`Simulation::techno_deactivate`，带有工厂队列刷新和声音互斥 |
| `736135` | UnitClass_Update_Deactivated | UnitClass_Update_Deactivated | `1004CFD0` |较早移植 |
| `73C143` | UnitClass_DrawVXL_Deactivated | UnitClass_DrawVXL_Deactivated | `1004CEA0` |较早移植 |
| `73DBF9` | UnitClass_Mi_Unload_Decactivated | UnitClass_Mi_Unload_Decactivated | `1004CF80` |较早移植 |
| `73FD5A` | UnitClass_GetActionOnObject_Deactivated | UnitClass_GetActionOnObject_Deactivated | `1004CF50` |移植：停用的梯级（请参阅残差）|
| `7404B9` | UnitClass_GetActionOnCell_Deactivated | UnitClass_GetActionOnCell_Deactivated | `1004CF30` |移植：停用的梯级（请参阅残差）|

### Hooks.cpp <a id="hooksgapcpp"></a>

|钩|名称 | Ares.dll |处置 |
|---|---|---|---|
| `44E2B0` | BuildingClass_Mi_Unload_LargeGap | `1004D1B0` |移植：int 半径 (`toggle_gap_supercharge`)。 Ares 仅在电量发生变化时才起作用，因此它会跳过库存移除和对不运行的未充电发电机进行空重新添加 (`0x44E30E..0x44E326`)：等效：运行边缘 (`0x454B91..0x454BEB`、Ares `0x454BDC`) 会删除正在运行的客户端在更新结束时所持有的间隙，无论哪种方式，库存的添加在不运行时不会存入任何内容 |
| `454BDC` | BuildingClass_UpdatePowered_LargeGap | `1004D250` |移植：int GapRadiusInCells |
| `4566D5` | BuildingClass_GetRangeOfRadial_LargeGap | BuildingClass_GetRangeOfRadial_LargeGap | `1004D170` |移植：GetSensorRange 中的 int radius |
| `65731F` | RadarClass_UpdateMinimap_Lock | RadarClass_UpdateMinimap_Lock | RadarClass_UpdateMinimap_Lock `1004D2C0` |不适用：雷达表面锁定（DirectDraw 性能）|
| `65757C` | RadarClass_UpdateMinimap_Unlock | 雷达类_更新小地图_解锁`1004D2F0` |不适用：雷达表面解锁|
| `657CF2` | MapClass_MinimapChanged_Lock1 | `1004D270` |不适用：小地图表面锁定|
| `657D35` | MapClass_MinimapChanged_Unlock1 | `1004D2A0` |不适用：小地图表面解锁|
| `657D3D` | MapClass_MinimapChanged_Lock2 | `1004D270` |不适用：小地图表面锁定|
| `657D8A` | MapClass_MinimapChanged_Unlock2 | `1004D2A0` |不适用：小地图表面解锁|
| `6FB1B5` | TechnoClass_CreateGap_LargeGap | `1004D330` |移植：int GapRadiusInCells |
| `6FB306` | TechnoClass_CreateGap_Optimize | 技术类_CreateGap_Optimize `1004D360` |等效：相同的单元格写入，更少的 GetCellAt 调用 |
| `6FB4A3` | TechnoClass_CreateGap_LargeGap | `1004D330` |移植：int GapRadiusInCells |
| `6FB5F0` | TechnoClass_DeleteGap_Optimize | TechnoClass_DeleteGap_Optimize | `1004D3A0` |等效：相同的单元格写入，更少的 GetCellAt 调用 |

### 钩子.机械.cpp <a id="hooksmechanicalcpp"></a>

|钩|名称 | Ares.dll |处置 |
|---|---|---|---|
| `51C913` |步兵类_CanFire_Heal | `1004E270` |移植：医疗人员向任何受损的 Techno 开火 |
| `51E710` | InfantryClass_GetActionOnObject_Heal | 步兵类_GetActionOnObject_Heal | `1004E2E0` |移植：`Simulation::infantry_heal_action`（参见残差）|
| `520731` |步兵类_更新射击状态_治疗 | `1004E420` |移植：军医保留任何受损的技术目标|
| `6F7FC5` | TechnoClass_CanAutoTargetObject_Heal | TechnoClass_CanAutoTargetObject_Heal | `1004E490` |移植：治疗车可以带走任何受损的盟友|
| `6F8EE3` | TechnoClass_FindTargetType_Heal | TechnoClass_FindTargetType_Heal | `1004E4A0` |移植：治疗者目标类别 0x403C |
| `6F8F1F` | TechnoClass_FindTargetType_Heal | TechnoClass_FindTargetType_Heal | `1004E4A0` |移植：治疗者目标类别 0x403C |
| `6FA361` | TechnoClass_Update_LoseTarget | `1004E4C0` |移植：电脑治疗师保持盟友，减少敌人|
| `736E8E` | UnitClass_UpdateFiringState_Heal | UnitClass_UpdateFiringState_Heal | UnitClass_UpdateFiringState_Heal `1004E6E0` |移植：治疗单位保留任何受损的技术目标 |
| `73FDBD` | UnitClass_GetActionOnObject_Heal | UnitClass_GetActionOnObject_Heal | `1004E5A0` |移植：`Simulation::unit_repair_action`（Ares手臂）|
| `741113` | UnitClass_CanFire_Heal | 单位类别_CanFire_Heal | `1004E540` |移植：治疗单位对任何受损的 Techno 开火 |

### Hooks.Spotlights.cpp <a id="hooksspotlightscpp"></a>

|钩|名称 | Ares.dll |处置 |
|---|---|---|---|
| `435820` |建筑灯光类_CTOR | `1004EA20` |等价：TechnoExt::Spotlight 是拥有的指针 |
| `435BFA` | BuildingLightClass_Draw_Start | BuildingLightClass_Draw_Start | `1004EB30` |较早移植 |
| `435CD3` | BuildingLightClass_Draw_Spotlight | BuildingLightClass_Draw_Spotlight | `1004EAC0` |较早移植 |
| `436072` | BuildingLightClass_Draw_430 | `1004EAA0` |等效：基于 StartHeight 的梁高度 |
| `4360D8` | BuildingLightClass_Draw_400 | BuildingLightClass_Draw_400 | BuildingLightClass_Draw_400 `1004EA70` |等效：基于 StartHeight 的梁高度 |
| `4360FF` | BuildingLightClass_Draw_250 | `1004EA40` |等效：基于 StartHeight 的梁高度 |
| `436459` | BuildingLightClass_更新 | `1004EC10` |较早移植 |
| `436A2D` | BuildingLightClass_PointerGotInvalid_OwnerCloak | BuildingLightClass_PointerGotInvalid_OwnerCloak | BuildingLightClass_PointerGotInvalid_OwnerCloak `1004EBC0` |较早移植 |
| `4370C0` | BuildingLightClass_SDDTOR | `1004EBE0` |等效：析构函数清除拥有的指针 |
| `441163` | BuildingClass_Put_DontSpawnSpotlight | `1004EA10` |移植：由 Techno hook 制作的建筑灯 |
| `6F6D0E` | TechnoClass_Put_1 | `1004EDE0` |移植：HasSpotlight Techno 在 Unlimbo 上大放光彩 |
| `6F6F20` | TechnoClass_Put_2 | `1004EDE0` |移植：HasSpotlight Techno 在 Unlimbo 上大放光彩 |

### 钩子.武器.cpp <a id="hooksweaponscpp"></a>

|钩|名称 | Ares.dll |处置 |
|---|---|---|---|
| `5F8084` | | ObjectTypeClass_UnloadTurretArt | `100423B0` |等效：没有 18 槽体素绑定到空闲 |
| `5F8277` | | ObjectTypeClass_Load3DArt_NoSpawnAlt1 | `10041280` |移植：需要一个单位的 NoSpawnAlt `<Image>WO` 对，无论它的 `Turret=` (`rules::voxel_model_plan`) |
| `5F848C` | | ObjectTypeClass_Load3DArt_NoSpawnAlt2 | ObjectTypeClass_Load3DArt_NoSpawnAlt2 | `100413A0` |移植：跳过库存WO加载到炮塔插槽中（`rules::voxel_model_plan`）|
| `73B6E3` | UnitClass_DrawVXL_NoSpawnAlt | UnitClass_DrawVXL_NoSpawnAlt | `10041460` |等效：单元绘制在每个构建中按名称读取 `{type}WO` 对 (`voxel_frame_catalog::unit_atlas_variants`)；残差：`Turret=yes` NoSpawnAlt 单位绘制没有炮塔的主体，而Ares在其上方绘制炮塔（零售和蛮力没有这种类型） |
| `5F9634` |对象类型类_LoadFromINI | `100413B0` |移植：TechnoType 以 Ares 方式读取 `AlternateTheaterArt` (`ObjectImageState::read_ares_alternate_theater_art`)；它的消费者Load2DArt（`10041040`，钩`0x5F9070`）被移植到`ObjectImageState::load_unowned_shp`：图像加上剧院字母，一旦艺术INI有该部分，代替AlternateArcticArt |
| `5F865F` | | ObjectTypeClass_Load3DArt_Turrets | ObjectTypeClass_Load3DArt_Turrets `10042220` |等效：炮塔体素枚举没有 18 界 |
| `5F887B` | | ObjectTypeClass_Load3DArt_Barrels | ObjectTypeClass_Load3DArt_Barrels `10042090` |等效：桶体素枚举没有 18 界 |
| `70DC70` |技术类_SwitchGunner | `10042480` |较早移植 |
| `7128C0` | TechnoTypeClass_LoadFromINI_Weapons1 | `10042570` |等效项：LoadWeapons 读取器 (WeaponSlots) |
| `715B1F` | TechnoTypeClass_LoadFromINI_Weapons2 | TechnoTypeClass_LoadFromINI_Weapons2 | `10042590` |等效：LoadWeapons 读取的艺术 FLH 块 |
| `7177C0` | TechnoTypeClass_GetWeapon | 技术类型类_GetWeapon | `10042510` |等效：扩展武器记录|
| `7177E0` | TechnoTypeClass_GetEliteWeapon | 技术类型类_GetEliteWeapon | `100424E0` |等效：扩展武器记录|
| `717890` | TechnoTypeClass_SetWeaponTurretIndex | 技术类型类_SetWeaponTurretIndex | `100425A0` |等效： 扩展转塔工作台|
| `7178B0` | TechnoTypeClass_GetWeaponTurretIndex | `10042540` |等效： 扩展转塔工作台|
| `73B90E` | UnitClass_DrawVXL_Barrels1 | `100425D0` |等效：绘制读取无界索引体素 |
| `73BCCD` | UnitClass_DrawVXL_Barrels2 | `10042610` |等效：绘制读取无界索引体素 |
| `73BD15` | UnitClass_DrawVXL_Turrets | UnitClass_DrawVXL_Turrets `10042650` |等效：绘制读取无界索引体素 |
| `73BD6A` | UnitClass_DrawVXL_Barrels3 | `10042630` |等效：绘制读取无界索引体素 |
