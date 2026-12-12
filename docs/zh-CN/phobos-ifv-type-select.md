---
layout: default
title: "按 IFV 模式类型选择"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos 可选：按 IFV 模式类型选择

每个 VERA20K 构建都带有这个扩展。当游戏按 Phobos 规则运行时
（`RuleSet::phobos()`）它才生效。它在 Ares `GroupAs` 之上增加一层
当前 IFV 武器模式的分组，使按 `T` 类型选择时可以只选中同一模式的 IFV，
而不是把同型的全部模式一起选中。

```ini
[General]
TypeSelectUseIFVMode=false       ; 布尔值，默认 false

[VEHICLETYPE]
WeaponGroupAsN=                  ; 字符串，N 为从 1 开始的武器模式索引
                                 ; 两个开关都开启时默认 N，否则默认 0

[Phobos]
TypeSelectUseIFVMode=yes         ; 布尔值，默认 yes（RA2MD.INI 用户端开关）
```

`TypeSelectUseIFVMode` 分为规则和用户两半。`[General]` 是规则开关，默认
no；`[Phobos]` 是玩家的用户开关，默认 yes。只有两者同时开启时，没有
显式标签的模式才会用模式号作为组名；任一关闭时，所有未标注模式都归入
组 `0`。显式写入的 `WeaponGroupAsN` 在任一情况下都优先，因此手写标签
始终能分隔模式。用户开关只属于本地输入，不进入多人规则摘要。

`WeaponGroupAsN` 只为 `Gunner=yes` 的类型读取，并读取在 `WeaponCount`
之后。`N` 从 1 开始：`WeaponGroupAs1` 对应模式 0，`WeaponGroupAs2` 对应
模式 1。缺失或空白标签回退到上面的默认值；标签按 Phobos 的固定字符串
截断到 31 字节。

选择时，已选中或被框选的 Gunner 会贡献当前模式组。候选 Gunner 除了要
匹配 Ares `GroupAs` 键，还必须匹配其中一个模式组。模式组属于整次选择，
而不是某个基础 `GroupAs` 组；其他基础组的候选只要其模式组在该集合内就会
被选中，这与 Phobos 的 `IFVGroups` 一致。非 Gunner 候选不受这一层过滤。
`T` 点按、单击和框选路径，以及 VERA 的右键双击类型选择，共用同一套比较。

该功能需要 Ares：`RuleSet::ares()` 关闭时，类型选择仍使用原版的精确
类型键，`WeaponGroupAsN` 不会分隔任何单位。Phobos 开关关闭时这些键不会
生效，保持原版类型选择。

## 原生位置

Phobos 在 `0x00732C30` 跳转 `TechnoClass_IDMatches`
（`src/Misc/Selection.cpp` 的 `DEFINE_FUNCTION_JUMP(LJMP, 0x732C30, ...)`）：
候选检查先比较 Ares 的 `GetSelectionGroupID`，然后对 Gunner 候选，在
`IFVGroups` 非空时比较 `TechnoTypeExt::GetGunnerID(CurrentWeaponNumber)`。
同一个函数还替换了 `0x004ABCEB` 和 `0x006D9FF0` 的
`Tactical_MakeFilteredSelection`。

`TechnoTypeExt::GetGunnerID` 在 `WeaponGroupAs[idx]` 非空白时返回手写标签；
否则两个开关都开启时返回 `idx + 1`，任一关闭时返回 `0`。
`TechnoTypeExt::LoadFromINIFile` 只对 Gunner 类型把向量调整到
`WeaponCount`，并按顺序读取 `WeaponGroupAs1..N`。VERA 把这些值保存在
`GunnerTurrets` 中，并在加载时从已保存的合并规则正文重建，因此不改变
存档的线格式。
