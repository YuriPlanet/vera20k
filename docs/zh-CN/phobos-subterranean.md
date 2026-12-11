# 钻地移动高度与速度

这组 Phobos 键控制 `Locomotor=Tunnel` 单位的钻地深度和地下水平速度。对应钩子为
`TunnelLocomotionClass_Process_SubterraneanHeight1..3`（`0x728F89`、`0x728FC6`、
`0x728FF2`）、`TunnelLocomotionClass_ProcessStateDigging_SubterraneanHeight`
（`0x7295E2`）和 `TunnelLocomotionClass_ProcessDigging_SlowdownDistance`
（`0x72958E`）。这些键会为该局开启 Phobos；原版数据不含它们。

```ini
[General]
SubterraneanHeight=-256      ; 轻子（leptons），原版深度
SubterraneanSpeed=7.5        ; 格/帧，即原版 19 个整轻子/帧

[VEHICLE]
SubterraneanHeight=-384      ; 可空；缺省取 [General]
SubterraneanSpeed=5          ; 负数或缺省取 [General]
```

`SubterraneanHeight` 是以轻子为单位的 Z 坐标，应保持负值。Phobos 允许填写大于 -50
的值，但提示可能出现异常；VERA 按作者数据保留并参与运行，不做额外钳制。

`SubterraneanSpeed` 走 Phobos 的 `INIParser::ReadSpeed`，不是普通的 `Speed=`
百分比读取：`ReadDouble`、`min(value, 100) * 256 / 100`、向零截断，最后封顶
255。因此常见的 `7.5` 等于 19 个整轻子/帧（`5` → 12，`10` → 25，`100` → 255）。
每类型值为负或缺省时回退全局值；全局值为负或缺省时保持 19。显式写 `0` 就是真正的
零速度。

只有地下水平移动 `ProcessDigging` 的步长和到达判定使用这个速度。向下钻入的
`ProcessDugIn`/`ProcessDigging` 仍按单位的 `Speed` 与 `[General] TunnelSpeed`
计算，和原版一致。

Phobos 关闭或没有任何相关键时，Tunnel 运动保持原版 -256 深度和 19 轻子步长。
含全局键或每类型覆盖的游戏会以 `phobos-subterranean-travel-v1` 计入配置哈希；
完全没有这些键的游戏保持原来的联网身份。

## 残留差异

- Phobos 在调用 `GetCurrentSpeed` 前后临时把每类型速度写入 Type+678 再恢复。
  VERA 通过自己的整轻子速度入口计算同一数值，并把 fraction 固定为 1.0，不会改写
  共享类型。
- `SubterraneanSpeed=0` 会让钻地单位停在 `ProcessDigging` 中不前进，因为步长和
  到达阈值都为零。Phobos 同样如此；这些键属于作者数据，不是速度下限。
