---
layout: default
title: "教程：给单位换上 3D 模型和高清图片"
lang: zh-CN
---

# 教程：给单位换上 3D 模型和高清图片

[English](../en/picture-model-tutorial.md) | [简体中文](picture-model-tutorial.md)

VERA20k 除了读原版的 SHP 和 VXL，还能直接画两种普通格式的美术：

- **图片**：PNG / APNG，代替 SHP。用于步兵、建筑、动画、SHP 载具、地形物件等。
- **3D 模型**：glTF 二进制文件（`.glb`），代替 VXL + HVA。用于坦克、飞机等原本是
  Voxel 的单位。

两者都可以比游戏原分辨率更清晰（2 倍、4 倍），鼠标滚轮放大时画面依然锐利。

本教程用两个最小例子走一遍流程。完整规则（每个键、每种文件、边界情况）见
[picture-model-art.md](../en/picture-model-art.md)。

## 1. 开关只有一个：美术段里写不写

在 `artmd.ini` 的美术段里：

- 写了 `Picture=`：这个段用图片，**不再读它的 SHP**。
- 写了 `Model=`：这个段用模型，**不再读它的 VXL 和 HVA**。
- 都不写：和以前完全一样。

没有玩家选项。联机时它和规则一样参与一致性校验：**所有玩家必须有同样的文件**，
否则进不了同一局。（只想自己看得清楚、别人不用装的，是另一个功能：
[HD art](../en/hd-art.md)。）

## 2. 准备一个 Mod

文件放在 Mod 文件夹里，和放 SHP 一样：

1. 游戏里 **选项 → 模组 → 添加模组 → 自己制作模组**，建一个带原版文件的 Mod，比如 `Mods/MyArt`。
   它里面已经有一份 `artmd.ini`。
2. 下面做的 `.png`、`.glb` 直接放在 `Mods/MyArt/` 里（不要放子文件夹），或者打进
   `expandmd50.mix` 这样的包里。
3. 编辑 `Mods/MyArt/artmd.ini`，选这个 Mod 进游戏。

> Mod 里的 `artmd.ini` 会整个替换原版的，所以要在完整的文件上改，别只写几个段。

## 3. 例子一：给灰熊坦克换 3D 模型

### 3.1 最快的起点：把原版 VXL 导出成模型

引擎源码里的 `asset` 工具能把现有 VXL 转成 `.glb`，并算出合适的 `ModelSize=`：

```sh
python3 -m tools.cargo_run -- run --release --bin asset -- \
  export-model GTNK --out ~/my-art
```

得到 `~/my-art/model/GTNK.glb`、`GTNK.mask.png`（阵营色遮罩），命令输出的 JSON
里 `model_size` 就是建议的 `ModelSize=`（灰熊是 `247`）。把它在 Blender 里打开
（**文件 → 导入 → glTF 2.0**），就能看到节点结构，照着改或者重做。

> 用原版美术导出的文件只能自己用，不要发布。

### 3.2 模型要满足什么

| 要求 | 说明 |
|---|---|
| 格式 | `.glb`（Blender：**导出 → glTF 2.0**，格式选 *glTF Binary*）。不能用 Draco / meshopt 压缩、KTX2 贴图、骨骼蒙皮、形变。最大 64 MiB。 |
| 节点名字 | `body`（必须有）、`turret`、`barrel`，可选 `shadow`（单独的影子网格，不给就用 `body` 投影）。多炮塔用 `turret1`、`turret2`…。在 Blender 里就是物体的名字，建议三者平级，不要互相做父子。 |
| 朝向 | 车头朝前。Blender 里车头朝 **-Y**（正视图里朝向你），+Z 向上。导出器会自动换成 glTF 的 +Y 上、+Z 前。 |
| 原点 | 单位站在地上的那个点（车底中心）。 |
| 炮塔位置 | `turret` 和 `barrel` 照 `TUR.VXL`、`BARL.VXL` 的做法摆：从上往下看，炮塔的转轴对准原点，高度不变。转轴在车上往前多远，写进单位的 `TurretOffset=`，单位和 `ModelSize=` 一样是 lepton（这段距离 ÷ `body` 的长度 × `ModelSize=`）。游戏把炮塔往前挪这么远，绕这条竖直轴转；炮管绕炮塔的轴心上下俯仰。炮塔直接摆在它在车上的位置的话，会被往前挪两次，转起来绕着甩圈，而不是原地转。 |
| 大小 | 不用管模型单位。游戏按 `ModelSize=` 把 `body` 的前后长度缩放到这么多 lepton（1 格 = 256），整个模型同比缩放。 |
| 材质 | 读基础色贴图/颜色、法线贴图、自发光（自发光部分不受光照）、透明模式。金属度和粗糙度会被忽略，光照按原版 Voxel 的规则算。 |

### 3.3 阵营色

在模型旁边放 `GTNK.mask.png`，用的是基础色贴图的 UV：

- 红色通道 ≥128 的地方 → 画成拥有者的阵营色（按这里的亮度取色阶，所以那部分涂灰色）。
- 绿色通道 ≥128 的地方 → 不受光照（灯、发光部件）。

不给遮罩就没有阵营色。也可以用旁边的 `GTNK.texture.png`、`GTNK.normals.png`
代替模型里嵌入的基础色和法线贴图，改贴图时不用重新导出模型。

### 3.4 写进 artmd.ini

```ini
[GTNK]
Voxel=yes          ; 原来就有；Model= 只对 Voxel=yes 的段生效
Model=GTNK.glb
ModelSize=247      ; body 的长度，单位 lepton，范围 1~1536
```

炮塔、炮管不用单独声明，从同一个 `.glb` 里按节点名找。进游戏造一辆就能看到。

### 3.5 动画（可选）

动画代替 HVA 帧。下面以 Blender 为例：把会动的零件拆成单独的物体，用父子关系挂好，
直接给物体打关键帧。不要用骨架（Armature）、顶点权重和形态键（Shape Keys）。

#### 3.5.1 搭层级

```
body              车体
├── wheel_L1      子零件
├── wheel_R1
└── radar_pivot   Empty，当转轴
    └── radar_dish
turret            炮塔，和 body 平级
└── gatling       子零件
barrel            炮管，和 body 平级
```

1. 拆零件：Tab 进编辑模式，选中一个零件，`P` → Selection。
2. 定转轴：选中轴心处的顶点，`Shift+S` → Cursor to Selected；回到物体模式，
   Object → Set Origin → Origin to 3D Cursor。也可以在轴心放一个 Empty，把零件挂到
   它下面，给 Empty 打关键帧。
3. 起名：在大纲视图里把物体改名为 `body`、`turret`、`barrel`，不带 `.001` 这类后缀。
   子零件用别的名字。
4. 挂父子：先选子物体，再 Shift 选父物体，`Ctrl+P` → Object (Keep Transform)。
5. `body`、`turret`、`barrel` 之间不做父子。

#### 3.5.2 打关键帧

1. 时间轴设成动画的帧数。8 帧的动画：Start = 1，End = 8。
2. 选中物体按 `I`，给位置、旋转、缩放打关键帧。每个有动画的物体都在第一帧和最后一帧
   （这里是第 1 帧和第 8 帧）打关键帧。
3. 第 1 帧放正常姿势。
4. 循环动画的最后一帧不重复第 1 帧。8 帧转一圈的轮子：第 1 帧 0°，第 8 帧 315°。
5. 匀速转动的零件：选中它的关键帧，`T` → Linear。

#### 3.5.3 给部件分动画

部件用和它同名的动画（`body`、`turret`、`barrel1`……，不分大小写），没有就用第一个
不叫部件名的动画。部件下面的子物体跟部件用同一个动画。

- 只有移动动画（`body`）：导出时 Animation Mode 选 **Scene**，**Split Animation by
  Object** 不勾。
- 开火动画（`turret`），或 `body` 和 `turret` 各一套：
  1. 打开 NLA 编辑器，在每个有动画的物体上点 **Push Down**。
  2. 双击轨道改名：`turret` 下面物体的轨道都叫 `turret`，`body` 下面的都叫 `body`（只做开火
     动画时把轨道改名为 `turret` 且不要留未按部件命名的动画，否则 `body` 会回退去播它，单位
     一移动就播不到开火动画）。
  3. 导出时 Animation Mode 选 **Actions**，Bake & Merge → Merge Animation 选
     **NLA Track Names**（Blender 4.2、4.3 没有这一项，不用设）。

#### 3.5.4 什么时候播

| 动画 | 播放 |
|---|---|
| `body` | 单位移动时每 `WalkRate` 帧前进一帧（默认 1）；停下时每 `IdleRate` 帧前进一帧（默认 0），`IdleRate=0` 时停在当前帧。这两个键写在 `rulesmd.ini` 的单位段。 |
| `turret` | `body` 在第 0 帧（Blender 里的第 1 帧）时：开火和装填期间每帧前进一帧（加特林单位是转速大于 0 时），停火后停在当前帧。`body` 不在第 0 帧时：跟 `body` 同帧。 |
| `barrel` | 跟 `body` 同帧。 |
| 影子 | 第 0 帧（Blender 里的第 1 帧）。 |

两种做法二选一：

- 移动时动的零件（轮子、雷达）：放进 `body`。
- 开火时动的零件：做成 `turret` 的子物体，放进 `turret`，`body` 不做动画。

#### 3.5.5 导出

**文件 → 导出 → glTF 2.0**：

| 位置 | 设置 |
|---|---|
| Format | glTF Binary (.glb) |
| Include → Limit to | 勾 Selected Objects，只选零件和 Empty |
| Transform | 勾 +Y Up |
| Data → Shape Keys | 不勾 |
| Data → Skinning | 不勾 |
| Data 里的压缩（Compression，或 Draco Compression、Meshopt Compression） | 不勾 |
| Animation | 勾；Animation Mode 按 3.5.3 选 |
| Animation → Bake & Merge → Split Animation by Object（Blender 4.2、4.3 直接在 Animation 里） | Scene 模式时不勾 |
| Animation → Sampling Animations | 勾，Sampling Rate = 1 |
| Animation → Rest & Ranges → Use Current Frame as Object Rest Transformations | 不勾 |

#### 3.5.6 已经用骨架做好的动画

零件要用 `Ctrl+P` → Bone 挂在骨头上，不用顶点权重。导出前：

1. 把 `body`、`turret`、`barrel` 摆在正常姿势；挂在骨头上的，选中后 `Alt+P` →
   Clear and Keep Transformation。它们不打关键帧。
2. 选中其余零件（不选 `body`、`turret`、`barrel`），Object → Animation →
   **Bake Action**：帧范围填动画的范围，勾 Visual Keying、Clear Constraints（Blender
   5.2 起叫 Clear Local Constraints）、Clear Parents，Bake Data 选 Object。
3. 删除骨架。
4. 把烘焙过的零件重新挂到 `body`、`turret`、`barrel` 下面：`Ctrl+P` → Object。
5. 按 3.5.3 给部件分动画。

## 4. 例子二：给美国大兵换高清图片

### 4.1 先导出原版 SHP，拿到帧的排布

图片的**帧号就是 SHP 的帧号**：站立、行走、开火、死亡……每一帧放在哪里，`Sequence=`、
`Start=` 这些键照旧使用。所以最稳的做法是先把原版导出来，照着它逐帧重画：

```sh
python3 -m tools.cargo_run -- run --release --bin asset -- \
  export-picture GI --scale 2 --out ~/my-art
```

得到 `~/my-art/picture/GI.png`（APNG，每个 SHP 帧一帧，影子帧也在里面）和
`GI.mask.png`。`--scale 2` 是把每个像素放大成 2×2，方便在 2 倍画布上重画。

### 4.2 图片要满足什么

| 要求 | 说明 |
|---|---|
| 格式 | APNG，每个 SHP 帧一帧，帧数必须和原 SHP 一致（有影子的话后半段是影子帧）。只有一帧时可以用普通 PNG。透明背景（RGBA）。 |
| 尺寸 | 每帧画布是游戏原画布的整数倍（1x、2x、4x…）。 |
| 遮罩 | 旁边放 `GI.mask.png`，同样大小和帧数：红 ≥128 是阵营色，绿 ≥128 是不受光照。 |
| 帧的时间 | APNG 里的帧延时被忽略，播放节奏还是由 INI 决定。 |

### 4.3 写进 artmd.ini

```ini
[GI]
Picture=GI.png
PictureSize=78,66   ; 游戏里的画布大小（原 SHP 的宽高）；2 倍图片每帧是 156x132
```

`PictureSize=` 是**游戏里**的大小，不是图片文件的大小。不写的话就当图片是 1 倍的。
原 SHP 的画布大小可以用 `asset info GI.SHP` 查（`export-picture` 的输出里
`canvas` 也是它）。

### 4.4 建筑

建筑同理：`Picture=` 写在建筑的美术段，`Buildup=`、`BibShape=`、战车工厂门的动画在
这个段声明了 `Picture=` 之后，也按同名 `.png` 去找（如 `GTPOWRMK.png`），共用它的
`PictureSize=`。

## 5. 顺手换掉建造栏图标

```ini
[GTNK]
CameoPicture=gtnkicon.png      ; 60x48，或它的整数倍
AltCameoPicture=gtnkuico.png   ; 升级后的图标，可选
```

写在 Ares 读 `CameoPCX=` 的那个美术段里。

## 6. 出问题了怎么看

- 文件找不到、读不了、帧数或大小对不上，**进入对局后屏幕上会提示**是哪个段、哪个
  文件、什么原因（最多显示三条，其余在日志里）。
- `Model=` 没写 `ModelSize=` 或超出范围：这个段退回用原版 VXL。
- 模型文件坏了、或没有 `body` 节点：这个单位什么都不画（和 VXL 丢了一样）。
- 图片对不上：这个段什么都不画。
- 联机进不去房间：对方的文件和你的不一样，大家要装同一个版本的 Mod。

## 7. 还能用在哪里

同样的 `Picture=` / `Model=` 还能用于：动画和特效、SHP 载具、抛射体（Voxel 抛射体用
`Model=`）、建筑上的 Voxel 炮塔、残骸、围墙、矿石、树、弹坑、粒子、光照贴图，以及地形
tile（`PictureFileName=`）。鼠标指针、血条等界面图片只要把 `名字.png` 放在同名 SHP
旁边即可。每一项的细节见 [picture-model-art.md](../en/picture-model-art.md#keys)。
