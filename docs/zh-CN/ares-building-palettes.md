---
layout: default
title: "每种类型的 SHP 建筑调色板"
lang: zh-CN
---

# 每种类型的 SHP 建筑调色板

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

在 [Ares](ares.md) 参与的游戏中（`RuleSet::ares`），每个构建都会让每个已到达的 TechnoType 的 ART `Palette=` 请求加载自己用于 SHP 主体和建筑 `Buildup=` 帧的调色板。没有 Ares 的游戏保留原版兼容策略：只有请求第一个成功加载的自定义组的类型才能使用该组。失败的请求既不能遮蔽有效请求，也不能在任一游戏中继承其颜色。

固定 ART 段来自类型保留的规则 `Image=`，而不是 ART 图像重定向。原生读取器会保留已到达规则各遍中的最后一个非空请求，包括新 ART Palette 为空的 Image 更改。省略的规则类型段不会读取它。`Palette=` 是不带扩展名或地形后缀的名称；温带场景中的 `Palette=custom` 会解析为 `customtem.pal`。复用现有的容量 32 的原生名称读取器和 PAL 解码器。缺失或无效资产会选择现有的普通调色板后备。`TerrainPalette=yes` 对建筑主体和 MAKE 保持优先。

## 所有权与生命周期

原有的[已到达绑定机制](../../tools/rules_oracle/techno_palette_binding.md)负责保留：NativeRulesRegistryState 把绑定投影到现有的 ObjectType 中。其 `custom_palette_name()` 是唯一的请求来源；ART 安装和图集刷新不会重新读取它，也不会从最终 Image 推断它。共享的 `RuleSet::load_extra_building_palette` 解析请求名，或在调用方传入 None 时选择第一个成功加载的保留名。其可选的请求名参数只有在启用 Ares 时才允许不同的组。核心与客户端共用同一份文件查找/解码器实现。

现有的效果资产目录保留该解析器认可的成功加载名称。原版 DestroyAnim 重映射需要源类型已加载的组；Ares 会为每个 DestroyAnim 分配 GetRemapColour，该类型没有已加载的自定义组时使用普通阵营转换。两条路径都不查看源建筑的 TerrainPalette 标志。生产者分配重映射时，动画会冻结阵营和选定的调色板标识，因此建筑被移除后它仍然正确。这些标识随动画序列化并参与哈希，认可组名也参与现有的规则兼容性哈希。

初始图集构建和运行时刷新使用相同的请求名解析器。刷新本地名称缓存可避免重复解码共享调色板，也会缓存该次刷新的失败查找。现有的精灵图集拥有所有生成的调色板行。刷新保留常驻行、精灵矩形和索引平面；新场景会创建新的图集和资产目录。活动场景中的资源不可变；不支持在未更改的图集内热重载文件。

调色板存储会超出原先固定的 256 行分配继续增长，同时不会截断现有的 u32 精灵行标识。替换纹理时会上传所有已注册行，常驻索引页通过现有的 Batch 渲染器绑定替换纹理。安装刷新前会检查实际设备的 2D 纹理上限：过大的刷新会报告错误并保留旧图集，过大的初始加载则会显式失败。这仍是硬件上限，并不表示调色板数量无限。

wgpu27 的资源模型通过 [BindGroup](https://docs.rs/wgpu/27.0.1/wgpu/struct.BindGroup.html) 绑定具体纹理视图。因此替换行纹理会重建常驻页面绑定；只保留行号无法把旧绑定重定向到新存储。所选高度受实际设备的 [`max_texture_dimension_2d`](https://docs.rs/wgpu-types/27.0.1/wgpu_types/struct.Limits.html#structfield.max_texture_dimension_2d) 限制，而不是假定的适配器上限。

## 原生证据与边界

原始指令标识、活动调用者和复现命令记录在[绑定参考](../../tools/rules_oracle/techno_palette_binding.md)中。`TechnoType 71582B..715852` 以容量 `0x20` 读取 ART Palette，并调用 `717820`。非空名称会绑定 `6263D0` 的组，失败文件则绑定空值；空读取会跳过组存储。Palette 加载器 `627590` 构建地形专用文件名。`GetRemapColour 705D70` 读取实际类型的组，而 `DrawSHP 705EC7` 让 TerrainPalette 优先。

Ares 钩子 `715857` 在 `715876` 处恢复，解除了原版的成功组限制，同时不替换该读取器或绘制消费者。[固定 Ares 源码](https://github.com/Ares-Developers/Ares/blob/4f1d929920aca31924c6cd4d3dfa849daa65252a/src/Misc/Bugfixes.cpp#L76)。Ares `441D25` 在 `441D37`（上游 bug 231）恢复，绕过 `441D2F` 处的原版 DF0 测试。`441D37..441D41` 处的指令仍调用 `GetRemapColour` 并分配 `Anim+D4`。`GetRemapColour 705D82..705D9A` 读取类型的已加载组；其空组路径 `705DA1..705DF3` 选择普通阵营转换。随后可选的调色板名复制 `441D47..441D61` 仍然可达。Bib、活动动画和超级武器动画，以及体素调色板扩展，仍在此 body/MAKE 与 DestroyAnim 链之外。

这些是主体/调用者及已安装钩子的控制流发现。没有引入新的原生算术、RNG 抽取、计时器写入或分离调用。PAL 字节转换仍由现有且已测试的解码器负责。早期原版的多名称缓存/计数/历史残留仍然存在：此实现不会重现缓存退役 `717840`、历史名称基数，或没有 Ares 时多个成功组的原版中止行为。它也不声称在不同时间绑定到同一类型的两个不同历史名称会保留所有原版缓存对象。所选路径是当前保留的 body/MAKE 与生产者冻结的 DestroyAnim 绑定，包括空读取保留和缺失文件后备。原生 SAV 互操作性仍不在范围内：现有的原生自定义组加载可以选择方案 0，而 VERA 自己的快照保留选定的阵营和组。

## 重点回归

执行结果必须单独报告；以下只是回归覆盖范围，并不构成全场景原版/原生像素一致性认证。

- `ares_palette_requests_use_retained_names_and_resolve_each_loaded_group`：生产规则层和固定 ART、最终 Image 调色板为空时的保留、各自成功的文件、缺失文件，以及功能关闭时的准入。
- `building_palette_groups_survive_refresh_and_palette_texture_growth`：使用生产读取器、图集和 Batch 着色器的忽略型 GPU 回归。它加载后出现的第二组 body/MAKE、缺失文件和 TerrainPalette，扩充真实图集行纹理，然后绘制一个源行超过 255 的真实精灵（第二个自定义调色板开启，TerrainPalette 关闭）。GPU 读回会把它与低行上的同一生产精灵比较；关闭时还断言第二个主体复用已经驻留的 Unit 后备行。重新绑定后还会绘制保留的旧页面，并与新图集比较。使用相同 SHP 和阵营但不同组的幸存动画，在快照往返后请求各自的键，在没有任何捐赠建筑的情况下刷新，并按各自的调色板行绘制。此测试需要 wgpu 适配器并显式以 `--ignored` 执行。
- 现有的已到达绑定和缺失文件回归仍作为对照。`a_custom_palette_building_gives_its_destroy_anim_the_palette_scheme` 和 `palette_binding_failed_request_does_not_shadow_or_inherit_loaded_group` 保留原版行为（关闭），并断言 Ares 赋值无条件生效（开启）。`destroy_anim_retains_each_loaded_palette_and_house_fallback_after_save` 使用真实的致命接收者和源退役、不同的组、缺失文件、普通建筑、TerrainPalette、资源哈希和序列化。`retail_statue_bakes_against_the_theater_lib_palette` 检查现有原版资源路径，并需要本地原版资产。

MAKE 覆盖使用通用合成资源。此功能不包含任何特定 mod 的资产、加载器特例、客户端配置或路径。
