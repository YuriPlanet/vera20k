---
layout: default
title: "INI 文件指令"
lang: zh-CN
---

# INI 文件指令

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

VERA 在既有的 INI 源选择路径中展开包含。Ares `[#include]` 在以 Ares 方式（[Ares](ares.md)）读取的游戏中、每个构建都会运行，效果等同于选中的 mod 自带 `ares.mix`。Phobos `[$Include]` 与 `$Inherits=` 同样在每个构建中生效：原生版本用 `-Include` 和 `-Inheritance` 启动参数启用，VERA 没有这类启动参数，因此开关就是文档自身的数据。没有这些键的其他 INI 仍把它们当作普通的、未使用的 INI 内容。这些是扩展指令，不是原生 YR 语法。不含指令的文件保留其原生解析表示、重复段行为、内容哈希和保存用编码。原始 `IniFile` 字节解析器和反序列化器从不加载其他文件。

下面的 `$Inherits` 段复制策略是在[来源映射](#source-mapping)中致谢的 ra2-mono 改编，并非 Ares 或 Phobos 的声明；Phobos 自己的 `$Inherits` 通过另一个钩子读取。

```ini
[#include]
2=units.ini
10=weapons.ini

[ExampleUnit]
$Inherits=CommonUnit
Strength=250
```

## 优先级和边界

- 文档的 `[$Include]` 会运行并接管其 `[#include]`，就像 Phobos `-Include` 在 Ares 钩子（gamemd `0x474200`/`0x474314`）处恢复原版字节那样。在以 Ares 方式读取的游戏中，没有 `[$Include]` 的文档会展开其 `[#include]`。原生版本一次启动只运行一种方言；VERA 没有 `-Include` 启动开关，因此该段是否存在在每个构建中都选定 Phobos 方言，而单独的 `$Inherits=` 条目只展开继承、不影响 `[#include]`。
- 包含列表按存储的条目顺序读取，因为 Ares 用 `INIClass::GetKeyName`（`0x00526CC0`）遍历它们。Phobos 迭代该段的 `EntryIndex`，即 gamemd 的 CRC 查找索引；VERA 对它也保留存储顺序。看起来像数字的键只提供唯一名称，不会改变读取顺序。
- 在两种方言中，当前文档都先于其被包含文件读取。被包含文件会覆盖包含方文档，后面的列表项覆盖前面的项。Ares 记录了相同结果：根 `[E1] Strength=200` 加上被包含的 `Strength=300` 得到 `300`（[官方示例](https://ares-developers.github.io/Ares-docs/new/misc/include.html)）；Phobos 表示后读取的值获胜。Ares 在 `0x474314` 处的尾钩和 Phobos 在 `0x474230` 处的 `CCINIClass_Load_Inheritance` 都会在加载后合并。
- 两种方言在每次根加载时都只读取每个文件一次。Ares 会记录它读取的每个文件（`CCINIClass_ReadCCFile1`），跳过已记录的同名项（不区分大小写，`_stricmp`），并且只在最外层读取返回时清除记录；Phobos 保留 `SavedIncludes`。列出的文件缺失时，Ares 会跳过，Phobos 则视为致命错误（`Debug::FatalErrorAndExit`）。
- 原生版本会把每个被包含文件通过 `LoadFromStraw` 的合并分支加载进列出它的 INI。以 Ares 方式读取的游戏也这样做，使用 Ares 的解析器钩子（[Ares INI 语法](ares-ini-syntax.md)）；其他游戏用 `IniFile::merge` 组合。
- 被包含文件的 `[#include]` 列表会并入根列表。Ares 遍历这一张列表，每个嵌套层级共享同一个索引（`CCINIClass_ReadCCFile2` `10064660`），因此父级的剩余条目会先于其子级新增的条目读取。复用某个键的子项会替换较早的项。遍历从最后读取的条目（Ares 的 `GetKeyName` 钩子 `100651D0`）继续，VERA 则读取尚未读取的第一个条目。残留：如果子项替换了正在遍历的条目，原生版本会从已释放的内存继续。VERA 读取替换项及其后面的条目。
- 残留：Phobos 在每个文件之后重新遍历其共享的 `$Include` 段，跳过已保存的名称。VERA 改为按每个文件自己的 `$Include` 列表深度优先遍历，因此遇到嵌套的 Phobos 列表时，父级的剩余条目会在子级列表之后读取。
- 继承在 Include 扩展全部完成之后运行。`$Inherits=A,B` 只复制缺失的键：子项自有值获胜，其次是第一个提供该值的父项，因此左侧父级优先于右侧父级。继承可递归，且对每个父项深度优先。父段可以位于文档的任意位置，不必在子段上方，因为复制会遍历整个存储。父段通过原生 CRC 查找解析，不区分 ASCII 大小写，与 Phobos 一致；列表中的空项会被跳过。指令键不会被继承。
- Phobos 文档声称 `-Inheritance` 会禁用 Ares 的 `[A]:[B]` 继承，但其代码并没有移除那个钩子；VERA 保持两者同时生效，与 Phobos 的实际行为一致。同时使用两者的文档会同时得到两者。
- 文件缺失、回调失败、父项缺失、循环和深度限制都会产生带来源与引用链的结构化诊断。默认策略会警告并跳过失败的引用；相互独立的引用继续处理，但缺失的 Phobos `$Include` 引用始终是致命错误。严格调用方会在第一条诊断时拒绝其候选结果。
- 默认深度限制是活动根以下 64 条引用边，这是 VERA 的安全界限，因为原生版本没有此限制。它在读取下一个 Include 之前检查。已完成的继承父项可以复用，无需再次下降。
- 继承副本还要计入聚合扩展文本预算，每次复制前检查，且只针对子项未自有的条目：上限为合成文档自身键和值文本的 64 倍，至少 1 MiB，最多 32 MiB。深度和循环限制无法约束一个被许多子项继承的父项；该倍数给合法的宽扇出留出空间，而小文档无法据此获得大容量存储。超出预算总是使加载失败，而不会像 1024 条包含引用上限那样发布部分继承的存储。原版内容远低于该上限。
- 逻辑 Include 标识会规范化斜杠方向、点段和 ASCII 大小写，与主机操作系统/当前工作目录无关。文件查找仍由现有 VFS 负责。所有 Include 引用都使用同一个资源根，而不是包含文件所在的主机目录。这既不会增加任意主机路径访问，也不会新增 MIX 挂载。
- 每个合成的 INI 即使不含 `$Inherits=` 也会付出一次段扫描；其后的展开量由深度、引用数和文本上限约束，而零售数据不含该键。

原生词法规则仍然适用，包括精确的段/键大小写、省略空值和空段、字节拓宽以及物理行数限制。这里刻意不移植 mono 的 UTF-8 解析器，也不改动原版 YR 词法分析去匹配另一种扩展方言。尤其要注意，被原生解析器丢弃的空指令段不能覆盖另一个已解析的段。深度限制约束的是活动递归，而不是总图大小或重复 DAG 展开工作量；后者由包含引用上限、32 MiB 包含源预算和扩展文本预算约束。不透明资源别名不是文件系统/符号链接沙箱。可选层保留其现有的错误策略：不可用或加载失败的 `langrule.ini`、`soundmd.ini` 或 `evamd.ini` 会被跳过并发出警告，因此这些可选文件之一内部的致命 Phobos 包含错误不会中止启动。必需的规则、ART、AI 和地图选择会传播该错误。原版/不使用模组会完全跳过 `langrule.ini`；其可选选择和扩展只适用于选中的 mod。

## 生产集成

每个构建的 `rules::retail_sources::select_ini` 都会先展开指令，再把选定的物理快照交给现有的有序规则所有者。`DirectiveOptions::production` 让以 Ares 方式读取的游戏启用 Ares 方言；Phobos 方言则由文档自身的数据选定：`[$Include]` 段会接管其 `[#include]`，`$Inherits=` 条目会展开继承，均与构建能力无关。这个共享入口服务于规则、固定美术、AI、模式/战役定义、音效和 EVA。主题目录使用同一入口，同时保留其单独的 YR/RA2 播放列表处理。带资产支持的地图玩法和元数据会在读取字段之前展开解码后的地图 INI；地图保留现有的物理根来源标识，包括 MMX 包装字节。

根 `IniSourceIdentity` 仍然对精确的根字节做哈希。`SelectedIni` 还会按遍历顺序公开被包含的物理来源和结构化诊断。被包含的值会进入现有的有效 INI/规则哈希和存储的已处理 INI。加载快照读取的是已存储内容；它不会再次打开包含文件。保存的规则所有者和快照头会保留构建能力；能力不同的构建会在接纳其模拟之前拒绝该存档。

## 联机房间与地图

自定义局域网房间的快照在每个构建中都会打包主机解析出的 `[$Include]` 文件，`$Inherits=` 的展开结果也进入快照的生效规则摘要。因此，不展开这些指令的已发布版本会对同一个 mod 算出不同的摘要，房间在开局时以规则差异拒绝并说明差异；回滚则回到该版本自己的展开方式。双方仍保留原有的逐文件校验，被篡改或不完整的包在加载前依旧会被拒绝。

带 `[$Include]` 的地图若引用了安装中不存在的文件，加载会失败（Phobos 对缺失的 include 直接退出）。同一读取也生成地图元数据，因此这类地图可能从地图列表中消失，而不是以不同的数值出现。零售地图与零售规则都没有这些键，零售局不受影响。

VERA 没有 `-Include`/`-Inheritance` 启动开关：附带 `[$Include]` 的文档总是用 Phobos 方言取代其 `[#include]`，玩家无法在运行时为该文档选择 Ares 方言。

此改动不会选择其他游戏根、配置任意档案栈、移植其他 Ares/Phobos 玩法标签，也不会与任何特定 mod 建立兼容性。没有资产提供者的原始元数据辅助工具仍然是物理读取器。它不加载 Ares 或 Phobos DLL。

## 只读探针

```text
asset ini-expand rulesmd.ini --ra2-dir <YR directory> --strict
asset ini-expand rulesmod.ini --ra2-dir <mod directory> --source-only --all-mixes --strict
asset ini-expand root.ini --ra2-dir <game directory> --max-depth 16
```

JSON 报告根与依赖项标识、诊断、物理段和唯一段计数、新增提供的段以及有效 INI 哈希。`--strict` 会拒绝引用错误；普通模式会报告这些错误，同时不隐藏有效分支。`--all-mixes` 是既有工具提供的更宽搜索：用它探测成功，并不意味着游戏正常的档案栈能找到这些文件。两种特性都未启用时，显式只读的 `asset ini-expand` 探针仍然可用，并同时接受两种方言（`DirectiveOptions::default`），两个段都存在时优先 `$Include`。它使用与启用后的游戏相同的解析器、提供者和遍历。探测成功或回归通过，都不构成某个 mod 的游戏内验收测试。

`--source-only` 会创建一个显式的 INI 工具资源根，无需普通游戏所需的档案引导（例如没有 `multimd.mix` 的 MOD 目录）。它本身读取散放的根文件；加上 `--all-mixes` 会使用现有的磁盘 MIX 工具扫描。JSON 会把它标记为 `tooling_ini_root`，而不是游戏档案栈。游戏构造函数及其必需媒体检查保持不变。此模式不保证 MOD 获得原生档案优先级。

## 来源映射 <a id="source-mapping"></a>

包含与继承遍历改编自 **baixiong443** 的 ra2-mono `IniFile`，包括有界遍历修复。`$Inherits` 仍属于该改编；其未提交的文件未在已发布的捐赠者提交中声明。此贡献按 VERA 的 GPLv3 授权；未导入 Ares/Phobos 的 C++ 代码。

| 原生来源 | VERA 改编 |
| --- | --- |
| Ares.dll `CCINIClass_ReadCCFile1`/`2` 钩子（gamemd `0x474200`/`0x474314`，`ReadCCFile` `0x4741F0`） | `rules/ini_directives.rs` 中的 Ares 方言：对共享的存储顺序列表做一次遍历、每次根加载只跳过已记录项、缺失文件跳过、加载后合并 |
| Ares `INIClass::GetKeyCount` `0x526960`、`GetKeyName` `0x526CC0`、`ReadString` `0x528A10` | 遍历 `IniSection::physical_entries`，并以原生 `0x80` 缓冲容量调用 `read_name` |
| Phobos `src/Misc/Hooks.INIInheritance.cpp`（`CCINIClass_Load_Inheritance` `0x474230`） | Phobos 方言：`$Include`、每文件一次 `SavedIncludes`、缺失文件致命、加载后合并 |
| Phobos `src/Phobos.cpp` `-Include`（恢复 `0x474200`/`0x474314`） | 文档的 `$Include` 在每个构建中接管其 `[#include]`；VERA 没有启动参数，因此该段本身就是开关 |
| ra2-mono `IniFile.cs`（`InheritFromParent`、`DirectiveTraversal`）、`IniDirectiveProcessingOptions.cs` | `$Inherits` 策略、结构化诊断、严格模式以及 VERA 的深度/工作量限制 |
| `Ra2.Tests/IniDirectiveTests.cs` | `rules/ini_directives_tests.rs`，加上 VERA 的 VFS、类型化处理、地图、哈希和恢复回归 |

有意的调整包括：沿用宿主原生解析器/合并与不可变源快照，使用根相对 VFS 命名而不是主机当前工作目录标识，采用 VERA 的有界深度/工作量限制（原生两者都没有），以及严格加载会丢弃其候选结果。Phobos 跳过首行的怪癖未被复现：VERA 会解析整个被包含文件。文档中的 Ares 示例以及从 Ares.dll 和 Phobos 源码读出的包含策略，由 Rust 回归覆盖，而不是运行 Ares DLL。
