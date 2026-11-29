---
layout: default
title: "可选的 Ares PCX 侧边栏图标"
lang: zh-CN
---

# 可选的 Ares PCX 侧边栏图标 <a id="optional-ares-pcx-sidebar-icons"></a>

[English](../ares-pcx-cameos.md) · **简体中文** · [Deutsch](../de/ares-pcx-cameos.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


在每个构建中，[Ares](ares.md) 游戏都会绘制 ART `CameoPCX` 和 `AltCameoPCX`，以及 SuperWeaponType 规则键 `SidebarPCX`。其他游戏会忽略这些键。文件名包括其扩展名。普通键和升级键只能从类型的规则 `Image` ART 部分读取；该部分自己的 `Image` 重定向不会重定向这些读取。当前名称采用小写形式，且长度限制为 31 个字节。 `none` 和 `<none>` 是字面尝试的文件名，而不是明确的标记。

现有的资产管理器和 PCX 解码器提供索引像素及其嵌入式调色板。对于 `--features phobos`，3 平面 24 位 PCX 也会加载，其颜色用作存储：Phobos `RGB_PCX_Loader` (`0x6B9D9C`) 保留 16 位表面 gamemd 的解码器包。如果没有 Phobos，gamemd 的调色板转换会导致此类文件出现乱码，而 VERA 则保留 SHP 后备。升级加载的 PCX 优先于普通 PCX；普通 PCX 优先于升级的 SHP。失败的 PCX 负载会回退到现有的 SHP 路径。成功加载的透明 PCX 保持选中状态。 RGB565 包装的洋红色是透明的；黑色是不透明的。目标画布为 60x48，而源像素范围保留而不拉伸。

挂钩：StripClass_Draw_DrawPCX（`0x6A9A43`、Ares.dll `1005E300`）将加载的 PCX 位块传送到客串单元格（`render::sidebar_cameo_atlas`）上，并且当 CameoIsElite（`1003D800`）为玩家（`app::presentation::sidebar_render::shows_alt_cameo`）应答时，TechnoTypeClass_GetCameo（`0x712045`、`1005E480`）选取升级的图像。

图集是导出的呈现状态。对象、升级和超级武器条目具有由类型标识键控的独立命名空间。因此，共享缺失 PCX 的两个超级武器可以保留不同的 SHP 后备，并且超级武器无法在 ID 冲突时继承对象的升级图标。此功能不会引入新的模拟或快照状态。

[23-control original-instruction corpus](../tools/sidebar_oracle/pcx_cameos.md) 建立有界的文件名读取、选择、调色板打包和文字透明度。渲染器回归消耗这些黄金并通过生产解码器和收集器传递合成 PCX 文件。控件提供一些运行时服务；它们不执行完整的本机文件解码器、GPU 呈现或 DLL 启动。 24 位路径来自读取解码器、缓存负载和 Phobos 源，而不是来自该语料库。整个模组的视觉对等尚未建立。现有的猜测 SHP 后备文件名仍然是一个单独的预先存在的限制。不包含模组资产或资源适配器。
