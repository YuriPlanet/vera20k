---
layout: default
title: "Ares键盘命令"
lang: zh-CN
---

# Ares键盘命令 <a id="ares-keyboard-commands"></a>

[English](../ares-commands.md) · **简体中文** · [Deutsch](../de/ares-commands.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


Ares 3.0 在 gamemd 分配 UnitTab 的位置注册其键盘命令（CommandClassCallback_Register、hook `0x533058`、Ares.dll `10002A80`、`Ares.Commands.cpp`），按以下顺序：AIControl（仅适用于 `-AI-CONTROL`）、MapSnapshot、DumpTypes、DumpMemory、DumpAIBasePlan、FPSCounter 和 TogglePower。 VERA 将它们注册在其命令列表 (`app::input::hotkeys::catalog`) 中的同一位置，并在 Ares 演奏时在键盘页面上列出它们。它们的名称、类别和描述来自 CSF（`TXT_TOGGLE_POWER`、`TXT_INTERFACE`、`TXT_TOGGLE_POWER_DESC`、...）。没有一个有默认密钥。

## FPSCounter 和发行说明 <a id="fpscounter-and-the-release-note"></a>

FPSCounter 命令（`src/Commands/FPSCounter.h`、Ares.dll `100022F0`；文本`TXT_FPS_COUNTER`、`TXT_DEVELOPMENT`、`TXT_FPS_COUNTER_DESC`）显示或隐藏帧计数器。它开始隐藏并从一场比赛到下一场比赛保持不变。

TacticalClass_Draw_TheDarkSideOfTheMoon (Ares.dll `1006BE80`, hook `0x006D4B25`, `Misc/Surfaces.cpp`) 在战场左下角、计时器线之后和结果横幅之前从下往上打印线条 (`app::presentation::ares_tactical_text`)：

- 字符串表的`TXT_RELEASE_NOTE`，当它有文本时为红色。 Ares 自己的 `ares.csf` 将其保留为空，因此 mod 将其设置为 `stringtable00.csf` 至 `stringtable99.csf`；
- 当计数器打开时，`FPS: <rate> Avg: <average>` 呈白色：游戏在最后一秒计数的帧以及自计数开始以来的平均值 (gamemd `0x0055E33B`)。

每条线都位于战场左边缘的一个大小相同的黑匣子上。从未设置过 Ares 3.0 可以首先打印的稳定性警告（`Ares::GetStabilityWarning`、`10003650`，不返回任何内容）。

## 切换电源 <a id="togglepower"></a>

```ini
[General]
TogglePowerAllowed=yes   ; rulesmd.ini: lets the command arm power mode
```

当设置`TogglePowerAllowed=`时，命令(`src/Commands/TogglePower.h`)调用gamemd的`SetTogglePowerMode(-1)` (`0x004AC820`)。打开电源模式，显示字节 YR 永远不会装备（`app::input::power_mode`，`ui::sidebar::gadget_flash` 中的字节）：

- 进入需要玩家的建筑物之一并且没有建筑物放置，并清除选择。修理、销售和信标模式将其关闭，然后将它们关闭。右键单击（取消`0x004AAD30`），团队键和下一个/上一个对象将其关闭；放置建筑物、超级武器按钮和扳机输入锁也是如此。
- 在没有选择任何内容的情况下，光标悬停在可能被选择的玩家建筑之一上，不是 1x1 取消部署器，具有 `TogglePower=` 并消耗电力，或者是 `Powered=` 显示 TogglePower，其他地方为 NoTogglePower（DetermineAction `0x00692815`、Ares DisplayClass_ChooseAction_TogglePower `1005C790`、钩子 `0x0069281E`，这也拒绝建筑物扭曲或在 EMP 下）。两个游标都是`[MouseCursors]` 条目。
- 通过现有的在线/离线事件 (`Command::SetBuildingOnLine`)，单击此类建筑物可在打开时将其关闭，在关闭时将其打开（BandBox_LeftUp `0x004ABFB3`、Ares DisplayClass_LeftMouseButtonUp_ExecPowerToggle `10057ED0`、钩 `0x004ABFBE`）。在模式 (`0x004AC31A`) 下不会启动任何频段盒。

新场景从电源模式关闭开始，就像修复和销售 (Display Init_Clear `0x004A88C0`) 一样。在电源模式下进行的保存会在模式关闭时加载 (`sim::snapshot::saved_local_view`)。

## 不适用 <a id="not-applicable"></a>

- AIControl 将玩家的房屋交给计算机。 Ares 仅在使用 `-AI-CONTROL` 启动时才注册它，开关 VERA 的启动器没有 ([ares-skipped-hooks.md](ares-skipped-hooks.md)) 的对应项。
- DumpTypes 和 DumpAIBasePlan 将类型列表和计算机玩家的基本计划写入 Ares 的调试日志； DumpMemory 写入 Windows 小型转储。 VERA 既没有日志也没有转储。

MapSnapshot 在[ares-remaining.md](ares-remaining.md) 中打开。
