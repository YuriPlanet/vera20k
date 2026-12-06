---
layout: default
title: "Ares 鼠标光标"
lang: zh-CN
---

# Ares 鼠标光标

对局按 Ares 运行时（`RuleSet::ares`），每个构建都通过 Ares 的 `[MouseCursors]` 列表绘制软件光标，并允许类型为各自的动作指定光标。超级武器光标属于超级武器代码，随 Ares 超级武器走（`RuleSet::ares_form`，即规则以何种方式读取）。只有以 Ares 方式读取的规则才保有该列表的各行与 `Cursor.*` 键，因此规则按原版方式读取的对局绘制的是列表默认值。两个开关都没有的对局保留编译进程序的光标表（`0x0082D028`）及其动作切换（`DisplayClass::SetCursorFromAction @ 0x004AAE90`）。

```ini
[MouseCursors]                          ; rulesmd.ini，每轮 Rules
Spin=100,8,2,-1,-1,center,middle        ; 帧、数量、间隔、迷你帧、迷你数量、热区 X、热区 Y
Move=Spin                               ; 名称会复制该条目的光标

[MTNK]                                  ; TechnoType
Cursor.Move=Spin                        ; 另有 NoMove、Enter、NoEnter、Deploy、NoDeploy
Cursor.NoMove=none                      ; none 存为 -1

[GAPILE]                                ; BuildingType
Cursor.Spy=Enter                        ; 间谍的渗透光标

[105mm]                                 ; WeaponType
Cursor.Attack=Attack
Cursor.AttackOutOfRange=AttackOutOfRange

[SpyPlaneSpecial]                       ; 带 Ares 处理程序的 SuperWeaponType
Cursor=SpyPlane                         ; 处理程序的默认值；构造函数里为 Attack
NoCursor=Disallowed                     ; 在它不能开火的格子上
```

## VERA20K 的归属

- `rules/ares_mouse_cursor.rs`：该列表（`MouseCursorTypes`）。默认值（`InitDefaults @ 10007130`）是 Ares 命名下的 86 行原版条目，其中 6 行先由 `YR_GameInit_Pre @ 1005D7F0` 动画化（钩子 `0x52BA78`：ParaDrop、Chronosphere、IronCurtain、Detonate、`0x36`、IvanBomb），接着是 Tote、EngineerDamage、TogglePower、NoTogglePower、InfantryHeal、UnitRepair、TakeVehicle、Sabotage 与 RepairTrench（`0x56..0x5E`）。每趟规则加载都会追加自己的新键，并按列表顺序读取每个条目（`LoadBeforeTypeData @ 1002AEF0`、`MouseCursorTypeEntry::LoadFromINI @ 100075B0`），时机在同一趟的类型主体之前。类型键使用 `detail::read<MouseCursorType> @ 1000FB50`（TechnoTypeExt `1003DFB0`、BuildingTypeExt `1000DD40`、WeaponTypeExt `10055520`、SWTypeExt `10033370`，以及各处理程序 Initialize 时的默认值）。该列表随规则注册表存放：参与存档，在破坏性重置时重建。
- `render/cursor_atlas_ares.rs`：对局光标由该列表构建（钩子 `0x5BDC8C`、`0x5BDADF`、`0x5BDDC8`、`0x5BDE64`、`0x5BDBC4`、`0x5BDC1B`、`0x5BDB90`）：每个原版光标都绘制自己那一行的条目，因此重定义原版名字就会改变它；雷达绘制条目的迷你集，没有迷你集时用主集。
- `app/input/ares_cursor.rs`：逐查询的覆盖表（`Actions::CursorOverrides`，按 `0x5BDDC0` 的方式重置），写入点是 What_Action 移植版给出答案的地方：`Cursor.Move`/`NoMove` 与悬停科技对象的 `Cursor.Enter`/`NoEnter`（`0x6FFEC0`、`0x700600`）、自行部署光标（`0x7000CD`，掩体内单位的掩体在 `0x7400F0`）、武器的 `Cursor.Attack`（`0x70055D`、`0x700AA8`），以及对单个选中目标超距时的 `Cursor.AttackOutOfRange`（`0x4AB35A`）；渗透用 `Cursor.Spy` 或 Sabotage（`0x51EE6B`），劫持用 TakeVehicle（`0x51E7BF`），瓦砾上用 RepairTrench（`0x51E635`），EngineerDamage（`0x51E5E1`）。随后 `DisplayClass_SetAction_CustomCursor @ 10057F10` 在完成黑幕重映射之后，绘制动作的覆盖光标或表内光标。带处理程序的超级武器会显示 `Cursor` 或 `NoCursor`（`SWTypeExt::WhatAction @ 10033EB0`），战术地图与雷达上都是（`0x653B3A`）。
- `app/input/radar.rs`：被覆盖的动作只有在光标带雷达帧时才留在雷达上（`0x653CA6`）；其余动作沿用原版的保留表。因此在科技对象上，雷达也会保留 Repair（粉碎机、维修厂）与 NoEnter——它们的 `Cursor.Enter`/`NoEnter` 默认值带雷达帧；而已充能的超时空传送仪不留下任何雷达动作，无论是否选中。

电力模式的 TogglePower 与 NoTogglePower 动作（`0x69281E`、`0x4ABFBE`）见 [ares-commands.md](ares-commands.md)。

光标选择只属于表现层：没有任何模拟状态、RNG 抽取或哈希会读取该列表或覆盖表。

## 未涵盖

- `DisplayClass_ChooseAction_CanSell`（`0x6929FC`）随单位出售一起移植（[ares-reverse-engineering.md](ares-reverse-engineering.md)）。
- `FootClass_ActionOnObject_Allow`（`0x4D7524`）只让 Ares 的超级武器动作能到达步兵的点击；VERA 的雷达会丢弃 NoCursor 的点击，而不是分派它。`0x4AB366`、`0x4AB44A` 与 `0x5BDD9F` 是 0.A 的钩子，3.0 已不再安装。
- InfantryHeal 与 UnitRepair（`0x5A`/`0x5B`）：治疗分支（`0x51E710`、`0x73FDBD`）在 Organic 或步兵目标上、以及在任何其他目标上设置它们（`unit_repair_feedback`）；步兵的 Heal 直接显示光标。
- 光标为 -1（`none`）或超出列表时，Ares 会出错；VERA 保留原版光标。`Count` 为 0 时 Ares 会除零，VERA 只画一帧。
- 同一帧里其他选中物体的 What_Action 留下的覆盖不会被复现；只有最优物体的答案会写入覆盖。某个类分支绕过科技对象层级直接应答的 Attack，仍然采用 `Cursor.Attack`。
- 未移植的原版重定向（ParaDrop、IronCurtain、ForceShield、PsychicReveal）保留原版超级武器光标；UnitDelivery 及其他已处理的类型现在会显示各自的 `Cursor`。
