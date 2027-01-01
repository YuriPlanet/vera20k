---
layout: default
title: "建造上限组"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 建造上限组

本功能在每个构建中都会运行，仅在 Phobos 参与对局时读取这些键。它可以让多个
TechnoType 共享同一份建造上限。

```ini
[General]
BuildLimitGroup.ContentIfAnyMatch=false            ; 布尔值
BuildLimitGroup.NotBuildableIfQueueMatch=false     ; 布尔值

[TechnoType]
BuildLimitGroup.Types=GI,ZEALOT                    ; 组内的 TechnoType
BuildLimitGroup.Nums=10                            ; 单个总值，或逐类型上限
BuildLimitGroup.Factor=1                           ; 每个实例占用的上限值
BuildLimitGroup.ContentIfAnyMatch=                 ; 按类型覆盖全局布尔值
BuildLimitGroup.NotBuildableIfQueueMatch=          ; 按类型覆盖全局布尔值
BuildLimitGroup.ExtraLimit.Types=FACTORY           ; 拥有后提升上限的类型
BuildLimitGroup.ExtraLimit.Nums=10                 ; 每个额外单位提升的上限
BuildLimitGroup.ExtraLimit.MaxCount=3              ; 每种额外单位最多读取几个（0=不限）
BuildLimitGroup.ExtraLimit.MaxNum=100              ; 提升后每项上限的最大值（0=不限）
```

- `BuildLimitGroup.Types` 列出共享上限的类型，`BuildLimitGroup.Nums` 给出
  上限。实际检查使用待建造类型自己的 `BuildLimitGroup` 配置；两个列表都
  非空时该组才会生效。
- 按原版约定，`Types` 只声明组内成员：需要受上限约束的类型要写 `Nums`。
- `Nums` 只有一个数值时，所有成员的 `拥有数量 * Factor` 累加到一个共享
  总数中；多个数值时与 `Types` 按位置一一对应，每个成员使用自己的上限。
- `Factor` 默认为 1，表示每个实例占用多少上限（例如枪兵 1 人口、狂热者
  2 人口）。统计成员拥有数量时不会把 `DeploysInto`/`UndeploysInto`
  部署伙伴额外计入。
- `ContentIfAnyMatch` 默认为 false。`Nums` 有多个数值时，设为 true 时任一
  成员的“拥有数量 * Factor”达到其对应上限（待建造成员还会计入新单位的占用）
  就视为整组达到上限；为 false 时只有所有成员都满足各自的上限条件才视为达到
  上限。
- `NotBuildableIfQueueMatch` 默认为 false。设为 true 时订单中的等待单位也
  计入上限，达到上限后会移除多余等待订单；为 false 时忽略等待订单，只计算
  实际存活单位（包括正在工厂中制造的活动单位），因此等待订单会一直保留到
  实际数量达到上限后才清理。这两个布尔值都可以在 `[General]` 设全局默认值，
  并在具体 TechnoType 上覆盖。
- `ExtraLimit.Types` 与 `ExtraLimit.Nums` 按拥有的额外类型实例扩充上限：
  `MaxCount` 限制每种额外类型最多读取的实例数，`MaxNum` 限制扩充后的每项
  上限。建筑升级类型按已安装的升级数量统计。
- 队列清理只移除等待中的订单，不会删除或重置工厂里正在制造的活动单位及
  其生产进度，因此对应类型工厂数量变化不会导致生产进度异常重置。

这些键出现在游戏数据中时会开启 Phobos；Phobos 关闭时它们不起作用。写过
配置块或全局布尔值非默认时，会通过独立的标记区段进入多人规则摘要。