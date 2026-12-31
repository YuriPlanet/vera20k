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

## 建筑易主

同一个包装函数还修正了建筑被占领时的三个问题。它们都没有对应的键，开启 Phobos 即生效。

- `Powered=yes` 的建筑动画继续播放。原版在易主过程中暂停这些动画，直到断电再恢复供电才重新播放，所以被占领的雷达天线或心灵感应器会静止不动。Phobos 在易主结束时调用 `0x004549B0`：新主人电力足够就播放，不足就停止。`PoweredSpecial=yes` 的建筑同样执行。
- 同一次调用还会让被占领的机器人控制中心（`PowersUnit=`）立即算给新主人，前提是新主人电力足够：新主人已停机的遥控坦克恢复工作，EVA 随即播报。原版要等控制中心断电再恢复供电才算。
- 建造动画播放途中被占领的建筑会把建造动画播完。原版会让它立即落成。Phobos 跳过 `0x00448CEF` 处的落成调用，并丢弃易主过程中排入的任务和建筑状态（`0x0044939F`）。

VERA20K 的实现位于 `sim/world/sim_house_ownership.rs`。
