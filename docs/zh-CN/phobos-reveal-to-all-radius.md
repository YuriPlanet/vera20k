---
layout: default
title: "可选的 Phobos RevealToAll 半径"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 可选的 Phobos RevealToAll 半径

`RevealToAll=` 建筑在建成时会给当前玩家揭示一片圆形区域。原版的半径固定取
建筑的 `Sight=`，这个键可以单独指定：

```ini
[NAIRON]                 ; rulesmd.ini，BuildingType
RevealToAll.Radius=2     ; 整数，单位为格；默认取 [BuildingType] 的 Sight
```

原版在 `0x446816`（`BuildingClass::Place`）与 `0x4ADE55`（`sub_4ADCD0`，
房屋视野重走）调用 `UpdateSight(0, 0, 1, PlayerPtr, 0)`，半径 0 表示“自行
计算”。Phobos 把半径参数换成
`BuildingTypeExt::RevealToAll_Radius.Get(pType->Sight)`
（`src/Ext/BuildingType/Hooks.cpp`）：写了值就用该值（不再叠加高度加成），
没写就传原始 `Sight=`。`UpdateSight` 在半径恰好为 0 时仍按原逻辑计算
（`0x0070B0A6`）。圆形范围是游戏本体的 256 点圆，不是同名泰伯利亚之日
标志的 8 点圆。

这个键是 Phobos 的规则读取，因此键本身就会选择 Phobos，除非
`[General] Phobos=no`、Phobos 设置为 Off，或总开关关闭
（[开关说明](phobos.md#the-phobos-switch)）。与 Phobos 的
`BuildingTypeExt` 一样，它只对 `BuildingType` 读取；写在单位或步兵节里的
同名键既不生效，也不会选择 Phobos。

## VERA20K 的实现位置

- `rules/object_type` —— BuildingType 读取（`RevealToAll.Radius`，经
  `phobos_read` 读取的 `Nullable<int>`）与按类型保存的值。
- `sim/world/house_sight.rs` —— `RevealToAll=` 揭示及重揭示时传给
  `UpdateSight` 的半径，按 `RuleSet::phobos()` 门控。

## 残留差异

- **即使没写键，Phobos 也会替换原版揭示。** Phobos 总是传
  `pType->Sight` 这个非 0 半径，因此 Phobos 开启时，`RevealToAll=` 建筑的
  揭示不再获得原版半径 0 路径计算的高度加成与老兵视野缩放。触发：任何
  Phobos 游戏里处在高地、或属于老兵房屋的该类建筑；效果：圆形范围就是
  原始 `Sight=`；频率：该建筑每次建成揭示与重揭示；风险：原版会显示的
  格子仍然被遮住。这是 Phobos 自身的行为，平地、无老兵的测试观察不到。
- 半径就是传给 `UpdateSight` 的值，因此负数不会揭示任何格子；负数的原生
  地图遍历没有单独执行验证。
- 存档保留已登记的揭示范围（含半径），对应原生 `+0x254`/`+0x260` 缓存，
  释放时按该范围回收。
