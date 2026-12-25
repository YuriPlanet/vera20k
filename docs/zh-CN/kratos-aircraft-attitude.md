# 飞行器俯仰自动调整与子机起降朝向（AircraftAttitude）

KratosPP：`src/Ext/TechnoType/AircraftAttitudeData.h`、`AircraftAttitude.cpp`、
`AircraftAttitude.h`、`src/Ext/Helper/FLH.cpp`，钩子
`FlyLocomotionClass::Draw_Matrix @ 0x004CF80D`、
`TechnoClass::AI_Update @ 0x006F9E50` 与 `0x006FAF7A` / `0x006FAFFD`。

```ini
[AudioVisual]
; 以下为全局默认值；[TechnoType] 中同名键为微观覆盖
DisableAircraftAutoPitch=no
SpawnTakingOffDir=0
SpawnLandingDir=0
```

```ini
[HORNET]
DisableAircraftAutoPitch=yes
SpawnTakingOffDir=4
SpawnLandingDir=10
```

- 只有 `AircraftType` 会读取这三个键（Kratos 仅给 Aircraft 挂
  `AircraftAttitude` 组件）；写在步兵、车辆或建筑 section 里的同名键无效。
- `DisableAircraftAutoPitch=` 默认 `no`：关闭飞行器在上升和下降时自动调整
  俯仰，不影响原有 `PitchAngle` 俯冲低头与抬头。组件只在 **Voxel** 且使用
  **Fly** 运动器的飞行器上生效；判定先看类型声明的 `Locomotor=` 是否为 Fly
  （对齐 Kratos `IsFly`），运行时还要求当前运动器为 Fly，避免停用或切换中的
  残留状态触发。Kratos 开启时默认启用，因此默认的垂直机动也会自动抬头/低头。
- `SpawnTakingOffDir=`、`SpawnLandingDir=` 为 16 分圆偏移，默认 `0`。
  Kratos 源码没有范围检查；VERA 将越界值钳制到 `[0, 15]`，避免非法数据进入
  朝向计算。
- Kratos 的读取顺序是先读 `[AudioVisual]` 再读单位 section。单位 section
  再次读取时，`SpawnLandingDir` 的默认值是**刚解析出的** `SpawnTakingOffDir`：
  因此只写全局 `SpawnLandingDir` 时，每个未单独写 `SpawnLandingDir` 的飞机
  类型会把它覆盖回自己的 `SpawnTakingOffDir`。需要独立的起降方向时，请在
  飞机自己的 section 中写 `SpawnLandingDir=`。
- 朝向按 Kratos 源码 `GetRelativeDir` 的 `DirNormalized` / `GetRadian` /
  `Radians2Dir` 公式计算（`-360 / 16` 按 C++ 整数除法截断为 `-22`）。原生
  公式是 `sourceRad - targetRad`，转向与说明书按顺时针列出的方向表相反；本实现
  忠实复现原生源码。
- 子机降落时用 `SetDesired` 旋转主/副朝向到相对方向；子机在地面、有移动命令、
  任务为 `Guard` 或 `AreaGuard` 且母体 `RadialFireSegments <= 1` 时，用
  `SetCurrent` 立即把主/副朝向设置到起飞偏移。
- 自动俯仰角为每 tick 向目标靠近 `(float)Math::atan2(20, 256)`（零售
  `0x4CAE30` 查表值，约 `0.07310952` 弧度）；上限约为 `asin(高度差 / 距离)`。
  正角低头（俯冲），负角抬头（爬升）。安全偏差：Kratos 原式不做钳制，距离为
  0 时会得到 NaN；VERA 将 `高度差 / 距离` 钳制到 `[-1, 1]`，距离为 0 或
  非有限值时按 0 处理。该俯仰角同时作用于
  `Draw_Matrix`、`GetFLH` 与射击起点，并随 `GameEntity` 存档/哈希。
  `PitchAngle`/`_targetAngle` 以原生 binary32 位型保存；平滑步进、距离平方和与
  `asin` 自变量的比例除法走 VERA 的 x87 PC53/chop 数值路径。残差：距离的
  `sqrt` 使用宿主 f64 正确舍入，与原生 FPU 控制字下的 PC53 截断平方根最多相差
  1 ULP。
- 未移植的 Kratos 附加行为（本次三个键的真实需求之外）：机场停机位方向
  （`TryGetAirportDir` / `AircraftDockingOffsetData`）、空中 `Sleep` 时强制
  `Attack`/`Enter` 任务，以及仅 `AircraftDive` 使用的 `_smooth` /
  `_lockAngle` / `UnLock`。
- 还原度残差：飞行器阴影矩阵的俯仰合成、`cos` 缩放和缓存关闭提示未移植；
  非零俯仰下 VERA 绕开体素缓存直接绘制，而不是复刻 Kratos 关闭缓存的副作用。