---
layout: default
title: "地下单位和Ares挖掘效果"
lang: zh-CN
---

# 地下单位和Ares挖掘效果 <a id="subterranean-units-and-ares-dig-effects"></a>

[English](../ares-subterranean.md) · **简体中文** · [Deutsch](../de/ares-subterranean.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


没有零售尤里的复仇类型的挖掘，但`gamemd.exe`仍然携带泰伯利亚之日的地下动力，`TunnelLocomotionClass`。 VERA20K 在每个版本中移植它，因此 mod 可以选择它：

```ini
[DIGGER]                                              ; rulesmd.ini VehicleType
Locomotor={4A582743-9839-11D1-B709-00A024DDAFD1}      ; Tunnel (Phobos alias: Tunnel)
MovementZone=Subterannean
ROT=8                                                 ; dig-in/dig-out time is 64/ROT frames

[General]
TunnelSpeed=1        ; scales the sink and rise speed, divides the dig-in time (default 1.0)

[AudioVisual]
DigSound=...         ; played as the unit digs in and out (retail: the nuke siren)
Dig=...              ; anim spawned as it digs in and out (retail: unset)
```

在 VERA20K 中，`MovementZone=Subterranean` 是零售拼写`MovementZone=Subterannean` 的别名。

剧院 INI 门，单位可能会以[TileSetNNNN] AllowBurrowing= 出现（默认是）。

## 单位是做什么的 <a id="what-the-unit-does"></a>

移动指令通过单位设置器。少于 12 个单元且地面路线便宜的旅程、桥梁上的目的地或拒绝挖掘的单元（建筑物、地形物体、斜坡、桥梁或`AllowBurrowing=no`）在表面上行驶：驱动器接管直到它停止。任何其他旅行挖掘：

1. 设备转向目的地，然后挖掘64 / ROT / TunnelSpeed帧，播放DigSound和`Dig`；
2. 它下沉至零以下 256 个lepton并离开其单元格；
3. 它沿直线行进，每帧 19 个lepton，位于每个单元格下方；
4. 在它表面的目的地附近，或者，当它自己的单元格被阻挡时，重新瞄准附近的可通行单元格（根本没有单元格用`C4Warhead`摧毁它）；
5. 它升到地面，露出周围并挖掘`64 / ROT`帧，然后停下来。

在地下，它不在任何单元格列表中，因此没有任何东西可以对其进行扫描、挤压、区域损坏、时空转移或电磁脉冲。它的层位于地下，因此武器无法向其开火，并且它会绘制出传感器查询视为隐藏的涟漪。挖掘时无法开火。收到新命令的堆焊单元将命令排队并首先完成堆焊。军工厂通过驱动器将隧道产品从其海湾中驱动出来，就像它驱动时空矿工一样。

## Ares挖掘效果 <a id="ares-dig-effects"></a>

当游戏玩 Ares ([Ares](ares.md)) 时，每个构建都会让 TechnoType 选择其挖掘效果：

```ini
[DIGGER]
DigInSound=...    ; replaces DigSound while digging in; `none` silences it
DigOutSound=...   ; replaces DigSound while surfacing
DigIn=...         ; replaces Dig while digging in; `none` spawns nothing
DigOut=...        ; replaces Dig while digging out
```

未设置的键保留 `[AudioVisual]` 值。Ares还将没有目的地的挖掘变成立即停止，而不是转向地图原点。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/locomotor_type.rs`：隧道 CLSID (`0x007E9A50`) 和 Phobos 别名。 `rules/ruleset.rs`、`rules/rules_type_references.rs`：`TunnelSpeed`（`0x0066EDA9`，构造函数 1.0）和 `Dig`（`0x0066A59B`）。 `map/theater.rs`：`AllowBurrowing` (`0x00546177`)。
- `sim/movement/tunnel_movement.rs`：类状态、计时器、算术和两个绘制查询 — `Draw_Matrix 0x00729B40` (`draw_tilt`) 和 `Z_Adjust 0x00729E50`（`draw_z_adjust`：全深度的 45 个本机 Z 行加上屏幕行中地板下方的所有者深度）。 `app/presentation/instances/foot_depth.rs` 将后者输入`FootClass::GetZAdjustment` 的运动项，`app/presentation/instances/units.rs` 将前者输入`GroundPose`。 `sim/movement/tunnel_process.rs`：Process (`0x00728E30`)、Move_To (`0x00728AF0`)、Stop_Moving (`0x00728C00`)、CellClass 的洞穴测试 (`0x00486FF0`)、Unit setter 的 Tunnel 臂 (`0x007427C0`) 和 `AStarAttempt` (`0x00746000`)。
- 消费者：地下层（`sim/world/display_registry.rs`、`In_Which_Layer 0x0072A1A0`）、视觉角色（`sim/game_entity.rs`、`0x007291D0`）、FIRE_MOVING（`sim/combat/fire_error_world.rs`、`0x0072A1C0`）、地面导航队列臂（`sim/movement/track_path.rs`、`0x007422F7`）、战厂出口（`0x0044DEDD`）和到达地下的全隧道增援队（`sim/team_script_vm/reinforcements.rs`、 `0x0065E2D3..0x0065E404`）。
- Ares：`rules/ares_techno_type.rs`读取四个键； `sim/movement/tunnel_process.rs` 播放它们（`PlayDigEffects`、Ares.dll `0x100443E0`、钩子`0x728EF0`、`0x7292CF`、`0x7297C4`、`0x7299A9`）并移植空目标修复（`0x1005D500`、钩子`0x72920C`）。第五个钩子 `0x7293DA` 位于 `ProcessDiggingIn` (`0x00729370`) 中，没有任何调用。

## 未涵盖 <a id="not-covered"></a>

- 一名隧道步兵的行动命令。
- `Draw_Matrix 0x00729B40` 的空闲臂将单元的斜率矩阵 (`0x007559B0`) 乘以面值； VERA 在坡道上绘制一个空闲隧道单元标高。新的云端硬盘`Force_New_Slope` (`0x00742BE3`)。
- 定时挖掘阶段期间的保存会恢复本机加载重新启动它的阶段 (`0x0072A150`)。
