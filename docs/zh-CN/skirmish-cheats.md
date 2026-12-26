---
layout: default
title: "遭遇战作弊码"
lang: zh-CN
---

# 遭遇战作弊码

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

离线遭遇战中，按 **Enter** 或 **Backspace** 打开聊天。输入内容后按 **Enter**，就会在对局中显示出来。较长的消息会随输入分段出现。**Esc** 会取消还留在输入行上的文字。关闭作弊时，本地聊天照样可用。

要用命令，请在开局前到 **遭遇战 → 游戏选项** 勾选 **允许作弊码**。打开聊天，输入完整命令（例如 `/help`），再按 **Enter**。开启作弊后，按 **/** 也会直接打开聊天并带上斜杠。

| 命令 | 效果 |
| --- | --- |
| `/money 10000` | 给当前余额加 10,000 信用点。 |
| `/money` | 切换无限金钱（余额不足时自动补满）。 |
| `/build` | 切换立即建造。 |
| `/build anywhere open` | 切换任意位置建造（`close` 关闭，省略参数则取反）；仍保留占地与地图边界限制。 |
| `/power` | 切换无限电力；和面板的 Infinite Power 是同一个开关。 |
| `/repair` 或 `/autorepair` | 每帧免费恢复己方受损建筑最大生命值的 1%。开启后将取代付费修理。 |
| `/ore` | 切换无限矿石：矿车照常装车，但矿格密度不减少。 |
| `/reveal` | 切换全局可见（持久开图；`/spysat` 是一次性开图）。 |
| `/elite` | 把选中的单位提升到精英（三星）。 |
| `/ai easy` | 把所有电脑切到该难度。 |
| `/ai hard Computer1` | 只切指定电脑；`/ai` 单独使用会列出电脑和当前难度。 |
| `/ai income 150` | 按百分比放大/缩小所有电脑每车矿的收入（25–400%；0 或 100 恢复原版）。 |
| `/spysat` | 为你的阵营揭示一次地图。之后黑幕重置时地形可能再次被遮住。 |
| `/rhino 200` | 在你点击处放置至多 200 辆犀牛坦克。 |
| `/spawn ZEP 100` | 在你点击处放置至多 100 艘基洛夫飞艇。 |
| `/help` | 列出可用命令。 |

`/ai income` 只作用于电脑：人类房屋、被动房屋、使用玩家规则的 Brutal 指挥官和机器人座位的房屋仍按原版结算；低百分比会四舍五入，并保证一车矿至少结算 1 bale。

`/build`、`/power`、`/repair`、`/ore`、`/reveal`、`/elite`、`/ai` 以及不带参数的 `/money` 属于训练器写入：需要**允许作弊码**，会关闭本局录像，网络对局中不可用；`/money <金额>` 仍是会写进录像的作弊命令。`/ai` 会立即改变战斗倍率和按难度索引的 AI 表（机器人座位的房屋仍用玩家的战斗倍率），但当前出兵计时器不重置，下一波兵可能仍按旧节奏到来；从困难降到低档会撤掉 Brutal 指挥官，从低档升到困难不会重新立座。`/ore` 对所有采矿车生效（人和电脑都算），密度为 0 的矿格不产矿。`/reveal` 也接受 `/map`、`/fullmap`；`/build` 接受 `/instantbuild`；`/elite` 接受 `/promote`。

`/spawn` 接受当前规则中的步兵、车辆、舰船、飞机和建筑 ID，包括 mod 新增的单位与建筑。`/spawn` 与 `/rhino` 每条命令都接受 1 到 2,000 个对象。

使用建筑 ID（含围墙与建筑升级）时，会启用与普通建造相同的地基放置光标、占地格网与半透明预览。作弊放置跳过工厂成品、建造范围与迷雾限制，但仍保留地形、坡度、桥梁、占用与地图边界校验；未探索区域也能显示地基预览并放置。第一栋建筑的地基与点击格对齐，其余建筑从周围合适的格子向外铺开。作弊面板的 **Unit Spawner** 在 **BLD** 筛选中列出这些建筑。

要放置一批单位，输入命令并按 **Enter**。你可以先移动镜头找到位置，再**左键点击战场**生成队伍。舰船请点水面。放置前**右键**或按 **Esc** 可取消。再次打开聊天同样会取消待放置的队伍。生成从所点的格子开始，向周围合适的格子铺开，并报告放得下多少单位。无论你玩哪一方，这些单位都属于你的阵营。`/money`、`/spysat` 与 `/help` 在按下 **Enter** 后立即生效。

作弊码默认关闭。该勾选框保存到 `VERA.INI` 的 `[VERA] SkirmishCheats=`，且只对离线遭遇战生效。录像会重放你用过的作弊码。

## 本地 JSON-RPC 端口

作弊面板的 **General** 页有 **LOCAL RPC** 区域，提供 **Start RPC** / **Stop RPC** 按钮。启动后监听仅限本机的 `127.0.0.1:0`（系统分配空闲端口），面板上会显示地址与端口；包含本次随机 token 的完整 URL 写入 `logs/cheat-rpc-url.txt`，并打印到终端。该 token 即访问凭据，停服时会删除该文件。在 `VERA.INI` 中设置 `[VERA] CheatRpc=yes`，即可在进入离线作弊对局时自动启动。

关闭作弊面板不会停服；退出对局或失去离线作弊资格时会自动停服并清空待处理请求。联机、回放与观战一律拒绝。端口开放的是与面板相同的离线作弊能力：写入走同一套权威入口与门控，因此录像类 `SkirmishCheat` 动作可重放，训练器动作会关闭本局录像。

典型应用场景：

1. **实机调试**：让 agent 直接从运行中的对局读取游戏内状态（`match.get_state`、`match.get_houses`、`match.get_entities`、`match.get_catalog`），无需截屏或读内存。
2. **对接直播平台**：通过 Twitch.tv、Bilibili.com 的弹幕/礼物中间件，观众发言或触发礼物时往游戏里放单位、建筑或加钱。
3. **agent 直接干预对局**：让 LLM / agent 通过面板同款作弊动作主动介入对局，与玩家互动。

外部通过 `POST /rpc` 发送 JSON-RPC 2.0 请求，并在 `Authorization: Bearer <token>` 或 URL 查询参数 `?token=<token>` 中携带 token。先调用 `rpc.capabilities` 可获取完整方法清单：

| 方法 | 用途 |
| --- | --- |
| `rpc.capabilities` | 列出方法与参数格式 |
| `match.get_state` | tick、地图尺寸、本地玩家、阵营摘要、选中单位 |
| `match.get_houses` | 阵营详情（资金、电力、单位构成） |
| `match.get_entities` | 可按 `owner`、`category`、`type_id`、`limit` 过滤 |
| `match.get_catalog` | 当前规则中可刷的单位与建筑 ID |
| `cheat.add_credits` / `cheat.set_credits` | `{"amount": 整数}` |
| `cheat.spawn` | `{"type_id": "GAPOWR", "count": 4, "x": 30, "y": 28}`；省略 `x`/`y` 为基地出兵 |
| `cheat.set_flag` | `{"toggle": "infinite_money", "on": true}` |
| `cheat.trainer_action` | `{"action": "heal_all"}`（另有 `veteran_all`、`promote_selected`、`superweapons_ready`、`reveal_map_once`） |

```json
{"jsonrpc":"2.0","id":1,"method":"match.get_state","params":{}}
{"jsonrpc":"2.0","id":2,"method":"cheat.spawn","params":{"type_id":"GAPOWR","count":4,"x":30,"y":28}}
{"jsonrpc":"2.0","id":2,"result":{"placed":4,"requested":4,"type_id":"GAPOWR"}}
```
