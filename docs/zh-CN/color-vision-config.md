---
layout: default
title: "色觉可及性：最终范围"
lang: zh-CN
---

# 色觉可及性：最终范围 <a id="color-vision-accessibility-final-scope"></a>

[English](../color-vision-config.md) · **简体中文** · [Deutsch](../de/color-vision-config.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


> 最终范围，已实施。这是规范和功能文档（从 `docs/index.md` 链接）。早期的草案记录了替代方案和悬而未决的问题；他们在这里得到解决。请参阅“实施状态”了解已发布的形状，并参阅“残差”了解仍需要验证的内容。

所有这些都是 VERA 专用的演示扩展。 gamemd 没有等效项，因此没有可引用的本机函数/地址，并且 gamemd 派生的数字内核的本机 Oracle 规则不适用。 `sim/`、网络、保存或回放没有任何内容；如果没有不同步，两个客户端可能会有所不同。

## 决定 <a id="decision"></a>

**在最终合成帧上发送**选项中的一个下拉菜单和一个全视口道尔顿化过滤器。**该选择将在下一帧上生效。过滤器在帧中最后运行，在绘制游戏世界、侧边栏、UI、菜单和每个覆盖层之后，因此整个屏幕一起重新着色。 `Off` 是默认值并短路该通道。

没有强度控制，没有 CVD 安全调色板，没有形状冗余，没有共享运行时配置文件，没有 Machado 矩阵。原因如下。

## 控制 <a id="the-control"></a>

`Display` 页面上的一个`Setting::List` 保留为`[VERA] ColorVisionMode=<int>`。

|行| `ini_value` |矩阵|意义|
|---|---|---|---|
| `Off` | 0 | 身份 | 零售图像（默认） |
| `Not sure? (red-green)` | 1 | 绿色盲 | 常见红绿校正，推荐 |
| `Red-green, green type` | 2 | 绿色盲 | 绿色盲 / 绿色弱视 |
| `Red-green, red type` | 3 | 红色盲 | 红色盲 / 红色弱视 |
| `Blue-yellow` | 4 | 蓝色盲 | Tritan 缺陷 |

`Not sure? (red-green)` 和`Red-green, green type` 是**相同的矩阵**。第一个是为那些无法指出自己缺陷的玩家提供的标签快捷方式，而不是第五个过滤器；它自己的行表明它使用哪种校正。未知或超出范围的 INI 值会回退到`Off`，因此手动编辑的配置文件永远不会启用构建不知道的过滤器。

状态行帮助必须适合每种发布语言（`shell_text::every_status_help_fits_the_status_line_in_every_language`）的一行，因此发布的文本仅包含玩家在打开开关之前需要的内容：它立即应用（与`HouseColorStrength`的“下一场战斗使用它”不同），色调发生变化而不是恢复原始图像，并且`Off`返回零售。 “不确定？（红-绿）”表示`Generic` 的作用；蓝黄色模型的低可靠性和稀有性（< 0.01% 的男性）被记录在这里，并被排除在一行状态文本之外。设置屏幕本身是通过过滤器绘制的，因此它兼作实时预览。

## 覆盖范围：为什么没有力度控制 <a id="coverage-why-no-strength-control"></a>

之所以考虑严重程度，是因为大约四分之三的红绿色缺陷患者是色*弱*，而不是色*盲*：他们的视锥反应曲线太接近，而不是缺失。全强度二色性矩阵针对二色性进行校准并对其进行过度校正。

**产品决策：已发货的 Team Color Strength（`[VERA]` `HouseColorStrength=`，VERA PR #3453）已经为战斗中的人群提供服务。** 提高八种颜色的饱和度和价值准确地解决了异常三色视者所面临的“差异被压缩”问题，而无需改变任何色调。添加严重性滑块将在已经起作用的温和修正之上进行第二次更严厉的修正；它还需要色盲游戏测试来校准，这是正常视力维护者无法做到的。因此过滤器每种类型都保持二进制。

这两个功能是互补的，而不是冗余的，这就是使这对功能完整的原因：

|需要|服务由 |
|---|---|
| 在战斗中区分八支队伍（颜色弱） | 乐队增强（#3453，已发货） |
| 阅读屏幕上的*所有*颜色编码信息（色盲） | 最终帧过滤器（本规范） |

频段增强仅涉及 16 色 `[Colors]` 斜坡及其消费者（精灵图集、体素斜坡纹理、雷达点、目标线、侧边栏行）。该过滤器触及每个像素，包括生命条、选择括号、矿石、超级武器指示器、激光、菜单口音和选项屏幕本身。只需要球队身份的弱色球员根本不需要启用过滤器。

残留，已记录但未采取行动：频段增强无法帮助颜色较弱的玩家读取*非团队* UI 颜色。如果这在游戏测试中很重要，那么解决方案是对同一过滤器进行更温和的预设，而不是第二种机制。

## 矩阵数据（编译就绪） <a id="matrix-data-compile-ready"></a>

模拟向普通观看者展示了 CVD 观看者已经看到的内容；这对观看者没有帮助。道尔顿化将丢失的错误路由到有缺陷的眼睛仍然可以分离的通道中：

```
M_correct = M_sim + M_shift * (I - M_sim)
```

来自 open-northland PR #45 的参考输入（RGB 空间简化 ColorJack / Brettel 形式，仅二色性），无需归属即可重复使用：

```
SIM.protanopia    = [0.567, 0.433, 0; 0.558, 0.442, 0; 0, 0.242, 0.758]
SIM.deuteranopia  = [0.625, 0.375, 0; 0.700, 0.300, 0; 0, 0.300, 0.700]
SIM.tritanopia    = [0.950, 0.050, 0; 0, 0.433, 0.567; 0, 0.475, 0.525]
SHIFT_RED_GREEN   = [0, 0, 0; 0.7, 1, 0; 0.7, 0, 1]
SHIFT_BLUE_YELLOW = [1, 0, 0.7; 0, 1, 0.7; 0, 0, 0]
```

计算公式给出了要编译的常量（用一个小脚本验证；每行总和为 1，因此保留了白点）：

```
CORRECT.deuteranopia = [ 0.625000,  0.375000,  0.000000;
                         0.262500,  0.737500,  0.000000;
                         0.262500, -0.262500,  1.000000]
CORRECT.protanopia   = [ 0.567000,  0.433000,  0.000000;
                         0.303100,  0.696900,  0.000000;
                         0.303100, -0.303100,  1.000000]
CORRECT.tritanopia   = [ 1.000000, -0.332500,  0.332500;
                         0.000000,  0.667500,  0.332500;
                         0.000000,  0.475000,  0.525000]
```

`Off` 是单位矩阵。将变换后的 RGB 钳位为 0..1；保持阿尔法不变。

**这些矩阵对伽马编码的 sRGB 值进行操作，而不是线性光。** PR #45 通过 SVG `feColorMatrix` 和 `color-interpolation-filters="sRGB"` 应用它们，VERA 的最终帧是 sRGB 目标。读取编码的通道字节（通过本机上的 unorm 同级视图，见下文），将矩阵应用于这些字节，然后将它们写回。无 sRGB<->线性往返。这也是为什么这里*不*使用Machado (2009)：它的矩阵是为线性光RGB定义的，它的实际值是连续`severity`参数和CIEDE2000测量，两者都不在范围内。采用它会增加转换要求，但没有任何好处。

早期的“两个不一致的矩阵模型”问题是通过范围解决的，而不是通过选择获胜者来解决：#3453 中的 dE00 测量属于 CVD 安全调色板链，该链尚未构建。如果该链再次复活，则必须单独校准，并且不得重复使用这些过滤矩阵作为其选择模型。

## 实施图 <a id="implementation-map"></a>

### 设置、枚举、UI <a id="setting-enum-ui"></a>

|关注|位置/模板|
|---|---|
| 枚举形状（`ALL`、`label()`、`choices()`、`ini_value()`、`from_ini_value()`） | `src/ui/main_menu_dialogs/options.rs:318-377` (`HealthBarMode`) |
| 下拉 ID | `options.rs:454-464` (`LauncherComboId`) |
| 页面布局 | `options.rs:1484-1498` (`Category::Display`) |
| 事件 + 值字段 + `select_*()` | `options.rs:683-725`, `:745-835`, `:1350-1404` |
| 标签/帮助常量 | `options.rs:59-141` |
| 标题 + 状态帮助 + 弹出点击 + 所选行 + 面部访问器 | `src/ui/main_menu_dialogs/options/shell.rs:1072-1080`, `:935-948`, `:981-986`, `:784-790`, `:697-700` |
| 组合面部文本 + 开放列表行 | `src/app/frontend/skirmish_shell_render/launcher_options.rs:247-257`, `:315-332` |
| 配置文件字段/默认/读/写 | `src/app/persistence/options_profile.rs:173-177`, `:336`, `:582-586`, `:717-796` |
| **固定大小数组** | `options_profile.rs:363-371`：`vera: [...; 31]`，最后附加密钥 |
| 事件链 | `src/app/persistence/options/launcher.rs:24-66`, `:101-148`, `:157-234`; `src/app/shell_main_menu.rs:86-242` |
| 每帧访问器 | `src/app/state.rs:62-66`（`health_bar_mode()` 是模板） |
| 国际化 | `src/i18n/vera20k.*.ini`（10 个文件）； 7 个新按键（标签、帮助、5 行）； `VERA:` 前缀；如果一种语言缺少一种语言，`src/i18n/mod.rs:1426-1432` 就会失败 |

检查代码时发现两个不明显的约束：

- 将新密钥附加到`vera` 数组的**末尾**。测试 `options_profile.rs:1583-1588` 断言前十个 `[VERA]` 行是连续运行的；插入中间会破坏它。
- 将新的`Setting::List` 添加到`options.rs:2172-2238` (`every_control_is_on_exactly_one_page`) 中的`every` 数组，否则测试将失败。没有黄金配置文件；两个 `formatted_sections()` 测试从数组中得出它们的期望。

将枚举放在 `src/ui/` 与 `HealthBarMode` 一起（它拥有其 i18n 标签），并将矩阵常量放在 `src/render/` 中的 pass 旁边。 `rules/` 是核心，这是纯粹的演示问题；不要在那里放桌子。为该模式保留一个所有者：配置文件字段，通过一个访问器读取每一帧。

### 最终帧传递 <a id="final-frame-pass"></a>

|关注|位置/模板|
|---|---|
| 新文件 | `src/render/color_vision.rs`, `src/render/color_vision.wgsl` |
| 模块声明 | `src/render/mod.rs:22-111` |
| 通行证所有者/建筑 | `src/render/gpu.rs`：`GpuContext`拥有`ColorVisionFilter`；没有 `RendererState` 字段，没有调整大小连线 — 当帧范围或格式更改时，通道会重新创建其快照 |
| 插入点 | `src/app/frame.rs` `timer.end_frame` 之后，`queue.submit` / `output.present` 之前，加上所有其他直接存在的路径（见下文） |
| 全屏通行证模板 | `src/render/chrono_screen.rs`（shader_source + 编码视图）、`src/render/depth_shift.rs`（最小）、`src/render/scaled_copy.rs:404-475`（管道 + 双着色器测试） |
| 同纹理读/写 | `src/render/screen_presentation.rs:12-60` |
| sRGB 助手 | `src/render/webgl.rs`：`srgb_wgsl()`（从`palette_light.wgsl`共享`srgb_encode` / `srgb_decode`） |

通行证要求：

- 一个全屏三角形 (`draw(0..3)`)、`texture_2d<f32>` + `textureLoad`，一个包含 3x3 矩阵的制服。没有存储缓冲区，没有计算，没有重新解释视图 - WebGL2 后备没有这些 (`src/render/webgl.rs:1-14`)。
- 首先`copy_texture_to_texture(output.texture -> scratch)`，然后渲染到带有草稿边界的`output.texture`； wgpu 禁止一次性读取和写入相同的纹理。两个表面路径都暴露`COPY_SRC`，包括浏览器的屏幕外`WebPresent`纹理(`web_present.rs:30-33`)。
- **两个构建都使用一个着色器。** 表面纹理没有 unorm 同级视图（`gpu.rs:424` 设置 `view_formats: vec![]`），因此两条路径都绑定普通 sRGB 视图：加载时硬件解码，着色器调用 `srgb_encode`，应用矩阵、钳位，然后使用 `srgb_decode` 进行存储。存储的字节在本机和 WebGL2 上匹配，不需要 `encoded_format` 或 `fallback_*` 对。
- 当模式为`Off`时跳过整个pass：不复制，不绘制，不统一写入。这使得零售图像字节相同并且默认成本为零。
- 按照 `scaled_copy.rs:457-475`，通过 naga 验证单个组装的着色器。

**为什么这个插入点覆盖了UI。** 游戏UI被绘制到`render_game`内的`composition_view`（`src/app/presentation/render/mod.rs`的第4-6阶段），但菜单、得分屏幕、性能覆盖、状态文本、屏幕震动和软件光标直接绘制到`frame.rs:1008-1464`中的`output.texture`上。 `scaled_copy.wgsl` 只是一个在中帧使用的缩放/侧边栏重采样器，并且在 100% 缩放时完全跳过（`src/app/renderer_state.rs:62-95` 使用普通的 `copy_texture_to_texture`）。只有 `frame.rs` 最后的通道才能看到每个像素。

**每个当前路径都使用相同的过滤器。** 地图加载进度屏幕在帧循环之外同步重新绘制：`pump/render.rs`（`present_blank`，`present_native_loading`），`pump.rs`（`present_saved_game_loading`）和`frontend/startup_splash.rs`（`render_and_present`）各自获取一个帧，提交并调用`output.present`自己。因此，仅连接到 `frame.rs` 的过滤器显示整个负载的未校正颜色。 `GpuContext` 拥有过滤器并每帧发布一次矩阵 (`AppState::color_vision_matrix`)；所有五个当前路径在`submit`之前调用`gpu.encode_color_vision(...)`。 Startup 在第一次启动之前发布持久模式，因为尚不存在 `AppState`，并且 `Off` 仍会跳过所有 GPU 工作。如果新的直接 `output.present` 路径忘记了调用，则测试 `every_direct_present_path_encodes_the_shared_filter` 将失败。

**屏幕截图和捕获保持未过滤。** 所有回读 (`frame.rs:1471-1576`) 都比过滤器的绘制更早地在同一命令缓冲区中进行编码，因此它们观察到未校正的帧。无需更改屏幕截图代码。

**浏览器构建不需要第二条路径。** 在 wasm 中，`GpuFrame.texture` 已经交换为离屏 sRGB `WebPresent` 纹理 (`src/render/gpu.rs:594-599`)； `WebPresent::present` 通过 unorm 视图读取其编码字节，然后将它们复制到 unorm 画布。过滤器将 sRGB 编码的字节写入同一纹理中，因此呈现效果保持不变。

## 测试和验收 <a id="tests-and-acceptance"></a>

通过生产代码进行集中测试，使用边界而不是扫描：

1. `Off` 不发布矩阵（跳过该过程）；没有丢失信息`correction(I, shift)`保持身份，并且三种模式中的每一种都扩展为上面编译的`CORRECT`常量，行总和等于1。纯VERA-only函数不需要本机oracle或golden。
2. `[VERA] ColorVisionMode=` 通过`apply_ini` / `transform_settings` 往返，未知值（`7`、`-1`、非数字）钳位到`Off`，同时保留无主密钥。
3. 组装好的WGSL（共享sRGB helpers + pass body）通过naga解析并验证；一个来源涵盖了原生和 WebGL2。
4. 源代码防护断言每个生产 `output.present(` 路径都会调用 `encode_color_vision`，因此新的同步重绘无法默默地删除过滤器（上面的加载屏幕回归）。

#3453 测量的客观接受目标（Machado 2009 + CIEDE2000，`dE00 < 10` 读取为相同颜色）：将最差的配对 — 绿盲下的 DarkSky/Magenta 2.7，红盲下的 DarkGreen/Orange 1.4，红盲下的 DarkGreen/DarkSky 7.7 — 在匹配模型下提高到 10 以上。正常视力的审核者无法判断色调变化保持舒适的程度，因此**最终签核需要由色觉缺陷的玩家进行一次游戏测试**； dE00 是一个代理，而不是替代品。在将其视为免费之前，还要确认额外的全屏通行证不是 20,000 单位的可测量帧成本回归。

## 实施情况 <a id="implementation-status"></a>

所有这些都是 VERA-only 演示代码：

- 新功能：`src/render/color_vision.rs`（编译时矩阵，通过，四项测试）和`src/render/color_vision.wgsl`（一个全屏三角形，从`palette_light.wgsl`提供共享的sRGB助手）。
- 该过滤器位于 `GpuContext` (`src/render/gpu.rs`) 上，它是每个帧输出路径共享的所有者。 `app/frame.rs`在`render_frame`的顶部发布模式，并在`submit`之前对其进行编码；四个同步加载/启动呈现路径编码相同的已发布矩阵。
- 设置：`ColorVisionMode` 枚举 + 显示页面上的 `Setting::List`、`[VERA] ColorVisionMode=`、启动器事件链、`app/state.rs` 中的每帧访问器以及所有 10 种语言文件中的 7 个新 `VERA:ColorVision*` 键。 `docs/index.md` 将此文件链接为功能文档。
- 地图加载重绘绕过帧循环，因此所有五个现有路径现在共享 `GpuContext::encode_color_vision`，由源防护固定。

建议验证：`cargo check`；上面列出的四项重点测试； `cargo test -p vera20k --lib` 用于其他地方的回归；用于目视检查的 `--profile fast` 本机构建。游戏屏幕截图和捕获回读在过滤器之前进行编码并且保持不变，因此请比较屏幕本身。

尚未验证：wasm/WebGL2 构建、游戏内图像比较、20,000 单位帧成本基准以及色觉缺陷玩家的游戏测试。

## 残差 <a id="residuals"></a>

- 矩阵、dE00 数字和患病率估计来自两个 PR 描述和已发布的人口数据，而不是针对此存储库中 VERA 的零售调色板重新运行。这些是应用于色盲观众的二色性矩阵；它们故意不针对异常三色性进行调整，而发货的频带增强则服务于此。
- 矩阵无法发明不存在的信息。当一对颜色完全塌陷时，它可以将这对颜色分开，但结果可能看起来都不像原来的颜色。严重的情况仍然需要非颜色提示（小地图点形状、构建单元标记）； #3453 的后续为其命名，并且明确**超出此范围**，而不是作为一个想法删除。
- CVD 安全调色板（#3453 的其他后续版本）超出了范围，原因与严重性控制相同：交付的频段增强满足了战斗中团队身份的需求。如果复活，他们需要自己的可重复的 dE00 选择证据。
