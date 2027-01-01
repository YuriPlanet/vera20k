---
layout: default
title: "Phobos 运输机装载"
lang: zh-CN
---

# Phobos 运输机装载

本页对应 **FS-21** 的 Phobos 运输机装载，
[Phobos 拉取请求 2270](https://github.com/Phobos-developers/Phobos/pull/2270)，
提交 `1f10a34`。该拉取请求尚未**合并**进 Phobos，因此其中的键仍可能改变。

实际工作由 VERA20K 自己的[运输机装载](../en/dropship-loadout.md)移植（Tiberian Sun
的界面与投送）完成；本页列出其上的 Phobos 键。地图 `[Basic]` 中任何
`DropshipLoadout.*` 键都会为该局启用 [Phobos](phobos.md)，而这些键只在 Phobos
启用时生效。

## 已移植的键

这些键写在地图的 `[Basic]` 中，或写在一个国家自己的节中（规则或地图里），只对
该国家的玩家生效；国家节的键优先于 `[Basic]`。

| 键 | 默认值 | 含义 |
| --- | --- | --- |
| `DropshipLoadout.StartingDropships` | 原版 `StartingDropships` | 运输机数量，在 VERA20K 中为 0 到 3。 |
| `DropshipLoadout.Money` | `-1` | `0` 或更大：仅供装载界面的预算。负数：所属方自己的资金。 |
| `DropshipLoadout.CostMultiplier` | `1.0` | 界面上每个价格都会乘以该值并四舍五入；负数按 0 处理。 |
| `DropshipLoadout.OpenAtStart` | `yes` | `no` 阻止界面在第一帧前打开。 |
| `DropshipLoadout.AddUnusedMoneyToPlayer` | `no` | `yes`：接受装载后，独立预算中剩余的钱会交给所属方。 |

```ini
[Americans]
DropshipLoadout.Money=4000
DropshipLoadout.CostMultiplier=0.8
DropshipLoadout.AddUnusedMoneyToPlayer=yes
```

## 触发动作 901：创建运输机装载运输

```ini
ID=1,901,1,[TeamType],[DropshipIndex],[OverwriteOwner],[OwnerIndex],[PersistentCargo],A
```

TeamType 的队伍抵达 TeamType 自己的路径点，携带该队伍所属方的运输机
`DropshipIndex`（从 0 开始）的装载。使用 `PersistentCargo=1` 时装载会保留，动作
可以再次运送它；否则装载会被清空。空的或不存在的运输机不运送任何东西。该动作
只在战役和遭遇战中运行，除非 VERA20K 的
[`DropshipDelivery=Trigger`](../en/dropship-loadout.md#how-the-loadout-arrives)
为所有游戏启用它。

当 `OverwriteOwner=1` 时，`OwnerIndex` 指定队伍及其载机所属的所属方：多人槽位
（`<Player @ A>` 起）或国家索引。货物仍归装载所属方所有。若索引不指向任何所属
方，则不运送任何东西，并保留货物。TeamType 的 `VeteranLevel` 会像作用于队伍中
每个成员那样作用于货物。

在 VERA20K 中，载机就是 TeamType 的特遣队，且必须恰好包含一种运输机类型
（`IsDropship=yes` 的飞行器，或 `DSHP`），与 Tiberian Sun 的投送相同。

## 拖放

无论是否写出 Phobos 键，界面的拖放、帧、工具提示、标题、飞行员指示灯与行指示
灯在所有游戏中都遵循 PR 2270（[运输机装载](../en/dropship-loadout.md)）。单位
自己的 `UIDescription=`（用于启用 Phobos 的键）会将其文本加入工具提示。

## 不按 Phobos 名称读取的内容

由于拉取请求 2270 尚未合并，VERA20K 只按 Phobos 的名称读取上面的键。开局适合
装载界面的其余功能现在已经以 [VERA 名称](../en/dropship-loadout.md#vera-keys)
提供：载机及其规模上限、固定单位和初始单位、国家自己的单位列表，以及图像、位置、
调色板、主题、EVA 和音效键。以下内容没有 VERA 名称：

- 超级武器键与 `RememberPurchasedCargo`。
- 触发动作 900（打开运输机装载窗口），以及任务中打开该界面。
- `AllowableUnitsN` 列表。
- 用于箭头、标题、飞行员灯和行灯的 PCX 图片（PCX 背景可用）。

有一处价格不同：

- Phobos 按所属方的实际价格计算图标价格（`GetActualCost`）；VERA20K 则乘以原始
  的 `Cost=`。

## 致谢

- **FS-21**：Phobos 运输机装载
  （[PR 2270](https://github.com/Phobos-developers/Phobos/pull/2270)，提交
  `1f10a34`）。
