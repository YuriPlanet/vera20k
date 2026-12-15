---
layout: default
title: "VXL 阴影与体素光照"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# VXL 阴影与体素光照

这组 Phobos 功能存在于每个构建中，并随 Phobos 开关启用。它为体素载具增加炮塔阴影、由多个 VXL 截面拼出一整块车身阴影、按飞行高度缩放空军阴影，并允许游戏替换所有体素使用的光照方向。

```ini
[AudioVisual]
DrawTurretShadow=false            ; 布尔，默认 false
AirShadowBaseScale=0.5            ; 双精度，默认 0.5
HeightShadowScaling=false         ; 布尔，默认 false
HeightShadowScaling.MinScale=0.0  ; 双精度，默认 0.0
UseFixedVoxelLighting=false       ; 布尔，默认 false
VoxelLightSource=                 ; 浮点 x,y,z，默认原版光源

[TECHNOTYPE]                      ; ART 段（art.ini / artmd.ini）
TurretShadow=                     ; 布尔，默认继承 DrawTurretShadow
ShadowIndices=                    ; 整数列表，体素截面索引
ShadowIndex.Frame=0               ; 整数，默认 0
ShadowIndices.Frame=              ; 整数列表，默认 -1（绘制这一帧的机身帧）
ShadowSizeCharacteristicHeight=   ; 可空整数，默认该类型自身的高度
```

`TurretShadow` 会把炮塔与炮管各自的模板阴影画在车身阴影旁，朝向来自身的不透明层：炮塔用自身朝向，炮管也用炮塔朝向；炮管模板固定在水平俯仰，因为 VERA 的模板矩阵没有炮管旋转，而 Phobos 会在原生展平前绕炮管轴俯仰。ART 键覆盖全局开关，Phobos 关闭时两者都不生效。

`ShadowIndices` 用列出的截面取代单个 `ShadowIndex=`；每一项对应的 `ShadowIndices.Frame=` 选取它的 HVA 帧（默认 `-1` 表示取绘制这一帧的机身帧，载具的模板键不带机身帧，因此为第 0 帧）。`ShadowIndex.Frame` 调整单截面路径的帧，原版固定为 0。各截面的模板会按裁剪框的并集合成一张精灵图，这正是原版模板缓冲所在的空间。

`AirShadowBaseScale` 取代原版空军阴影调用方乘进观察矩阵的 `0.5`。开启 `HeightShadowScaling=yes` 时改用
`Max(AirShadowBaseScale ^ (高度 / 特征高度), MinScale)`，特征高度取 `ShadowSizeCharacteristicHeight=`，否则取该类型的 `JumpjetHeight=`/`FlightLevel=`。Phobos 在基准值不小于 0.98 时关闭这条按高度缩放的路径。

`VoxelLightSource` 是所有体素着色所用的世界方向，按 Phobos 的做法归一化后经体素相机矩阵（`Matrix3D::VoxelDefaultMatrix`）送入相机空间。Phobos 文档中标注为原版的那个值 `0.201,-0.907,-0.362` 能把原版相机空间光源 `(-0.5,-0.7071,+0.5)` 复现到 1e-3 以内，因此不写任何键的游戏与原版逐位一致。`UseFixedVoxelLighting` 去掉原版 `VXL_CalcNormals` 在构造 Blinn-Phong 半角向量前加到光源上的 `{0, 0, 1}`：原版用观察者 +Z 把光源向上偏了一点，固定算法直接使用光源本身。

## 原版位置

`VXL_CalcNormals` 在 `0x00753D86` 压入 `{0, 0, 1}` 作为半角向量的次级向量，光源本身来自 `0x00887470`。模板阴影经 `0x00753F90`（矩阵）与 `0x00756860`（栅格）绘制，空军调用方在 `0x00707319..0x0070732C` 把投影四边形乘以 `0.5`。Phobos 用自有系数替换这次乘法、在 `0x00753D86` 的压栈处替换光照向量，并通过 `Ext/TechnoType/Hooks.MatrixOp.cpp` 增加炮塔模板绘制。

## VERA20K 的归属

- `rules/phobos_globals.rs`：六个 `[AudioVisual]` 值、生效的空军缩放与高度公式。它们不进入规则摘要，因为只影响画面。
- `rules/art_data.rs`：五个 TechnoType ART 值。
- `rules/ruleset/lookup.rs`：`phobos_turret_shadow`，图集层表与两条绘制路径共读的唯一答案。
- `render/vxl_normals.rs`：`VxlLight`、相机空间光源与次级向量，串联到 `blinn_phong_pages`/`diffuse_pages`。
- `render/vxl_shadow.rs`：`ShadowSection`、`render_sections` 与并集合成。
- `render/unit_atlas.rs`：每个模型的截面表、烘焙进阴影的缩放、模型的光照。
- `app/presentation/instances/units.rs`：炮塔模板键、绘制期的高度缩放、炮塔的屏幕偏移。

## 残差

- `TurretShadow` 把炮塔与炮管模板追加在车身阴影旁。Phobos 在原版 `UseTurretShadow` 字节置位时改为取代车身阴影；VERA 没有该字节，因此只走追加这条路。
- `ShadowIndices.Frame=-1`（默认）取绘制这一帧的机身帧，但地面载具的阴影缓存键不携带机身帧（原版为 0），因此这类单位的模板始终取自 HVA 第 0 帧；飞机的阴影键带机身帧，模板会随动画帧变化。
- `ShadowIndices` 最多保留八项，即每个模型记录的内联容量；更长的列表只画前八个截面。多截面模板先合成为一张精灵，机身遮罩（`mask_body`）按第一个截面的中心裁切整张合成图；Phobos 只对 `ShadowIndex=` 的那一个截面套遮罩。
- 高度公式使用 `libm::pow`，Phobos 使用 Padé 近似；在零售高度区间内两者相差约 1e-3。
- 高度缩放发生在图集烘焙时的投影四边形上；高度逐帧变化（如喷气载具）时由绘制期缩放已烘焙的精灵。结果是模板的最近邻缩放，而不是按缩放后尺寸重新栅格；被遮罩的喷气载具阴影仍按未缩放的模板中心采样机身遮罩，Phobos 会随缩放后的矩阵取样。
- `ShadowSizeCharacteristicHeight=` 取代该分支自身的特征高度：`Fly` 飞机用 `FlightLevel=`，`Jumpjet` 单位用 `JumpjetHeight=`，其它地面单位的阴影用全局 `[JumpjetControls] CruiseHeight=` 且只在高于 208 时按 `height - 208` 缩放；`Rocket` 的阴影不缩放（Phobos 只旋转它）。
- 炮塔模板只为地面载具绘制：抬升/喷气路径、建筑与飞机仍只有车身阴影。模板先按图层烘焙进图集，因此开启后该机型的图集会多出一份炮塔/炮管模板；炮管模板只按水平俯仰烘焙一次（VERA 的模板矩阵没有炮管旋转，Phobos 会俯仰），两个模板也不套车身遮罩，而 Phobos 会把遮罩中心传给炮塔绘制。
- 声明式模型（`model_units` 的 `ModelShadowDraw`）的阴影仍走原版半观察者与 `ModelDraw`，`AirShadowBaseScale=`/`HeightShadowScaling=` 尚未覆盖这条路径。
- `VoxelLightSource`/`UseFixedVoxelLighting` 已接入单位与建筑的体素图集；弹丸与体素动画仍用原版光源。
- 仅当 `TurretShadow`/`VoxelLightSource` 等键写进游戏实际加载的 ART 文件时才能单独选中 Phobos：开关通过与 `IsAnimDelayedBurst` 并列的 ART 扫描记录它们。