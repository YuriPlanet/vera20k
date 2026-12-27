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

这三个键属于 Phobos：只要出现任意一个，在未设置 `[General] Phobos=` 时会自动
启用 Phobos；设置为 `Phobos=no` 或启动器关闭 Phobos 时仍保持原版表现，尽管这些值
仍会被解析保存。该染色不保存逐对象状态，绘制时直接读取类型数据，因此类型数据的
生命周期与其他 TechnoType 属性一致。

Phobos 在 `TintTypeClass::LoadFromINIFile` 中读取这些键，并在
`TechnoExt::UpdateTintValues`（`TechnoType/Body.cpp`、`TechnoClass` 的绘制 tint
链）中最先应用类型染色。VERA 将其存于 `rules::object_type::PhobosTechnoTint`，
在 `rules::object_type::reader` 中读取，并经
`app::presentation::lighting::techno_type_tint` 与 `custom_tint` 合并。