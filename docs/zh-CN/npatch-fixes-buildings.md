---
layout: default
title: "NPatch 建筑与经济修复"
lang: zh-CN
---

# NPatch 建筑与经济修复

属于 NPExt 缺陷修复链的一部分；见 [NPatch 功能与 NPExt 修复](npatch-features.md)。

## 建筑放置、建造、经济与传感器

- #2930（NPExt 条目 53）：选中建筑的环半径（`GetSensorRange @ 0x004566B0`）不再查询 `SensorArray=`——`SensorArray=yes` 的建筑回落到其普通武器射程半径，而不再绘制 `CloakRadiusInCells=`。隐形发生器分支保持原生行为。
- #2953（NPExt 条目 17）：海军工厂的集结点只接受已解析的水面格。原生 `SetRallyPoint`（`0x00443860`）在两栖区解析点击，于是该区内的陆地格被接受，舰船搁浅。被拒绝的点击仍播放集结点提示音，而开局船坞若偏移格是陆地则没有集结点。
- #2965（NPExt 条目 6）：被拒绝的 `UndeploysInto=` 转换（`BuildingClass::Mission_Selling @ 0x00449C30`，Unlimbo 退款尾部 `0x0044A16B..0x0044A176`）会随建筑一起删除从未放置的 limbo 单位。原生保留它，于是它的 `Add_Tracking @ 0x004FF700` 计数持续计入 ShortGame 的 BaseUnit 总和，失败闸门（`HouseClass::Update` `0x004F8E92..0x004F8F77`）也就从不宣告被清空的房屋失败。这是 #2965 的一部分：拆解已在出售的船坞是另一处 VERA 与原生之间的差距。
- #2966（NPExt 条目 34）：`CanBeOccupied=` 建筑在红血及以下拒绝所有进入者，包括所有者（`BuildingClass::CanBeOccupiedBy @ 0x00457CE0`，`IsRedHP` 位于 `0x00457D8F`），于是从战斗碉堡放出、被自家房屋弄到红血的步兵再也无法重新进驻。在 NPatch 下建筑自己的房屋豁免；其他房屋仍被拒绝。
- #2971（NPExt 条目 95）：由 MultiplayPassive 房屋拥有的科技建筑（`NeedsEngineer=`）会跳过 Grand_Opening 的 Idle18 + Active3..6 填充，而夺取时重跑 `Grand_Opening`（`BuildingClass::ChangeOwner`，`0x00448CEF`）会在非被动房屋拥有它后填上这些空槽。原生在首次开启时就填充（`0x0044632E..0x00446374`），没有所有权分支，于是场景放置的无主油井也会出油。为真实房屋放置时保留原生填充；交还给被动房屋的建筑保留现有槽位。
- #2978（NPExt 条目 18）：棱镜支援链行走（`0x0044B357..0x0044B4BD`）拒绝处于 body 状态 0 的塔（Building+534），于是未完工的塔在基地建设期间不再贡献光束。正在出售的塔处于同一状态，也会被拒绝。
- #2972（NPExt 条目 12）：玩家建造的 `SensorArray=` 建筑在开启时就会盖上 `SensorsSight=` 与 `DetectDisguiseRange=` 圆圈，尽管处于 Construction 任务；limbo 只移除这份盖下的沉积。原生 `AddSensorArrayAt @ 0x00455820` 拒绝生效中的 Construction 任务（已建成的 NAPSIS 仍持有的任务），而移除时又重读了当前所有者与有符号的 `CloakRadiusInCells=` 字节，留下负的边缘计数并抹掉夺取者的覆盖。建造者在被夺取后保留自己的圆圈（原生所有者不对称，残留）。此开关开启时，Ares 的计数传感器槽位不在此路径内。
- #2960（NPExt 条目 71）：工业工厂不折扣有机 VehicleType（海豚、乌贼）。原生 `TechnoTypeClass::Cost_Of`（0x00711F00）按 RTTI 选择 UnitsCostBonus 槽位，没有有机分支，于是 `FactoryPlant` 也乘了它们；NPatch 保留国家的 `Cost*Mult`，去掉工厂系数。
- #2954（NPExt 条目 49）：仍在建造中的战争工厂（`Building+534` 为 0）会扣住已完成的载具而不放出。原生 `Factory_AI` 只管生产开始，出口（`BuildingClass::Exit_Object @ 0x00443C60`）与传送带的 `PLACE` 尾部没有建造准入，于是载具离开未完工的工厂进入自己的占地并卡住。扣留只覆盖 `WeaponsFactory=` 生产者；克隆缸、医院、兵营、运输与增援出口保留全部原生准入，手动 `PLACE` 也会把完成对象留到之后的出口。
