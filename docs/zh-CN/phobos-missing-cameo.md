---
layout: default
title: "可选的 Phobos 缺失建造图标"
lang: zh-CN
---

# 可选的 Phobos 缺失建造图标

VERA20K 已移植 Phobos 的 `[AudioVisual] MissingCameo=`。所有构建都包含它，由运行时 Phobos 开关决定是否生效；设置该键本身会启用 Phobos，除非 `[General] Phobos=no` 或启动器把 Phobos 设为 Off。生效后，它替换侧边栏为缺少建造图标美术的类型显示的占位图。

```ini
[AudioVisual]                 ; rulesmd.ini
MissingCameo=XXICON.SHP       ; 文件名，含 .shp 或 .pcx 扩展名
```

默认就是原版 `XXICON.SHP`：某类型自己的建造图标加载失败时，游戏便加载它。`none` 或 `<none>` 会清空该名称，仍回到原版文件。Phobos 的两个钩子按小写后的名字决定走哪条路：

| 名称 | 路径 |
| --- | --- |
| 不是 `XXICON.SHP`、且含 `.shp` | 该文件加载时，配置的 SHP 替换已加载的 `XXICON.SHP` 句柄（`Replace_XXICON_With_New`：`0x715A4D`、`0x716D13`、`0x6CEE31`、`0x6CE8AA`） |
| 含 `.pcx` | 在原版句柄的绘制调用内，`StripClass_Draw_DrawMissing`（`0x6A99F3`）把 PCX 贴进 60x48 格，并在该 PCX 加载成功时跳过 SHP 绘制 |
| 其他任何内容，或无法加载的文件 | 原版 `XXICON.SHP` |

PCX 分支只在原版 `XXICON.SHP` 句柄已加载时运行；PCX 加载成功时钩子直接返回，不再绘制 SHP。没有可加载的原版句柄时，该类型什么都不画。名字里同时带两种扩展名时，先走 `.shp` 分支，再走 `.pcx` 分支。

该键对科技对象建造图标与 SuperWeaponType 图标都生效；Phobos 对两者的 `ReadINI`/`Load` 都下了钩子。本身有建造图标美术的类型不受影响。

## VERA20K 的归属

- `rules/native_processing/pass_processor.rs`：每趟规则加载都在类型主体之前读取 `MissingCameo`，与 `RulesExt::ExtData::LoadBeforeTypeData`（`0x679A15`）一致，经由 32 字节的 `PhobosFixedString` 缓冲。该读取被标记为 Phobos 读取，因此只设置这个键也会启用扩展。后一趟取值为空则保留前一趟，`none` 会清空它，场景重置也保留该值。
- `rules/ruleset/general.rs`：`GeneralRules::missing_cameo`，由该保留的标量发布，默认值为 `DEFAULT_MISSING_CAMEO`，对外暴露为 `RuleSet::missing_cameo`，并在 `rules/ruleset/loading.rs` 中投影。
- `rules/native_processing/registry_state.rs`：保留值存入 `NativeRulesRegistryState::rules_missing_cameo`。旧写入器产生的存档在迁移时通过填充恢复为原版 `XXICON.SHP`。
- `render/sidebar_cameo_atlas.rs`：`render_cameo` 先试声明的、由图像推导出的与旧有的 SHP 候选，最后才用 `render_placeholder_cameo`；后者先询问 `rules.phobos()`，再调用 `render_missing_cameo`。`render_superweapon_cameo` 对没有 `SidebarImage=` 的图标同样处理。`render_missing_cameo` 实现上面两条分支，`render_pcx_cameo` 由 Ares 的 `CameoPCX` 与本键共用。

## 残留

- SHP 分支在类型的建造图标加载时执行，而 gamemd 会把该句柄（`+0x6F0`）保留到后续各趟加载。因此只有后一层（模式 INI 或地图）才设置的 `MissingCameo=`，可能漏掉建造图标较早加载完成的类型。VERA20K 对每个类型都按最终取值绘制。
- `Cameo=` 就指向 `XXICON` 的类型同样会加载原版句柄，因此 Phobos 的绘制分支也会把配置的 `.pcx` 画在它上面；VERA20K 则绘制该类型的 `XXICON.SHP`。
- `AltCameo=` 保持自己的查找、没有后备，与原生 `+0x1F8` 字段一致，该钩子不碰它。
- 每个没有美术的类型都会在图标图集里得到一份自己的占位图副本。
- PCX 分支沿用 Ares 的 60x48 画布约定，而不从表面重新推导目标区域，因为 VERA 是合成侧边栏图集，而不是直接贴进原生 `SidebarSurface`。
- PCX 分支加载 8 位索引色 PCX。三平面 24 位 PCX 会回退到 `XXICON.SHP`；Phobos 独立的 `RGB_PCX_Loader` 钩子不属于本键的移植范围。
