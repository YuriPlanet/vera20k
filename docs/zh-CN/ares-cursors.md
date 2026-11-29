---
layout: default
title: "Ares鼠标光标"
lang: zh-CN
---

# Ares鼠标光标 <a id="ares-mouse-cursors"></a>

[English](../ares-cursors.md) · **简体中文** · [Deutsch](../de/ares-cursors.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


当 Ares 玩游戏时 (`RuleSet::ares`)，每个版本都会通过 Ares `[MouseCursors]` 列表绘制软件光标，并让类型命名其操作的光标。超级武器光标是超级武器代码，遵循Ares超级武器（`RuleSet::ares_form`，规则的解读方式）。只有以 Ares 方式读取的规则才能保存列表的行和`Cursor.*` 键，因此以常规方式读取规则的游戏会绘制列表的默认值。没有开关的游戏保留编译的光标表 (`0x0082D028`) 及其动作开关 (`DisplayClass::SetCursorFromAction @ 0x004AAE90`)。

```ini
[MouseCursors]                          ; rulesmd.ini, every Rules pass
Spin=100,8,2,-1,-1,center,middle        ; Frame,Count,Interval,MiniFrame,MiniCount,HotX,HotY
Move=Spin                               ; a name copies that entry's cursor

[MTNK]                                  ; TechnoType
Cursor.Move=Spin                        ; also NoMove, Enter, NoEnter, Deploy, NoDeploy
Cursor.NoMove=none                      ; none stores -1

[GAPILE]                                ; BuildingType
Cursor.Spy=Enter                        ; a spy's infiltration cursor

[105mm]                                 ; WeaponType
Cursor.Attack=Attack
Cursor.AttackOutOfRange=AttackOutOfRange

[SpyPlaneSpecial]                       ; SuperWeaponType with an Ares handler
Cursor=SpyPlane                         ; handler default; constructor Attack
NoCursor=Disallowed                     ; over a cell it may not fire at
```

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/ares_mouse_cursor.rs`：列表 (`MouseCursorTypes`)。默认值 (`InitDefaults @ 10007130`) 是 Ares 名字下的 86 行，其中 6 行首先由 `YR_GameInit_Pre @ 1005D7F0` 动画（钩 `0x52BA78`：ParaDrop、Chronosphere、IronCurtain、Detonate、`0x36`、IvanBomb），然后是 Tote、EngineerDamage、TogglePower、NoTogglePower、InfantryHeal、UnitRepair、TakeVehicle、Sabotage 和修复沟槽 (`0x56..0x5E`)。每个规则传递都会附加其新键，并在同一传递的类型主体之前按列表顺序（`LoadBeforeTypeData @ 1002AEF0`、MouseCursorTypeEntry::LoadFromINI @ 100075B0）读取每个条目。类型键使用 `detail::read<MouseCursorType> @ 1000FB50`（TechnoTypeExt `1003DFB0`、BuildingTypeExt `1000DD40`、WeaponTypeExt `10055520`、SWTypeExt `10033370` 以及处理程序的初始化默认值）。该列表与规则注册表一起存在：保存，在破坏性重置时重建。
- `render/cursor_atlas_ares.rs`：匹配游标是从列表构建的（挂钩`0x5BDC8C`、`0x5BDADF`、`0x5BDDC8`、`0x5BDE64`、`0x5BDBC4`、`0x5BDC1B`、`0x5BDB90`）：每个库存游标都会绘制其行的条目，因此重新定义普通名称会改变它；雷达绘制条目的迷你集，或者在没有条目时绘制其主集。
- `app/input/ares_cursor.rs`：每个查询覆盖表（`Actions::CursorOverrides`，像`0x5BDDC0`一样重置），写入What_Action端口回答的位置：`Cursor.Move`/`NoMove`和悬停的Techno的`Cursor.Enter`/`NoEnter`（`0x6FFEC0`，`0x700600`），自部署游标（`0x7000CD`，位于`0x7400F0`的掩体单位的掩体），武器的 `Cursor.Attack` (`0x70055D`, `0x700AA8`)，对于超出范围的单独选择，`Cursor.AttackOutOfRange` (`0x4AB35A`)； Cursor.Spy 或 Sabotage 用于渗透 (`0x51EE6B`)，TakeVehicle 用于劫持 (`0x51E7BF`)，RepairTrench 在瓦砾上 (`0x51E635`) 和 EngineerDamage (`0x51E5E1`)。 `DisplayClass_SetAction_CustomCursor @ 10057F10` 然后在护罩重新映射后绘制操作的覆盖或其表光标。手持的超级武器会在战术地图和雷达上显示`Cursor` 或`NoCursor` (SWTypeExt::WhatAction @ 10033EB0) (0x653B3A)。
- `app/input/radar.rs`：仅当光标具有雷达框时，覆盖的动作才会保留在雷达上（`0x653CA6`）；其他人保留库存。因此，在 Techno 上，雷达还保留了 Repair（Grinder、depot）和 NoEnter，其 `Cursor.Enter`/`NoEnter` 默认值具有雷达框架，而武装的 Chronosphere 则不会留下任何雷达动作，无论是否选择。

电源模式的 TogglePower 和 NoTogglePower 操作（`0x69281E`、`0x4ABFBE`）位于 [ares-commands.md](ares-commands.md) 中。

光标选择仅用于演示：无模拟状态、RNG 绘制或散列读取列表或覆盖。

## 未涵盖 <a id="not-covered"></a>

- `DisplayClass_ChooseAction_CanSell` (`0x6929FC`) 与单位销售 ([ares-reverse-engineering.md](ares-reverse-engineering.md)) 一起移植。
- `FootClass_ActionOnObject_Allow` (`0x4D7524`) 只能让Ares超级武器的动作达到脚的咔哒声； VERA 的雷达发出 NoCursor 单击，而不是发送它。 `0x4AB366`、`0x4AB44A` 和 `0x5BDD9F` 是 0.A hooks 3.0 不再安装。
- InfantryHeal 和 UnitRepair (`0x5A`/`0x5B`)：治疗臂 (`0x51E710`, `0x73FDBD`) 将它们设置在建制或步兵目标以及任何其他目标 (`unit_repair_feedback`) 上；步兵的治疗直接显示光标。
- 光标为 -1 (`none`) 或超出 Ares 列表故障； VERA 保留库存光标。Ares除以零计数，绘制一帧。
- 覆盖同一帧中留下的另一个选定对象的 What_Action 不会被再现；只有最好的对象的答案才会写下它们。类臂在没有 Techno 梯级的情况下应答的攻击仍然需要 `Cursor.Attack`。
- 未移植的库存重定向（ParaDrop、IronCurtain、ForceShield、PsychicReveal）保留库存超级武器光标； UnitDelivery 和其他处理的类型现在显示它们的 `Cursor`。
