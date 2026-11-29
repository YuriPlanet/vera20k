---
layout: default
title: "可选的Phobos定制矿石生成器"
lang: zh-CN
---

# 可选的Phobos定制矿石生成器 <a id="optional-phobos-custom-ore-spawners"></a>

[English](../phobos-ore-spawners.md) · **简体中文** · [Deutsch](../de/phobos-ore-spawners.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


使用`--features phobos` 进行构建，以读取`TerrainTypes` 条目上Phobos `TerrainTypeExt` 的五个`SpawnsTiberium.*` 键。默认构建保留库存生成器：源自身资源类型的一个密度为 3 的单元格位于八个邻居之一中。

在`rulesmd.ini`中：

```ini
[TIBTRE01]                         ; TerrainType
SpawnsTiberium=yes                 ; boolean, the stock gate
SpawnsTiberium.Type=0              ; integer, [Tiberiums] list index
SpawnsTiberium.Range=1             ; integer
SpawnsTiberium.GrowthStage=3       ; integer or min,max
SpawnsTiberium.CellsPerAnim=1      ; integer or min,max
SpawnsTiberium.Particle=           ; ParticleType
```

`TerrainTypeExt::LoadFromINI` 挂在 TerrainTypeClass_LoadFromINI @ 0x0071E0A6 上，即每个 TerrainTypeClass::ReadINI @ 0x0071DEA0 传递的末尾，并且每个 `Valueable` 读取都会保留其键不存在或无法解析时给出的字段。因此，后面的规则、模式或地图层仅覆盖其命名的键。 `GrowthStage=`和`CellsPerAnim=`是`PartialVector2D<int>`：读取器最多扫描两个逗号分隔的整数并记录它得到了多少个，因此`4,8`是包含范围`4..=8`和单值拼写，反向对或两端相等的对是一个不绘制任何内容的固定值。较长的列表不是选择集——第三个值及之后的值永远不会被读取。

生成器的动画中点 (`TerrainClass_AI_Animated @ 0x0071C84D`) 绘制 `CellsPerAnim=`，然后多次调用 `CellClass::SpreadTiberium @ 0x00483780` 和 `force=1`，并在第一次调用时停止，不会产生任何东西。两个 Phobos 钩子改变了这个调用：

- `CellClass_SpreadTiberium_TiberiumType @ 0x00483811` 取代了`mov [esp+0x20],0` 存储，只有当生成器自己的单元格解析为没有`TiberiumClass` 时，原始存储才会到达`mov [esp+0x20],0` 存储。因此，`SpawnsTiberium.Type=` 取代了库存Riparius 后备，并且站在自己矿石上的刷怪笼仍然会传播该矿石：已解析的索引会跳过 `0x004837FE`/`0x0048380F` 处的商店。
- `CellClass_SpreadTiberium_CellSpread @ 0x0048381D` 替换了加载`TiberiumClass::Array` 的六个字节、`0x00483839` 处的`Random__RandomRanged @ 0x0065C7E0(0,7)` 以及八方向循环。它在`AdjacentCellsInRange(Range)`上绘制一个起始索引，获取`CanTiberiumGerminate @ 0x004838E0`承认的第一个单元格，将绘制的生长阶段钳位到`0..=NumFrames-1`并将其作为数量传递给`IncreaseTiberium @ 0x00487190`。与原始版本一样，它返回第一个放置结果并且不重试其他邻居。生成器立即成熟的单元也通过 `RegisterForSpread @ 0x00722AF0` 加入该资源的传播队列，它保留自己的准入和重复数据删除功能。

`Range` 在枚举器将其限制为 256 之前转换为无符号；因此，负值选择有界最大值。

`AdjacentCellsInRange` 遍历 YRpp 的 `CellSpreadEnumerator`，因此 `Range=1` 生成器会搜索 9 个单元格 — 首先是中心，然后用 gamemd 自己的 CellSpread 表的偏移量 2 和 4 交换环 1 — 并且 `Range=2` 搜索该表的
21. 所覆盖的集合与 `CellSpread=2` 弹头损坏的同一个磁盘；步行
顺序不是，因此Phobos生成器和股票会为同一 RNG 状态选择不同的邻居。该中心是一个候选者，`CanTiberiumGerminate` 拒绝了它，因为它拒绝了活产卵者占据的每个单元格。

`SpawnsTiberium.Particle=` 在该循环之后，无论是否有任何单元格接受矿石，`SpawnsTiberium.Particle=` 都会在生成器自己的 `Location` 处发射一个粒子。 Phobos 在 `0xA8ED78` 处调用全局上的 `ParticleSystemClass::SpawnParticle @ 0x0062E430`，其中 `ScenarioSetup @ 0x00685040` 用文字 `GasCloudSys` 实例填充，因此矿石粒子共享场景的一个共享系统，而不是第二个共享系统。 `ValueableIdx<ParticleTypeClass>::Read` 使用`FindIndex` 并且从不分配：成功的查找会替换引用；查找失败只会清除不区分大小写的 `none` / `<none>` (`INIClass::IsBlank`)。未知的非空白名称会保留前一个名称。 `INI_EX::ReadString` 对于不存在的值或空值返回零，因此两者都不会更改引用。

残差（触发、效果、频率）：

- `[Tiberiums]` 外部的`SpawnsTiberium.Type=`，当源没有矿石并且需要后备时，会本地取消引用空`TiberiumClass::Array` 槽。 VERA 不会发芽，因此产卵者不会释放单元格，也不会进一步扩散。只有自定义数据才能达到此目的。

扩展字段按类型保留在规则流程所有者中，输入模拟配置哈希与类型的其余部分，并与保留的规则记录跨越保存边界。保存会记录构建能力，并且无法在其他模式下加载，因此Phobos生成器永远不会在库存扫描下意外回放。

此功能不会加载 Phobos DLL 或建立完整的 mod 兼容性。
