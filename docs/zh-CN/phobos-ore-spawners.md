---
layout: default
title: "可选的 Phobos 自定义矿石生成器"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 可选的 Phobos 自定义矿石生成器

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

本功能已在所有构建中可用。`TerrainTypes` 条目上的任一 `SpawnsTiberium.*` 键都是 Phobos 读取，会打开本局的 Phobos 开关。开关关闭时，原版生成器保留本格/八邻格扫描、源资源类型或 Riparius 回退和密度 3；开关打开时，生成器才使用下面的扩展字段。

在 `rulesmd.ini` 中：

```ini
[TIBTRE01]                         ; TerrainType
SpawnsTiberium=yes                 ; 布尔值，原版开关
SpawnsTiberium.Type=0              ; 整数，[Tiberiums] 列表索引
SpawnsTiberium.Range=1             ; integer
SpawnsTiberium.GrowthStage=3       ; 整数或 min,max
SpawnsTiberium.CellsPerAnim=1      ; 整数或 min,max
SpawnsTiberium.Particle=           ; ParticleType
```

`TerrainTypeExt::LoadFromINI` 挂在 `TerrainTypeClass_LoadFromINI @ 0x0071E0A6` 上，也就是每一趟 `TerrainTypeClass::ReadINI @ 0x0071DEA0` 的末尾；键缺失或无法解析时，每个 `Valueable` 读取都保留传给它的字段值。因此后续的规则层、模式层或地图层只会覆盖它点名的键。`GrowthStage=` 与 `CellsPerAnim=` 是 `PartialVector2D<int>`：读取器最多扫描两个以逗号分隔的整数，并记录实际读到几个，所以 `4,8` 是闭区间 `4..=8`；而只写一个值、写成反向的一对、或两端相等的一对，都表示一个固定值，不做抽取。更长的列表不是可选集合——第三个及之后的值根本不会被读取。

生成器的动画中点（`TerrainClass_AI_Animated @ 0x0071C84D`）会抽取 `CellsPerAnim=` 次，也就是调用 `CellClass::SpreadTiberium @ 0x00483780` 这么多次（`force=1`），并在第一次没有催生出任何东西的调用处停止。两个 Phobos 钩子改动了这个调用：

- `CellClass_SpreadTiberium_TiberiumType @ 0x00483811` 替换了 `mov [esp+0x20],0` 这条存储指令：原版只有生成器自己所在格解析不到 `TiberiumClass` 时才会走到它。因此 `SpawnsTiberium.Type=` 取代了原版回退到 Riparius 的行为；而站在自己矿石上的生成器扩散的仍是那种矿石——解析出的索引会跳过 `0x004837FE`/`0x0048380F` 处的存储。
- `CellClass_SpreadTiberium_CellSpread @ 0x0048381D` 替换了加载 `TiberiumClass::Array` 的那六个字节、`0x00483839` 处的 `Random__RandomRanged @ 0x0065C7E0(0,7)` 以及八方向循环。它在 `AdjacentCellsInRange(Range)` 范围内抽取一个起始索引，取第一个通过 `CanTiberiumGerminate @ 0x004838E0` 的格子，把抽取到的生长阶段钳制到 `0..=NumFrames-1`，再作为增量传给 `IncreaseTiberium @ 0x00487190`。与原版一样，它返回第一次放置的结果，不再尝试其他相邻格。被生成器一次催熟的格子也会通过 `RegisterForSpread @ 0x00722AF0` 加入该资源的扩散队列，其准入与去重规则仍由该队列自己负责。

`Range` 在枚举器把它钳制到 256 之前会先转成无符号，因此负值取到的是这个上限。

`AdjacentCellsInRange` 遍历 YRpp 的 `CellSpreadEnumerator`：`Range=1` 的生成器会搜索九个格子——先中心，再搜第 1 环，且在该环内把 gamemd 自带 CellSpread 表的偏移量 2 和 4 对调——`Range=2` 则搜索该表的 21 个格子。覆盖的格集合与 `CellSpread=2` 弹头杀伤的圆盘相同，但遍历顺序不同，所以在同一 RNG 状态下，Phobos 生成器与原版生成器会挑中不同的相邻格。中心同样是候选格，`CanTiberiumGerminate` 会拒绝它，也会拒绝任何被活动生成器占据的格子。

该循环结束后，`SpawnsTiberium.Particle=` 会在生成器自己的 `Location` 处发射一个粒子，无论有没有格子接受矿石。Phobos 对 `0xA8ED78` 处的全局对象调用 `ParticleSystemClass::SpawnParticle @ 0x0062E430`，而 `ScenarioSetup @ 0x00685040` 已用字面量 `GasCloudSys` 实例填充该全局，因此矿石粒子与场景共用同一个系统，而不是另建一套。`ValueableIdx<ParticleTypeClass>::Read` 使用 `FindIndex`，从不分配新对象：查找成功就替换引用；查找失败时，只有不区分大小写的 `none` / `<none>`（`INIClass::IsBlank`）才会清除引用。未知的非空名称保留原来的引用。`INI_EX::ReadString` 对缺失或空值返回零，所以这两种情况都不会改动引用。

## 兼容说明

- `[Tiberiums]` 之外的 `SpawnsTiberium.Type=`，在源本身没有矿石、需要该回退时，会在原生代码里解引用 `TiberiumClass::Array` 的空槽。VERA 不催生任何东西，因此该生成器不产出格子，也不再继续扩散。只有自定义数据会走到这里。

这些扩展字段按类型保留在规则流程的所有者里；只有在 Phobos 开关打开时，它们才随类型的其余部分一起进入模拟配置哈希，并随保留的规则记录跨越存档边界。存档记录的是运行时开关，而不是构建能力：旧存档会转换到当前布局；开关关闭的存档会精确重放原版扫描，开关打开的存档则保留自定义生成器。因此 Phobos 生成器不会意外地按原版扫描重放。

本功能不加载 Phobos DLL，也不建立完整的 mod 兼容性。
