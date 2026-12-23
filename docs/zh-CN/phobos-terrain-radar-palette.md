---
layout: default
title: "地形对象的小地图颜色与自定义色盘"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 地形对象的小地图颜色与自定义色盘

`MinimapColor=` 是 Phobos 的规则键：写了它就会为本局打开扩展开关，开关关闭时地形对象保持原版小地图颜色。`Palette=` 是从地形类型自己的 ART 段读取的键，段里声明了就用它，与其他 Phobos ART 键一致；零售 ART 没有地形段声明该键，因此原版数据仍用气候色盘。

## 小地图颜色

```ini
[SOMETERRAINTYPE]         ; TerrainType，rules.ini
MinimapColor=12,34,56     ; R,G,B，可选
```

`CellClass_CellColor_TerrainRadarColor @ 0x0047C065` 用 `MinimapColor` 替换原版雷达单元格颜色的两个分量。VERA 用该颜色绘制整个地形对象所在的单元格。Phobos 会在读取颜色之前跳过 `RadarInvisible=yes` 的类型；VERA 的雷达目前不对地形对象判定 `RadarInvisible`（见残差），这类对象仍会按其 `MinimapColor` 绘制。该键保存在处理后的类型上，也投影到每个存活对象，因此地形对象被移除后单元格会回到地形颜色。

`MinimapColor=` 的值无法解析时保留上一次的值；整局 Phobos 关闭时（启动设置或 `[General] Phobos=no`）不读取该键；缺省时使用原版地形对象的小地图颜色 200,200,160。

## 自定义色盘

```ini
; art.ini
[SOMETERRAINTYPE]         ; TerrainType，段名为该类型的 Image
Palette=MYTERRAIN         ; 基名，不带 .pal，也不带三位气候后缀
```

`TerrainClass_Draw_Palette @ 0x0071C2BC` 把绘制色盘换成该类型的 `PaletteFile`；Phobos 通过 `TerrainTypeExt::PaletteFile.Read(..., "Palette")` 从 ART 读取它。这个名字是传给 `ColorScheme::GeneratePalette` 的基名，游戏会补上三位气候后缀和 `.pal`，所以温带下 `Palette=MYTERRAIN` 读取 `MYTERRAINTEM.PAL`。VERA 按同样方式解析：`MYTERRAIN` + 气候后缀 + `.pal`。

文件缺失时保留原版气候色盘或矿石色盘，与 Phobos 的开发者警告和空色盘行为一致。

## 残差

- Phobos 会用所属 House 的颜色方案给自定义色盘做明暗转换（`pPalettes->Items[colorSchemeIndex]->LightConvert`；墙格取墙主 House，否则取当前玩家）。VERA 不做 House 颜色方案的明暗转换，因此期待该着色的色盘会以未映射的颜色绘制。现有气候色盘同样没有这一步。
- 色盘在构建 overlay 图集时只加载一次。对局中重新读取 rules 或 ART 不会重建它，直到图集重建；Phobos 会在 INI 读取时重建 `Palette`。
- Phobos 在应用 `MinimapColor` 之前先判定 `RadarInvisible`，因此 `RadarInvisible=yes` 的地形类型不会用到自定义颜色。VERA 的雷达只按占用判断地形对象单元格，尚未对地形对象判定 `RadarInvisible`，所以这类对象仍会按原版或自定义颜色绘制。原版颜色在引入该键之前就有同样的缺口。
- Phobos 用 `Nullable` 规则读取器读 `MinimapColor`，`<default>` 会把先前的值清回原版颜色；VERA 的读取器接受同样的清除写法，但只保留最后一次规则层读取的结果，与其他 Phobos 可空键一致。
- 每个地形对象的颜色在创建时从类型复制并随存档保存；这一功能之前的存档没有该字段，迁移按“无键”填充，因此这些对象在设置了 `MinimapColor` 的新规则下仍显示原版颜色，直到重新放置或重新生成。Phobos 从类型实时读取，没有这个差异。

这两个键都只影响显示；字段随规则与地形对象保留以便读档，但不进入模拟配置哈希。