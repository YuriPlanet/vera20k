---
layout: default
title: "Ares 空投覆盖"
lang: zh-CN
---

# Ares 空投覆盖

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

随游戏附带 `ares.mix` 时，每个构建都会读取这些键（[Ares](ares.md)）。Ares 把两种空投类型（`ParaDrop`、`AmerParaDrop`）交给它的 SW_ParaDrop 处理器：该处理器按超级武器读取各自的载机，并在 SideExt 值之前回退到逐国家的空投配置块，因此设置了这些键的阵营会用上自己的单位列表、载机与伞盖。

## 国家键

| 键 | 解析 |
| --- | --- |
| `ParaDrop.Types=` | `GetParadropContent @ 0x1001BC20`：只要该国家的列表非空，就替换阵营的列表。`remove_non_paradroppables`（`0x100768C0`）保留 InfantryType 与 UnitType 的身份，丢弃未注册的名称。 |
| `ParaDrop.Num=` | 与类型列表成对生效。发送者 `0x100741A0` 在两个列表等长之前什么都不发，所以国家类型列表没有计数、或计数偏少时不会发出任何东西，也绝不会回退到阵营。 |
| `ParaDrop.Aircraft=` | `GetParadropPlane @ 0x1001BCB0`（字段 `+0x154`）：取国家索引，除非它是 `-1`（从未设置，或为 `none`），此时取阵营的 `+0x74`，再退到 `PDPLANE`。 |
| `Parachute.Anim=` | `GetParachuteAnim @ 0x1001BBC0`（字段 `+0x158`）：取国家动画，否则走阵营在 `0x1002E0F0` 的取值函数，再退到字面量 `PARACH`。只有当类型没有自带降落伞时，伞盖钩子才会走到这里。 |

四个键都是 `Valueable`，不是 `Nullable`。缺省或空值保留原字段（ReadString 返回 0），未知类型名同样保留；`none`/`<none>` 清除载机与伞盖，列表值则整体替换列表。不存在 `<default>` 写法：只有把类型列表留空，才是回退到阵营。该块由通用国家读取器 `0x1001C5D0` 读取，`0x1001C530` 会为每个 INI（规则、模式与地图）调用它，且紧跟在一次性的 `ParentCountry=` 复制（`HouseTypeExt::InheritSettings @ 0x1001BDC0`）之后，所以子级自己的键会覆盖继承来的值。空投发送哪些单位属于模拟状态，因此这些字段同时进入保留的国家扩展与状态哈希，键为 `ares-country-paradrop-v1`。

## 超级武器键

SW_ParaDrop::LoadFromINI（`0x10073F70`）在超级武器的节里读取默认（`ParaDrop`）、每个 Side（`ParaDrop.<Side>`）与每个 Country（`ParaDrop.<Country>`）的载机，每次都经 GetParadropPlane（`0x100739E0`）：

| 键 | 解析 |
| --- | --- |
| `<base>.Count=` | ReadInteger；默认取该列表当前大小，新列表时为 1（default）、默认列表的大小（Side）或该 Country 所属 Side 的大小（Country）。计数为负则不保留任何载机。 |
| `<base>[.PlaneN].Aircraft=` | 第 N 架载机（N > 1；第 1 架没有 `.PlaneN`）：`Valueable<AircraftTypeClass*>`，Find；`none` 清除它。 |
| `<base>[.PlaneN].Types=` | `ValueableVector<TechnoTypeClass*>`，Find，再 `remove_non_paradroppables`。 |
| `<base>[.PlaneN].Num=` | 仅在 `.Types` 已有值时读取；缺少 `.Num`，或长度对不上，都会清空该载机的两个列表。 |

每一遍都就地解析已存的载机，所以未设置的键保留先前的值。Initialize（`0x10073DC0`）给 `AmerParaDrop` 一个默认载机，取自 `[General] AmerParaDropInf=`/`AmerParaDropNum=`，也就是规则首次读取时保存的值。SendParadrop（`0x10074350`）飞出的载机数量，取 Country、Side 与 default 三个列表中最具体者的数量；第 i 架载机从该阵营的回退值（即上面的国家键）起步，再按 default、Side、Country 的顺序取第 1 架与第 i 架，采用那些同时具备两个列表的载机的列表，以及那些指定了载机的载机的机型。每架载机（SendPDPlane `0x100741A0`）按计数携带列表中每个 InfantryType 与 UnitType。这些载机存放在超级武器的 `AresSuperWeaponLaunch` 里，由超级武器元数据参与哈希。

## 消费方

`[TechnoType] Parachute.Anim=` 让下落的步兵、载具或飞机在国家与阵营之前选用自己的伞盖。TechnoTypeExt 的构造函数把指针初始化为空（`1003C884`），它的逐层读取器（`1003E385`、`Valueable::Read1000EB20`）会保留缺省、空与未知名称。`none` 或 `<none>` 清除指针并恢复国家/阵营回退。`ObjectClass_SpawnParachuted_Animation` 钩子（`5F5ADD`，Ares.dll `10047C60`）取代原版“规则 + BBC”的加载，并以这次选择在 `5F5AE3` 处恢复执行。共享的伞盖资产闭包为模拟与绘制绑定这三层。当该类型级键单独出现在规则或地图层中时，它也会启用自己的读取器与 Ares 行为。

- `sim::superweapon::paradrop::ares_launch`（SW_ParaDrop::Activate `0x10073CD0`，经 `superweapon::fire` 中的 Ares 重定向）在行动阵营的 country、side 与 `[General]` 列表上解析该超级武器的载机，并让国家载机先于 SideExt 载机与 `PDPLANE`。
- `sim::aircraft::drop_payload` 从载机下方格子的中心投下非步兵乘客（AircraftClass_Paradrop_Units `0x10048BA0`，钩子 `0x415CA6`）。
- `sim::movement::parachute_descent::attach_parachute_anim` 按 类型 → 国家 → 阵营 → 规则 的顺序返回伞盖名称。

## 残留

- 被 `Put` 拒绝的伞降载机会连同乘客一起留在 Limbo，与 Ares 的做法相同；VERA 也不会把它放到地图上。
- `[General]` 列表中的未注册名称不会登机（`sim::superweapon::paradrop` 中原版的未知名称残留）；载机照常运载其余类型。
- 载机与伞盖的国家适配器沿用已测试的阵营链路；回归测试覆盖列表优先级、“有类型无计数”时的答案，以及四个国家键的读取/继承规则。
