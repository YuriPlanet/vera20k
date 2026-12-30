---
layout: default
title: "Phobos 矿车控制"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos 矿车控制

这些语句让矿车保留区域警戒、分批卸矿、自定义采矿与卸矿速率，并在卸矿后返回最近的矿区：

```ini
[General]
HarvesterDumpAmount=0.0        ; 浮点，<=0 表示卸完全部
HarvesterScanAfterUnload=false ; 布尔
Storage.TiberiumIndex=-1       ; 整数，-1 保持原矿石种类，需要 Ares

[VehicleTypes]
0=HARV
[HARV]
Harvester=yes
Harvester.CanGuardArea=false              ; 布尔
Harvester.CanGuardArea.RequireTarget=false
HarvesterScanAfterUnload=yes             ; 布尔，可省略
HarvesterLoadRate=5                      ; 整数，可省略
HarvesterDumpRate=0.01                   ; 分钟，可省略
HarvesterDumpAmount=3                    ; 浮点，可省略
```

`Harvester.CanGuardArea=` 允许矿车执行区域警戒任务，而不是被切换成采矿任务。只有玩家控制的矿车会读取它，AI 矿车照旧工作。打开 `Harvester.CanGuardArea.RequireTarget=` 后，每次进入区域警戒都需要在该类型的区域警戒范围里有目标；没有目标时重新排入采矿任务。

`HarvesterDumpAmount=` 限制矿车每次卸矿的数量，类似《泰伯利亚之日》的机制；小于或等于 0 时一次卸完。写在类型上时覆盖全局 `[General] HarvesterDumpAmount=`。

`HarvesterDumpRate=` 是卸矿动画卸载一份矿石所需的时间，单位为分钟；`HarvesterLoadRate=` 是采矿计时器使用的阶段速率。类型不写时分别继承 `[General] HarvesterDumpRate=` 和 `[General] HarvesterLoadRate=`。

`HarvesterScanAfterUnload=` 让空矿车在卸矿后重新扫描长扫描范围，前往更近的矿区，而不是返回满载时记录的位置。`Weeder=` 矿车保持原版返回路径。该语句可省略，省略时继承 `[General]` 的值。

开启该功能有概率使刚造出的矿车无视重工集结点，因为卸矿后的扫描会重新决定任务目的地。

## 矿厂旁的等待格

满载的矿车离矿厂太远，或矿厂正忙时，会先开到矿厂 `QueueingCell=` 附近的一格。原版按轮式车辆的条件、在全图任意区域里找这一格，因此可能选中矿车到不了的格子，也可能跳过矿车本可以碾压进入的格子。开启 Phobos 后，没有 `Teleporter=yes` 的矿车改用自己的 `SpeedType=` 和 `MovementZone=`，并只在自己能到达的区域里找（`UnitClass_Mission_Harvest_PathfindingFix`，hook `0x73ED66`）。

## 储存的矿石类型

`Storage.TiberiumIndex=` 让单位在 `Refinery.UseStorage=yes` 的建筑卸矿时，把原矿存入指定的矿石槽，而不是所采矿石自己的槽；默认 `-1` 保持原种类。该语句需要 Ares；Phobos 关闭时（`[General] Phobos=no` 或启动器中的 Phobos 设置）不生效，走原本的卸矿路径（Ares 开启时走 Ares 路径，否则走原版路径）。

Phobos 按价值换算：`数量 * 所采矿石.Value / 目标矿石.Value`，每次浮点运算按 binary32 取整，然后调用 `HouseClass::GiveTiberium` 存入，并把原矿数量清零。例如价值 25 的矿石 10 包会变成价值 50 的矿石 5 单位。当所属方会储存资源时，原矿不付现金；Ares 以现金结算的 AI 所属方仍会收到换算后的价值。净化器的奖励仍按现金支付。

VERA 会拒绝超出四个储存槽或已加载矿石类型的索引，也会拒绝价值为 0 的来源或目标，保持原版槽位，而不是除零或丢掉矿石。与 Phobos 钩子一致，该重定向只作用于单位卸矿，不作用于奴隶矿车向主人的卸矿。`Weeder=` 单位的卸矿也会在杂草分支前被同一钩子重定向，因此存入指定矿石且不增加杂草。

## 来源

- `UnitTypeExt`（`src/Ext/UnitType/Body.h`、`Body.cpp`）读取这六个键。
- `FootClass_MissionAreaGuard_Miner`（`0x4D6D34`，跳至 `0x4D6D69`）。
- `UnitClass_Harvesting` / `UnitClass_Harvest` 的采矿速率钩子（`0x73D515`、`0x73D5D5`、`0x73E951`）。
- `UnitClass_Mission_Unload_DumpAmount`（`0x73E411`）与卸矿速率钩子（`0x73E361`）。
- `UnitClass_MissionHarvest_HarvesterScanAfterUnload`（`0x73E730`）。
- `RulesExt::Storage_TiberiumIndex`（`src/Ext/Rules/Body.cpp`）、`UnitClass_Unload_Storage` 的钩子（`0x0073E474`）与 `BuildingExt::StoreTiberium`。

## VERA20K 中的归属

- `src/rules/object_type/reader.rs` 与 `src/rules/object_type.rs` 用 Phobos 读取器读取六个键；`src/rules/ruleset/general.rs` 读取全局值。
- `src/sim/world/techno_ai/mission_handlers.rs` 让符合条件的矿车留在普通区域警戒路径。
- `src/sim/miner/miner_system.rs` 按类型的采矿速率装载阶段，并在卸矿后执行长扫描。
- `src/sim/miner/refinery_dock.rs` 使用类型的卸矿间隔与卸载上限，并在单位卸矿时调用 `src/sim/ares_tiberium_storage.rs::phobos_store_tiberium`。

## 残留

- VERA 的货舱以整包矿石表示，原生存储量是浮点数，因此大于 0 但小于 1 的 `HarvesterDumpAmount=` 每次会卸一整包。
- `Harvester.CanGuardArea.RequireTarget=` 使用区域警戒掩码的被动 Greatest Threat 扫描，但不带原生 `Target_And_Estimate_Damage` 的调用局部视线与迷雾输入。
- 同一 Phobos 文档节的 `DefaultToGuardArea=` 与 `Anim.ShouldUseCellDrawer=` 尚未移植。
- VERA 会拒绝越界的 `Storage.TiberiumIndex=` 或价值为 0 的来源/目标类型，并保持原版槽位；Phobos 不检查这些值。
