---
layout: default
title: "可选的 Phobos 自定义 pip 尺寸与帧"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 可选的 Phobos 自定义 pip 尺寸与帧

本功能存在于所有构建中。下面的任一键都是 Phobos 读取，会打开本局的 Phobos
开关。开关关闭时，每一行都保留 gamemd 原版的 `pips.shp`/`pips2.shp` 帧，
以及单位 `(4,0)`、建筑 `(4,2)` 的格子步长；开关打开后，下面的键才替换一般、
弹药、子机与矿石行的尺寸、偏移和帧。

```ini
[AudioVisual]                              ; rulesmd.ini
Pips.Generic.Size=4,0                      ; 单位一般步长，默认 4,0
Pips.Generic.Buildings.Size=4,2            ; 建筑一般步长，默认 4,2
Pips.Ammo.Size=4,0                         ; 单位弹药步长，默认 4,0
Pips.Ammo.Buildings.Size=4,2               ; 建筑弹药步长，默认 4,2
Pips.Tiberiums.EmptyFrame=0                ; PIPS 帧，默认 0
Pips.Tiberiums.Frames=                     ; 按矿石类型索引的帧，默认空列表
Pips.Tiberiums.DisplayOrder=               ; 类型顺序，空列表回退 0,2,3,1
Pips.Tiberiums.WeedEmptyFrame=0            ; PIPS 帧，默认 0
Pips.Tiberiums.WeedFrame=1                 ; PIPS 帧，默认 1

[SOMETECHNO]                               ; TechnoType
AmmoPipFrame=13                            ; PIPS2 帧，默认 13
EmptyAmmoPipFrame=-1                       ; PIPS2 帧，-1 不画空槽
AmmoPipWrapStartFrame=14                   ; PIPS2 帧，默认 14
AmmoPipSize=                               ; 可选 X,Y；覆盖全局弹药步长
AmmoPipOffset=0,0                          ; 像素，默认 0,0
ShowSpawnsPips=yes                         ; 布尔值，默认 yes
SpawnsPipFrame=1                           ; PIPS 帧，默认 1
EmptySpawnsPipFrame=0                      ; PIPS 帧，默认 0
SpawnsPipSize=                             ; 可选 X,Y；覆盖全局一般步长
SpawnsPipOffset=0,0                        ; 像素，默认 0,0
```

## 尺寸与偏移

`Pips.Generic.Size` 替换一般 pip 之间的步长，`Pips.Generic.Buildings.Size`
替换建筑的一般步长。一般步长供乘员、乘客、吸收乘客、心灵控制、矿石和子机行
共用；子机行先用自己的 `SpawnsPipSize`，未设置时回退到对应的全局一般尺寸。
`Pips.Ammo.Size` 与 `Pips.Ammo.Buildings.Size` 只用于 `PipScale=Ammo` 行；
TechnoType 的 `AmmoPipSize` 覆盖它们，并以建筑或单位的全局弹药尺寸作为回退。
`SpawnsPipSize` 只覆盖子机行，并继承一般尺寸。

X、Y 分量分别是每画完一个 pip 后横向与纵向前进的像素。`AmmoPipOffset`
和 `SpawnsPipOffset` 只移动各自行的第一个 pip，单位为像素。建筑或单位的
选择来自对象的职业，与 foundation 尺寸无关。职业锚点和行的抬升仍为原版：
载具 `(-15,10)`、步兵 `(-4,10)`、建筑 `(6,-1)`，弹药行仍在普通锚点上方三像素。

原版 `PipScale=Ammo` 行使用 PIPS2 帧 13；如果 RA2 安装的 `pips2.shp`
缺少 YR 插入的那一帧，则用帧 12。自定义 `AmmoPipFrame` 在两种安装中都按写入
值使用。

## 弹药帧与 `PipWrap`

`PipWrap=0` 或为负时，行最多绘制 `GetPipMax` 个槽。已装填的槽使用
`AmmoPipFrame`；从第一个空槽开始，非负的 `EmptyAmmoPipFrame` 画满剩余槽，
原版哨兵 `-1` 则直接结束该行。因此自定义空帧可以为空弹匣画出轮廓。

`PipWrap>0` 时，行只画 `PipWrap` 个槽，而不是 `GetPipMax` 个。层数为
`GetPipMax / PipWrap - 1`；每个槽从 `AmmoPipWrapStartFrame` 开始，每空一层
就回退一帧。满弹匣取最高层（`start + levels + 1`），空弹匣或低于第一层时
保留起始帧。`PipWrap` 大于 `GetPipMax` 时没有层，每个槽都画起始帧。

## 矿石与杂草帧

非 Weeder 的 `PipScale=Tiberium` 对象按矿石类型分别计数：
`amount / Storage * GetPipMax`，四舍五入，与原版按类型数量一致。然后按
`Pips.Tiberiums.DisplayOrder` 的顺序填槽：每个槽先从顺序中第一个仍有剩余
pip 的类型取一个，取不到时才用 `Pips.Tiberiums.EmptyFrame`。顺序会去掉
重复和越界索引，再按注册顺序补上所有缺失类型；空顺序表示 `0,2,3,1`。

`Pips.Tiberiums.Frames` 按矿石类型索引。类型超出列表长度，或对应值为负时，
类型 1 回退到帧 5，其余类型回退到帧 2；空列表因此为四种原版矿石画出
`2,5,2,2` 的帧集合。拥有更多类型的 mod，其新增类型都回退到帧 2。Phobos
本身对越界值仍会索引 SHP 并崩溃；VERA 改为回退，因为外部数据不应让游戏
停止。

`Weeder=yes` 的单位用 `Pips.Tiberiums.WeedFrame` 画已装填槽，用
`Pips.Tiberiums.WeedEmptyFrame` 画其余槽，装填数量来自对象自身的矿石储存。
`Weeder=yes` 的建筑则读房屋的 `+0x314` 杂草储存：`GetWeedStoragePercentage`
用总量除以 `[General] WeedCapacity=`，Phobos 再乘以 `GetPipMax` 并加 0.5，
建筑行按这个数量画。建筑行依赖 Ares 的 `0x00709B4E` 重新放行
Building Tiberium 行；带 `Storage=` 的 Refinery/ResourceDestination 还需
`Refinery.UseStorage=`。没有 Ares 时，原版 `0x00709B61` 仍隐藏所有建筑
Tiberium 行。VERA 在 `sim/economy.rs` 中建立该储存；`Weeder=` 卸载分支通过
`GiveWeed` 填充它，且不支付现金。原版没有 `Weeder=yes` 建筑，只有
自定义数据会走到建筑行。

## 兼容说明

- 负值或越界帧会被跳过或替换为上面的回退，而不是复现 Phobos 的越界 SHP
  索引和 IE。
- 行长度仍来自原版 `GetPipMax` 与显示的 `PIP_ROW_LIMIT`；自定义数据不能
  让 HUD 画出无上限的行。

这些键随其余规则一起保留并跨越存档。开关本身也在保留状态中：Phobos 关闭
时保存的游戏继续使用原版帧，打开时保存的游戏继续使用自定义帧。
