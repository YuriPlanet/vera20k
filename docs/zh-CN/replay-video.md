---
layout: default
title: "回放转视频"
lang: zh-CN
---

# 回放转视频

*本页由机器翻译；术语、代码与路径保持原样，歧义以英文原文为准。*

`--replay-video` 用普通游戏渲染器渲染一份录制好的回放，并把合成帧流式送入
ffmpeg。它是 VERA20k 的工具模式，不是原版开关，也不是玩法功能：不改任何规则、
INI 键或网络消息。渲染器只在 `video` 特性下编译，因此默认构建和发行版都不包含
它：

```sh
cargo build --features video --bin vera20k
vera20k --replay-video \
  --replay replays/replay_tick20000_1795269539.vrep \
  --ra2-dir /path/to/ra2 \
  --out /path/to/match.mp4
```

回放必须是自包含的诊断日志，带 `startup` 块和已完成的终点——与可见的
`--replay` 启动及 `--replay-verify` 要求相同。只有诊断段、没有启动块的日志无法
重建，会被拒绝。录制的地图会在回放文件旁（或上一级目录）查找，且必须与启动块
的 SHA-256 一致；否则使用原版 maps 目录。

## 选项

| 选项 | 默认 | 含义 |
|---|---|---|
| `--replay <file>` | 必填 | 要渲染的回放，`.json` 或 `.vrep`。 |
| `--ra2-dir <dir>` | 必填 | 录制该回放时所用规则与美术资源的原版安装目录。此模式不读取 `RA2_DIR`。 |
| `--out <new.mp4>` | 必填 | 新 MP4 的绝对路径。已存在的文件绝不覆盖。必须位于源码检出之外。 |
| `--width <px> --height <px>` | `1920 x 1080` | 隐藏窗口与视频尺寸。两者都必须是偶数且不超过 8192。 |
| `--every <ticks>` | `3` | 保留帧之间相隔的录制 tick 数。输出帧率为回放自身 tick 率除以该值（45 Hz / 3 = 15 fps）。必须整除回放的 tick 率，否则音轨与画面会漂移。 |
| `--max-ticks <n>` | 整份回放 | 处理到第 `n` 个录制 tick 后停止，用于快速检查。 |
| `--ffmpeg <program>` | `ffmpeg` | 编码器可执行文件。必须能从 stdin 接收原始 BGRA 帧。 |
| `--full-map` | 关 | 每帧都容纳整张可玩地图，而不是跟随录制的镜头。需要低于游戏滚轮下限的缩放，只有此工具构建允许。 |
| `--hide-ui` | 关 | 省略侧栏、命令栏、小地图、消息和其他固定在屏幕上的 HUD。 |
| `--hide-cursor` | 关 | 省略游戏内软件光标。可与 `--hide-ui` 组合。 |

编码器通过 shell 截图所用的同一条 GPU 回读路径接收紧凑的 BGRA8 帧，并以
`yuv420p` 和 `-movflags +faststart` 编码 H.264。每帧在游戏底部命令栏上方带
水印：第一行 `VERA20K v<version> | https://github.com/YuriPlanet/vera20k`，
第二行 `replay: <文件名>`。它由 ffmpeg 的 `drawtext` 滤镜使用引擎已内置的字体
绘制——Noto Sans，文件名非 ASCII 时改用 Noto Sans CJK。字体和文本放在私有临时
目录，编码结束即删除；含引号或冒号的文件名无法逃逸进滤镜图。因此所选 `ffmpeg`
必须包含 `drawtext`（libfreetype）。缺少该滤镜会让本次运行失败，而不是静默生成
没有水印的视频。

`ffmpeg` 只是运行时工具依赖：运行开始时才解析，不在构建时解析。编码器缺失或
失败会让运行以错误结束；残缺的 MP4 会留在原处供检查。

回放 JSON 记录命令和状态哈希，不记录声音。视频的音轨从游戏本身捕获：捕获运行
时，SFX 与 Theme 播放器从物理设备转到 rodio 离线混音器，回放期间实际播放的 PCM
会被记录并混入 MP4。音频服务由回放的虚拟 tick 时钟驱动，因此即使渲染慢于实时，
录下的音轨仍与视频共用同一条时间线。时钟和每个 tick 的 PCM 帧数都由精确的 tick
计数与 tick 率推导，而不是把 `1000 / tick_hz` 截断到整毫秒，所以音轨和画面从头
到尾保持对齐。若启动时两个输出设备都不存在，本次运行保持静音。所选 `ffmpeg`
还必须支持 AAC 编码和原始 `f32le` 输入。

对完整回放，运行会在最后一帧回读之后、关闭编码器之前，通过生产用
`ReplayPlayback` 游标检查录制的状态哈希，然后记录检查点数、最终 tick 和最终
状态哈希。不匹配会让运行结束，而不是静默生成一场不同对局的视频。`--max-ticks`
预览会在录制终点之前停止，因此没有终点检查。

## 检查

`video` 是已登记的能力（[capabilities.md](capabilities.md)），每日能力构建会
编译它。其专项测试需要该特性和 app 测试组：

```sh
python -m tools.capability_tests build video
python -m tools.cargo_run -- test -p vera20k --lib --features video,tests-app app::diagnostics::replay_video::
```
