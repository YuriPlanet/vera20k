---
layout: default
title: "可选的 Ares TechnoClass 钩子：治疗单位、部署朝向、裂缝等"
lang: zh-CN
---

# 可选的 Ares TechnoClass 钩子：治疗单位、部署朝向、裂缝等

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

当游戏玩 Ares 时，每个构建都会采用这些钩子 ([Ares](ares.md))；其他游戏保留下面指定的每个原版路径。本页涵盖`Ext/Techno/Hooks.cpp`、`Hooks.Deactivated.cpp`、`Hooks.Gap.cpp`、`Hooks.Mechanical.cpp`、`Hooks.Spotlights.cpp` 和`Ext/TechnoType/Hooks.Weapons.cpp` 的钩子；最后的表格给出了每个人的性格。 `ares-techno-types.md`、`ares-cloak-power.md`、`ares-veterancy.md` 和其他页面已描述的钩子显示为“早已移植”。

```ini
[MyTank]                     ; TechnoType
TurretROT=4                  ; 次要（炮塔）转向速率，否则用 ROT
Passengers.BySize=no         ; 货舱按人头计数，而不是 Size=
ImmuneToBerserk=yes          ; 覆盖 ImmuneToPsionics 对 Psychedelic 的判断
VeteranAbilities=RADIMMUNE   ; also POISONIMMUNE, PSIONICWEAPONIMMUNE
DeployDir=2                  ; 0..7，DeployingAnim 部署者采用的面朝
VoiceRepair=MyRepairVoice    ; 修理武器的攻击语音
GapRadiusInCells=10          ; 按整数读取
SuperGapRadiusInCells=12     ; 按整数读取
HasSpotlight=yes             ; 任意 Techno，在 Unlimbo 时创建
```

## 治疗单位

每个治疗武器（`GetWeaponDamageValue` 小于零）都会扫描步兵、车辆和飞机类别（`or ebx,403Ch`、1004E4A0、钩子 0x6F8EE3/0x6F8F1F）；治疗车辆在 Evaluate_Candidate 中接受任何受损盟友（1004E490、0x6F7FC5；在 CnCNet 录像里还会跳过之后的射程与评分步骤，选扫描时最先遇到的那个），电脑阵营的治疗单位会保留盟友目标、放走非盟友目标（1004E4C0、0x6FA361）。开火错误接受任何受损的 Techno（单位 1004E540、0x741113；步兵 1004E270、0x51C913），ILLEGAL 开火状态会保留它（1004E6E0、0x736E8E；1004E420、0x520731）。携带 TemporalClass 的移动炮塔单位会开火，除非其 SelectWeapon(NULL) 武器是 Temporal（1004BC80、0x741206），因此带 Chrono 炮手的 IFV 仍会移动并发射其他模式。

## 战斗、运输和声音

ReceiveDamage 的报复会打开骑乘攻击者的敞篷运输载具（1004AD10、0x702A38）。等级能力 RADIMMUNE、POISONIMMUNE、PSIONICWEAPONIMMUNE 和 PSIONICSIMMUNE 加入接收者的类型标志（1004A950、0x701BFE）；RADIMMUNE 还会跳过 Foot 的辐射脉冲（10049490、0x4DA584）；`ImmuneToBerserk` 覆盖接收者中的迷幻免疫与开火错误（10049EF0、0x6FC417）。`Passengers.BySize=no` 的单位舱位在其三项房间测试中比较人头与 `Passengers=`，保留 SizeLimit 测试（1004C150/1004C1D0/1004C210）。隐形航母自身的 Detach_All 不再杀死其停靠的生成体（1004A910、0x707B19）。Temporal 更新会释放目标的 JammerClass（1004BB60、0x71A84E）。MindControl 点数显示会计入第一个 MindControl 武器的 Damage（1004B910、0x7162B0）。攻击语音先取 `VoiceRepair`，再取大小写敏感的 `FV` VoiceIFVRepair，然后取等级覆盖并在精英到新兵间回退，最后在 VoiceAttack 上做一次 `RandomRanged` Main 抽签（1004B1D0、0x7090A8）。

## 移动、部署和聚光灯

`TurretROT` 在单位和飞机构造时设置次要朝向的速率（1004BC40、0x735584；10048AC0、0x413FFA）。带 `DeployingAnim=` 的简单部署器会在动画开始前以八分之一圈转向其 `DeployDir`（否则用 `[AudioVisual]`）（1004C2D0、0x739B8A）；着陆的 jumpjet 只按 DeployingAnim 转向（100499F0、0x54C767）；没有 DeployToLand 的空中部署器就在原地部署（1004C380、0x739ADA）。每个 `HasSpotlight=` 的 Techno 都会在 TechnoClass::Unlimbo 处获得其 BuildingLight（1004EDE0、0x6F6D0E/0x6F6F20），替换建筑自身的构造（1004EA10、0x441163）。裂缝半径按整个 TechnoTypeExt 整数读取（1004D330、1004D250、1004D170、1004D1B0）。

## VERA20K 的归属

- `sim/combat/threat_mask.rs`、`greatest_threat.rs`：治疗单位类别与候选人；`sim/world/techno_ai.rs`：放弃盟友目标。
- `sim/combat/fire_error.rs`和`fire_error_world.rs`：U6、U10、I2和T26/T27； `sim/combat/world_fire.rs`：非法射击状态。
- `sim/combat/world_receiver.rs`：报复源和足部辐射； `sim/combat/receiver_call.rs`：接收器免疫。
- `rules/ares_techno_type.rs`：`ImmuneToBerserk`、`DeployDir`；`rules/ares_abilities.rs`：等级豁免；`rules/object_type.rs`：裂缝半径、最大点数、`VoiceRepair`。
- `sim/radio/receive.rs`：按尺寸； `sim/world/lifecycle.rs`：聚光灯构造和生成管理器转发； `sim/temporal.rs`：干扰器。
- `sim/unit_simple_deploy.rs`、`sim/world/jumpjet_cruise.rs`：部署方向；`sim/world/selection_voice.rs`：开火语音；`sim/world/world_spawn/construction.rs`：炮塔 ROT。

## 残留

- 停用的光标与点击动作（`Hooks.Deactivated.cpp`）：单元格 What_Action 在其唯一入口返回 0（`Simulation::cell_move_action`），ClickedAction 的拒绝逻辑会把停用对象从点击的接收者中移除（`Simulation::click_order_receivers`），GetDeactivatedAction 10044AD0 在该对象拥有光标时决定悬停光标（`capability_cursor_for_hover`）。点击路径不需要每个接收者的档位：松开时询问每个选中对象自己的 What_Action 并交给它的 ClickedAction（`0x4AE83A`、`0x4AE844`），其停用拒绝只放行 Detonate（0x37），而 GetDeactivatedAction 只对位于自身上方的单个选中对象回答 Detonate，这正是自点击生产者发送的情形。因此丢弃停用接收者是等效的。当光标所有者被停用时，它的回答决定整个松开，所以没有对象收到命令（`ares_head_hook_selection_click`），按住 Shift 也一样：类钩子在 Techno 的 ToggleSelect（0x700107）之前，它们的 Select 或 0 会在选择之前清除选择（BandBox_LeftUp 0x4ABE4A）。SelectBestObjectForAction 把被 EMP 的对象排为 1。
- 治疗分支：单位的分支（1004E5A0、钩子 0x73FDBD）替换 `Simulation::unit_repair_action` 中的原版分支，步兵分支（1004E2E0、钩子 0x51E710）在 `Simulation::infantry_heal_action` 的盟友测试之后替换原版行。启用 Ares 时，只要所选武器的 Verses 够得到，两者都能治疗任何受损盟友（除非按住 ForceMove），并设置 InfantryHeal/UnitRepair；原版步兵只能治疗受损步兵（0x51E73C），位于 SetCursorFromAction 的 0x3C 行之下。点击会发送同样的 Attack（`healer_object_action`，它先询问步兵行再进入分支）。对非盟友阵营的物体（包括地形物体），治疗步兵回答 AttackSupport（0x51E797）：箭头；Foot 的 case 0x3B（0x4D74E0）会让它进入自身的区域守卫。对任何其他盟友则选择（0x51E78B），但运输载具会继续走后面的行，Alt 的 Move 与 Ctrl+Alt 的 GuardArea 仍然有效。对自身时走 0x51E748 的自分支 GuardArea，除非其类型设置 `NoSelfGuardArea=yes`（10049710；`Simulation::infantry_healer_guards_itself`），或者它是多个选中对象中的工程师——后者会先拒绝 Ctrl 的 Attack（0x51E6B4）。Foot 的 case 0x3B 根据武器 0 的伤害选择任务（0x4D7C93）：武器 0 不能治疗的治疗单位会进入自身 Guard（`attack_support_command`）。在地形物体上，分支的 AttackSupport 取代 Alt 的 Move 与 Ctrl+Alt 的 GuardArea，但不取代 Shift 的 ToggleSelect（`healer_supports_over_terrain`、`healer_terrain_key_order`）。战役中尾部保留 Move Foot 在受掩护盟友上方生成的掩护级（0x51E77F、`heal_arm_keys`）。只有模组才能触达这些，因为没有原版步兵能治疗。在每个构建中，分支都跟随游戏的 Ares 开关（`RuleSet::ares`），其光标也跟随 Ares 光标所有者（`app::input::ares_cursor`）。
- Init_1 的任何武器槽的捕获管理器和寄生虫以及寄生虫槽钩子（0x629804、0x62A020、0x62A7B1）；炮手时间交换（0x74642C、0x74653C）；悬停部署到陆地（0x513EAA、0x514A21、0x514DFE）；Occupier+VehicleThief 过期（0x4D9A83）。
- 生成管理器放出的飞机保持母舰开火点的高度，再加生成管理器的 10 lepton（0x414338）。原版的鱼鹰和大黄蜂也适用；按原版 art 数据，两者都从 10 lepton 高处起飞。
- 原版中休眠：飞行航母的召回单元格（0x6B783B）。
- 演示和音频：损坏火花和烟雾粒子系统列表（0x6FAD49、0x702894）、移动声音（0x4DAA68、0x7101CF）。空袭声音（0x41D5AE、0x41D940）移植到`sim/airstrike.rs`。
- Temporal hook 的 AttachEffect 动画隐藏。

<a id="rulesext-general-keys"></a>
## RulesExt 通用键

在玩 Ares 的游戏中，下面的 RulesExt `[General]` 和 `[AudioVisual]` 键由 LoadBeforeTypeData (`1002AB60`) 或 LoadAfterTypeData (`1002A800`) 中的 `AresGeneralRules` (`rules/native_processing.rs`) 读取，默认值取自构造函数（`1002A360`）。没有 Ares 的游戏不会使用它们。

```ini
[General]
TeamRetaliate=no              ; 已读取，未消费（见下）
AIFriendlyDistance=           ; unset: AISafeDistance
StartInMultiplayerUnitCost=   ; 未设置：平均成本
EnemyWrench=yes
[AudioVisual]
DiskLaserAnimEnabled=no
InfantryElectrocuted=         ; 仅 Find；未设置：ELECTRO，否则 AnimTypes[1]
```

### VERA20K 拥有它们的地方

- `rules/ruleset.rs`：InfDeath=5 动画（InfantryClass_ReceiveDamage_ ElectricDeath `1002C930`，钩子`0x518744`），按最终的 AnimType 注册表解析。
- `sim/team_script_vm/actions.rs`：脚本操作 54 重新组合其参数加上来自基础单位的`AIFriendlyDistance`（否则`AISafeDistance`）单元格（`1003A2A0`，钩子`0x6EFB69`）；动作 53 收集其参数以及来自敌方基地的`AISafeDistance`（`1003A270`，钩子`0x6EF8A1`）。
- `sim/scenario_bootstrap.rs`：一组`StartInMultiplayerUnitCost`每个起始单位的价格（`1001EE10`，钩`0x5D6D9A`）。
- `sim/world/disk_laser.rs`：盘状激光器的命中使其弹头闪烁，并与`DiskLaserAnimEnabled`一起播放其伤害动画（`1004CFF0`，钩`0x4A76ED`）。
- `app/presentation/ui_overlays.rs`：`EnemyWrench`，扭曲测试，修理扳手的帧和偏移，以及所有者关闭该建筑时显示的断电标记，供该玩家与观战者查看（`10049FE0`，钩`0x6F526C`；它仅覆盖建筑物，不包括停用的单位）。乘客点（`1004A280`，钩`0x709D38`）采用TechnoExt::GetPassengerPips（`10044C90`）：只有`PipScale=Passengers`类型，最后一位乘客在前，每个人都夹在左边的点上，在枪手的第一个点之后一个间隔步，`Passengers.BySize`，以及隧道网络；另一个 PipScale 则绘制自己的比例。

### 未涵盖

- `TeamRetaliate`（`1003A180`，钩子`0x6EB432`）被`team_ai::ares_team_retaliate`（[ares-warhead-residuals.md](ares-warhead-residuals.md)）消耗。
- `CanMakeStuffUp` (`100677B0`, hook `0x687C16`; `100680F0`, hook `0x55AFB3`)：Ares 的随机 VeteranRatio/BuildSpeed/BuildupTime 编写了不可变规则，其 90 帧步兵恐慌未移植。
- `Message.SilosNeeded` (`10024AE0`, hook `0x4F8C23`) 被读取但未打印：筒仓 nag 的 EVA 线播放 (`sim/house_eva.rs`)，其消息线需要客户端消息事件 ([ares-tiberium.md](ares-tiberium.md))。
- `UnitsUnsellable`：仓库的单位销售 ([ares-reverse-engineering.md](ares-reverse-engineering.md))。
- `HunterSeeker*` 默认值：[ares-hunter-seeker.md](ares-hunter-seeker.md)。

## 钩子表

移植：在此链中移植。等效：VERA 已经这样做了；代码现在引用了该钩子。不适用：不存在 VERA 对应项。未列出 3.0 DLL 删除的钩子（这些文件中的 34 个）。

### 钩子.cpp

| 钩子 | 名称 | Ares.dll |状态 |
|---|---|---|---|
| `413FFA` | AircraftClass_Init_TurretROT | `10048AC0` | 移植：飞机二次面向 TurretROT |
| `414338` | AircraftClass_Put_SpawnHigh | `10048C10` | 移植：生成的飞机保持其发射 Z（`world/lifecycle/reveal.rs`） |
| `415544` | AircraftClass_Mi_Unload_Blocked | `10048B30` | 移植：[ares-transports.md](ares-transports.md) |
| `415CA6` | AircraftClass_Paradrop_Units | `10048BA0` | 移植：`sim::aircraft::drop_payload`（[ares-country-paradrop.md](ares-country-paradrop.md)） |
| `415DF6` | AircraftClass_Paradrop_Carryall | `10048B80` | 移植：[ares-transports.md](ares-transports.md) |
| `41668B` | AircraftClass_ReceiveDamage | `10048C50` | 早已移植 |
| `416C3A` | AircraftClass_Carryall_Unload_Facing | `10048920` | 移植：[ares-transports.md](ares-transports.md) |
| `416C4D` | AircraftClass_Carryall_Unload_DestroyCargo | `100488C0` | 移植有残留：[ares-transports.md](ares-transports.md) |
| `416C94` | AircraftClass_Carryall_Unload_UpdateCargo | `10048A10` | 移植：[ares-transports.md](ares-transports.md) |
| `416CF4` | AircraftClass_Carryall_Unload_Guard | `100489D0` | 移植：[ares-transports.md](ares-transports.md) |
| `416E37` | AircraftClass_Mi_MoveCarryall_CanTote | `10048B00` | 移植：[ares-transports.md](ares-transports.md) |
| `417D75` | AircraftClass_GetActionOnObject_CanTote | `10048A60` | 移植：[ares-transports.md](ares-transports.md) |
| `417DD2` | AircraftClass_GetActionOnObject_NoManualUnload | `10048A90` | 早已移植 |
| `41946B` | AircraftClass_ReceivedRadioCommand_QueryEnterAsPassenger_KillDriver | `10048CF0` | 移植：[ares-transports.md](ares-transports.md) |
| `41949F` | AircraftClass_ReceivedRadioCommand_SpecificPassengers | `10048D10` | 移植：[ares-transports.md](ares-transports.md) |
| `41BE80` | ObjectClass_DrawRadialIndicator | `10049A70` | ported: `app::presentation::radial_indicators` with `ObjectType::ares_techno_radial_radius`, for the selected non-Buildings |
| `41D5AE` | AirstrikeClass_PointerGotInvalid_AirstrikeAbortSound | `10048DE0` | ported: `sim::airstrike` |
| `41D940` | AirstrikeClass_Fire_AirstrikeAttackVoice | `10048D60` | ported: `sim::airstrike` |
| `446EE2` | BuildingClass_Place_InitialPayload | `10048EB0` | 移植：[ares-transports.md](ares-transports.md) |
| `44A03C` | BuildingClass_Mi_Selling_Transfer | `10048E90` | 早已移植 |
| `4566B0` | BuildingClass_GetRangeOfRadial_Radius | `10048E60` | 移植：建筑半径（`rules::object_type`）；其他 Techno 的指示器为 0x41BE80，已移植 |
| `471C96` | CaptureManagerClass_CanCapture | `10048ED0` | 早已移植 |
| `4D718C` | FootClass_Put_InitialPayload | `100491B0` | 移植：[ares-transports.md](ares-transports.md) |
| `4D85E4` | FootClass_UpdatePosition_TiberiumDamage | `10049280` | 早已移植 |
| `4D98C0` | FootClass_Destroyed | `10049080` | 移植：DontScore/Insignificant 门和`EVA.Lost` ([ares-warhead-residuals.md](ares-warhead-residuals.md)) |
| `4D9920` | FootClass_SelectAutoTarget_Cloaked | `100491E0` | 早已移植 |
| `4D9A83` | FootClass_PointerGotInvalid_OccupierVehicleThief | `10049180` | 残留：Occupier+VehicleThief 目的地到期 |
| `4D9EBD` | FootClass_CanBeSold_SellUnit | `10048FD0` | 早已移植 |
| `4DA584` | FootClass_Update_RadImmune | `10049490` | 移植：RADIMMUNE 跳过足部辐射 |
| `4DA8B2` | FootClass_Update_AnimRate | `100493D0` | 早已移植 |
| `4DAA68` | FootClass_Update_MoveSound | `10049460` | 残留：在磁控管下移动声音（音频） |
| `4DECAE` | FootClass_Crash_Spin | `10049050` | 早已移植 |
| `4DFE00` | FootClass_GarrisonStructure_TakeVehicle | `10049130` | 早已移植 |
| `513EAA` | HoverLocomotionClass_UpdateHover_DeployToLand | `10049670` | 残留：Hover DeployToLand 登陆 |
| `514A21` | HoverLocomotionClass_ILocomotion_Process_DeployToLand | `10049550` | 残留：Hover DeployToLand 登陆 |
| `514DFE` | HoverLocomotionClass_ILocomotion_MoveTo_DeployToLand | `10049510` | 残留：Hover DeployToLand 登陆 |
| `516305` | HoverLocomotionClass_sub_515ED0 | — | 已移植：命令在这一轮处理里结束时，单位速度归零（`hover_speed_update`） |
| `519675` | InfantryClass_UpdatePosition_BeforeInfantrySpecific | `10049820` | 早已移植 |
| `5198AD` | InfantryClass_UpdatePosition_EnteredGrinder | `100498D0` | ported: `sim::reverse_engineering` (ares-reverse-engineering.md) |
| `51CE9A` | InfantryClass_Idle | `10049740` | 早已移植 |
| `51E748` | InfantryClass_GetActionOnObject_NoSelfGuardArea | `10049710` | ported: `Simulation::infantry_healer_guards_itself` |
| `51E7BF` | InfantryClass_GetActionOnObject_CanCapture | `10049690` | 早已移植 |
| `51F76D` | InfantryClass_Unload | `10049790` | 早已移植 |
| `5202F9` | InfantryClass_UpdateVehicleThief_Check | `10049970` | 等效：VehicleThief 或 CanDrive 承认以下内容 |
| `5203F7` | InfantryClass_UpdateVehicleThief_Hijack | `100499A0` | 早已移植 |
| `52138C` | InfantryClass_UpdateDeployment_Deso2 | `100497F0` | 早已移植 |
| `5215F9` | InfantryClass_UpdateDeployment_Deso1 | `100497C0` | 早已移植 |
| `5240BD` | InfantryTypeClass_LoadFromINI_DamageSparks | `100499E0` | 移植：跳过每趟对步兵火花标志的清除（`RulesPassProcessor::process_techno_family`） |
| `53C450` | TechnoClass_CanBePermaMC | `10049DA0` | 早已移植 |
| `54C767` | JumpjetLocomotionClass_State4_54C550_DeployDir | `100499F0` | 移植：jumpjet DeployDir 仅带有 DeployingAnim |
| `5F3FB2` | ObjectClass_Update_MaxFallRate | `10049BA0` | 早已移植 |
| `629804` | ParasiteClass_UpdateSquiddy | `10049C60` | 残留：寄生武器槽（Init_1寄生部分） |
| `62A020` | ParasiteClass_Update | `10049C30` | 残留：寄生武器槽（Init_1寄生部分） |
| `62A7B1` | Parasite_ExitUnit | `10049C90` | 残留：寄生武器槽（Init_1寄生部分） |
| `6B783B` | SpawnManagerClass_Update_SpawnHigh | `10049CC0` | 残留：飞行载体瞄准其单元格生成 |
| `6F3283` | TechnoClass_CanScatter_KillDriver | `10049F90` | 早已移植 |
| `6F407D` | TechnoClass_Init_1 | `1004A530` | 早已移植：颞槽；捕获管理器和任何插槽的寄生虫都是残留的 |
| `6F4103` | TechnoClass_Init_2 | `1004A870` | 等效：跳过原版经理； Init_1 取代了它们 |
| `6F526C` | TechnoClass_DrawExtras_PowerOff | `10049FE0` | 移植：扳手门、帧和偏移以及断电标记 (`app/presentation/ui_overlays.rs`) |
| `6F6A58` | TechnoClass_DrawHealthBar_HidePips_KillDriver | `1004A260` | 早已移植 |
| `6F6AC9` | TechnoClass_Remove | `1004B140` | 早已移植 |
| `6F826E` | TechnoClass_CanAutoTargetObject_CivilianEnemy | `10049D00` | 早已移植 |
| `6F9E50` | TechnoClass_Update | `1004B320` | 早已移植 |
| `6FA743` | TechnoClass_Update_SelfHeal | `1004B820` | 早已移植 |
| `6FACD9` | TechnoClass_Update_DamageSparks | `1004B760` | 早已移植 |
| `6FAD49` | TechnoClass_Update_SparkParticles | `1004B870` | 残留： DamageSparksParticleSystems |
| `6FC0D3` | TechnoClass_CanFire_DisableWeapons | `10049EA0` | 早已移植 |
| `6FC417` | TechnoClass_CanFire_PsionicsImmune | `10049EF0` | 移植：PSIONICSIMMUNE 和 ImmuneToBerserk vs Psychedelic |
| `6FE31C` | TechnoClass_Fire_AllowDamage | `1004A370` | 早已移植 |
| `6FF28F` | TechnoClass_Fire_BerserkROFMultiplier | `1004A3D0` | 早已移植 |
| `700536` | TechnoClass_GetActionOnObject_NoManualFire | `1004A460` | 早已移植 |
| `7008D4` | TechnoClass_GetActionOnCell_NoManualFire | `1004A430` | 早已移植 |
| `700EEC` | TechnoClass_CanDeploySlashUnload_NoManualUnload | `10049E70` | 早已移植 |
| `7014D5` | TechnoClass_ChangeOwnership_RadarJammer | `10049FB0` | 早已移植 |
| `701914` | TechnoClass_ReceiveDamage_Damaging | `1004ACF0` | 之前移植：Aftermath 钩子读取的损坏标志 |
| `701BFE` | TechnoClass_ReceiveDamage_Abilities | `1004A950` | 移植：等级免疫和 ImmuneToBerserk 在此完成；早点进门 |
| `702050` | TechnoClass_ReceiveDamage_SuppressUnitLost | `1004B020` | 早已移植 |
| `702185` | TechnoClass_ReceiveDamage_OverrideVoiceDie | `1004ADA0` | 早已移植 |
| `7021F5` | TechnoClass_ReceiveDamage_OverrideDieSound | `1004AD60` | 早已移植 |
| `702200` | TechnoClass_ReceiveDamage_SpillTiberium | `1004AEC0` | 早已移植 |
| `702216` | TechnoClass_ReceiveDamage_TiberiumHeal | `1004B050` | 早已移植 |
| `702819` | TechnoClass_ReceiveDamage_Aftermath | `1004AB50` | 早已移植 |
| `702894` | TechnoClass_ReceiveDamage_SmokeParticles | `1004AE20` | 残留： DamageSmokeParticleSystems |
| `702A38` | TechnoClass_ReceiveDamage_OpenTopped | `1004AD10` | 移植：报复开启敞篷运输 |
| `702CFE` | TechnoClass_ReceiveDamage_PreventScatter | `1004ADE0` | 早已移植：PreventScatter |
| `702E64` | TechnoClass_RegisterDestruction_Bounty | `1004B100` | 早已移植 |
| `707B19` | TechnoClass_PointerGotInvalid_SpawnCloakOwner | `1004A910` | 移植：隐形航母保留其产卵 |
| `7087EB` | TechnoClass_ShouldRetaliate_KillDriver | `1004B2D0` | 早已移植 |
| `7090A8` | TechnoClass_SelectFiringVoice | `1004B1D0` | ported: `sim::world::selection_voice` |
| `7091D6` | TechnoClass_CanPassiveAquire_KillDriver | `10049F70` | 早已移植 |
| `709D38` | TechnoClass_DrawPipscale_Passengers | `1004A280` | 移植：`scale_pip_draws` 与 GetPassengerPips `10044C90` (`app/presentation/ui_overlays.rs`) |
| `70BE80` | TechnoClass_ShouldSelfHealOneStep | `1004B2F0` | 早已移植 |
| `70DEBA` | TechnoClass_UpdateGattling_Cycle | `1004B6C0` | 早已移植 |
| `70E2B0` | TechnoClass_IronCurtain | `1004A880` | 早已移植 |
| `7101CF` | FootClass_ImbueLocomotor | `10049160` | 残留：在磁控管下移动声音（音频） |
| `7162B0` | TechnoTypeClass_GetPipMax_MindControl | `1004B910` | 移植：MindControl 武器中的 MindControl pips |
| `718275` | TeleportLocomotionClass_MakeRoom | `1004B980` | 早已移植 |
| `71A84E` | TemporalClass_UpdateA | `1004BB60` | 移植：Temporal 释放目标雷达干扰器 |
| `71A917` | TemporalClass_Update_Erase | `1004BBC0` | 早已移植 |
| `732C30` | TechnoClass_IDMatches | `1004A490` | 早已移植 |
| `735584` | UnitClass_CTOR_TurretROT | `1004BC40` | 移植：单位二次面向 TurretROT |
| `73758A` | UnitClass_ReceivedRadioCommand_QueryEnterAsPassenger_KillDriver | `1004C250` | 早已移植 |
| `73762B` | UnitClass_ReceivedRadioCommand_BySize1 | `1004C150` | 移植：Passengers.BySize=no counts head |
| `73769E` | UnitClass_ReceivedRadioCommand_SpecificPassengers | `1004C270` | 移植：`sim::radio::receive::unit_can_enter_radio`（Passengers.Allowed/Disallowed，[ares-building-hooks.md](ares-building-hooks.md)） |
| `73778F` | UnitClass_ReceivedRadioCommand_BySize2 | `1004C190` | 不适用：未表示单位 DockNow (0x15) 分支 |
| `73782F` | UnitClass_ReceivedRadioCommand_BySize3 | `1004C1D0` | 移植：Passengers.BySize=no counts head |
| `737994` | UnitClass_ReceivedRadioCommand_BySize4 | `1004C210` | 移植：Passengers.BySize=no counts head |
| `737F97` | UnitClass_ReceiveDamage | `1004C0E0` | 早已移植 |
| `738749` | UnitClass_Destroy_TiberiumExplosive | `1004BD90` | 早已移植 |
| `739956` | UnitClass_Deploy_Transfer | `10048E90` | 早已移植 |
| `739ADA` | UnitClass_SimpleDeploy_Height | `1004C380` | 移植：机载简单部署器部署； InAir 仅适用于 DeployToLand |
| `739B8A` | UnitClass_SimpleDeploy_Facing | `1004C2D0` | 移植：简单的部署程序首先转向 DeployDir |
| `739F21` | UnitClass_UpdatePosition_Visceroid | `1004C530` | 移植：`Simulation::ares_visceroid_merge`，把原始 Type 写入 `[General] LargeVisceroid`（[ares-tiberium.md](ares-tiberium.md)） |
| `73A1BC` | UnitClass_UpdatePosition_EnteredGrinder | `1004C460` | 移植：`sim::reverse_engineering`，含劫持者退款（[ares-reverse-engineering.md](ares-reverse-engineering.md)） |
| `73DE90` | UnitClass_Mi_Unload_SimpleDeployer | `1004C070` | 移植：[ares-transports.md](ares-transports.md) |
| `740031` | UnitClass_GetActionOnObject_NoManualUnload | `1004BEF0` | 早已移植 |
| `74031A` | UnitClass_GetActionOnObject_NoManualEnter | `1004BEA0` | 早已移植 |
| `741206` | UnitClass_CanFire | `1004BC80` | 移植：移动步兵战车除非其炮手武器是时间武器否则会开火 |
| `741613` | UnitClass_ApproachTarget_OmniCrusher | `1004BC10` | 早已移植 |
| `7418AA` | UnitClass_CrushCell_CrushDamage | `1004BCE0` | 早已移植 |
| `7441B6` | UnitClass_MarkOccupationBits | `1004BFF0` | ported: `track_host::track_raw_mark_at` records the marked plane (`GameEntity::ares_alt_occupation`) |
| `744216` | UnitClass_UnmarkOccupationBits | `1004C3E0` | 移植：`track_host::track_raw_mark_at` 也会清除记录的平面；VERA 的原版过桥与坍塌只标记并清除一个平面，因此它只对位于没有桥位的格子上方、与桥面同高的单位有意义 |
| `74642C` | UnitClass_ReceiveGunner | `1004C110` | 残留：炮手时间交换 |
| `74653C` | UnitClass_RemoveGunner | `1004C2A0` | 残留：炮手时间交换 |
| `746B89` | UnitClass_GetUIName | `1004BF20` | 早已移植 |
| `746C55` | UnitClass_GetUIName_Space | `1004BF90` | 早已移植 |
| `747BCF` | UnitTypeClass_LoadFromINI_Turrets | `1004C620` | 早已移植 |

### Hooks.Deactivated.cpp

| 钩子 | 名称 | Ares.dll |状态 |
|---|---|---|---|
| `417CCB` | AircraftClass_GetActionOnObject_Deactivated | `1004CB00` | 移植：停用的档位（请参阅残留） |
| `417F83` | AircraftClass_GetActionOnCell_Deactivated | `1004CAE0` | 移植：停用的档位（请参阅残留） |
| `4436F7` | BuildingClass_ActionOnCell_Deactivated | `1004CB30` | 移植：停用的档位（请参阅残留） |
| `447218` | BuildingClass_GetActionOnObject_Deactivated | `1004CB70` | 移植：停用的档位（请参阅残留） |
| `447548` | BuildingClass_GetActionOnCell_Deactivated | `1004CB50` | 移植：停用的档位（请参阅残留） |
| `4D74EC` | FootClass_ActionOnObject_Deactivated | `1004CBC0` | 移植：停用的档位（请参阅残留） |
| `4D7D58` | FootClass_ActionOnCell_Deactivated | `1004CBA0` | 移植：停用的档位（请参阅残留） |
| `51D0DD` | InfantryClass_Scatter | `1004CC60` | 早已移植 |
| `51E440` | InfantryClass_GetActionOnObject_Deactivated | `1004CC30` | 移植：停用的档位（请参阅残留） |
| `51F808` | InfantryClass_GetActionOnCell_Deactivated | `1004CC10` | 移植：停用的档位（请参阅残留） |
| `5200B3` | InfantryClass_UpdatePanic | `1004CC80` | 早已移植 |
| `70FBE0` | TechnoClass_Activate | `1004CCB0` | 移植：`Simulation::techno_reactivate`，含工厂队列刷新与声音互斥 |
| `70FC90` | TechnoClass_Deactivate | `1004CDC0` | 移植：`Simulation::techno_deactivate`，含工厂队列刷新与声音互斥 |
| `736135` | UnitClass_Update_Deactivated | `1004CFD0` | 早已移植 |
| `73C143` | UnitClass_DrawVXL_Deactivated | `1004CEA0` | 早已移植 |
| `73DBF9` | UnitClass_Mi_Unload_Decactivated | `1004CF80` | 早已移植 |
| `73FD5A` | UnitClass_GetActionOnObject_Deactivated | `1004CF50` | 移植：停用的档位（请参阅残留） |
| `7404B9` | UnitClass_GetActionOnCell_Deactivated | `1004CF30` | 移植：停用的档位（请参阅残留） |

### Hooks.cpp

| 钩子 | 名称 | Ares.dll |状态 |
|---|---|---|---|
| `44E2B0` | BuildingClass_Mi_Unload_LargeGap | `1004D1B0` | 移植：int 半径 (`toggle_gap_supercharge`)。 Ares 只在电量发生变化时才生效，因此它会跳过原版的移除，也跳过对未运行的未充电发电机做空重加 (`0x44E30E..0x44E326`)：等效：运行边缘 (`0x454B91..0x454BEB`、Ares `0x454BDC`) 会删除正在运行的客户端在更新结束时所持有的裂缝，无论哪种方式，原版的添加在不运行时不会存入任何内容 |
| `454BDC` | BuildingClass_UpdatePowered_LargeGap | `1004D250` | 移植：int GapRadiusInCells |
| `4566D5` | BuildingClass_GetRangeOfRadial_LargeGap | `1004D170` | 移植：GetSensorRange 中的 int radius |
| `65731F` | RadarClass_UpdateMinimap_Lock | `1004D2C0` | 不适用：雷达表面锁定（DirectDraw 性能） |
| `65757C` | RadarClass_UpdateMinimap_Unlock | `1004D2F0` | 不适用：雷达表面解锁 |
| `657CF2` | MapClass_MinimapChanged_Lock1 | `1004D270` | 不适用：小地图表面锁定 |
| `657D35` | MapClass_MinimapChanged_Unlock1 | `1004D2A0` | 不适用：小地图表面解锁 |
| `657D3D` | MapClass_MinimapChanged_Lock2 | `1004D270` | 不适用：小地图表面锁定 |
| `657D8A` | MapClass_MinimapChanged_Unlock2 | `1004D2A0` | 不适用：小地图表面解锁 |
| `6FB1B5` | TechnoClass_CreateGap_LargeGap | `1004D330` | 移植：int GapRadiusInCells |
| `6FB306` | TechnoClass_CreateGap_Optimize | `1004D360` | 等效：相同的单元格写入，更少的 GetCellAt 调用 |
| `6FB4A3` | TechnoClass_CreateGap_LargeGap | `1004D330` | 移植：int GapRadiusInCells |
| `6FB5F0` | TechnoClass_DeleteGap_Optimize | `1004D3A0` | 等效：相同的单元格写入，更少的 GetCellAt 调用 |

### 钩子.机械.cpp

| 钩子 | 名称 | Ares.dll |状态 |
|---|---|---|---|
| `51C913` | InfantryClass_CanFire_Heal | `1004E270` | 移植：医疗人员向任何受损的 Techno 开火 |
| `51E710` | InfantryClass_GetActionOnObject_Heal | `1004E2E0` | ported: `Simulation::infantry_heal_action` (see Residuals) |
| `520731` | InfantryClass_UpdateFiringState_Heal | `1004E420` | 移植：军医保留任何受损的技术目标 |
| `6F7FC5` | TechnoClass_CanAutoTargetObject_Heal | `1004E490` | 已移植：治疗车接受任何受损的盟友，在 CnCNet 录像里选扫描时最先遇到的那个 |
| `6F8EE3` | TechnoClass_FindTargetType_Heal | `1004E4A0` | 移植：治疗单位目标类别 0x403C |
| `6F8F1F` | TechnoClass_FindTargetType_Heal | `1004E4A0` | 移植：治疗单位目标类别 0x403C |
| `6FA361` | TechnoClass_Update_LoseTarget | `1004E4C0` | 移植：电脑治疗单位保留盟友、放走敌人 |
| `736E8E` | UnitClass_UpdateFiringState_Heal | `1004E6E0` | 移植：治疗单位保留任何受损的技术目标 |
| `73FDBD` | UnitClass_GetActionOnObject_Heal | `1004E5A0` | ported: `Simulation::unit_repair_action` (Ares arm) |
| `741113` | UnitClass_CanFire_Heal | `1004E540` | 移植：治疗单位对任何受损的 Techno 开火 |

### Hooks.Spotlights.cpp

| 钩子 | 名称 | Ares.dll |状态 |
|---|---|---|---|
| `435820` | BuildingLightClass_CTOR | `1004EA20` | equivalent: TechnoExt::Spotlight is the owned pointer |
| `435BFA` | BuildingLightClass_Draw_Start | `1004EB30` | 早已移植 |
| `435CD3` | BuildingLightClass_Draw_Spotlight | `1004EAC0` | 早已移植 |
| `436072` | BuildingLightClass_Draw_430 | `1004EAA0` | 等效：基于 StartHeight 的梁高度 |
| `4360D8` | BuildingLightClass_Draw_400 | `1004EA70` | 等效：基于 StartHeight 的梁高度 |
| `4360FF` | BuildingLightClass_Draw_250 | `1004EA40` | 等效：基于 StartHeight 的梁高度 |
| `436459` | BuildingLightClass_Update | `1004EC10` | 早已移植 |
| `436A2D` | BuildingLightClass_PointerGotInvalid_OwnerCloak | `1004EBC0` | 早已移植 |
| `4370C0` | BuildingLightClass_SDDTOR | `1004EBE0` | 等效：析构函数清除拥有的指针 |
| `441163` | BuildingClass_Put_DontSpawnSpotlight | `1004EA10` | 移植：由 Techno hook 制作的建筑灯 |
| `6F6D0E` | TechnoClass_Put_1 | `1004EDE0` | 移植：HasSpotlight 的 Techno 在 Unlimbo 时获得其灯光 |
| `6F6F20` | TechnoClass_Put_2 | `1004EDE0` | 移植：HasSpotlight 的 Techno 在 Unlimbo 时获得其灯光 |

### 钩子.武器.cpp

| 钩子 | 名称 | Ares.dll |状态 |
|---|---|---|---|
| `5F8084` | ObjectTypeClass_UnloadTurretArt | `100423B0` | 等效：没有 18 槽体素绑定到空闲 |
| `5F8277` | ObjectTypeClass_Load3DArt_NoSpawnAlt1 | `10041280` | 移植：单位的 NoSpawnAlt `<Image>WO` 对无论 `Turret=` 如何都必须存在（`rules::voxel_model_plan`） |
| `5F848C` | ObjectTypeClass_Load3DArt_NoSpawnAlt2 | `100413A0` | 移植：跳过把原版 WO 载入炮塔槽（`rules::voxel_model_plan`） |
| `73B6E3` | UnitClass_DrawVXL_NoSpawnAlt | `10041460` | 等效：单位绘制在每个构建中都按名称读取 `{type}WO` 对（`voxel_frame_catalog::unit_atlas_variants`）；残留：`Turret=yes` 的 NoSpawnAlt 单位绘制该车身时不带炮塔，而 Ares 会在其上绘制炮塔（原版和 Brute Force 都没有这种类型） |
| `5F9634` | ObjectTypeClass_LoadFromINI | `100413B0` | 移植：按 Ares 方式读取的 TechnoType 会读取 `AlternateTheaterArt`（`ObjectImageState::read_ares_alternate_theater_art`）；其消费者 Load2DArt（`10041040`、钩子 `0x5F9070`）在 `ObjectImageState::load_unowned_shp` 中移植：当 art INI 含有该节时，用 Image 加一次剧场字母代替 AlternateArcticArt |
| `5F865F` | ObjectTypeClass_Load3DArt_Turrets | `10042220` | 等效：炮塔体素枚举没有 18 界 |
| `5F887B` | ObjectTypeClass_Load3DArt_Barrels | `10042090` | 等效：炮管体素枚举没有 18 界 |
| `70DC70` | TechnoClass_SwitchGunner | `10042480` | 早已移植 |
| `7128C0` | TechnoTypeClass_LoadFromINI_Weapons1 | `10042570` | 等效项：LoadWeapons 读取器 (WeaponSlots) |
| `715B1F` | TechnoTypeClass_LoadFromINI_Weapons2 | `10042590` | 等效：LoadWeapons 读取的艺术 FLH 块 |
| `7177C0` | TechnoTypeClass_GetWeapon | `10042510` | 等效：扩展武器记录 |
| `7177E0` | TechnoTypeClass_GetEliteWeapon | `100424E0` | 等效：扩展武器记录 |
| `717890` | TechnoTypeClass_SetWeaponTurretIndex | `100425A0` | 等效：扩展炮塔表 |
| `7178B0` | TechnoTypeClass_GetWeaponTurretIndex | `10042540` | 等效：扩展炮塔表 |
| `73B90E` | UnitClass_DrawVXL_Barrels1 | `100425D0` | 等效：绘制读取无界索引体素 |
| `73BCCD` | UnitClass_DrawVXL_Barrels2 | `10042610` | 等效：绘制读取无界索引体素 |
| `73BD15` | UnitClass_DrawVXL_Turrets | `10042650` | 等效：绘制读取无界索引体素 |
| `73BD6A` | UnitClass_DrawVXL_Barrels3 | `10042630` | 等效：绘制读取无界索引体素 |
