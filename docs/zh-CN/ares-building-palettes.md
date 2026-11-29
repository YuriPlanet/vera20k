---
layout: default
title: "每种类型的 SHP 建筑调色板"
lang: zh-CN
---

# 每种类型的 SHP 建筑调色板 <a id="per-type-shp-building-palettes"></a>

[English](../ares-building-palettes.md) · **简体中文** · [Deutsch](../de/ares-building-palettes.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


在 [Ares](ares.md) 玩的游戏 (`RuleSet::ares`) 中，每个构建都让每个达到的 TechnoType ART `Palette=` 请求加载自己的 SHP 主体调色板并构建 `Buildup=` 框架。没有 Ares 的游戏保留原始兼容性策略：只有请求第一个成功加载的自定义组的类型才能使用该组。失败的请求不能隐藏有效的请求，也不能继承其在任一游戏中的颜色。

固定的 ART 部分是类型的保留规则`Image=`，而不是 ART 图像重定向。本机读取器保留已到达的规则传递中的最后一个非空请求，包括新 ART 调色板为空的图像更改。省略的规则类型部分不会读取它。 `Palette=` 是没有扩展名或剧院后缀的名称； `Palette=custom`在温和的情况下解析`customtem.pal`。现有的容量为32 位的本机名称读取器和PAL 解码器被重新使用。丢失/无效的资源选择现有的普通调色板后备。 `TerrainPalette=yes` 保持建筑主体和 MAKE 的优先级。

## 所有权和生命周期 <a id="ownership-and-lifecycle"></a>

原始[reached binding mechanism](../tools/rules_oracle/techno_palette_binding.md) 拥有保留：NativeRulesRegistryState 将绑定投影到现有的ObjectType 中。它的`custom_palette_name()`是唯一的请求源； ART 安装和图集刷新不会重新读取或从最终映像推断它。共享的 `RuleSet::load_extra_building_palette` 解析请求的名称，或者在调用者提供 None 时选择第一个成功加载的保留名称。其可选的 requests-name 参数仅在启用了 Ares 的情况下才允许不同的组。跨核心和客户端有一种文件查找/解码器实现。

现有的效果资产目录保留该解析器承认的成功加载的名称。原始 DestroyAnim 重新映射需要源类型的加载组； Ares 为每个 DestroyAnim 分配 GetRemapColour，当该类型没有加载自定义组时，使用普通的房屋转换。两条路径都不会参考源建筑物的 TerrainPalette 标志。当制作者分配其重新映射时，动画会冻结房屋和选定的调色板标识，因此在建筑物被移除后它仍然保持正确。这些身份与动画一起序列化和散列，并且承认的组名称参与现有规则兼容性散列。

初始图集构建和运行时刷新使用相同的请求名称解析器。刷新本地名称缓存可避免重复解码共享调色板；它还缓存该刷新的失败查找。现有的精灵图集拥有所有生成的调色板行。刷新保留常驻行、精灵矩形和索引平面；新场景会创建新的图集和资产目录。对于活动场景，资源是不可变的；不支持在未更改的图集中热重载文件。

调色板存储的增长超出了以前固定的 256 行分配，而不会截断现有的 u32 sprite 行标识。在纹理替换时，所有注册的行都会上传，并且驻留索引页通过现有的批处理渲染器绑定替换纹理。在安装刷新之前会检查实际设备 2D 纹理限制：过大的刷新会报告错误并保留旧图集，而过大的初始加载会显式失败。这仍然是硬件上限，而不是无限调色板的主张。

wgpu27 资源模型通过 [BindGroup](https://docs.rs/wgpu/27.0.1/wgpu/struct.BindGroup.html) 绑定具体纹理视图。因此，替换行纹理会重建驻留页面绑定；仅保留行号无法将旧绑定重定向到新存储。所选高度受实际设备 [`max_texture_dimension_2d`](https://docs.rs/wgpu-types/27.0.1/wgpu_types/struct.Limits.html#structfield.max_texture_dimension_2d) 限制，而不是假定的适配器限制。

## 本土证据和边界 <a id="native-evidence-and-boundaries"></a>

原始指令标识、主动调用者和复制命令记录在[binding reference](../tools/rules_oracle/techno_palette_binding.md) 中。 TechnoType71582B..715852 读取容量为 0x20 的 ART Palette 并调用 717820。非空名称bind6263D0的组，包括失败文件的空值；空读取会跳过组存储。 Palette loader627590 构建剧院特定的文件名。 GetRemapColour705D70 读取实际类型的组，而 DrawSHP705EC7 则赋予 TerrainPalette 优先权。

Ares hook715857 在 715876 处恢复，消除了原来的成功组限制，而无需更换该读取器或吸引消费者。 [Pinned Ares source](https://github.com/Ares-Developers/Ares/blob/4f1d929920aca31924c6cd4d3dfa849daa65252a/src/Misc/Bugfixes.cpp#L76)。 Ares441D25 在 441D37（上游 bug231）恢复，绕过了在 441D2F 的原始 DF0 测试。 441D37..441D41处的指令仍然调用GetRemapColour并分配Anim+D4。 GetRemapColour705D82..705D9A 读取类型的加载组；其空组路径705DA1..705DF3选择普通房屋转换。随后的可选调色板名称 copy441D47..441D61 仍然可以访问。 Bib、活动动画和超级动画以及体素调色板扩展仍然位于该 body/MAKE 和 DestroyAnim 链之外。

这些是主体/调用者和已安装的挂钩控制流发现。没有引入新的本机算术、RNG 绘制、计时器写入或分离调用。 PAL 字节转换保留在现有的经过测试的解码器中。早期原始的多名称缓存/计数/历史残留仍然存在：此实现不会重现缓存退休717840、历史名称基数或没有 Ares 的游戏中多个成功组的原始中止行为。它也没有声明在不同时间绑定到一种类型的两个不同的历史名称保留所有原始缓存对象。所选路径是当前保留的 body/MAKE 和生产者冻结的 DestroyAnim 绑定，包括空读取保留和丢失文件回退。本机 SAV 互操作性仍然超出范围：现有本机自定义组负载可以选择方案 0，而 VERA 自己的快照保留选定的房屋和组。

## 重点回归 <a id="focused-regressions"></a>

执行结果必须单独报告；以下是回归覆盖范围，而不是全场景零售/原生像素平价认证。

- `ares_palette_requests_use_retained_names_and_resolve_each_loaded_group`：生产规则图层和固定 ART、空的最终图像调色板保留、单独的成功文件、丢失文件和功能禁用的准入。
- `building_palette_groups_survive_refresh_and_palette_texture_growth`：使用生产读取器、图集和批处理着色器忽略 GPU 回归。它加载后期的第二个主体/MAKE 对，缺少文件和 TerrainPalette，增长真实的图集行纹理，然后绘制源行超过 255 的真实精灵（第二个自定义调色板打开，TerrainPalette 关闭）。 GPU 读回将其与低行的相同生产精灵进行比较； OFF 还断言第二个主体重用已经驻留的 Unit 后备行。重新绑定后还会绘制保留的旧页面并与新图集进行比较。使用相同的 SHP 和房屋但不同组的幸存动画在快照往返后请求单独的密钥，在没有任何捐赠者建筑物的情况下刷新，并根据各自的调色板行进行绘制。此测试需要 wgpu 适配器和显式 `--ignored` 执行。
- 现有的达到绑定和丢失文件回归仍然是控制。 `a_custom_palette_building_gives_its_destroy_anim_the_palette_scheme` 和 `palette_binding_failed_request_does_not_shadow_or_inherit_loaded_group` 保留库存行为 OFF 并断言无条件 Ares 赋值 ON。 `destroy_anim_retains_each_loaded_palette_and_house_fallback_after_save` 使用真正的致命接收器和源退休、不同的组、丢失的文件、普通建筑、TerrainPalette、资源哈希和序列化。 `retail_statue_bakes_against_the_theater_lib_palette` 检查现有零售资源路径并需要本地零售资产。

MAKE 覆盖范围使用通用合成资源。没有特定 mod 的资产、加载程序特殊情况、客户端配置或路径是此功能的一部分。
