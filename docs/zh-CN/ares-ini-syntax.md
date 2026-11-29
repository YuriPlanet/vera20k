---
layout: default
title: "Ares INI 语法"
lang: zh-CN
---

# Ares INI 语法 <a id="ares-ini-syntax"></a>

[English](../ares-ini-syntax.md) · **简体中文** · [Deutsch](../de/ares-ini-syntax.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


Ares 的启动会挂钩 gamemd 的 INI 文本阅读器 `INIClass::LoadFromStraw` (`0x525A60`)，因此它加载的每个 INI 都会获得三个扩展：`+=` 键、`[Child]:[Base]` 部分和后来的重复键。在游戏中，阅读Ares方式 ([Ares](ares.md))，作为 `ares.mix` 附带的选定模组，每个构建都会在阅读器移植的位置添加它们：`IniFile::from_str` / `from_bytes` ([`ini_ares_syntax.rs`](../src/rules/ini_ares_syntax.rs))。规则、美术、AI、模式、地图、声音、EVA、主题、UI 和设置 INI 都通过它加载。其他游戏保留了本地读者。

```ini
[VehicleTypes]
+=TANK2          ; becomes var_0, var_1, ...

[TANK2]:[MTNK]   ; starts with MTNK's entries
Sight=9
Sight=10         ; the later Sight wins
```

## 行为 <a id="behaviour"></a>

`LoadFromStraw` 有两个臂，根据 INI 是否已经持有一个节来选择。新的负载构建每个部分并在结束后链接它。加载到具有部分 (`0x525BFA`) 的 INI 时，会用 `INIClass::PutString` (`0x528660`) 写入每个条目，这会替换一个键并将其列在最后。 `ReadCCFile` 以这种方式将每个 Ares `[#include]` 和 Phobos `$Include` 文件加载到列出它的 INI 中，因此游戏读取 Ares 的方式会将包含的文件加载到根 INI (`IniFile::merge_load`) 中，而不是用 `IniFile::merge` 组合它们。这在 `phobos` 版本中也成立，这使得游戏的 `merge` 保持以普通方式读取。文件的 `[#include]` 条目会加入根目录，因此包含操作接下来会读取它们。这些条目包括该臂加载的未终止的最后一行。

- **`+` 键。** 恰好是`+` 的键将变为`var_<n>`。一个柜台服务于双臂。每个 INI 都有 VERA 编号，继续遍历其包含的文件，因此 `[BuildingTypes]` 等注册表会分配每个条目，包括包含文件中的条目。图层（规则、模式、地图）是单独的 INI。每个通道都在自己的通道上行走，因此两层中相同的 `var_` 名称不会发生冲突。
- **继承。** 标头`]`之后的文本可以命名基数：空白、`:`、空白、`[name]`，`]`之前没有`;`。基地的条目按顺序写在孩子的名字下面。它们来自正在加载的 INI，因此基础必须已加载：在同一文件的较早位置，或者在包含文件或较早包含的文件中。缺失或更新的基础会记录警告并且不会复制任何内容，并且地图无法继承规则部分。在包含的文件中，孩子自己的密钥将替换复制的密钥。在新加载中，如在根 `rulesmd.ini` 中，复制发生在链接子节之前。因此，拥有自己密钥的子项将成为同一个名称的两个部分，读者将看到本地 CRC 索引的答案。这是 Ares 自己的行为（Ares bug 895552：主规则文件中的继承丢失了密钥）。包含文件的第一个标头永远不会继承：读取器在挂钩循环之前处理它。
- **重复键。** 其 CRC 已被该部分较早条目删除的键会删除该条目，因此较晚的值获胜并列在最后。没有Ares，第一个获胜。这也适用于重复键的零售文件。

解析是确定性的。地图和 INI 摘要、多人游戏内容哈希和 `GetCRC` 所有哈希结果条目。已保存的游戏会存储已处理的 INI，并且不会再次解析它们。 `+` 计数器未保存：没有任何内容加载到已保存的 INI 中。

## 挂钩 <a id="hooks"></a>

|游戏MD | Ares.dll |名称 |维拉 |
|---|---|---|---|
| `0x5260A2` | `10065280` | INIClass_Parse_IteratorChar1 | INIClass_Parse_IteratorChar1 | `ares_syntax::load_fresh` (`iterator_key`) | `ares_syntax::load_fresh` (`iterator_key`) | `ares_syntax::load_fresh` (`iterator_key`)
| `0x525D23` | `100652F0` | INIClass_Parse_IteratorChar2 | INIClass_Parse_IteratorChar2 | `ares_syntax::load_into` (`iterator_key`, 值切入缓冲区) |
| `0x525DDB` | `100655E0` | INIClass_Parse_IniSectionInincludes_PreProcess2 | INIClass_Parse_IniSectionInincludes_PreProcess2 | `load_fresh` → `pre_process` (`10065470`) |
| `0x525E44` | `10065580` | INIClass_Parse_IniSectionInincludes_CopySection2 | INIClass_Parse_IniSectionInincludes_CopySection2 `load_fresh` → `copy_section` (`10065380`) |
| `0x525CA5` | `100655B0` | INIClass_Parse_IniSectionInincludes_PreProcess1 | INIClass_Parse_IniSectionInincludes_PreProcess1 | `load_into` → `pre_process` |
| `0x525C28` | `10065550` | INIClass_Parse_IniSectionInincludes_CopySection1 | INIClass_Parse_IniSectionInincludes_CopySection1 | `load_into` → `copy_section` |
| `0x5260D9` | `10065610` | INIClass_Parse_Override | INIClass_Parse_Override | `load_fresh` → `replace_entry` |

`put_string`端口`INIClass::PutString`。按名称查找遵循 `INIClass::GetSection` (`0x526810`)，包括在索引排序之前应答的缓存对。这些查找决定稍后的基本查找找到哪个同名部分。

## 残差 <a id="residuals"></a>

- 自上次清除场景以来，本机 `+` 编号在加载的每个 INI 中继续，因为 `Ares::Clear` (`10004D90`) 会重置它。 VERA 的名称在每个 INI 中都是唯一的，但数量可以不同。字面上名为 `var_<n>` 和 `GetCRC` 的 mod 键与本机对等项相比，可以区分出区别。两个层也可以在本机共享一个名称，因为每个层都有自己的 INI。
- 缓存的部分对仅在一次加载中遵循。 VERA 的读者搜索排序索引，仅当读者首先询问负载查找的姓氏时，该索引才会有所不同，并且该名称有两个部分。
- 包含文件未终止的最后一行上的标头将其基本集保留为下一个加载的第一个标头；维拉把它扔掉了。
- 每个包含文件的`[#include]` 条目都会加入根目录的列表，并且一次步行会依次读取它们（`CCINIClass_ReadCCFile2` `10064660`；请参阅[INI directives](ini-directives.md)）。替换正在遍历的条目的文件通过释放的内存发送本机。 VERA 读取替换条目及其后面的根条目。

不涉及 RNG 平局、计时器或分离。
