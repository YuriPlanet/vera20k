---
layout: default
title: "将建筑视为载具"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 将建筑视为载具

原版的 `BuildingTypeClass` 虚函数（vtable `+0x80`，经 `0x00457620` 转到
`BuildingTypeClass__Is1x1WithUndeploy @ 0x00465D40`，YRpp 的 `IsVehicle`，
VERA 的 `is_1x1_with_undeploy`）只有在类型设置了 `UndeploysInto` 且
Foundation 为 1x1 时返回 true。Phobos 允许 BuildingType 直接指定这个答案。

```ini
[BuildingType]                 ; rulesmd.ini，或地图自带的类型数据
ConsideredVehicle=yes          ; yes/no，不写则沿用原版
```

| 键 | 默认 | 作用 |
| --- | --- | --- |
| `[BuildingType] ConsideredVehicle` | 未设置（原版） | 原生 `IsVehicle` 虚函数使用的答案 |

`ConsideredVehicle=yes` 会让非 1x1 的类型也按载具处理，即使没有
`UndeploysInto` 也一样；`ConsideredVehicle=no` 会让原本符合条件的 1x1
`UndeploysInto` 类型不再按载具处理。这个键只从 `[BuildingType]` 读取；写在
VehicleType 上的同名键会被忽略，也不会因此打开 Phobos。`[General] Phobos=no`
仍保持原版答案。

这个答案会进入所有原生 `IsVehicle` 判定：基地被攻击提示、框选、单位计数和
目标分类。Phobos 还会在虚函数为 true 时清掉
`BuildingClass::ChangeOwner` 的 announce 参数（`BuildingClass_SetOwningHouse_Wrapper`，
vtable `0x7E4290`），所以占领被视为载具的建筑时不会发出雷达请求，也不会播报
占领 EVA。

在 `0x00465D40`，Phobos 用六字节钩子改写了 `BuildingTypeClass_IsVehicle`，在
原版的 `UndeploysInto`（`+0x408`）和 Foundation 检查之前直接返回扩展中写入的
值。VERA 的 `is_1x1_with_undeploy` 是这一答案的唯一所有者；`ConsideredVehicle`
只在 `ObjectCategory::Building` 且 Phobos 开关打开时读取。
