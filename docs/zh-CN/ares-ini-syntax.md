---
layout: default
title: "Ares INI 语法"
lang: zh-CN
---

# Ares INI 语法

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

Ares 启动时会钩住 gamemd 的 INI 文本读取器 `INIClass::LoadFromStraw`（`0x525A60`），因此它加载的每个 INI 都获得三项扩展：`+=` 键、`[Child]:[Base]` 继承节，以及后写覆盖的重复键。按 Ares 方式读取的游戏（选择随包提供 `ares.mix` 的 mod 时即如此，见 [Ares](ares.md)），每个构建都会在移植了读取器的位置加上这三项：`IniFile::from_str` / `from_bytes`（[`ini_ares_syntax.rs`](../../src/rules/ini_ares_syntax.rs)）。规则、美术、AI、模式、地图、声音、EVA、主题、UI 与设置 INI 都经它加载。其他游戏保留原生读取器。

```ini
[VehicleTypes]
+=TANK2          ; 变成 var_0、var_1、……

[TANK2]:[MTNK]   ; 从 MTNK 的条目开始
Sight=9
Sight=10         ; 后出现的 Sight 获胜
```

## 行为

`LoadFromStraw` 有两条分支，取决于 INI 是否已有节。全新加载会构建每个节，并在其结束时链接一次。向已有节的 INI 加载（`0x525BFA`）时，每个条目都用 `INIClass::PutString`（`0x528660`）写入，这会替换同名键并将其列在最后。`ReadCCFile` 用这种方式把 Ares 的 `[#include]` 与 Phobos 的 `$Include` 文件加载进列出它的那个 INI，所以按 Ares 方式读取的游戏会把被包含文件载入根 INI（`IniFile::merge_load`），而不是用 `IniFile::merge` 组合它们。`phobos` 构建同样如此，它只为按原版方式读取的游戏保留 `merge`。文件的 `[#include]` 条目会并入根列表，所以包含遍历接下来读取它们；这些条目也包括未终止的最后一行，本分支会加载它。

- **`+` 键。** 恰好为 `+` 的键变成 `var_<n>`。两条分支共用一个计数器。VERA 按 INI 编号，并延续到其包含文件，因此像 `[BuildingTypes]` 这样的注册表会分配每个条目，包括来自包含文件的条目。层（规则、模式、地图）是各自独立的 INI，各自按自己的趟遍历，所以两层中相同的 `var_` 名称不会冲突。
- **继承。** 节头 `]` 之后的文本可以指定基节：空白、`:`、空白、`[name]`，且其 `]` 之前不能有 `;`。基节的条目会按顺序写到子节名下。它们来自正在加载的 INI，所以基节必须已加载：在同一文件更早处，或在包含它的文件、更早被包含的文件中。基节缺失或出现在后面时会记录警告且不复制任何内容；地图也不能继承规则节。在被包含文件里，子节自己的键随后会替换复制来的键。全新加载时（如根 `rulesmd.ini`），复制发生在子节被链接之前。因此自带键的子节会变成同名的两个节，读取器看到哪个取决于原生 CRC 索引的答复。这是 Ares 自身的行为（Ares bug 895552：主规则文件中的继承会丢键）。被包含文件的第一个节头从不继承：读取器在钩子循环之前就处理了它。
- **重复键。** 若某键的 CRC 与该节较早条目的 CRC 相同，会删除较早条目，于是后写的值获胜并排在最后。没有 Ares 时先写的获胜。这同样适用于重复写键的原版文件。

解析是确定性的。地图与 INI 摘要、多人内容哈希与 `GetCRC` 都对结果条目做哈希。存档保存已处理的 INI，不会再次解析。`+` 计数器不保存：不会有任何东西加载进已保存的 INI。

## 钩子

| gamemd | Ares.dll | 名称 | VERA |
|---|---|---|---|
| `0x5260A2` | `10065280` | INIClass_Parse_IteratorChar1 | `ares_syntax::load_fresh`（`iterator_key`） |
| `0x525D23` | `100652F0` | INIClass_Parse_IteratorChar2 | `ares_syntax::load_into`（`iterator_key`，值截到缓冲区） |
| `0x525DDB` | `100655E0` | INIClass_Parse_IniSectionIncludes_PreProcess2 | `load_fresh` → `pre_process`（`10065470`） |
| `0x525E44` | `10065580` | INIClass_Parse_IniSectionIncludes_CopySection2 | `load_fresh` → `copy_section`（`10065380`） |
| `0x525CA5` | `100655B0` | INIClass_Parse_IniSectionIncludes_PreProcess1 | `load_into` → `pre_process` |
| `0x525C28` | `10065550` | INIClass_Parse_IniSectionIncludes_CopySection1 | `load_into` → `copy_section` |
| `0x5260D9` | `10065610` | INIClass_Parse_Override | `load_fresh` → `replace_entry` |

`put_string` 移植 `INIClass::PutString`。按名称查找遵循 `INIClass::GetSection`（`0x526810`），包括索引排序之前就能作答的缓存对。这些查找决定后续的基节查找命中哪个同名节。

## 残留

- 原生 `+` 编号会跨自上次场景清除以来加载的每个 INI 连续递增，因为 `Ares::Clear`（`10004D90`）会重置它。VERA 的名称在每个 INI 内唯一，但编号可能不同。字面名为 `var_<n>` 的 mod 键，以及与原生对端比较的 `GetCRC`，都能看出差异。原生下两层也可以共用同一个名称，因为每层都是独立的 INI。
- 缓存节对只在一次加载内生效。VERA 的读取器搜索排序索引，只有当读取器首次请求本次加载最后查找过的名称、且该名称有两个节时才会不同。
- 被包含文件的最后一行未终止、且带节头时，其基节会残留到下一次加载的第一个节头；VERA 直接丢弃。
- 每个被包含文件的 `[#include]` 条目都会并入根列表，一次遍历依次读取它们（`CCINIClass_ReadCCFile2` `10064660`；见 [INI 指令](ini-directives.md)）。若某文件替换了正在遍历的条目，原生会读到已释放的内存。VERA 会读取替换后的条目及其后的根条目。

不涉及 RNG 抽取、计时器或分离。
