---
layout: default
title: "可选的 Phobos 自定义采矿动画"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 可选的 Phobos 自定义采矿动画

本功能在每个构建中都会运行。当 Phobos 参与对局时——`[General] Phobos=yes`，
或 INI 自身包含这些键——会在 `VehicleTypes` 条目上读取 Phobos `UnitTypeExt` 的
三个 `OreGathering.*` 键。原版对局，或 `[General] Phobos=no`，仍绘制字面
`OREGATH.SHP` 本体，每个朝向 15 帧，与原版完全一致。

在 `rulesmd.ini` 中：

```ini
[HARV]                             ; VehicleType
OreGathering.Anims=                ; Animation list
OreGathering.FramesPerDir=15       ; integer list
OreGathering.Tiberiums=0           ; 整数列表，[Tiberiums] 索引
```

`UnitTypeExt::LoadFromINI` 在 UnitType 主体末尾按该顺序读取这三个列表。`ValueableVector::Read` 在键存在时整体替换列表，键缺失时原样保留，因此后一层规则、模式或地图要么把列表整个换掉，要么完全不动。`Anims=` 把每个逗号分隔的词条拿到已注册的 `AnimType` 数组里解析，数组中没有的词条丢弃；`Tiberiums=` 与 `FramesPerDir=` 把每个词条当 `Parser<int>` 解析，转换失败的就丢弃。

`UnitClass_DrawIt_OreGath @ 0x73D223` 替换 `UnitClass::DrawIt @ 0x0073CEC0` 里采矿覆盖层的绘制点。VERA20k 只在矿车（`Harvester=yes`）处于采矿状态、未受时空扭曲影响且 `Is_Moving()` 和 `Is_Moving_Now()` 均为假时绘制吸矿动画。矿车脚下还必须有它能采集的资源。即使停车后采矿标志仍然有效，矿车在无矿地面或高架桥面上也不会播放吸矿动画。

- `CellClass::GetContainedTiberiumIndex @ 0x00485010` 返回矿车所在格的资源索引。
- 用该索引去 `OreGathering.Tiberiums=` 里查槽位，列表为空表示每种资源都用 0 号槽；
- 槽位决定 `OreGathering.Anims=` 的动画图像与 `OreGathering.FramesPerDir=` 的帧数；对应列表为空时分别默认 `OREGATH.SHP` 与 15；
- 帧号为 `frames * facingRow + (Foot+0x538 + CurrentFrame) % frames`，与 `0x0073D1E2..0x0073D273` 处原版计算的行号与带符号余数相同，只是把字面量 15 换成了 `frames`。

这些列表按下标一一对应，Phobos 并不校验它们的长度关系：`Tiberiums=` 比 `Anims=` 长时会越界读到动画列表之外，`FramesPerDir=` 比所取槽位短时也会越界读到自身之外。VERA 对列表没有的槽位保留原版图像与原版 15 帧；帧数不为正时同样回退，而原生 `%` 在此会出错。

精灵图集按规则里注册的 AnimType 标识预加载，而不是按当前地图上的收割机。既有的动画图像所有者解析每个类型已加载的 Shape，包括 `Image=`、地形文件名与保留下来的加载请求。该钩子取的是原始 SHP 帧，因此即使图像超过 120 帧或带阴影，每个物理帧都仍然可用。

采集绘制使用 `anim.pal` 与单位的采集点，不叠加 AnimType 的 `XDrawOffset` / `YDrawOffset`；普通 AnimClass 绘制保留自己的位置与调色板上下文。Phobos 可以通过 AnimTypeExt 的调色板选中 `CustomPalette=`；那套独立的自定义动画调色板机制此处尚未实现，因此作者指定的自定义调色板仍算残留。

## 兼容说明

并行列表缺槽或帧数不为正时，按上述回退保留原版；作者写了 `CustomPalette=` 时仍用 `anim.pal`。只有自定义数据才会走到这些情况。

本功能不加载 Phobos DLL，也不构成完整的模组兼容。
