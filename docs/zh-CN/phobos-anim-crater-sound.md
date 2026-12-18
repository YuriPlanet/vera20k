---
layout: default
title: "Phobos 自定义弹坑矿石销毁与动画独立声音"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos 自定义弹坑矿石销毁与动画独立声音

每个 VERA20K 构建都包含这些 Phobos 功能。设置以下任意键或
`[General] Phobos=yes` 即开启游戏的 Phobos 开关。开关关闭时，`Crater=`
动画仍会清除所在格矿石，且忽略 `DetachedReport=`。

```ini
[General]                          ; rulesmd.ini
AnimCraterDestroyTiberium=true     ; 布尔；默认 yes

[Animation]                        ; artmd.ini，任意 AnimType
Crater.DestroyTiberium=            ; 可空布尔；默认继承 [General] AnimCraterDestroyTiberium
DetachedReport=                    ; VocClass 声音名；默认无
```

`AnimCraterDestroyTiberium` 与 `Crater.DestroyTiberium` 控制
`AnimClass::Middle` 中的弹坑清矿逻辑：Phobos 在 `0x004250E1` 挂钩（6 字节，
替换 `mov ecx,[esp+0x1C]; push 6`），条件为 false 时跳到 `0x004250EC`，跳过
`CellClass::Reduce_Tiberium @ 0x00480A80` 的调用。生效值为 false 时，所在格
矿石保持不变，Middle 其余工作（弹坑污渍放置和大弹坑判定）照常执行。
`Crater.DestroyTiberium` 为可空布尔，仅对该动画覆盖全局值。Phobos 开启时，
全局关闭或任一按动画覆盖值都会进入模拟配置摘要；使用默认值或 Phobos 关闭的
对局不增加摘要字节。

`DetachedReport` 按 Phobos 的 `ValueableIdx<VocClass>` 读取：名称在声音目录中
不区分大小写匹配。已注册名称会设置该提示音；`none` 和 `<none>` 会清除它
（除非目录确实注册了该字面名称）；缺失、空值及未知非空名称保留先前的值
（首次读取时仍为未设置）。Phobos 在 `AnimClass::Start` 的
`0x00424CF1` 挂钩（6 字节，替换 `mov al,[esi+0x198]`）。在静音/`NoEffects`
判断之前、在绑定句柄的 `StartSound`/`Report` 事件之前，若设置了
`DetachedReport`，就会以动画坐标和空声音句柄调用
`VocClass::PlayAt @ 0x007509E0` 播放。因此它是独立的一次性 `VocAt` 事件：
不占用也不更新动画的 `StartSound` 句柄，关闭音效时仍会播放，也不会随绑定
报告一起停止或重启；之后绑定的 `StartSound`/`Report` 仍走原有句柄流程。由于
只影响音频，`DetachedReport` 不计入模拟配置摘要。