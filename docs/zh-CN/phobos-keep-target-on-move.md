---
layout: default
title: "可选 Phobos 载具移动保留目标"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 可选 Phobos 载具移动保留目标

这个 Phobos 功能默认关闭，只有 `[VehicleType]` 显式打开时才生效。载具收到
普通 Move 命令时，不再清空已经持有的攻击目标，而是在之后每帧重新判断该目标
是否仍在将要交战的那件武器射程内。

```ini
[VehicleType]                          ; rulesmd.ini，或地图自带的类型数据
KeepTargetOnMove=yes
KeepTargetOnMove.Weapon=-1             ; GetWeapon 槽位，-1 表示按目标自动选取
KeepTargetOnMove.NoMorePursuit=yes     ; yes 表示停下后目标出射程即放弃
KeepTargetOnMove.ExtraDistance=0.0     ; 附加到射程判定上的格数，可为负
```

| 键 | 默认 | 作用 |
| --- | --- | --- |
| `KeepTargetOnMove` | `false` | Move 时若目标仍在攻击距离内，则保留 TarCom |
| `.Weapon` | `-1` | 每帧判定使用的武器槽位；`-1` 按目标自动选取 |
| `.NoMorePursuit` | `true` | 设为 `false` 时，停在 Guard 的目标出射程会改为排队 Attack |
| `.ExtraDistance` | `0` | 附加到所测武器射程上的格数，负值会缩短判定距离 |

Move 钩子只在事件不携带目标对象、单位是 Unit、当前 TarCom 非空，并且
`IsCloseEnoughToAttack` 用当前选中的武器接受该 TarCom 时才保留目标。命令仍会
写入目的地并排队 Move，只是跳过清空目标和开顶乘客复制目标的那一段。此功能
不检查单位是否具备移动中开火能力。

之后每个 `UnitClass::AI` 在 FootClass::AI 之后，由每单位 latch 再测一次配置
武器的射程。目标出了射程就清空 TarCom 和 latch；若单位已停在 Guard 且
`NoMorePursuit=no`，则改为排队 Attack，让单位继续追击。目标已失效或类型关闭
该键时，latch 会清除。任务不在 Move/Guard 时 Phobos 不改 latch；下一次 Unit
的 MegaMission 命令（AreaGuard 除外）会在非保留分支把它清零，除非该命令又
重新保留了目标。Move 和 Guard 仅在目标仍可达时保留它。

## VERA20K 的归属位置

- `rules/object_type.rs` 和 `rules/object_type/reader.rs`：四个
  `TechnoTypeExt::KeepTargetOnMove` 字段，按 Phobos 的顺序
  （`Body.cpp:1167-1170`）从类型自己的 section 读取，并用 `phobos_read` 包裹：
  `read_bool`、`read_int`、`read_bool`、`read_phobos_leptons`。最后一个经过
  原生 `ftol` 路径把格数换算成 leptons。
- `rules/ruleset/config_hash.rs`：多人规则摘要列出写了 `KeepTargetOnMove` 的
  类型，以及会改变结果的三个设置。原版世界和没有该键的类型不改变摘要。
- `sim/game_entity.rs` 与 `sim/game_entity/wire.rs`：每 Unit 的 latch，构造为
  false 并带 `#[serde(default)]`。`sim/snapshot/migration.rs` 把它登记为所有
  旧存档都缺失的字段，旧档读作构造值 false。
- `sim/world/world_commands.rs`：Move 事件的钩子 `0x004C7462`，位于原生
  target setter `0x004C7467` 和开顶乘客尾部 `0x004C749D` 之前。命中时自行写入
  目的地并返回，对应 Phobos 跳到 `0x004C74C0`。
- `sim/world/keep_target_on_move.rs`：`UpdateKeepTargetOnMove`
  （`src/Ext/Unit/Body.cpp:106-158`）及其 `UnitClass::AI` 调用点
  `0x00736480`，放在 `0x0073647B call 0x004DA530`（FootClass::AI）之后、
  Unit body 第二次 Ready/Commence 之前。
- `sim/combat/in_range.rs`：`in_range_with_weapon` 用调用方指定的武器记录复用
  普通 source/target/InRange 归属，让 `ExtraDistance` 加宽判定而不另造一套
  射程规则。

## 兼容说明

- Phobos 直接把 `ExtraDistance` 加到 `WeaponType` 记录的 `Range` 上。VERA 在
  判定时克隆该记录并使用 `saturating_add`，所以 INI 中大到溢出的值会钳制，
  而不是回绕成哨兵值。地图正常使用的数值完全一致。
- 初始钩子使用 VERA 的 `CanFireAtTarget` 归属（`0x006F7780`：选武器加
  InRange，不检查合法性）。它和 Phobos 经由 `IsCloseEnoughToAttack` 到达的
  门槛相同，并且刻意不询问移动中开火能力。
- `.Weapon` 超出单位槽位数量时找不到武器记录，按 Phobos 的 `GetWeapon` 空分支
  不做射程判定，latch 保持。
