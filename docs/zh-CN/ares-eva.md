---
layout: default
title: "可选Ares EVA 语音"
lang: zh-CN
---

# 可选Ares EVA 语音 <a id="optional-ares-eva-voices"></a>

[English](../ares-eva.md) · **简体中文** · [Deutsch](../de/ares-eva.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


搭载 `ares.mix` 的游戏会在每个版本中读取额外的 EVA 语音标签 ([Ares](ares.md))。其他游戏保留了原来的三个语音栏和原来的侧绑定行为。

在固定的 `EVAMD.INI` 中注册额外的标签及其普通事件：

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

该事件的选定样本是不带 `.WAV` 的物理文件名，仅限于八个本机字节。缺失的额外列是沉默的；它不会落回到尤里那里。标签保留其第一个注册顺序并在不使用 ASCII 大小写的情况下进行比较。 `Allied`、`Russian` 和`Yuri` 仍然是内置标签。

在规则中，为现有方选择一个标签：

```ini
[ExampleSide]
EVA.Tag=ExampleVoice
```

每个到达的规则传递都会针对相同的固定 EVAMD 目录解析此密钥。缺失值、空值和未知值保留先前的选择。未注册的`none`或`<none>`将清除它；相反，具有该拼写的注册标签获胜。 EVAMD 不是地图/模式规则图层。已保存的侧面状态保留已解析的索引。

新鲜/成功的保存负载采用来自`Scenario.Side`。队列保存事件标识并在出队时选择样本，因此稍后的显式绑定也会影响已排队的事件。重置队列会保留该绑定。

读者限制、本机控制覆盖范围和排除记录在 [native component evidence](../tools/spatial_oracle/ares_eva.md) 中。此功能不会加载 Ares DLL 或建立完整的 mod 兼容性。
