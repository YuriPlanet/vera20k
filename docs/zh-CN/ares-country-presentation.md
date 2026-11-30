---
layout: default
title: "Ares国家介绍"
lang: zh-CN
---

# Ares国家介绍 <a id="ares-country-presentation"></a>

[English](../ares-country-presentation.md) · **简体中文** · [Deutsch](../de/ares-country-presentation.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


当游戏以Ares方式（[Ares](ares.md)）读取时，每个构建都会使用这些，作为`ares.mix` 制作的选定模组。这涵盖了 shell、加载屏幕和嘲讽流使用的 Ares 3.0 国家/地区键。十个股票国家/地区 ID (`Americans` ... `YuriCountry`) 会在 `[Countries]` 中的任何位置保留其股票显示；任何其他 ID 均采用已安装 DLL 的未知国家/地区默认值。

## 按键 <a id="keys"></a>

|关键|效果|
| --- | --- |
| `File.Flag=` | 每个`Game_GetFlagSurface`（`0x1001DCE0`，补丁站点`0x4E3562`，5字节）消费者的徽章表面：小冲突/LAN/WOL玩家和对手行，合作得分屏幕，外交行和加载进度行。库存 ID 保留 `usai.pcx` … `yrii.pcx` 和其他 ID `rani.pcx`。名称小写并缩减为 31 字节；空值保留当前文件，`none`/`<none>` 清除它，这会回答`0x4E3567` 处钩子的空表面分支，因此该行显示`rani.pcx`。 HouseType 数组外部的国家/地区索引（观察者或随机行）将选股链保持在`0x4E3579`。 |
| `MenuText.Status=` | 国家/地区下拉列表中的状态帮助 CSF 键。库存ID保留`STT:PlayerSide*`；其他ID保留`GUI:Unknown`。 |
| `File.Taunt=` | 嘲讽路径（31 字节；`none` 清除它），用 `~~`（Ares 文档）或 `%02i`（库存默认值）替换为两位数的嘲讽编号。 |
| `ListIndex=` | 下拉位置；领带保持`[Countries]`秩序。负值会隐藏该行。默认 100。 |
| `RandomSelectionWeight=` | 人类“随机”国家权重。默认 1。 |
| `AIRandomSelectionWeight=` | AI“随机”国家权重。可选：在读取设置它之前，AI 行使用 `RandomSelectionWeight`。 `ParentCountry` 不会复制它。 |
| `File.ObserverFlag=`, `File.ObserverBackground=`, `File.ObserverFlagAltPalette=` | Retained observer-strip art. Its only consumers are `StripClass_Draw_DrawObserverBackground @ 0x6AA0CA` and `StripClass_Draw_DrawObserverFlag @ 0x6AA164`; VERA's observer strip (`app::presentation::observer_strip`) does not read it yet. |

`ParentCountry=` 在主规则块 (`0x1001C770`) 读取子级的 `File.*` 和 `MenuText.Status` 键后运行一次性副本 (`0x1001BDC0`)，因此父级的旗帜、状态、嘲讽和观察者艺术会覆盖它们。只有复制后读取的公共密钥（`RandomSelectionWeight`、`AIRandomSelectionWeight`、`ListIndex`）覆盖它； `ListIndex` 成为父级 + 1，除非子级设置它。相同的副本适用于加载屏幕字段。

常用和未知的默认值是 `HouseTypeExt::Initialize` (`0x1001C0F0`) 处 3.0 DLL 的初始化表，从扩展构造函数调用并以存储的国家/地区 ID 为键； VERA 将其保存在共享`country_loading` 表中。 `0x1001C413` 处的未知分支是 `rani.pcx`、`GUI:Unknown`、`taunts\tauam%02i.wav`、`ls%sobs.shp` 和 `mplsobs.pal`。国家/地区下拉钩子是`hWnd_PopulateWithCountryNames @ 0x4E3A6A`（`.inj`条目后面的Ares函数）：它过滤`Multiplay=yes` +非空`UIName`，删除负`ListIndex`，按`ListIndex`然后`ArrayIndex2`排序，并首先插入`GUI:Random`。

随机国家选择使用具有正权重的 `Multiplay=yes` 国家的 Ares 池。一个有界场景根据累积权重选择一个国家； AI行使用`AIRandomSelectionWeight`。正如 Ares 文档所述，隐藏行在权重保持为正值时仍然符合条件。

## 消费者 <a id="consumers"></a>

- `RuleSet::country_flag`、`country_status_key`、`country_taunt_pattern`、`country_list_index`、`country_random_weight`、`country_ai_random_weight` 项目保留的 CountryExt 值。
- `ui::skirmish_shell::country_choices` 排序/隐藏； `CountryMenuCatalog` 在每个可见国家旁边都有国旗和状态。
- `SkirmishShellChromeAtlas` 预加载库存标志以及启动规则中的每个自定义`File.Flag`；小冲突/合作行使用目录名称。
- `app::loading::pump::loading_row_insignia` 从其自己的 HouseType 索引解析每个加载进度行，`render::loading_screen_chrome` 将该名称解码到尝试的图集中。指数超过 9 的国家/地区的行现在会在股票链没有条目的地方绘制自己的标志；观察者行保留`obsi.pcx`。
- `app::input::taunt`和`SfxPlayer::play_taunt`将嘲讽号码替换为国家模式；缺少的自定义模式仅针对索引 0..9 回退到库存字节映射。

## 残差 <a id="residuals"></a>

- **观察者艺术**（`File.ObserverFlag`、`File.ObserverBackground`、`File.ObserverFlagAltPalette`）被解析、默认和继承，但没有渲染器使用它。安装的DLL将`StripClass::Draw`内的两个绘图站点挂钩：`0x6AA0CA`（6字节）替代国家的观察者背景SHP，或将PCX位块传输到行原点大小为121x96的侧边栏中；当 `File.ObserverFlagAltPalette` 设置时，`0x6AA164`（6 字节）用调色板索引 9 替换观察者标志 SHP，否则为 0，或者在行原点 + (70, 70) 处位块传输 PCX 45x21。 VERA 的观察带绘制了每个国家的库存图片 (`render::sidebar_chrome` `ObserverArt`)；一个国家/地区自己的 SHP 或 PCX 及其调色板选择，需要在该地图集旁边加载每个国家/地区的图片。只有在 LAN 或有观察者的在线游戏中设置这些键的 Ares mod 才能看到差异。
- PCX 丢失或无法解析的`File.Flag` 离开该行时在 VERA 中没有徽章。当加载失败时，Ares 会清除名称 (`0x1001C7CA..0x1001C7E5`)，因此 gamemd 会看到空表面并回答 `0x4E3567` `rani.pcx` 分支。只有 `none` 密钥到达此处的该分支。
- LAN 大厅自己的对等行保留`side_icon: None`，因此这些行函数中剩余的三个`Game_GetFlagSurface` 调用站点（`0x5DB239`、`0x5EA41C`、`0x5EA697`）没有可覆盖的VERA 对应项。
- 加载行测量调用仍然保留索引0的图标大小（`insignia_measure_size`）；本地路由通过同一个钩子调用，因此清除 America 的 `File.Flag` 的 mod 会改为测量 `rani.pcx`。标签最多移动 1-2 像素。
- `ParentCountry` 复制在 `[Countries]` 注册命令中。在其父级之前列出的子级继承父级的构造函数/默认值，而不是稍后在同一传递中读取的值； Ares 同样按数组顺序读取国家/地区。
- 加权选秀使用累积权重的一次有界抽签。安装的`DiscreteDistributionClass`主体并未在此链中单独执行；记录的权重/总和概率和Ares池门是生产路径所实现的。
- 否定的`RandomSelectionWeight`/`AIRandomSelectionWeight` 被视为不合格。 Ares 在其发行版中将有符号字段转换为无符号字段，这是一个创作错误，而不是可用的排除（使用 0）。
- 国家呈现状态是进程/GUI 状态，不是模拟 CRC 的一部分。它由实时规则所有者保留，并在新的开始时从同一国家/地区阅读器重建。
