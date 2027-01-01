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

本页描述已实现的子集及明确的残余项，不声称与 Phobos 完全等价。

LaserTrail 数据主要从 `artmd.ini` 读取；AttachEffect 的 `LaserTrail.Type` 与 VoxelAnim 回退则来自 `rulesmd.ini`：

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
IsHideable=true                  ; 布尔值；HideLaserTrailEffects=yes 时隐藏

[SOMEPROJECTILE]                 ; 抛射体 ART 图像节
LaserTrail.Types=SOMETRAIL       ; 类型名列表

[SOMETECHNO]                     ; 单位 ART 图像节
LaserTrailN.Type=SOMETRAIL       ; N 从 0 递增
LaserTrailN.FLH=0,0,0            ; 前、侧、高
LaserTrailN.IsOnTurret=false     ; 布尔值
```

```ini
[AttachEffectTypes]
0=SOMEEFFECT
[SOMEEFFECT]                     ; rulesmd.ini
LaserTrail.Type=SOMETRAIL         ; 每个存活实例追加一条非固有尾迹

[SPARK]                          ; rulesmd.ini VoxelAnimType
LaserTrail.Types=SOMETRAIL       ; ART 未给出列表时的回退
```

## 注册表与类型

`[LaserTrailTypes]` 是注册表：键名无意义，每个值是一个 LaserTrailType 名称。名称按首次出现顺序保留，并按大小写不敏感去重。已注册但缺少同名节时保留上述构造函数默认值。所有被单位、抛射体或 VoxelAnim 引用的类型都必须先在此注册；列表中的未知名称会被忽略。

`[SOMETRAIL]` 是该类型自己的节（节名等于类型名，与 Phobos `Enumerable` 一致）。键名区分大小写；`DrawType` 值大小写不敏感，非法值保留当前值（默认 `laser`）。整数、布尔、颜色与可空值均使用共享的 Phobos/INI 读取器（`read_phobos_*`），空值或非法值保留原值。`FadeDuration` 可空，未设置时按绘制类型取 64（laser）、17（ebolt）、15（radbeam）；`Beam.Color` 与 `Bolt.Color1..3` 为可空颜色。

读取顺序与 `LaserTrailTypeClass::LoadFromINI` 一致：`DrawType`、`IsHouseColor`、`Color`、`Thickness`、`IsAlternateColor`、`Bolt.Color1..3`、`Bolt.Disable1..3`、`Bolt.Arcs`、`Bolt.ZAdjust`、`Beam.Color`、`Beam.Amplitude`、`FadeDuration`、`SegmentLength`、`IgnoreVertical`、`IsIntense`、`CloakVisible`、`CloakVisible.DetectedOnly`、`DropPodOnly`、`IsHideable`。默认值来自 Phobos 构造函数，不来自零售 INI 数值。

## 附加规则

- **TechnoType**：从 ART 图像节按 `N=0,1,2,...` 读取 `LaserTrailN.Type/FLH/IsOnTurret`；遇到第一个缺失或未注册的 `.Type` 即停止，不读取后续槽位。`FLH` 默认 `0,0,0`，`IsOnTurret` 默认 `false`。每个槽位独立保存类型、偏移与炮塔标志，因此可让多条不同颜色、厚度、透明度的尾迹分别从车体和炮塔不同位置发出。偏移沿用 Phobos `TechnoExt::GetFLHAbsoluteCoords` 语义（`sim::combat::fire_coord` 的 `laser_trail_coordinate`），不叠加武器、驻军或像素偏移。槽位数量没有额外上限：与 Phobos 一样按 `N=0,1,2,...` 扫描，遇到第一个缺失或未注册的 `.Type` 即停止；ART 节的条目数提供有限的终止上界。
- **AttachEffect**：`AttachEffectTypeClass` 从 `[AttachEffectTypes]` 规则节读取 `LaserTrail.Type`（`[LaserTrailTypes]` 中的类型名）；空字符串与 `none` 视为空。一个存活的 `AttachEffectClass` 在构造时向对象追加一条非固有尾迹（FLH `0,0,0`、`IsOnTurret=false`），析构时按实例精确移除。多个 AttachEffect（包括同一类型的多个 `Cumulative` 重复实例）按附加顺序各自拥有独立尾迹和历史；只刷新、不新建实例的重复附加不会新建尾迹。类型转换只重建固有尾迹并保留 AttachEffect 尾迹；移除实例会移除其对应尾迹。
- **Projectile**：从抛射体 ART 节读取 `LaserTrail.Types`；存在 `Image=` 时优先查其节，否则按类型 ID 查找，与 Phobos `BulletTypeExt` 一致。抛射体类型变更时重建尾迹；类型为 `Inviso` 时清空。
- **VoxelAnim**：VERA 优先从 VoxelAnim 的 ART 图像节读取 `LaserTrail.Types`，从而满足“所有 LaserTrail 语句写在 `artmd.ini`”的要求；若 ART 中未写或为空，则回退到 Phobos 原生的 `rulesmd.ini [VoxelAnimType] LaserTrail.Types`，兼容已有 Phobos mod。ART 列表非空时覆盖 Rules 回退。

## 运行行为

尾迹状态由表现层 owner（`app::presentation::laser_trails`）维护，每逻辑帧读取实时 sim 对象，不写入 `Simulation`、模拟哈希或模拟 Main RNG。`ebolt` 的 phase 从应用的进程级 Main RNG（`MainRngDraws`）抽取；尾迹历史保存在快照中性字段 `saved_laser_trails` 中，不计入模拟哈希。

- 首次只记录当前位置；之后仅当与上次位置的距离平方**严格大于** `SegmentLength²` 时才生成分段。超过阈值时无论是否实际绘制都会更新上次位置。
- 仅在对象可见、未隐身，且（`IgnoreVertical=yes` 时）`|dx| > 16` 或 `|dy| > 16` 时绘制分段；纯垂直移动不绘制但仍推进历史位置。
- **隐身**：`CloakVisible=no` 时隐身单位不绘制；`CloakVisible=yes` 且 `CloakVisible.DetectedOnly=yes` 时，仅对非观察者、非盟友且拥有该单位所在格传感器的观察者隐藏（盟友与观察者仍可见）。`Uncloaking` 且 `CloakVisible=no` 时把历史重置到当前位置而不绘制。进入运输工具/limbo 时清空历史。
- **隧道**：Phobos 的 `FootExt::IsInTunnelState` 只来自原生 `FootClass::TunnelAI` 进/出钩子（`UnitClass` `0x735A26`/`0x736005`，`InfantryClass` `0x51B389`/`0x51BA94`），位于地图管道路径（`UnitClass::TubeMovement` `0x7359F0`、`CellClass::GetTubeAtCell` `0x484F20`）。VERA 将其映射到同一原生 TubeClass 状态 `EntityStore::active_tube()`。VERA 的 `TunnelRuntime` 运动器是独立的 `TunnelLocomotionClass`（CLSID `{4A582743-9839-11D1-B709-00A024DDAFD1}`，`0x7E9A50`，构造 `0x728A00`，vtable `0x7F5A24`）；没有零售类型选用它，它也不会设置 Phobos 的 `IsInTunnelState`，因此明确不计入。入隧道时隐藏尾迹并清空 `LastLocation`；出隧道时再次清空，使第一个洞外样本重新起算，不会跨地图连线。
- **类型变化**：单位类型转换（`FootExt::UpdateTypeData`）时按新类型的 `LaserTrailN` 槽位重建固有尾迹（含新 FLH 与 `IsOnTurret`），并把已有的非固有 AttachEffect 尾迹保留在其后。若新类型没有固有槽位且没有剩余 AttachEffect，则移除该 owner。抛射体类型变化时同样重建其尾迹列表。
- **所属色**：单位 owner 改变（捕获、心灵控制、`ChangeOwner`）后，`IsHouseColor=yes` 的尾迹改用新 owner 的 house laser 颜色，对应 Phobos `HouseClass::ChangeOwnership` 钩子；非 house-color 尾迹保持类型颜色。
- **绘制类型**：`laser` 生成 `LaserDrawClass` 分段，使用类型颜色（`IsHouseColor=yes` 且有 owner 时取所属色，无 owner 回退类型颜色）、原样保留的 `Thickness`（Phobos `LaserTrailTypeClass::Thickness` 是普通 `Valueable<int>`，无上限）、`IsIntense` 作为 `supported`、`FadeDuration` 默认 64。`ebolt` 生成 EBolt，应用 `Bolt.DisableN`/`Bolt.ColorN`、`Bolt.Arcs`、`Bolt.ZAdjust`、`IsAlternateColor`，寿命为 `1 << (clamp(FadeDuration, 1, 31) - 1)`（默认 17 帧）；初始 phase 遵循原生 `EBoltClass::Init`（`0x4C2AA3`）：每创建一个 EBolt 从应用的进程级 Main RNG（`MainRngDraws`）抽取一次闭区间 `ranged(0, 256)`。模拟层独立的 Main RNG 与 `state_hash` 不受任何影响。`radbeam` 生成辐射束，`FadeDuration` 默认 15，`Beam.Amplitude` 默认 40.0，`Beam.Color` 未设置时取规则辐射颜色。
- **Projectile 采样时序**：Phobos 在 Bullet AI 开始、飞行移动之前用移动前的 `location` 与 `location + Velocity` 更新尾迹。VERA 在子弹飞行前（批量 Phase 4a；关闭 turn streams 时则在每个抛射体的串行 live-object 回合之前）发出只读 `ProjectileLaserTrailSample`（id、类型、owner、移动前位置、速度），表现层在整帧之后消费这些样本；采样不修改模拟状态、RNG、顺序、存档或哈希。首帧可生成第一段，同帧稍后被销毁的抛射体仍贡献最后一段。
- **DropPodOnly**：仅对机动单位（Foot 类）生效：`DropPodOnly=yes` 时，只有使用 Ares DropPod 运动器的单位保留尾迹；建筑不是 Foot 类，因此不受过滤。Projectile 与 VoxelAnim 也不受 `DropPodOnly` 过滤。落地时 `DropPodTypeClass.cpp:155-157` 会从链接单位的尾迹列表真正删除所有类型为 `DropPodOnly` 的尾迹（无论来自固有槽位还是 AttachEffect）；VERA 执行同样的物理删除并保留其余固有/AttachEffect 尾迹，同一 AttachEffect 实例存活期间不会重建已被删除的尾迹。VERA 复用同一实体发起下一次 Ares DropPod 时，会在进入新空投时按类型附件恢复固有 `DropPodOnly` 槽位并清空历史，使新空投从自身落点起算（Phobos 在新建单位时初始化这些槽位）。
- **历史与读档**：Phobos 在每个对象扩展中保存 `LaserTrailClass` 列表（`TechnoExt::Serialize`、`BulletExt::Serialize`、`VoxelAnimExt::Serialize`：Type、Visible、Cloaked、FLH、IsOnTurret、CurrentColor、LastLocation、Intrinsic），原生读档不重新运行构造或 `Unlimbo`，因此保存的尾迹集合与上次位置按原样恢复。VERA 将同一表现层状态保存在快照的中性字段 `saved_laser_trails` 中（含 DropPod 删除/抑制状态、隧道/空投边沿标志），不计入模拟哈希。`MatchEffectsPresentation` 在读档重置效果后安装该状态；首次更新会清理已不存在的 owner，同一位置时仅保留 `LastLocation` 而不绘制。读档后移动会从保存点画线，与 Phobos 一致。不含该新增字段的旧存档没有尾迹载荷，读档后首个更新再从实时对象重建。损坏的存档坐标会被安全拒绝：超出 `±2^26`（远大于任何可玩地图坐标）的 `LastLocation` 会被丢弃而不会跨地图画线，FLH 偏移钳制到同一范围，距离平方使用 `i128`，任意 `i32` 坐标组合都不会溢出。
- **IsHideable**：客户端开关是导入后的配置文件（`VERA.INI`，内容来自 `RA2MD.INI`）中 `[Phobos] HideLaserTrailEffects`，启动时按精确大小写节名/键名读取，默认 `false`（`Phobos.INI.cpp:124`；`:71` 的静态 `true` 会被覆盖）。开关开启时，类型 `IsHideable=yes`（构造函数默认 `true`）的尾迹在 `LaserTrailClass::Update` 中提前返回，不改写 `LastLocation`；`IsHideable=no` 的类型继续更新。VERA 在 Techno、Projectile 与 VoxelAnim 更新中复现该提前返回，并保留原生 Bullet/VoxelAnim 在 `Update` 前填入样本、以及 Techno `Uncloaking` 绕过 `Update` 重置历史的行为。默认 `false` 时所有类型与既有行为一致，玩家现有数据不受影响。

## 开关与限制

`Phobos=auto` 时，ART 中出现 `[LaserTrailTypes]` 或任何 `LaserTrail*` 键会自动开启 Phobos 开关；玩家的 `Phobos=off` 仍然优先。Phobos 关闭或没有任何 LaserTrail 数据（零售）时表现层为空，不生成任何效果。`LaserTrailN` 的解析与 Phobos 一致，没有槽位数量上限；面对畸形数据时以 ART 节条目数作为有限终止上界。存档中尾迹的 interner ID 由读档准入统一校验，恢复时丢弃当前 ART 注册表不存在的类型索引。

## 残余项

- EBolt 的 phase 在整帧结束后提交尾迹分段时抽取，按 VERA 的 Techno、Projectile、VoxelAnim 扫描顺序进行，而不是在原生逐对象更新中生成。取值范围（闭区间 `0..=256`）、每个新建 EBolt 抽取一次以及均匀分布都与 `EBoltClass::Init` 一致；但 VERA 的应用进程 Main 是独立的随机单元，与 audio、UI、合成共用，并非原生唯一的全局 Main，因此本地序列只与独立的 `MainRng` 一致，不代表跨线程/跨模块与原版逐值一致，同一帧多个 owner 各自获得哪个 phase 的顺序也可能不同（玩家不可见）。
- 渲染安全：`Thickness` 与 Phobos 一样原样传递。负宽度不会绘制外层线；极大的宽度被渲染循环的颜色衰减 `break` 限定迭代次数，畸形值不会卡住一帧。
- `TunnelRuntime` 与 `DropPodOnly` 不再有语义待办：前者基于原生地图管道证据明确排除在 `IsInTunnelState` 之外；后者已按落地物理删除尾迹，并采用上文记录的同实体复用映射。