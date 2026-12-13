---
layout: default
title: "可选的 Phobos 图像交换"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 可选的 Phobos 图像交换

VERA20K 移植了 Phobos 的 `[General] ArtImageSwap=`。每个构建都包含它，
由运行时 Phobos 开关决定是否生效。设置该键会开启 Phobos，除非
`[General] Phobos=no`，或启动器里的 Phobos 设置为 Off。生效后，科技类型
自己 ART 节里的 `Image=` 会为全部科技类型指定 SHP 或 VXL 图像，而不再只限
于动画和建筑。

```ini
[General]                     ; rulesmd.ini
ArtImageSwap=false            ; boolean，默认 false
```

按键关闭时保持 gamemd 的原版读取：art `Image=` 由动画和建筑使用，步兵、
载具和飞机仍使用 rules `Image=` 或类型 ID 选出的图像。按键开启后，类型
自己的 ART 节提供视觉文件名：

| 类型 | 视觉文件 |
| --- | --- |
| 步兵 | art `Image=` 名字加 `.SHP` |
| 载具，`Voxel=no` | art `Image=` 名字加 `.SHP` |
| 载具，`Voxel=yes` | art `Image=` 名字加 `.VXL` |
| 飞机，`Voxel=yes` | art `Image=` 名字加 `.VXL` |
| 飞机，`Voxel=no` | 不变；`ReplaceImageAircraft` 只替换 voxel 飞机 |
| 建筑 | 原版 art `Image=` 读取；本功能不为建筑增加第二条路径 |

`Image=` 只写文件名，不带 `.SHP` 或 `.VXL` 扩展名。它只替换视觉文件名；
类型自己的 ART 节仍决定标志、调色板、Cameo 和炮塔。若这个名字同时也是一个
ART 节，该节里的其他语句不会被读取。Phobos 把值读进 `char[25]` 缓冲区，
因此 VERA20K 最多保留 24 个字符。

## 原生 hook

Phobos 同时 hook 受影响类型类的 `ReadINI` 和 `Load`：

| 类型 | `ReadINI` | `Load` |
| --- | --- | --- |
| 步兵 | `0x524734` | `0x524B53` |
| 载具 | `0x747B49` | `0x74809E` |
| 飞机 | `0x41CD54` | `0x41CE7E` |

`ReplaceImageInfantry` 总是创建 `name.SHP` 引用。`ReplaceImageUnit` 在
`Voxel=no` 时创建 `name.SHP`，在 `Voxel=yes` 时临时把 `ImageFile` 换成
`name` 并调用 `LoadVoxel`。`ReplaceImageAircraft` 只在 `Voxel=yes` 时做
voxel 替换。Phobos 只从 `RULESMD.INI` 读一次该键
（`Phobos.INI.cpp:275`），存入 `Phobos::Config::ArtImageSwap`；其构造默认值
为 false（`Phobos.INI.cpp:49`）。

## 原版 art 警告

开启前需要删除或改写以下原版占位写法：

```ini
[CAML]
Image=JOSH

[BFRT]
Image=SREF
```

这两个非建筑科技类型原本通过 art `Image=` 借用别的类型的图像。功能开启后，
占位名会变成真正的替换名，类型会加载 `JOSH.SHP` 或 `SREF.SHP`，不再使用
原本的图像。

`[CLNT]` 在原版中没有自己的图像。art 里曾用 `Image=ARND` 占位，但因为缺少
本功能而没有生效；现在 rules 节改为 `Image=CIVC`，视觉名不再来自旧的
`[CLNT]` art 占位。`[UTNK]` 等节也改用 `rulesmd.ini` 选图像
（`[UTNK] Image=HTNK`）。`ArtImageSwap=true` 本身不会让这些节冲突，但旧的
art `Image=` 占位必须在它开始命名文件前删除或改写。

## VERA20K 中的归属

- `rules/native_processing/pass_processor.rs`：每个到达的规则层都通过
  `phobos_read` 读取 `ArtImageSwap`，因此该键本身就会把游戏标记为 Phobos。
  后续层没有该键时保留前值。读取发生在类型注册表之前，与标量 Rules 读取
  的顺序一致。
- `rules/ruleset/general.rs`：`GeneralRules::art_image_swap`，默认 false，
  由保留的标量发布，并进入规则摘要。
- `rules/native_processing/pass_techno.rs`：`ObjectTypeClass::ReadINI` 读完
  类型自己的 ART 节后，在键和 Phobos 开关都开启时调用
  `apply_phobos_art_image_swap`。步兵和载具总是适用；飞机只在
  `Voxel=yes` 时适用；建筑保留原版 art `Image=` 读取。
- `rules/object_image.rs`：`ObjectImageState::image_swap` 保存单独的视觉名。
  `apply_phobos_art_image_swap` 只从自己的 ART 节读 `Image=`，
  `visual_image` 同时供 SHP 请求（`load_plain_shp`）和 voxel 加载
  （`load_voxel`）使用，自己的 `Voxel=`、`Turret=`、`Cameo=` 和调色板读取
  不受影响。后续 rules 读取改变 rules `Image=` 时，`read_input` 会清空交换。
- `rules/voxel_frame_catalog.rs`：`voxel_image_id` 和
  `object_voxel_image_id` 只在
  `rules.phobos() && rules.general.art_image_swap` 时跟随交换名，使绘制和
  模型计划使用与 `load_voxel` 相同的 VXL 名。
- `rules/ruleset/config_hash.rs`：该设置进入配置哈希，多人房间不能混合
  对此问题答案不同的游戏。
- `sim/snapshot/migration.rs`：旧存档通过 `image_swap` 填充保留旧的
  `ObjectImageState`；已经含有该字段的存档正常恢复。
- 测试：`rules_in_core/native_processing_tests.rs` 覆盖步兵 SHP、载具
  SHP、voxel 飞机和非 voxel 飞机；`rules/object_image.rs` 覆盖只改视觉名；
  `render/unit_atlas_tests.rs` 覆盖载具 VXL 名；
  `rules/extension_switch_tests.rs` 覆盖 Phobos 开关和关闭情形。

## 与 Phobos 的差异

Phobos 只从 `RULESMD.INI` 读一次 `ArtImageSwap`。VERA20K 会读取每个到达
的规则层，然后读取模式和地图层，因此只有后续层设置的键也能改变视觉，
而 Phobos 会保留较早的答案。这是 VERA20K 分层规则模型的结果。

## 实现方式与适用范围

VERA20K 把 rules `Image=` 和视觉交换名保存在两个字段里，而不是在
`LoadVoxel` 前后临时改写 `ImageFile`。最终图像、标志和存档身份一致；
读取保留 rules 图像的代码仍看到类型自己的图像。

非 voxel 飞机保留 rules 图像，与 `ReplaceImageAircraft` 一致。这是有意
的，即使步兵或载具可以使用 SHP 交换。

超过 24 个字符的值会被截断，与原生 `char[25]` 读取一致。
