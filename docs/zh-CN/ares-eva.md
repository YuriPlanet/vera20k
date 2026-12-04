---
layout: default
title: "可选的 Ares EVA 语音"
lang: zh-CN
---

# 可选的 Ares EVA 语音

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

随游戏提供 `ares.mix` 时，每个构建都会读取额外的 EVA 语音标签（[Ares](ares.md)）。其他游戏保留原版的三列语音与原来的阵营绑定行为。

在固定的 `EVAMD.INI` 里，与它原有的事件一起注册额外标签：

```ini
[EVATypes]
0=ExampleVoice

[DialogList]
0=EVA_Example

[EVA_Example]
Allied=EXAMPLEA
Russian=EXAMPLER
Yuri=EXAMPLEY
ExampleVoice=EXAMPLEV
```

该事件选中的样本是不带 `.WAV` 的物理文件名，最多八个原生字节。缺少相应的额外列即静默，不会回落到尤里。标签按首次注册的顺序保留，比较时不区分 ASCII 大小写。`Allied`、`Russian` 与 `Yuri` 仍是内置标签。

在规则里为某个既有阵营选一个标签：

```ini
[ExampleSide]
EVA.Tag=ExampleVoice
```

每一趟已执行的规则读取都用同一个固定 EVAMD 目录解析该键。缺失、空值与未知名称都保留先前的选择。未注册的 `none` 或 `<none>` 会清除它；若恰好有同名注册标签，则以该标签为准。EVAMD 不是地图/模式规则层。存档中的阵营状态保留解析后的索引。

全新开局或成功读档时，绑定取自 `Scenario.Side`。队列保存的是事件标识，样本在出队时才选定，因此之后再做的显式绑定也会影响已经在队列里的事件。重置队列会保留该绑定。

读取器限制、原生控制覆盖范围与排除项见[原生组件证据](../../tools/spatial_oracle/ares_eva.md)。本功能不加载 Ares DLL，也不建立完整的 mod 兼容性。
