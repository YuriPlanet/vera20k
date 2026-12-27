---
layout: default
title: "自定义单位染色"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 自定义单位染色

TechnoType 可以从出厂起就带有自己的染色和光照强度修正，不必等待护盾、铁幕、
力场护盾或 AttachEffect 为其染色。

```ini
[TechnoType]                         ; rulesmd.ini，或地图自带的类型数据
Tint.Color=255,128,64                ; R,G,B；每通道 0..255，默认 0,0,0
Tint.Intensity=0.5                   ; 0.0 表示标准光照，默认 0.0
Tint.VisibleToHouses=owner,team      ; 默认 all
```

| 键 | 默认 | 作用 |
| --- | --- | --- |
| `Tint.Color` | `0,0,0` | 按 RGB 颜色按位或进自定义染色字；缺失、空值或非法文本保持当前颜色 |
| `Tint.Intensity` | `0.0` | 以千分之一为单位加到光照强度上的修正；缺失或非法文本保持当前值 |
| `Tint.VisibleToHouses` | `all` | 能看到染色的所属分组：`none`、`owner`/`self`、`allies`/`ally`、`team`、`enemies`/`enemy` 或 `all`；缺失或未知文本保持当前掩码 |

颜色不是黑色或强度不为零时启用染色；`Tint.Color=0,0,0` 且
`Tint.Intensity=0.0` 时不染色。类型染色会最先并入与 AttachEffect 和护盾染色
相同的自定义染色通道：颜色字按位或，强度相加。`team` 包含所属方及其盟友；
`self` 是 `owner` 的别名，`ally` 是 `allies` 的别名。

Phobos 将 `TintTypeClass` 保存在 TechnoType 上，并在每个实际读到的 Rules
层中调用 `LoadFromINIFile`。每个 `Valueable` 读取在键缺失、空值或文本非法时
保留当前值，因此后一层的非法项会保留前一层已设的值，合法项只替换其自身字段。

这三个键属于 Phobos：只要出现任意一个，在未设置 `[General] Phobos=` 时会自动
启用 Phobos；设置为 `Phobos=no` 或启动器关闭 Phobos 时仍保持原版表现，尽管这些值
仍会被解析保存。该染色不保存逐对象状态，绘制时直接读取类型数据，因此类型数据的
生命周期与其他 TechnoType 属性一致。

染色会作用于所有读取 Phobos 自定义染色的 Techno 绘制（`GetTintColor` 或上
`GetCustomTintColor`，`ApplyCustomTintValues` 加上强度），包括建筑、步兵、
载具和飞机主体。
通过 Phobos 的 `AnimClass_Draw_TintColor`（`0x00423420`），建筑的槽位动画和
载具的部署动画（`DeployAnim`）会继承所属方的自定义染色；其他动画（包括
AttachEffect 与伞降动画）在 Phobos 中不会继承所属方的自定义染色。

Phobos 在 `TintTypeClass::LoadFromINIFile`
（`src/New/Type/Affiliated/TintTypeClass.cpp`）中读取这些键，并在
`TechnoExt::UpdateTintValues`（`src/Ext/Techno/Body.Update.cpp`，另见
`TechnoType/Body.cpp`）中最先应用类型染色。VERA 将其存于
`rules::object_type::PhobosTechnoTint`，在 `rules::object_type::reader`
中通过 `IniSection` 记录的逐层值历史读取（按顺序应用每个实际读到的层的值，
因此后层非法文本会保留前层值），并经
`app::presentation::lighting::techno_type_tint` 与 `custom_tint` 合并。