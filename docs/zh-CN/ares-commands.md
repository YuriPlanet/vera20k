---
layout: default
title: "Ares 键盘命令"
lang: zh-CN
---

# Ares 键盘命令

Ares 3.0 在 gamemd 为 UnitTab 分配的位置注册自己的键盘命令（`CommandClassCallback_Register`，钩子 `0x533058`，Ares.dll `10002A80`，`Ares.Commands.cpp`），顺序为：AIControl（仅在带 `-AI-CONTROL` 时）、MapSnapshot、DumpTypes、DumpMemory、DumpAIBasePlan、FPSCounter 与 TogglePower。VERA 把同样的命令注册在命令表的同一处（`app::input::hotkeys::catalog`），并在对局运行 Ares 时把它们列在键盘设置页。命令名、分类与说明来自 CSF（`TXT_TOGGLE_POWER`、`TXT_INTERFACE`、`TXT_TOGGLE_POWER_DESC` 等）。它们都没有默认按键。

## FPSCounter 与发行说明

FPSCounter 命令（`src/Commands/FPSCounter.h`，Ares.dll `100022F0`；文本 `TXT_FPS_COUNTER`、`TXT_DEVELOPMENT`、`TXT_FPS_COUNTER_DESC`）用于显示或隐藏帧率计数。它初始为隐藏，并在对局之间保持上次的设置。

`TacticalClass_Draw_TheDarkSideOfTheMoon`（Ares.dll `1006BE80`，钩子 `0x006D4B25`，`Misc/Surfaces.cpp`）在战场左下角自下而上打印若干行，位置在计时行之后、结局横幅之前（`app::presentation::ares_tactical_text`）：

- 字符串表的 `TXT_RELEASE_NOTE`，有文本时以红色显示。Ares 自带的 `ares.csf` 把它留空，模组可把它写进 `stringtable00.csf` 到 `stringtable99.csf`；
- 计数器开启期间，以白色显示 `FPS: <rate> Avg: <average>`：游戏在上一秒内计到的帧数，以及开始计数以来的平均值（gamemd `0x0055E33B`）。

每行都画在战场左边缘一个与自身等大的黑框上。Ares 3.0 原本可以先打印的稳定性警告从不出现（`Ares::GetStabilityWarning`，`10003650`，不返回任何内容）。

## 切换电力

```ini
[General]
TogglePowerAllowed=yes   ; rulesmd.ini：让该命令进入电力模式
```

设置 `TogglePowerAllowed=` 后，该命令（`src/Commands/TogglePower.h`）会调用 gamemd 的 `SetTogglePowerMode(-1)`（`0x004AC820`），从而打开电力模式——一个 YR 从不启用的显示状态字节（`app::input::power_mode`，即 `ui::sidebar::gadget_flash` 里的那个字节）：

- 进入需要玩家有建筑、且没有在放置建筑，并会清空当前选择。维修、出售与信标模式会关掉它，它也会关掉这些模式。右键（取消 `0x004AAD30`）、编队键、上一个/下一个对象都会关掉它；放置建筑、按下超级武器按钮，以及触发器锁定输入同样如此。
- 没有选中任何东西时，光标指向己方一座可被选中的建筑，且该建筑不是 1x1 的不可部署对象、带 `TogglePower=` 并且耗电，或带 `Powered=`，就显示 TogglePower，其余位置显示 NoTogglePower（`DetermineAction` `0x00692815`，Ares `DisplayClass_ChooseAction_TogglePower` `1005C790`，钩子 `0x0069281E`；该钩子还会拒绝正在超时空传送或处于 EMP 下的建筑）。两个光标都是 `[MouseCursors]` 条目。
- 点击这样的建筑：开着就关掉，关着就打开（`BandBox_LeftUp` `0x004ABFB3`，Ares `DisplayClass_LeftMouseButtonUp_ExecPowerToggle` `10057ED0`，钩子 `0x004ABFBE`），走现有的开/关线路事件（`Command::SetBuildingOnLine`）。该模式下不会拉出框选（`0x004AC31A`）。

新场景开始时电力模式是关的，与维修、出售一致（`Display Init_Clear` `0x004A88C0`）。在电力模式下存的档，读入时该模式为关（`sim::snapshot::saved_local_view`）。

## 不适用

- AIControl 把玩家的阵营交给电脑。Ares 只在以 `-AI-CONTROL` 启动时注册它，而 VERA 的启动器没有对应开关（[ares-skipped-hooks.md](ares-skipped-hooks.md)）。
- DumpTypes 与 DumpAIBasePlan 把类型列表与电脑玩家的基地计划写进 Ares 的调试日志；DumpMemory 写 Windows 小型转储。VERA 既没有该日志，也没有转储。

MapSnapshot 见 [ares-remaining.md](ares-remaining.md)。
