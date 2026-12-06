---
layout: default
title: "色觉可及性：最终范围"
lang: zh-CN
---

# 色觉可及性：最终范围

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

> 最终范围，已实施。这既是规范，也是功能文档（由 `docs/en/index.md` 链接）。早期的草案记录了替代方案和悬而未决的问题；它们在这里得到解决。已发布的形态见“实施情况”，仍需验证的内容见“残留”。

所有这些都是 VERA 专用的表现层扩展。gamemd 没有对应物，因此没有可引用的原生函数或地址，针对 gamemd 派生数值内核的原生 Oracle 规则也不适用。它不触及 `sim/`、网络、存档或回放；两个客户端即使表现不同，也不会不同步。

## 决定

在**选项里提供一个下拉菜单，并在最终合成帧上应用一个覆盖整个视口的道尔顿化过滤器。** 选择在下一帧生效。过滤器在帧中最后运行，此时游戏世界、侧边栏、UI、菜单和所有覆盖层都已绘制完毕，因此整个屏幕会一起重新着色。`Off` 是默认值，并会直接跳过该通道。

不做强度控制，不做 CVD 安全调色板，不做形状冗余，不做共享的运行时配置文件，也不使用 Machado 矩阵。原因见下文。

## 控件

`Display` 页面上的一个 `Setting::List`，持久化为 `[VERA] ColorVisionMode=<int>`。

| 行 | `ini_value` | 矩阵 | 含义 |
|---|---|---|---|
| `Off` | 0 | 单位矩阵 | 原版图像（默认） |
| `Not sure? (red-green)` | 1 | 绿色盲 | 常见的红绿校正，推荐 |
| `Red-green, green type` | 2 | 绿色盲 | 绿色盲 / 绿色弱 |
| `Red-green, red type` | 3 | 红色盲 | 红色盲 / 红色弱 |
| `Blue-yellow` | 4 | 蓝色盲 | tritan（蓝色盲）缺陷 |

`Not sure? (red-green)` 和 `Red-green, green type` 使用**同一个矩阵**。前者是为说不出自己缺陷类型的玩家准备的标签捷径，而不是第五种过滤器；它自己那一行会说明用的是哪种校正。未知或超出范围的 INI 值会回退到 `Off`，因此手工编辑的配置文件永远不会启用构建不认识的过滤器。

状态行帮助必须在每种发布语言中都放得下一行（`shell_text::every_status_help_fits_the_status_line_in_every_language`），因此发布的文本只包含玩家在拨动开关前需要知道的内容：它立即生效（不同于 `HouseColorStrength` 的“下一场战斗才使用”），色相会改变，而不是恢复原图，并且 `Off` 会回到原版。“Not sure? (red-green)”说明了 `Generic` 做什么；蓝黄色模型的低可靠性和稀有性（男性中低于 0.01%）记录在这里，不放进一行状态文本。设置界面本身也是通过该过滤器绘制的，因此它同时充当实时预览。

## 覆盖范围：为什么不做强度控制

之所以考虑严重程度，是因为大约四分之三的红绿色缺陷者是色*弱*而非色*盲*：他们的视锥反应曲线彼此太接近，而不是缺失。全强度的二色觉矩阵是针对二色觉者校准的，会对他们过度校正。

**产品决策：已发布的队伍颜色强度（`[VERA]` `HouseColorStrength=`，VERA PR #3453）已经在战斗中服务这部分人群。** 提高八种阵营颜色的饱和度和明度，正好解决异常三色觉者面临的“差异被压缩”问题，而不改动任何色相。再加一个严重程度滑块，就是在已经有效的温和校正之上叠一层更重的校正；它还需要色觉缺陷玩家测试来校准，而正常视力的维护者做不到这一点。因此过滤器对每种类型都保持二值。

这两个功能互补而非重复，正因如此这一对才完整：

| 需求 | 由什么满足 |
|---|---|
| 在战斗中区分八支队伍（色弱） | 色带增强（#3453，已发布） |
| 读懂屏幕上*所有*颜色编码信息（色盲） | 最终帧过滤器（本规范） |

色带增强只涉及 16 级 `[Colors]` 色带及其消费者（精灵图集、体素色带纹理、雷达点、目标线、侧边栏行）。过滤器触及每个像素，包括血条、选择框、矿石、超级武器指示器、激光、菜单强调色和选项界面本身。只需要队伍身份的色弱玩家完全不必启用过滤器。

残留，已记录但未处理：色带增强无法帮助色弱玩家读取*非队伍*的 UI 颜色。如果这在游戏测试中确实重要，解决办法是同一过滤器的一个更温和预设，而不是第二种机制。

## 矩阵数据（可直接编译）

模拟让正常视力者看到 CVD 观看者已经看到的样子；这对该观看者没有帮助。道尔顿化把丢失的误差引导到缺陷眼睛仍能区分的通道里：

```
M_correct = M_sim + M_shift * (I - M_sim)
```

参考输入来自 open-northland PR #45（RGB 空间简化的 ColorJack / Brettel 形式，仅二色觉），可无偿复用、无需署名：

```
SIM.protanopia    = [0.567, 0.433, 0; 0.558, 0.442, 0; 0, 0.242, 0.758]
SIM.deuteranopia  = [0.625, 0.375, 0; 0.700, 0.300, 0; 0, 0.300, 0.700]
SIM.tritanopia    = [0.950, 0.050, 0; 0, 0.433, 0.567; 0, 0.475, 0.525]
SHIFT_RED_GREEN   = [0, 0, 0; 0.7, 1, 0; 0.7, 0, 1]
SHIFT_BLUE_YELLOW = [1, 0, 0.7; 0, 1, 0.7; 0, 0, 0]
```

计算公式得到要编译的常量（已用小脚本验证；每行之和为 1，因此白点得以保留）：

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

`Off` 是单位矩阵。把变换后的 RGB 钳到 0..1；alpha 保持不变。

**这些矩阵作用于 gamma 编码的 sRGB 值，而不是线性光。** PR #45 通过 SVG 的 `feColorMatrix` 和 `color-interpolation-filters="sRGB"` 应用它们，而 VERA 的最终帧是 sRGB 目标。读取编码后的通道字节（原生上通过 unorm 同级视图，见下文），对这些字节应用矩阵，再写回。不做 sRGB 与线性之间的往返。这也是这里*不*使用 Machado (2009) 的原因：它的矩阵是为线性光 RGB 定义的，其真正价值在于连续的 `severity` 参数和 CIEDE2000 测量，两者都不在范围内。采用它只会增加转换要求，却没有好处。

早先“两个不一致的矩阵模型”的顾虑是通过范围划定解决的，而不是选出赢家：#3453 中的 dE00 测量属于 CVD 安全调色板链，而该链并未构建。如果该链日后复活，必须单独校准，并且**不得**把这些过滤矩阵复用为它的选择模型。

## 实施图

### 设置、枚举、UI

| 关注点 | 位置 / 模板 |
|---|---|
| 枚举形状（`ALL`、`label()`、`choices()`、`ini_value()`、`from_ini_value()`） | `src/ui/main_menu_dialogs/options.rs:318-377`（`HealthBarMode`） |
| 下拉 ID | `options.rs:454-464`（`LauncherComboId`） |
| 页面布局 | `options.rs:1484-1498`（`Category::Display`） |
| 事件 + 值字段 + `select_*()` | `options.rs:683-725`、`:745-835`、`:1350-1404` |
| 标签/帮助常量 | `options.rs:59-141` |
| 标题 + 状态帮助 + 弹出点击 + 所选行 + 面部访问器 | `src/ui/main_menu_dialogs/options/shell.rs:1072-1080`、`:935-948`、`:981-986`、`:784-790`、`:697-700` |
| 组合面部文本 + 展开列表行 | `src/app/frontend/skirmish_shell_render/launcher_options.rs:247-257`、`:315-332` |
| 配置文件字段/默认/读/写 | `src/app/persistence/options_profile.rs:173-177`、`:336`、`:582-586`、`:717-796` |
| **固定大小数组** | `options_profile.rs:363-371`：`vera: [...; 31]`，新键追加在最后 |
| 事件链 | `src/app/persistence/options/launcher.rs:24-66`、`:101-148`、`:157-234`；`src/app/shell_main_menu.rs:86-242` |
| 每帧访问器 | `src/app/state.rs:62-66`（`health_bar_mode()` 是模板） |
| 国际化 | `src/i18n/vera20k.*.ini`（10 个文件）；7 个新键（标签、帮助、5 行）；`VERA:` 前缀；`src/i18n/mod.rs:1426-1432` 在某种语言缺少其中一个键时报错 |

检查代码时发现两个不明显的约束：

- 把新键追加到 `vera` 数组的**末尾**。测试 `options_profile.rs:1583-1588` 断言前十个 `[VERA]` 行是连续的一段；插在中间会破坏它。
- 把新的 `Setting::List` 加入 `options.rs:2172-2238`（`every_control_is_on_exactly_one_page`）的 `every` 数组，否则该测试会失败。没有黄金配置文件；两个 `formatted_sections()` 测试从数组中推导期望。

把枚举放在 `src/ui/` 中与 `HealthBarMode` 一起（它拥有自己的 i18n 标签），矩阵常量放在 `src/render/` 中该通道旁边。`rules/` 属于核心，而这是纯表现层问题；不要在那里放跳转表。为该模式保留一个所有者：配置文件字段，每帧通过一个访问器读取。

### 最终帧通道

| 关注点 | 位置 / 模板 |
|---|---|
| 新文件 | `src/render/color_vision.rs`、`src/render/color_vision.wgsl` |
| 模块声明 | `src/render/mod.rs:22-111` |
| 通道所有者/构建 | `src/render/gpu.rs`：`GpuContext` 拥有 `ColorVisionFilter`；没有 `RendererState` 字段，也没有调整大小的连线——帧范围或格式变化时，通道会重建自己的快照 |
| 插入点 | `src/app/frame.rs` 中 `timer.end_frame` 之后、`queue.submit` / `output.present` 之前，以及所有其他直接呈现路径（见下文） |
| 全屏通道模板 | `src/render/chrono_screen.rs`（shader_source + 编码视图）、`src/render/depth_shift.rs`（最小示例）、`src/render/scaled_copy.rs:404-475`（管线 + 双着色器测试） |
| 同纹理读/写 | `src/render/screen_presentation.rs:12-60` |
| sRGB 助手 | `src/render/webgl.rs`：`srgb_wgsl()`（共享 `palette_light.wgsl` 中的 `srgb_encode` / `srgb_decode`） |

该通道的要求：

- 一个全屏三角形（`draw(0..3)`）、`texture_2d<f32>` + `textureLoad`，以及一个存放 3x3 矩阵的 uniform。没有存储缓冲区，没有计算，没有重新解释视图——WebGL2 后备路径没有这些（`src/render/webgl.rs:1-14`）。
- 先 `copy_texture_to_texture(output.texture -> scratch)`，再把 scratch 绑定到 `output.texture` 上渲染；wgpu 禁止在一次通道中同时读写同一纹理。两条表面路径都暴露 `COPY_SRC`，包括浏览器的离屏 `WebPresent` 纹理（`web_present.rs:30-33`）。
- **两个构建共用一个着色器。** 表面纹理没有 unorm 同级视图（`gpu.rs:424` 设置 `view_formats: vec![]`），因此两条路径都绑定普通的 sRGB 视图：加载时由硬件解码，着色器调用 `srgb_encode`，应用矩阵、钳位，然后用 `srgb_decode` 存储。存储的字节在原生和 WebGL2 上一致，不需要 `encoded_format` 或 `fallback_*` 配对。
- 模式为 `Off` 时跳过整个通道：不复制、不绘制、不写 uniform。这样原版图像字节完全相同，默认成本为零。
- 按 `scaled_copy.rs:457-475` 的做法，用 naga 验证单个组装后的着色器。

**为什么这个插入点能覆盖 UI。** 游戏 UI 绘制到 `render_game` 内的 `composition_view`（`src/app/presentation/render/mod.rs` 的第 4–6 阶段），但菜单、得分画面、性能覆盖层、状态文本、屏幕震动和软件光标直接绘制到 `frame.rs:1008-1464` 的 `output.texture` 上。`scaled_copy.wgsl` 只是帧中途使用的缩放/侧边栏重采样器，在 100% 缩放下完全跳过（`src/app/renderer_state.rs:62-95` 使用普通的 `copy_texture_to_texture`）。只有 `frame.rs` 最末端的通道才能看到每个像素。

**每个当前路径都使用同一个过滤器。** 地图加载进度画面在帧循环之外同步重绘：`pump/render.rs`（`present_blank`、`present_native_loading`）、`pump.rs`（`present_saved_game_loading`）和 `frontend/startup_splash.rs`（`render_and_present`）各自获取一帧、提交并自行调用 `output.present`。因此只挂在 `frame.rs` 上的过滤器会让整个加载过程显示未校正的颜色。`GpuContext` 拥有该过滤器，并每帧发布一次矩阵（`AppState::color_vision_matrix`）；所有五个呈现路径都在 `submit` 之前调用 `gpu.encode_color_vision(...)`。启动画面在第一次闪屏之前发布持久化的模式，因为此时还没有 `AppState`；`Off` 仍会跳过所有 GPU 工作。如果新的直接 `output.present` 路径忘了调用，测试 `every_direct_present_path_encodes_the_shared_filter` 就会失败。

**屏幕截图和捕获保持未过滤。** 所有回读（`frame.rs:1471-1576`）都在同一命令缓冲区中先于过滤器的绘制编码，因此它们观察到的是未校正的帧。无需改动截图代码。

**浏览器构建不需要第二条路径。** 在 wasm 中，`GpuFrame.texture` 已经换成离屏 sRGB 的 `WebPresent` 纹理（`src/render/gpu.rs:594-599`）；`WebPresent::present` 通过 unorm 视图读取其编码字节，然后再复制到 unorm 画布。过滤器把 sRGB 编码的字节写入同一纹理，因此呈现效果保持不变。

## 测试与验收

通过生产代码做集中测试，使用边界而不是扫描：

1. `Off` 不发布矩阵（跳过该通道）；没有丢失信息时 `correction(I, shift)` 保持单位矩阵，三种模式各自展开为上面编译的 `CORRECT` 常量，行和等于 1。纯 VERA 专用的函数不需要原生 oracle 或黄金样本。
2. `[VERA] ColorVisionMode=` 通过 `apply_ini` / `transform_settings` 往返，未知值（`7`、`-1`、非数字）钳到 `Off`，同时保留无关键。
3. 组装后的 WGSL（共享 sRGB 助手 + 通道主体）通过 naga 解析并验证；一份源码同时覆盖原生和 WebGL2。
4. 源代码防护断言每个生产 `output.present(` 路径都会调用 `encode_color_vision`，因此新的同步重绘无法悄悄丢掉过滤器（即上面的加载画面回归）。

客观验收目标来自 #3453 的测量（Machado 2009 + CIEDE2000，`dE00 < 10` 视为同色）：把最差的配对——绿色盲下的 DarkSky/Magenta 2.7、红色盲下的 DarkGreen/Orange 1.4、蓝色盲下的 DarkGreen/DarkSky 7.7——在对应模型下提高到 10 以上。正常视力的审核者无法判断色调变化在多大程度上仍然舒适，因此**最终签核需要由一名色觉缺陷玩家做一次游戏测试**；dE00 只是代理，不是替代品。在把它当作免费之前，还要确认额外的全屏通道在 20,000 单位下不是可测量的帧成本回归。

## 实施情况

全部是 VERA 专用的表现层代码：

- 新增：`src/render/color_vision.rs`（编译期矩阵、该通道、四项测试）和 `src/render/color_vision.wgsl`（一个全屏三角形，接收 `palette_light.wgsl` 提供的共享 sRGB 助手）。
- 过滤器位于 `GpuContext`（`src/render/gpu.rs`）上，它是每个帧输出路径共享的唯一所有者。`app/frame.rs` 在 `render_frame` 开头发布模式，并在 `submit` 之前编码；四个同步的加载/启动呈现路径编码同一个已发布矩阵。
- 设置：`ColorVisionMode` 枚举 + Display 页面上的 `Setting::List`、`[VERA] ColorVisionMode=`、启动器事件链、`app/state.rs` 中的每帧访问器，以及全部 10 个语言文件中的 7 个新 `VERA:ColorVision*` 键。`docs/en/index.md` 把本文件作为功能文档链接。
- 地图加载重绘绕过帧循环，因此所有五个呈现路径现在共享 `GpuContext::encode_color_vision`，并由源代码防护固定。

建议验证：`cargo check`；上面列出的四项集中测试；`cargo test -p vera20k --lib` 检查其他地方的回归；用 `--profile fast` 做一次原生构建以目视检查。游戏截图和捕获回读在过滤器之前编码，保持未校正，所以请比较屏幕本身。

尚未验证：wasm/WebGL2 构建、游戏内图像比较、20,000 单位的帧成本基准，以及色觉缺陷玩家的游戏测试。

## 残留

- 矩阵、dE00 数字和患病率估计来自两份 PR 描述和已发布的人口数据，而不是针对本仓库中 VERA 的原版调色板重新运行。这些是应用于色盲受众的二色觉矩阵；它们有意不为异常三色觉调整，那部分由已发布的色带增强服务。
- 矩阵无法发明不存在的信息。当一对颜色完全塌缩时，它可以把这对颜色拉开，但结果可能看起来都不像原来的颜色。严重的情况仍然需要非颜色提示（小地图点形状、建造格标记）；#3453 的后续为其命名，并且明确**超出本范围**，而不是作为一个想法删掉。
- CVD 安全调色板（#3453 的另一项后续）同样超出范围，原因与严重程度控制相同：已发布的色带增强已经满足战斗中队伍身份的需求。如果复活，它需要自己的可复现 dE00 选择证据。
