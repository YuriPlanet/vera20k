# AI 基地建造键

Phobos 改变电脑方部署机动建造车、重设基地中心、放置建造场和连接围墙方式的 `[AI]` 开关（`Ext/Rules/Body.cpp`、`Ext/BuildingType/Hooks.Placing.cpp`）。零售数据不含这些键，因此零售局仍按原版运行。

| 键 | 默认 | 效果 |
| --- | --- | --- |
| `AIAutoDeployMCV=` | yes | 已拥有建造场的电脑方让机动建造车留在 Guard，不再部署（`UnitClass_Mission_Guard_AIAutoDeployMCV @ 0x740A11`，`NumConYards > 0` 时跳过 `0x740A50`）。 |
| `AISetBaseCenter=` | yes | 设为 `no` 时，拥有一个以上建造场的电脑方再部署时不写基地中心、不重跑 `RefreshBuildOptionsAfterDeploy`、不重新集结（`UnitClass_TryToDeploy_AISetBaseCenter @ 0x739889`，`NumConYards > 1` 时跳过 `0x73992B`）。 |
| `AIBiasSpawnCell=` | no | 拥有一个以上建造场的电脑方把基地中心改到离出生点最近的存活建造场（`HouseClass_AIHouseUpdate_CheckAIBaseCenter @ 0x4FD538`）。单人战役忽略；距离平方超过 131072 的建造场不改变中心。 |
| `AIForbidConYard=` | no | 该方不再放置 `ConstructionYard=yes` 建筑：节点被标记为已放置且不再重试，建造失败（`0x42EB8E`、`0x4451F8`），计划继续执行下一步。电脑方因此也不再维修建造场（`0x00450630` 的自动维修起点 `0x004506B2` 被跳过；低信用出售仍会发生）。 |
| `AINodeWallsOnly=` | no | 电脑方只在起点格属于同类型围墙基地节点时才自动连接该方向的围墙（`0x5885D1`、`0x5887C1`）。 |
| `AICleanWallNode=` | no | 八格邻域内没有 `ProtectWithWall=yes` 建筑的围墙被拒绝放置，其围墙节点被移除（`0x4451F8`，失败路径 `0x4454E6`）。 |

每个键都是 Phobos 输入：文档写了其中一个，`[General] Phobos=` 就会打开（见 [Phobos 开关](phobos.md)），因此不需要启动参数，也不依赖编译特性。

## 说明

- `AISetBaseCenter=no` 跳过整个 `0x7398D9..0x73992B` 段，包括 `0x739920` 处的 `GatherWhenMCVDeploy=` 重新集结钩子。
- `AIForbidConYard=yes` 是建筑行为而非停产：建造仍消耗时间，后续计划步骤照常推进。
- `AINodeWallsOnly=` 只约束一轮连接的起点：该方放下第一格填充后，其余方向照旧放行。
- `AICleanWallNode=` 只检查八格邻域内任意建筑的 `ProtectWithWall=`，不区分所有者。
- `AIBiasSpawnCell=` 在场景启动时读取出生点。该出生点不进入玩家存档布局，读档后保留存档里的基地中心，不会重新偏置。

## 联机

这些键位于规则 INI 中，因此联机规则摘要及其 `rules` 文件部件已经能在两局不一致时点名文件和变化的 `[AI]` 段，不需要单独的设置项。附带这些键的 mod 只能与同样读取它们的游戏同局。
