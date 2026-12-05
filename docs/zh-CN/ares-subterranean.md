---
layout: default
title: "地下单位与 Ares 挖掘效果"
lang: zh-CN
---

# 地下单位与 Ares 挖掘效果

原版尤里的复仇没有任何类型会挖掘，但 `gamemd.exe` 仍保留着泰伯利亚之日的潜地移动器 `TunnelLocomotionClass`。VERA20K 在每个构建中都移植了它，模组可以这样选用：

```ini
[DIGGER]                                              ; rulesmd.ini VehicleType
Locomotor={4A582743-9839-11D1-B709-00A024DDAFD1}      ; Tunnel（Phobos 别名：Tunnel）
MovementZone=Subterannean
ROT=8                                                 ; 掘入/掘出时间为 64/ROT 帧

[General]
TunnelSpeed=1        ; 缩放沉降与上升速度，并缩短掘入时间（默认 1.0）

[AudioVisual]
DigSound=...         ; 单位掘入与掘出时播放（原版：核弹警报）
Dig=...              ; 掘入与掘出时生成的动画（原版：未设置）
```

在 VERA20K 中，`MovementZone=Subterranean` 是原版拼写 `MovementZone=Subterannean` 的别名。

地形 INI 用 `[TileSetNNNN] AllowBurrowing=`（默认 yes）决定单位能在哪里出土。

## 单位的行为

移动命令经由 Unit 的 setter 处理。地面路线代价不大、路程不足 12 格的行程，目的地落在桥上，或格子里不允许挖掘（建筑、地形物体、斜坡、桥，或 `AllowBurrowing=no`），就走地面：由 `Drive` 接管直到停下。其余行程都挖地：

1. 单位转向目的地，然后用 `64 / ROT / TunnelSpeed` 帧掘入，播放 `DigSound` 与 `Dig`；
2. 沉到零下 256 lepton 并离开所在格；
3. 以每帧 19 lepton 直线行进，位于所有格子之下；
4. 接近目的地时上浮；若自己的格子被占，就改选附近的可通行格（连一个可通行格都没有时，用 `C4Warhead` 将其摧毁）；
5. 升到地面，揭示周围，再用 `64 / ROT` 帧掘出，然后停下。

在地下时它不在任何格子列表里，因此没有东西能扫描、碾压、范围伤害、超时空传送或对它施加 EMP。它位于地下层，武器无法向它开火，绘制为一道涟漪，传感器查询视其为隐藏。挖掘期间它无法开火。正在上浮的单位收到新命令时，会先把命令排队、完成上浮。战争工厂会让隧道产品经 `Drive` 驶出车库，与超时空矿车相同。

## Ares 挖掘效果

当对局按 Ares 运行（[Ares](ares.md)）时，每个构建都允许科技对象类型自选挖掘效果：

```ini
[DIGGER]
DigInSound=...    ; 掘入时替换 DigSound；`none` 表示静音
DigOutSound=...   ; 上浮时替换 DigSound
DigIn=...         ; 掘入时替换 Dig；`none` 则不生成
DigOut=...        ; 掘出时替换 Dig
```

未设置的键沿用 `[AudioVisual]` 的值。Ares 还会把没有目的地的掘入变成立即停止，而不是转向地图原点。

## VERA20K 的归属

- `rules/locomotor_type.rs`：Tunnel 的 CLSID（`0x007E9A50`）与 Phobos 别名。`rules/ruleset.rs`、`rules/rules_type_references.rs`：`TunnelSpeed`（`0x0066EDA9`，构造函数默认 1.0）与 `Dig`（`0x0066A59B`）。`map/theater.rs`：`AllowBurrowing`（`0x00546177`）。
- `sim/movement/tunnel_movement.rs`：类的状态、计时器、算术与两个绘制查询——`Draw_Matrix 0x00729B40`（`draw_tilt`）与 `Z_Adjust 0x00729E50`（`draw_z_adjust`：满深度时的 45 行原生 Z，加上所有者在屏幕行下的深度）。`app/presentation/instances/foot_depth.rs` 把后者送入 `FootClass::GetZAdjustment` 的移动器项，`app/presentation/instances/units.rs` 把前者送入 `GroundPose`。`sim/movement/tunnel_process.rs`：`Process`（`0x00728E30`）、`Move_To`（`0x00728AF0`）、`Stop_Moving`（`0x00728C00`）、CellClass 的挖掘判定（`0x00486FF0`）、Unit setter 的 Tunnel 分支（`0x007427C0`）与 `AStarAttempt`（`0x00746000`）。
- 使用方：地下层（`sim/world/display_registry.rs`，`In_Which_Layer 0x0072A1A0`）、视觉角色（`sim/game_entity.rs`，`0x007291D0`）、`FIRE_MOVING`（`sim/combat/fire_error_world.rs`，`0x0072A1C0`）、上浮时的导航队列分支（`sim/movement/track_path.rs`，`0x007422F7`）、战争工厂出口（`0x0044DEDD`），以及全为 Tunnel 的增援小队在地下抵达（`sim/team_script_vm/reinforcements.rs`，`0x0065E2D3..0x0065E404`）。
- Ares：`rules/ares_techno_type.rs` 读取这四个键；`sim/movement/tunnel_process.rs` 播放它们（`PlayDigEffects`，Ares.dll `0x100443E0`，来自钩子 `0x728EF0`、`0x7292CF`、`0x7297C4`、`0x7299A9`），并移植空目的地修复（`0x1005D500`，钩子 `0x72920C`）。第五个钩子 `0x7293DA` 位于 `ProcessDiggingIn`（`0x00729370`）中，而后者无人调用。

## 未涵盖

- Tunnel 步兵的移动命令。
- `Draw_Matrix 0x00729B40` 的 Idle 分支会把所在格的坡度矩阵（`0x007559B0`）乘进朝向；VERA 在坡道上把空闲的 Tunnel 单位画成水平。新 `Drive` 的 `Force_New_Slope`（`0x00742BE3`）。
- 在定时挖掘阶段存档，读档时按原生 Load 的做法重启该阶段（`0x0072A150`）。
