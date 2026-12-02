---
layout: default
title: "可选的 Ares PCX 建造图标"
lang: zh-CN
---

# 可选的 Ares PCX 建造图标

只要对局按 [Ares](ares.md) 运行，每个构建都会绘制 ART 中的 `CameoPCX` 与 `AltCameoPCX`，以及 SuperWeaponType 的规则键 `SidebarPCX`；其他对局忽略这些键。文件名要连扩展名一起写。普通与精英键只从该类型在规则里 `Image` 指定的 ART 节读取；该节自身的 `Image` 重定向不影响这两处读取。给出名字后统一转小写，并限制在 31 字节以内。`none` 与 `<none>` 是要按字面尝试的文件名，不是“清空”标记。

现有的资产管理器与 PCX 解码器提供索引像素及其内嵌调色板。带 `--features phobos` 时，3 平面 24 位 PCX 也能加载，颜色按存储值直接使用：Phobos 的 `RGB_PCX_Loader`（`0x6B9D9C`）保留 gamemd 解码器由此打包出的 16 位表面。没有 Phobos 时，gamemd 的调色板转换会把这类文件弄花，VERA 则保留 SHP 后备。加载成功的精英 PCX 优先于普通 PCX，普通 PCX 优先于精英 SHP；PCX 加载失败则回落到现有的 SHP 路径。加载成功的透明 PCX 会保持选中。以 RGB565 打包的洋红为透明，黑色为不透明。目标画布为 60x48，源像素范围原样保留、不做拉伸。

钩子：`StripClass_Draw_DrawPCX`（`0x6A9A43`，Ares.dll `1005E300`）把加载好的 PCX 贴到建造图标格上（`render::sidebar_cameo_atlas`）；`CameoIsElite`（`1003D800`）对该玩家回答“是”时，`TechnoTypeClass_GetCameo`（`0x712045`，`1005E480`）改选精英图像（`app::presentation::sidebar_render::shows_alt_cameo`）。

图集是派生的表现层状态。对象、精英与超级武器条目各占一个命名空间，以类型标识为键。因此两个共用同一张缺失 PCX 的超级武器可以保住各自不同的 SHP 后备，超级武器也不会在 ID 冲突时继承对象的精英图标。本功能不引入任何新的模拟状态或快照状态。

[含 23 个对照项的原始指令语料](../../tools/sidebar_oracle/pcx_cameos.md)确立了文件名读取的边界、选择、调色板打包与颜色字透明度。渲染回归测试消费这些基准，并把合成的 PCX 文件送进生产解码器与收集器。对照项提供了部分运行时服务，但不执行完整的原生文件解码器、GPU 呈现或 DLL 启动。24 位路径来自阅读解码器、缓存加载与 Phobos 源码，而不是本语料。整模组的视觉一致性尚未确立；既有的“猜测 SHP 后备文件名”仍是一项独立的既有局限。不包含模组素材或资源适配器。
