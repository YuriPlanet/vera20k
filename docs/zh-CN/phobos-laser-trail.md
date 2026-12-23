---
layout: default
title: "激光尾迹（LaserTrail）"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 激光尾迹（LaserTrail）

Phobos LaserTrail 可为单位（Techno）、抛射体（Projectile）和 VoxelAnim 添加一条或多条彩色尾迹，支持激光、电弧（EBolt）和辐射束（RadBeam）三种绘制方式。功能包含在所有构建中，由 Phobos 开关启用；零售数据未编写相关键时保持关闭、行为不变。

所有 LaserTrail 数据均从 `artmd.ini` 读取：

```ini
[LaserTrailTypes]
0=SOMETRAIL

[SOMETRAIL]                      ; LaserTrailType 类型节（节名即类型名）
DrawType=laser                   ; laser | ebolt | radbeam，默认 laser
FadeDuration=                    ; 整数；laser/ebolt/radbeam 默认 64/17/15
SegmentLength=128                ; 整数，分段最小长度
IgnoreVertical=false             ; 布尔值
CloakVisible=false               ; 布尔值
CloakVisible.DetectedOnly=false  ; 布尔值
; laser
IsHouseColor=false               ; 布尔值
Color=255,0,0                    ; R,G,B
Thickness=4                      ; 整数
IsIntense=false                  ; 布尔值
; ebolt
IsAlternateColor=false           ; 布尔值
Bolt.Color1=                     ; R,G,B
Bolt.Disable1=false              ; 布尔值
Bolt.Color2=                     ; R,G,B
Bolt.Disable2=false              ; 布尔值
Bolt.Color3=                     ; R,G,B
Bolt.Disable3=false              ; 布尔值
Bolt.Arcs=8                      ; 整数
Bolt.ZAdjust=0                   ; 整数
; radbeam
Beam.Color=                      ; R,G,B；默认取 [Radiation] Color
Beam.Amplitude=40.0              ; 浮点数
DropPodOnly=false                ; 布尔值，见下文
IsHideable=true                  ; 布尔值，VERA 解析但不生效

[SOMEPROJECTILE]                 ; 抛射体 ART 图像节
LaserTrail.Types=SOMETRAIL       ; 类型名列表

[SOMETECHNO]                     ; 单位 ART 图像节
LaserTrailN.Type=SOMETRAIL       ; N 从 0 递增
LaserTrailN.FLH=0,0,0            ; 前、侧、高
LaserTrailN.IsOnTurret=false     ; 布尔值
```

## 注册表与类型

`[LaserTrailTypes]` 是注册表：键名无意义，每个值是一个 LaserTrailType 名称。名称按首次出现顺序保留，并按大小写不敏感去重。已注册但缺少同名节时保留上述构造函数默认值。所有被单位、抛射体或 VoxelAnim 引用的类型都必须先在此注册；列表中的未知名称会被忽略。

`[SOMETRAIL]` 是该类型自己的节（节名等于类型名，与 Phobos `Enumerable` 一致）。键名区分大小写；`DrawType` 值大小写不敏感，非法值保留当前值（默认 `laser`）。整数、布尔、颜色与可空值均使用共享的 Phobos/INI 读取器（`read_phobos_*`），空值或非法值保留原值。`FadeDuration` 可空，未设置时按绘制类型取 64（laser）、17（ebolt）、15（radbeam）；`Beam.Color` 与 `Bolt.Color1..3` 为可空颜色。

读取顺序与 `LaserTrailTypeClass::LoadFromINI` 一致：`DrawType`、`IsHouseColor`、`Color`、`Thickness`、`IsAlternateColor`、`Bolt.Color1..3`、`Bolt.Disable1..3`、`Bolt.Arcs`、`Bolt.ZAdjust`、`Beam.Color`、`Beam.Amplitude`、`FadeDuration`、`SegmentLength`、`IgnoreVertical`、`IsIntense`、`CloakVisible`、`CloakVisible.DetectedOnly`、`DropPodOnly`、`IsHideable`。默认值来自 Phobos 构造函数，不来自零售 INI 数值。

## 附加规则

- **TechnoType**：从 ART 图像节按 `N=0,1,2,...` 读取 `LaserTrailN.Type/FLH/IsOnTurret`；遇到第一个缺失或未注册的 `.Type` 即停止，不读取后续槽位。`FLH` 默认 `0,0,0`，`IsOnTurret` 默认 `false`。每个槽位独立保存类型、偏移与炮塔标志，因此可让多条不同颜色、厚度、透明度的尾迹分别从车体和炮塔不同位置发出。偏移沿用 Phobos `TechnoExt::GetFLHAbsoluteCoords` 语义（`sim::combat::fire_coord` 的 `laser_trail_coordinate`），不叠加武器、驻军或像素偏移。
- **Projectile**：从抛射体 ART 节读取 `LaserTrail.Types`；存在 `Image=` 时优先查其节，否则按类型 ID 查找，与 Phobos `BulletTypeExt` 一致。抛射体类型变更时重建尾迹；类型为 `Inviso` 时清空。
- **VoxelAnim**：VERA 优先从 VoxelAnim 的 ART 图像节读取 `LaserTrail.Types`，从而满足“所有 LaserTrail 语句写在 `artmd.ini`”的要求；若 ART 中未写或为空，则回退到 Phobos 原生的 `rulesmd.ini [VoxelAnimType] LaserTrail.Types`，兼容已有 Phobos mod。ART 列表非空时覆盖 Rules 回退。

## 运行行为

尾迹状态由表现层 owner（`app::presentation::laser_trails`）维护，每逻辑帧读取实时 sim 对象，不写入 `Simulation`、存档、哈希或 RNG。

- 首次只记录当前位置；之后仅当与上次位置的距离平方**严格大于** `SegmentLength²` 时才生成分段。超过阈值时无论是否实际绘制都会更新上次位置。
- 仅在对象可见、未隐身，且（`IgnoreVertical=yes` 时）`|dx| > 16` 或 `|dy| > 16` 时绘制分段；纯垂直移动不绘制但仍推进历史位置。
- **隐身**：`CloakVisible=no` 时隐身单位不绘制；`CloakVisible=yes` 且 `CloakVisible.DetectedOnly=yes` 时，仅对非观察者、非盟友且拥有该单位所在格传感器的观察者隐藏（盟友与观察者仍可见）。`Uncloaking` 且 `CloakVisible=no` 时把历史重置到当前位置而不绘制。进入运输工具/limbo 时清空历史。
- **绘制类型**：`laser` 生成 `LaserDrawClass` 分段，使用类型颜色（`IsHouseColor=yes` 且有 owner 时取所属色，无 owner 回退类型颜色）、`Thickness`（异常数据钳制到 `0..=64`）、`IsIntense` 作为 `supported`、`FadeDuration` 默认 64。`ebolt` 生成 EBolt，应用 `Bolt.DisableN`/`Bolt.ColorN`、`Bolt.Arcs`、`Bolt.ZAdjust`、`IsAlternateColor`，寿命为 `1 << (clamp(FadeDuration, 1, 31) - 1)`（默认 17 帧）；phase 来自表现层序列而非 sim 的 Main RNG。`radbeam` 生成辐射束，`FadeDuration` 默认 15，`Beam.Amplitude` 默认 40.0，`Beam.Color` 未设置时取规则辐射颜色。
- **DropPodOnly**：仅对机动单位（Foot 类）生效：`DropPodOnly=yes` 时，只有使用 Ares DropPod 运动器的单位保留尾迹；建筑不是 Foot 类，因此不受过滤。Projectile 与 VoxelAnim 也不受 `DropPodOnly` 过滤。
- **IsHideable**：Phobos 仅在客户端全局 `HideLaserTrailEffects` 开启时读取它。VERA 暂无对应全局开关，因此该键会被解析保存，但运行期不生效，设置它不会隐藏任何尾迹。

## 开关与限制

`Phobos=auto` 时，ART 中出现 `[LaserTrailTypes]` 或任何 `LaserTrail*` 键会自动开启 Phobos 开关；玩家的 `Phobos=off` 仍然优先。Phobos 关闭或没有任何 LaserTrail 数据（零售）时表现层为空，不生成任何效果。为避免畸形数据失控，单位最多读取 64 个尾迹槽位，厚度最多 64（正常定义为 1–4 个槽位、厚度 1–8）。尾迹复用现有 `Lasers`、`ElectricBolts`、`RadiationBeams` 表现层 owner；自动化测试覆盖数据、几何与 owner 路由，不包含 GPU 截图。