---
layout: default
title: "Ares空投覆盖"
lang: zh-CN
---

# Ares空投覆盖 <a id="ares-paradrop-overrides"></a>

[English](../ares-country-paradrop.md) · **简体中文** · [Deutsch](../de/ares-country-paradrop.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


搭载 `ares.mix` 的游戏会在每个版本中读取这些键 ([Ares](ares.md))。 Ares 将两个 paradrop 类型（`ParaDrop`、`AmerParaDrop`）传递给它的 SW_ParaDrop 处理程序，该处理程序读取每个超级武器自己的飞机，并回退到每个国家的 paradrop 块，位于 SideExt 值之前，因此设置这些键 paradrop 的房子会拥有自己的列表、飞机和天篷。

## 国家键 <a id="country-keys"></a>

|关键|分辨率|
| --- | --- |
| `ParaDrop.Types=` | `GetParadropContent @ 0x1001BC20`：虽然该国的列表非空，但它会替换该方的列表。 `remove_non_paradroppables` (`0x100768C0`) 保留 InfantryType 和 UnitType 身份并删除未注册的名称。 |
| `ParaDrop.Num=` | 与类型列表一起考虑。除非两个列表同样长，否则发送者 `0x100741A0` 不会发送任何内容，因此没有计数或计数太少的国家/地区类型列表不会发送任何内容，并且永远不会退回到一边。 |
| `ParaDrop.Aircraft=` | `GetParadropPlane @ 0x1001BCB0`（字段`+0x154`）：国家索引，除非它是`-1`（从未设置，或`none`），然后是该方的`+0x74`，然后是`PDPLANE`。 |
| `Parachute.Anim=` | `GetParachuteAnim @ 0x1001BBC0`（字段`+0x158`）：国家动画，否则一方的吸气剂位于`0x1002E0F0`，否则文字`PARACH`。仅当该类型没有自己的降落伞时，顶篷钩才会到达它。 |

每个密钥都是`Valueable`，而不是`Nullable`。不存在或为空的值会保留该字段（ReadString 返回 0），未知的类型名称也会保留该字段； `none`/`<none>` 清除飞机和座舱盖，列表值替换整个列表。没有 `<default>` 形式：将类型列表留空是推迟的事情。该块由公共国家读取器`0x1001C5D0`读取，`0x1001C530`在一次性`ParentCountry=`复制（`HouseTypeExt::InheritSettings @ 0x1001BDC0`）之后为每个INI（规则，模式和地图）运行`0x1001C530`，因此子级自己的密钥会覆盖它继承的密钥。 paradrop 发送的单位是模拟状态，因此字段在 `ares-country-paradrop-v1` 下输入保留的国家/地区扩展和状态哈希。

## 超级武器钥匙 <a id="superweapon-keys"></a>

SW_ParaDrop::LoadFromINI (`0x10073F70`) 在超级武器部分读取默认飞机 (`ParaDrop`)、每个侧面 (`ParaDrop.<Side>`) 和每个国家 (`ParaDrop.<Country>`) 的飞机，每个飞机都通过 GetParadropPlane (`0x100739E0`) 读取：

|关键|分辨率|
| --- | --- |
| `<base>.Count=` | 读取整数；默认列表的当前大小，或者对于新列表 1（默认），默认的大小 (Side) 或国家/地区的大小 (Country)。负计数不会保留任何飞机。 |
| `<base>[.PlaneN].Aircraft=` | 平面 N（N > 1；平面 1 没有`.PlaneN`）：`Valueable<AircraftTypeClass*>`，查找； `none` 清除它。 |
| `<base>[.PlaneN].Types=` | `ValueableVector<TechnoTypeClass*>`，查找，然后`remove_non_paradroppables`。 |
| `<base>[.PlaneN].Num=` | 仅当 `.Types` 具有值时才读取；缺失的 `.Num` 或其他长度的一个会清空该平面的两个列表。 |

每次传递都会解析存储的平面，因此未设置的键会保留较早的值。初始化（`0x10073DC0`）为`AmerParaDrop`提供`[General] AmerParaDropInf=`/`AmerParaDropNum=`的默认平面，因为规则在第一次读取时保存它们。 SendParadrop (`0x10074350`) 飞行的飞机数量与国家、地区和默认列表中最具体的飞机数量相同；飞机 i 从房子的后备（上面的国家/地区键）开始，然后从飞机 1 开始，然后按默认的飞机 i 的顺序列出侧面和国家/地区列表，以及具有这两者的任何飞机的列表以及命名其中之一的任何飞机的列表。每架飞机 (SendPDPlane `0x100741A0`) 都携带每个列出的 InfantryType 和 UnitType 计数次数。这些飞机位于超级武器的 `AresSuperWeaponLaunch` 中，超级武器元数据对其进行哈希处理。

## 消费者 <a id="consumers"></a>

`[TechnoType] Parachute.Anim=`选择在国家和侧面之前掉落的步兵、车辆或飞机自己的座舱盖。 TechnoTypeExt 的构造函数将指针初始化为 null (`1003C884`)，其每层读取器 (`1003E385`、`Valueable::Read1000EB20`) 保留缺席、空和未知名称。 `none` 或`<none>` 清除指针并恢复国家/地区回退。 `ObjectClass_SpawnParachuted_Animation` 挂钩（`5F5ADD`、Ares.dll `10047C60`）替换了库存规则+BBC 加载，并使用此选择在 `5F5AE3` 处恢复。共享的 Canopy 资产闭合绑定了所有三个层以进行模拟和绘图。当类型级密钥在规则或地图层中由其自身提供时，还可以启用其读取器和 Ares 行为。

- `sim::superweapon::paradrop::ares_launch`（SW_ParaDrop::激活`0x10073CD0`，通过`superweapon::fire`中的Ares重定向）解析代理家族的国家、边和`[General]`列表上的超级武器飞机，以及SideExt飞机和`PDPLANE`之前的国家飞机。
- `sim::aircraft::drop_payload` 从飞机下方的牢房中心投放一名非步兵乘客（AircraftClass_Paradrop_Units `0x10048BA0`，钩 `0x415CA6`）。
- `sim::movement::parachute_descent::attach_parachute_anim`通过类型→国家→边→规则顺序回答树冠名称。

## 残差 <a id="residuals"></a>

- 普特拒绝的一架伞降飞机与乘客一起陷入困境，Ares离开了它； VERA 也从未将其放在地图上。
- `[General]` 中的未注册名称没有列出任何内容（`sim::superweapon::paradrop` 中的库存未知名称残留）；该飞机携带其他类型的飞机。
- 飞机和座舱盖国家适配器乘坐已经经过测试的侧链；回归测试涵盖列表优先级、无计数答案的类型以及所有四个国家/地区键的读取/继承规则。
