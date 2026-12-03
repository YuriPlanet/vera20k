---
layout: default
title: "Ares 国家表现"
lang: zh-CN
---

# Ares 国家表现

当对局以 Ares 方式读取规则时（[Ares](ares.md)），每个构建都会使用这些键——随包提供 `ares.mix` 的模组就会让对局这样读取。本页涵盖主界面、加载画面与挑衅语音流所消费的 Ares 3.0 国家键。十个原版国家 ID（`Americans` … `YuriCountry`）无论排在 `[Countries]` 的哪个位置，都保留原版表现；其他 ID 采用所装 DLL 的未知国家默认值。

## 键

| 键 | 效果 |
| --- | --- |
| `File.Flag=` | 供每个 `Game_GetFlagSurface`（`0x1001DCE0`，补丁点 `0x4E3562`，5 字节）消费者使用的徽章贴面：遭遇战/LAN/WOL 的玩家行与对手行、合作结算页、外交行与加载进度行。原版 ID 保留 `usai.pcx` … `yrii.pcx`，其他 ID 用 `rani.pcx`。名字会转小写并截到 31 字节；空值保留当前文件，`none`/`<none>` 清除它，从而走钩子在 `0x4E3567` 的空贴面分支，该行于是显示 `rani.pcx`。国家索引落在 HouseType 数组之外时（观战者行或 Random 行），保留 `0x4E3579` 的原版选择链。 |
| `MenuText.Status=` | 国家下拉框里的状态帮助 CSF 键。原版 ID 保留 `STT:PlayerSide*`；其他 ID 保留 `GUI:Unknown`。 |
| `File.Taunt=` | 挑衅语音路径（31 字节；`none` 清除），其中 `~~`（Ares 文档写法）或 `%02i`（原版默认）会替换为两位数的挑衅编号。 |
| `ListIndex=` | 下拉位置；取值相同时按 `[Countries]` 顺序。负值隐藏该行。默认 100。 |
| `RandomSelectionWeight=` | 人类“随机”国家的权重。默认 1。 |
| `AIRandomSelectionWeight=` | AI“随机”国家的权重。可选：在读到它之前，AI 行使用 `RandomSelectionWeight`。`ParentCountry` 不会复制它。 |
| `File.ObserverFlag=`、`File.ObserverBackground=`、`File.ObserverFlagAltPalette=` | 保留的观战条美术。它唯一的消费者是 `StripClass_Draw_DrawObserverBackground @ 0x6AA0CA` 与 `StripClass_Draw_DrawObserverFlag @ 0x6AA164`；VERA 的观战条（`app::presentation::observer_strip`）尚未读取它。 |

`ParentCountry=` 会在主规则块（`0x1001C770`）读完子级的 `File.*` 与 `MenuText.Status` 之后执行一次性复制（`0x1001BDC0`），因此父级的旗帜、状态、挑衅与观战美术会覆盖它们。只有复制之后读取的公共键（`RandomSelectionWeight`、`AIRandomSelectionWeight`、`ListIndex`）能覆盖它；`ListIndex` 会变成父级 + 1，除非子级自己设置。加载画面的字段也执行同一套复制。

原版与未知国家的默认值来自 3.0 DLL 在 `HouseTypeExt::Initialize`（`0x1001C0F0`）的初始化表，由扩展构造函数调用、以存储的国家 ID 为键；VERA 把它放在共享的 `country_loading` 表里。其未知分支（`0x1001C413`）是 `rani.pcx`、`GUI:Unknown`、`taunts\tauam%02i.wav`、`ls%sobs.shp` 与 `mplsobs.pal`。国家下拉框的钩子是 `hWnd_PopulateWithCountryNames @ 0x4E3A6A`（`.inj` 条目背后的 Ares 函数）：它过滤出 `Multiplay=yes` 且 `UIName` 非空的国家，去掉负的 `ListIndex`，先按 `ListIndex` 再按 `ArrayIndex2` 排序，并把 `GUI:Random` 插在最前。

随机国家选择使用 Ares 的池：`Multiplay=yes` 且权重为正的国家。按累积权重做一次有界 Scenario 抽取来选定国家；AI 行使用 `AIRandomSelectionWeight`。权重仍为正的隐藏行依然可选，与 Ares 文档的描述一致。

## 消费者

- `RuleSet::country_flag`、`country_status_key`、`country_taunt_pattern`、`country_list_index`、`country_random_weight`、`country_ai_random_weight` 把保留的 CountryExt 值投影出来。
- `ui::skirmish_shell::country_choices` 负责排序与隐藏；`CountryMenuCatalog` 在每个可见国家旁带上旗帜与状态。
- `SkirmishShellChromeAtlas` 会从启动规则预载原版旗帜以及每个自定义 `File.Flag`；遭遇战/合作行使用目录里的名字。
- `app::loading::pump::loading_row_insignia` 按各自的 HouseType 索引解析每个加载进度行，`render::loading_screen_chrome` 把该名字解码进本次尝试的图集。索引超过 9 的国家行现在会画自己的旗帜，而原版链在该处没有条目；观战者行保留 `obsi.pcx`。
- `app::input::taunt` 与 `SfxPlayer::play_taunt` 把挑衅编号代入国家模式；自定义模式缺失时，只有索引 0..9 才回退到原版字节映射。

## 残留

- **观战美术**（`File.ObserverFlag`、`File.ObserverBackground`、`File.ObserverFlagAltPalette`）会被解析、取默认值并继承，但没有渲染器消费它。所装 DLL 在 `StripClass::Draw` 内挂两个绘制点：`0x6AA0CA`（6 字节）替换该国的观战背景 SHP，或把 PCX 贴在侧边栏行原点、尺寸 121x96；`0x6AA164`（6 字节）替换观战旗帜 SHP，设置了 `File.ObserverFlagAltPalette` 时用调色板索引 9，否则用 0，或把 PCX 以 45x21 贴在行原点 + (70, 70)。VERA 的观战条对所有国家都画原版图片（`render::sidebar_chrome` 的 `ObserverArt`）；要用某国自己的 SHP 或 PCX 及其调色板选择，需要在那个图集旁按国家加载图片。只有在 LAN 或联机对局中带观战者、且设置了这些键的 Ares 模组才会看出差别。
- `File.Flag` 的 PCX 缺失或无法解析时，VERA 里该行没有徽章。Ares 在加载失败时会清除名字（`0x1001C7CA..0x1001C7E5`），于是 gamemd 看到空贴面，走 `0x4E3567` 的 `rani.pcx` 分支。这里只有 `none` 键能走到该分支。
- LAN 大厅自己的对等行保持 `side_icon: None`，因此这些行函数里剩下的三个 `Game_GetFlagSurface` 调用点（`0x5DB239`、`0x5EA41C`、`0x5EA697`）没有可供覆盖的 VERA 对应物。
- 加载行的度量调用仍按索引 0 的图标尺寸预留（`insignia_measure_size`）；原生也经同一钩子走该调用，因此清掉美国 `File.Flag` 的模组会改为度量 `rani.pcx`。标签最多偏移 1–2 像素。
- `ParentCountry` 按 `[Countries]` 的注册顺序复制。排在父级之前的子级，继承的是父级的构造函数/默认值，而不是同一趟稍后读到的值；Ares 同样按数组顺序读取国家。
- 加权抽取按累积权重做一次有界抽取。所装 `DiscreteDistributionClass` 的函数体并未在本条链里单独执行；生产路径实现的是文档所述的权重/总和概率与 Ares 池门控。
- 负的 `RandomSelectionWeight`/`AIRandomSelectionWeight` 视为不可选。Ares 在其分布里把有符号字段转成无符号，这属于编写错误，而不是可用的排除手段（应当用 0）。
- 国家表现状态是进程/GUI 状态，不属于模拟 CRC。它由常驻的 Rules 所有者保留，并在新开局时由同一个国家读取器重建。
