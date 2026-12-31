---
layout: default
title: "战役系列"
lang: zh-CN
---

# 战役系列

每个战役系列都放在 `campaigns/<series>/campaign.ini`。每关指定一张地图，还可以设置规则、角色、路线和要带入下一关的状态。多名玩家可以共同指挥一个阵营，也可以各自担任不同的角色。

用 `asset campaign-check` 可以直接跑一个关卡，无需开房。想一起玩，可以开局域网房间。互联网房间还需要大厅支持。普通 **战役** 菜单读取游戏的 `battlemd.ini` 战役列表。

[键参考](campaign-manifest-keys.md) 列出每一节可接受的取值、默认值与读取位置。

## 从一关开始

先从这个系列结构开始。

```text
campaigns/broken-line/
  campaign.ini
  maps/opening.map
```

```ini
[Stage Opening]
Map=maps/opening.map
```

房间里的所有玩家默认共同控制地图 `[Basic] Player` 指定的阵营，共享单位、建筑和资金。作者自检仍然模拟一名玩家。

无需修改地图。如果本关要求两到四名玩家，在 `[Stage Opening]` 下设置 `MinPlayers=2` 和 `MaxPlayers=4`。要限制为单人，设置 `MaxPlayers=1`。

`campaign.ini` 以 UTF-8 保存，大小不超过 64 KiB。分号开始注释。节名、键名、关卡 ID、角色 ID、分支 ID 以及 House ID/House 引用（`[Roles]` 与 `[Grants]` 中）都按 ASCII 忽略大小写比较。ID 使用 ASCII 字母、数字、下划线与连字符。地图路径相对于系列目录，使用正斜杠。清单与其地图都必须落在系列目录内。使用普通文件名，不要盘符、上级目录段，也不要 `CON`、`COM1` 之类的 Windows 保留设备名。

标题解析依次使用完整区域代码、基础语言，最后是 `Title`。例如 `Title.zh-CN` 先于 `Title.zh`。设置列表按解析出的标题排序。所有翻译都放在同一份清单里。清单摘要包含注释与换行，房间会把它与地图的精确 SHA-256、以及展开 include 之后的地图摘要一起比对。

## 运行作者自检

```text
asset campaign-check campaigns/broken-line/campaign.ini Opening 120 --ra2-dir "/path/to/Yuri's Revenge"
```

参数是关卡 ID 与一个正帧数。工具会加载作者地图并核对每个被引用的阵营，在普通难度与固定种子下运行该关，再从诊断录像重建并检查每一个请求的帧。结果是 JSON，含 `stage`、`manifest_sha256`、`map_sha256`、`checked_frames` 与 `final_state_hash`。每个目的地都要跑一次自检，帧数取该关实际能到达的长度。

清单错误会给出文件、节、键、行号与修复建议。遇到 **grant names an undeclared role**，用点号前的部分对照 `[Roles <id>]`。阵营未知时，核对地图实际的 `[Houses]` ID。房间提示文件不一致时，比较两个摘要，再检查地图引用的 INI。最后开一场 LAN 对局，验证实际的角色选择、过场与路线投票。

## 增加角色与第二关

示例中的开场与终章地图，`[Houses]` 里都要有 `Americans` 与 `Russians`，两关各坐两名玩家。玩家能到达的每个目标关卡，都要补上对应角色。

```ini
[Campaign]
Title=Broken Line
Title.zh-CN=断线

[Stage Opening]
Map=maps/opening.map
Title=Breakthrough
Title.zh-CN=突破
MinPlayers=2
MaxPlayers=2

[Roles Opening]
Lead=Americans
Support=Americans

[Grants Opening]
Lead.Russians=FullControl
Support.Russians=UnitsOnly

[Rules Opening]
NetworkDiplomacyBriefing=Yes

[Routes Opening]
Coast=Finale

[CarryOver Opening]
Globals=Yes
Countdown=Yes
House.Americans=Credits,Difficulty
House.Russians=Credits

[Stage Finale]
Map=maps/finale.map
MinPlayers=2
MaxPlayers=2

[Roles Finale]
Lead=Americans
Support=Americans
```

`Lead` 与 `Support` 对其主阵营 `Americans` 拥有完整权限。`Lead` 还能对 `Russians` 下达战术指令与需要完全控制的命令；`Support` 可对该阵营下达战术指令。额外授权只属于该关卡的那个角色；终章若也需要，就在 `[Grants Finale]` 里再声明一次。

结算界面用目标关卡的标题标注每条分支。内置 **重试** 使用当前关卡及其收到的继承数据。`Retry` 这个名字保留给当前关卡；省略它即使用内置动作。要让路线出现在 **继续** 下面，换一个分支 ID。闭环可以重访某一关，并应用其出发记录。

`Globals`、`Countdown` 与 `MapStage` 接受布尔值，默认 `No`。`House.<id>` 接受 `Credits`、`Difficulty`，或两者用逗号分隔。每个接收地图都必须包含所继承的阵营 ID。它的 `[Basic] CarryOverMoney` 缩放带入的资金，`CarryOverCap` 给出上限。用 `CarryOverMoney=100%` 与 `CarryOverCap=-1`，可把带走的全额加到目标阵营的预算。接收地图设 `TimerInherit=Yes`，才会接收保存的倒计时。

### 规则覆盖

设置 `NetworkDiplomacyBriefing=Yes`，即可在 **外交** 下显示任务简报与只读的角色、权限摘要。简报写在地图的 `[Basic] Briefing`，或场景在 `MISSIONMD.INI` 里的简报。地图文本里用 `@` 换行。

## 安装并开房

把系列放到游戏目录或当前模组的 `campaigns/<series>/` 下。每位玩家需要相同的游戏构建、规则与战役文件。保留目录结构，包括地图引用的任何文件。两处都有同名系列时，由当前模组提供。

1. 创建局域网房间。模式列表中会显示已安装的战役和自定义系列。直接选择已安装的战役和地图即可，无需提取地图或编写 `campaign.ini`。
2. 选择关卡和难度。**共享阵营** 表示所有玩家共同控制 `[Basic] Player`。设有角色时，可为多人选择同一角色，共享其阵营和权限。`+` 表示已有其他玩家担任该角色。房间会优先分配空闲角色，多出的玩家自动加入第一个角色。开局前请检查分配结果。
3. 房间就绪后开始。缺少角色、文件不一致，或人数超出关卡限制，都会让对局无法开始。如果在关卡开始前启动被取消，例如有一台电脑无法加载，房间会带着相同的关卡、难度和继承状态重新打开，房主可以再次开始。

互联网房间需要 WOL 大厅公告 `campaign_rooms`，并在准入、开局与向观战者转发时带上战役选项。大厅提示战役房间不可用时，改用 LAN。[联机参考](../en/Networking.md#multiplayer-campaign-rooms)

角色可以获得对其他阵营的战术权限。作者可以把只读简报与角色概览加到游戏内的 **外交** 按钮。**角色** 列只给玩家用；连接级观战者没有角色，也不占关卡名额。若房主在普通大厅行里安排了旁观者，开局前先清空这些行；有 **观战** 动作时从那里加入。

游戏内过场可以把对局挂起，直到玩家到达同一点。在线时，若有玩家掉线，其他人等待约半分钟后继续，该玩家返回后会追上进度。结算界面上，**重试** 从该关的入口记录重开。**其他路线** 轮流显示可用目的地。**继续** 为显示的目的地投票，并带上出发关卡选定的状态。结算投票中的每位玩家必须选择同一动作；在线时不等待掉线的玩家。投票期间观战者可以离开。

<a id="replay-a-played-stage"></a>
## 回放打过的关卡

使用与录像匹配的游戏构建和资源。把地图留在录像记载的 `campaigns/<series>/` 路径下。诊断录像包含准入的角色、授权与继承数据，以及过场挂起期间使用的模拟输入。

```text
vera20k --replay replays/session.json --ra2-dir "/path/to/Yuri's Revenge"
vera20k --replay-verify replays/session.json --ra2-dir "/path/to/Yuri's Revenge"
```

第一条命令打开回放。第二条不需要窗口或大厅连接即可核验，并打印终局状态哈希。无头核验器使用原版规则。游戏提示版本不兼容时，重新录一份诊断录像。[诊断回放格式](../en/Networking.md#diagnostic-replays)
