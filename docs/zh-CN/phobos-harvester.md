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

## 来源

- `UnitTypeExt`（`src/Ext/UnitType/Body.h`、`Body.cpp`）读取这六个键。
- `FootClass_MissionAreaGuard_Miner`（`0x4D6D34`，跳至 `0x4D6D69`）。
- `UnitClass_Harvesting` / `UnitClass_Harvest` 的采矿速率钩子（`0x73D515`、`0x73D5D5`、`0x73E951`）。
- `UnitClass_Mission_Unload_DumpAmount`（`0x73E411`）与卸矿速率钩子（`0x73E361`）。
- `UnitClass_MissionHarvest_HarvesterScanAfterUnload`（`0x73E730`）。

## VERA20K 中的归属

- `src/rules/object_type/reader.rs` 与 `src/rules/object_type.rs` 用 Phobos 读取器读取六个键；`src/rules/ruleset/general.rs` 读取两个全局值。
- `src/sim/world/techno_ai/mission_handlers.rs` 让符合条件的矿车留在普通区域警戒路径。
- `src/sim/miner/miner_system.rs` 按类型的采矿速率装载阶段，并在卸矿后执行长扫描。
- `src/sim/miner/refinery_dock.rs` 使用类型的卸矿间隔与卸载上限。

## 残留

- VERA 的货舱以整包矿石表示，原生存储量是浮点数，因此大于 0 但小于 1 的 `HarvesterDumpAmount=` 每次会卸一整包。
- `Harvester.CanGuardArea.RequireTarget=` 使用区域警戒掩码的被动 Greatest Threat 扫描，但不带原生 `Target_And_Estimate_Damage` 的调用局部视线与迷雾输入。
- 同一 Phobos 文档节的 `DefaultToGuardArea=` 与 `Anim.ShouldUseCellDrawer=` 尚未移植。
