---
layout: default
title: "INI 文件指令"
lang: zh-CN
---

# INI 文件指令 <a id="ini-file-directives"></a>

[English](../ini-directives.md) · **简体中文** · [Deutsch](../de/ini-directives.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


VERA 扩展了其现有 INI 源选择路径中的内容。 Ares `[#include]` 在游戏中的每个版本中运行，读取 Ares 方式 ([Ares](ares.md))，作为 `ares.mix` 附带的选定 mod； Phobos `[$Include]` 与 `--features phobos` 一起编译。其他游戏和构建将它们视为普通的、未使用的 INI 内容。这些是扩展指令，而不是本机 YR 语法。没有指令的文件保留其本机解析表示、重复部分行为、内容哈希和保存的编码。原始`IniFile`字节解析器和反序列化器从不加载其他文件。

下面的 `$Inherits` 部分复制政策是 [Source mapping](#source-mapping) 中注明的 ra2-mono 改编，而不是 Ares 或 Phobos 声明； Phobos 自己的 `$Inherits` 通过不同的钩子读取。

```ini
[#include]
2=units.ini
10=weapons.ini

[ExampleUnit]
$Inherits=CommonUnit
Strength=250
```

## 优先级和边界 <a id="precedence-and-boundaries"></a>

- 使用 `--features phobos`，文档的 `[$Include]` 运行并接管其 `[#include]`，就像 Phobos `-Include` 通过在 Ares 挂钩 (gamemd `0x474200`/`0x474314`) 处恢复普通字节所做的那样。在游戏阅读 Ares 的方式中，没有 `[$Include]` 的文档会扩展其 `[#include]`，在 `phobos` 构建中也是如此：VERA 没有 `-Include` 启动开关，而本机一次启动运行一种方言。
- 包含列表按存储的条目顺序读取，因为 Ares 使用 `INIClass::GetKeyName` (`0x00526CC0`) 遍历它们。 Phobos 迭代该节的 `EntryIndex`、gamemd 的 CRC 查找索引； VERA 也保留了它的存储顺序。看起来数字的键仅提供唯一的名称；他们不会重新排序读取。
- 在两种方言中，当前文档都会在其包含的文件之前被读取。后代会覆盖其包含文档，而后面的列表条目会覆盖较早的条目。 Ares 记录了相同的结果： root `[E1] Strength=200` 加上包含的 `Strength=300` 给出 `300` ([official example](https://ares-developers.github.io/Ares-docs/new/misc/include.html))； Phobos 表示，稍后读取的值会获胜。Ares在`0x474314`处的尾钩和Phobos在`0x474230`处的`CCINIClass_Load_Inheritance`在加载后都会合并。
- 两种方言每次根加载时都会读取每个文件一次。 Ares 记录它读取的每个文件（`CCINIClass_ReadCCFile1`），跳过已记录的列出名称（不区分大小写`_stricmp`），并仅在最外层读取返回时清除记录；Phobos保留着`SavedIncludes`。列出的缺失文件会被 Ares 跳过，并在 Phobos (`Debug::FatalErrorAndExit`) 下致命。
- 每个包含的文件本身都会通过 `LoadFromStraw` 的合并臂加载到列出它的 INI 中。使用 Ares 的解析器钩子 ([Ares INI syntax](ares-ini-syntax.md)) 来读取 Ares 方式的游戏也会做同样的事情；其他游戏由`IniFile::merge`组成。
- 包含文件的 `[#include]` 列表加入根目录。 Ares 遍历该列表，每个嵌套级别都共享一个索引 (`CCINIClass_ReadCCFile2` `10064660`)，因此父级的剩余条目会在其子级添加的条目之前被读取。重用密钥的子条目将替换较早的条目。步行从它最后读取的条目（Ares 的 `GetKeyName` 钩子 `100651D0`）继续，并且 VERA 读取它尚未读取的第一个条目。剩余：如果子进程替换了正在行走的条目，则本机将继续从释放的内存中继续。 VERA 读取替换条目及其后面的条目。
- 残留：Phobos 在每个文件后重新遍历其共享的 `$Include` 部分，跳过保存的名称。 VERA 遵循每个文件自己的 `$Include` 列表深度优先，因此对于嵌套的 Phobos 列表，父级的剩余条目会在子级列表之后读取。
- 继承在完整的 Include 扩展之后运行。 `$Inherits=A,B` 仅复制缺失的键：子创作的值获胜，然后是第一个提供的父值。父节名称保持区分大小写。指令键不被继承。
- 丢失文件、回调失败、丢失父项、循环和深度限制会产生带有源和参考链的结构化诊断。默认策略警告并跳过失败的引用；独立引用继续，但缺少 Phobos `$Include` 引用始终是致命的。严格的调用者在第一次诊断时拒绝拥有的候选人。
- 默认深度限制是活动根以下 64 个参考边，这是一个 VERA 安全界限，因为本机没有。在下一次包含读取之前对其进行检查。完成的继承父母可以重复使用而无需下降。
- 继承副本还根据聚合扩展文本预算进行收费，在每个副本之前进行检查，并且仅针对子项未创作的条目：构成文档自己的键和值文本的 64 倍，至少 1 MiB，最多 32 MiB。深度和周期的限制不能束缚一个由许多孩子继承的父母；多个为合法的宽扇出留下了空间，而小文档无法授权大存储。超出预算总是会导致加载失败，而不是像 1024 个包含引用限制那样发布部分继承的存储。零售内容远远低于它。
- 逻辑包含标识独立于主机操作系统/cwd 规范斜杠方向、点段和 ASCII 大小写。文件查找仍然使用现有的 VFS。所有包含引用都使用相同的资源根目录，而不是包含文件的主机目录。这既不添加任意主机路径访问，也不添加新的 MIX 安装。

本机词汇规则仍然适用，包括精确的部分/键大小写、省略空值和无条目部分、字节加宽和物理行限制。这故意不移植 mono 的 UTF-8 解析器或更改普通 YR 词法分析以匹配不同的扩展方言。特别是被本机解析器丢弃的空指令部分不能覆盖另一个已解析的部分。深度限制限制主动递归，而不是总图大小或重复 DAG 扩展工作；包含引用限制、32 MiB 包含源预算和扩展文本预算界限都有效。不透明资源别名不是文件系统/符号链接沙箱。可选层保留其现有的错误策略：跳过不可用或失败的 `langrule.ini`、`soundmd.ini` 或 `evamd.ini` 并发出警告，因此这些可选文件之一内的致命 Phobos 包含错误不会中止启动。所需的规则、ART、AI 和地图选择会传播它。原始/无模组完全跳过`langrule.ini`；其可选选择和扩展仅适用于选定的模组。

## 生产一体化 <a id="production-integration"></a>

在游戏中，读取 Ares 方式或 `phobos` 构建，`rules::retail_sources::select_ini` 在将选定的物理快照传输给现有的有序规则所有者之前扩展指令。 `DirectiveOptions::production` 使游戏中的 Ares 方言能够以 Ares 方式读取，而在 `phobos` 版本中，`[$Include]` 可以读取 Phobos 的方言，并且当 Phobos 功能存在时，文档的 `[$Include]` 会取代其 `[#include]` 。该共享条目服务于规则、固定艺术、人工智能、模式/战役定义、声音和 EVA。主题目录使用相同的条目，同时保留其单独的 YR/RA2 播放列表处理。资产支持的地图游戏玩法和元数据在读取其字段之前扩展解码的地图 INI；映射保留现有的物理根源标识，包括 MMX 包装字节。

根`IniSourceIdentity` 仍然对确切的根字节进行哈希处理。 `SelectedIni` 还按遍历顺序公开了所包含的物理源和结构化诊断。包含的值输入现有的有效 INI/规则哈希和存储的已处理 INI。加载快照会读取存储的内容；它不会再次打开包含文件。保存的规则所有者和快照头保留构建能力；具有不同功能的构建在承认其模拟之前会拒绝保存。

这一更改不会选择其他游戏根目录、配置任意存档堆栈、移植其他 Ares/Phobos 游戏标签或与任何一个 mod 建立兼容性。没有资产提供者的原始元数据助手仍然是物理读者。它不加载 Ares 或 Phobos DLL。

## 只读探头 <a id="read-only-probe"></a>

```text
asset ini-expand rulesmd.ini --ra2-dir <YR directory> --strict
asset ini-expand rulesmod.ini --ra2-dir <mod directory> --source-only --all-mixes --strict
asset ini-expand root.ini --ra2-dir <game directory> --max-depth 16
```

JSON 报告根和依赖项身份、诊断、物理和唯一部分计数、新提供的部分以及有效的 INI 哈希。 `--strict` 拒绝引用错误；正常模式报告它们而不隐藏有效分支。 `--all-mixes` 是仅使用预先存在的工具进行更广泛的搜索：使用它进行成功的探测并不意味着游戏的正常存档堆栈可以找到这些文件。显式只读 `asset ini-expand` 探针在没有任何功能的情况下仍然可用，并要求两种方言 (`DirectiveOptions::default`)，当两个部分都存在时首选 `$Include`。它使用与启用的游戏相同的解析器、提供程序和遍历。无论是探测成功还是通过回归都不是 mod 的游戏内验收测试。

`--source-only` 创建一个显式的 INI 工具资源根，而不需要普通游戏所需的存档引导程序（例如没有 `multimd.mix` 的 MOD 目录）。它本身读取松散的根文件；添加`--all-mixes` 使用现有的disk-MIX 工具扫描。 JSON 将其标记为`tooling_ini_root`，而不是游戏存档堆栈。游戏构造函数及其所需媒体检查保持不变。此模式不保证 MOD 的本机存档优先级。

## 源映射 <a id="source-mapping"></a>

包含和继承遍历改编自 **baixiong443** 的 ra2-mono `IniFile`，包括有界遍历修复。 `$Inherits` 仍然是改编；其未提交的文件不会在已发布的捐助者承诺中被认领。此贡献遵循 VERA 的 GPLv3；没有导入 Ares/Phobos C++。

|原生来源 | VERA改编|
| --- | --- |
| Ares.dll `CCINIClass_ReadCCFile1`/`2` 钩子 (gamemd `0x474200`/`0x474314`, `ReadCCFile` `0x4741F0`) | `rules/ini_directives.rs` 中的 Ares 方言：遍历共享存储顺序列表、跳过每个根加载一次、跳过丢失文件、加载后合并 |
| Ares `INIClass::GetKeyCount` `0x526960`, `GetKeyName` `0x526CC0`, `ReadString` `0x528A10` | `IniSection::physical_entries` walk plus `read_name` with the native `0x80` buffer capacity |
| Phobos `src/Misc/Hooks.INIInheritance.cpp` (`CCINIClass_Load_Inheritance` `0x474230`) | Phobos 方言：`$Include`、`SavedIncludes` 每个文件一次、致命丢失文件、加载后合并 |
| Phobos `src/Phobos.cpp` `-Include` (`0x474200`/`0x474314` 已恢复) | A document's `$Include` takes over from its `[#include]`; selected by `DirectiveOptions::production` |
| ra2-单声道 `IniFile.cs` (`InheritFromParent`, `DirectiveTraversal`), `IniDirectiveProcessingOptions.cs` | `$Inherits` 策略、结构化诊断、严格模式和 VERA 深度/工作限制 |
| `Ra2.Tests/IniDirectiveTests.cs` | `rules/ini_directives_tests.rs`，加上 VERA VFS、类型化处理、映射、散列和恢复回归 |

有意的调整包括主机的本机解析器/合并和不可变源快照、根相对 VFS 命名而不是主机 cwd 身份、VERA 的有限深度/工作限制（本机两者都没有）以及丢弃其拥有的候选者的严格负载。 Phobos 的跳过第一行的怪癖没有被重现：VERA 解析整个包含的文件。记录的 Ares 示例以及从 Ares.dll 和 Phobos 源读取的包含策略由 Rust 回归覆盖，而不是 Ares DLL 运行。
