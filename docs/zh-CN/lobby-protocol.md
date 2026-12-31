---
layout: default
title: "VERA20k 大厅协议 v4"
lang: zh-CN
---

# VERA20k 大厅协议 v4

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

仅接受 HTTPS JSON。认证使用 `Authorization: Bearer <token>`；令牌、中继票据和数据包密钥绝不能写入日志。名称由 ASCII 字母、数字、`_` 或 `-` 组成，长度 1–24 字节，在活动会话中唯一，且不区分大小写。请求体最大 64 KiB、最多嵌套 64 层，并须在 5 秒内到达；单个玩家最多同时有 4 个、单个网络最多 8 个请求体正在传输，超出的 POST 返回 429 `rate_limited`。没有请求体的请求从不等待正在传输的请求体。每个 JSON 字符串和属性名都必须是合法 Unicode；在创建事件或持久状态之前发现的孤立代理项会被拒绝，而不是替换掉。

`POST /v1/sessions` 精确接受 `{nickname,protocol:4,password?,remember?,sign_in_token?}`，返回 `{player_id,nickname,token,expires_at,features?}`；若运营方设置了欢迎语，还会返回 `motd`：这是游戏在大厅聊天中逐行打印的文本，每个 `\n` 一行。没有它，游戏不打印任何欢迎语。`features` 列出协议 4 之外的大厅能力；游戏只提供其中列出的项：`visit_lobby`（[访问大厅](#visiting-the-lobby)）和 `campaign_rooms`（下文的 HostOptions `campaign`）。游戏通过[登录请求头](#sign-in-headers)说明自己是什么、能做什么。

每个条目都会获得新的随机玩家 UUID 和 Bearer 令牌。`expires_at` 是大厅时钟的 Unix 秒级时间戳，过期只由它决定；0.3.6 之前的游戏需要该字段，并会拒绝其本地时钟判定为过期的会话。仍活动的名称会返回 409 `name_unavailable`；输入同名永远不会顶替该会话。账号名称只能用密码或记住的登录信息登录；没有账号的名称则以访客身份进入（[账户](#accounts)）。访客的区域设置、好友和中继准入计数属于该玩家身份，并在注销或过期时随会话一起删除。空闲的大厅访问在 120 秒内没有请求或流确认后过期；已准入的玩家在网络中断期间，只要其所在对局还有另一名未完成的玩家在线，就能保留会话；否则可静默 10 分钟，直到明确完成/离开或对局/会话生命周期结束。之后进入的玩家会获得新身份和空的偏好设置。旧的 `POST /v1/accounts` 返回 426 `upgrade_required`。

失败的请求返回 `{error:{code,message,phrases?,retry_after?}}`；消息不得回显凭据。`retry_after` 随耗尽速率预算的 429 一起返回（准入限制见下文）。游戏向玩家展示的拒绝（登录、账户、版本、大厅已满或繁忙）也会把消息放入 `phrases`，与大厅行（`chat`）相同。客户端会把 426 的 `message`（纯文本，最多 160 个字符）连同下载页链接展示给玩家（vera20k.org；旧版本链接到 GitHub），因此它应写明玩家需要的版本；旧客户端只显示固定一行。426 还会让已发布的游戏重新检查更新，并在下一次空闲主菜单中提供较新版本，即使玩家此前跳过。运营方因维护关闭登录时，`POST /v1/sessions` 返回 503 `maintenance`，并附带运营方的一行 `message`（最多 160 个字符），客户端用它替代“无法连接”文本；其他 503 表示大厅不可用。已登录玩家保留其会话。大厅客户端（对局之外）如果事件轮询失败约一分钟，会告知玩家连接已丢失并停止轮询；下次登录时会先注销旧会话。

HTTP 路径保留 `/v1`。登录要求 `protocol:4`，其他值都会得到 426 `upgrade_required`。中继票据是 Wire 版本 2，中继数据报信封是版本 3，每跳 4 字节 MAC 下的纯文本（`services/relay/README.md`）；大厅能力与中继 Wire 版本相互独立。`GET /health` 报告 `protocol:4`。`GET /v1/stats` 不需要 Bearer，返回 `{online,in_game,open_games,games_24h,games_total}`：活动会话数、正在对局中的会话数、可加入的游戏房间数，以及最近 24 小时内开始的对局和历来累计的对局。它不指名任何玩家或房间，每个地址（IPv4 地址或 IPv6 /64）每分钟限 30 个请求，同一答案在 10 秒内服务所有读者。

`POST /v1/commands` 接受 `{request_id,after,operation,payload}`。请求 ID 在会话内唯一，重试是幂等的：重试发送同一负载；若大厅已提交的请求 ID 被换用另一个负载，则以 409 `request_conflict` 拒绝；被拒绝的请求不记录任何内容。响应和 `GET /v1/events?after=<cursor>` 返回 `{events:[{sequence,kind,payload}],cursor}`。序列在会话内递增。即使响应重复，事件在逻辑上也只出现一次。`GET /v1/channels?kind=0|41` 返回 `{kind,channels}`。`kind=41` 列表会略去房主游戏版本与调用方不同的游戏房间（[登录请求头](#sign-in-headers)）。大厅中的游戏每 5 秒（此前为 30 秒）请求一次 `kind=41` 列表和 `GET /v1/matches`，并每 53 秒请求一次 `kind=0`。客户端每秒最多轮询一次。响应最多包含 256 个事件和 256 KiB 的 UTF-8 JSON。命令自身的事件排在未读事件之后，放不下时留到下一次响应。被拒绝的命令不带任何事件：收到 409（例如 `stale_revision`）的客户端会立即轮询，以获知错过的内容。

`GET /v1/events/stream?after=<cursor>` 使用 WebSocket 升级和 Bearer 认证（无升级时返回 400），从 `after` 起，把与文本帧相同的回复推送出去——一旦请求、确认或过期新增了事件就推送。帧从流的最后一帧继续，因此可能重复命令答复已送达的事件，或出现得比它更晚；游戏保留较新的光标，并丢弃已拥有的事件。`revision` 在每个房间重新计数，因此客户端按 `sequence` 判断 `options` 是否已过时。流唯一的消息是 `{"ack":<cursor>}`，每 15 秒一次（每分钟最多 60 条）：它算作一次请求，用于空闲过期，并会收到一帧答复，没有新内容时为空。会话的较新流会以 4000 `replaced` 关闭较旧的流；如果某个流的请求现在会失败，则以 4000 加上该状态码（4401、4409 等）和错误码作为原因关闭。原生游戏使用流，在没有流时轮询，并在 5 秒后重连，逐步加倍到 5 分钟；浏览器构建则轮询。外部启动器启动的游戏从不使用流，并在 `timing_confirmed` 之后每分钟轮询一次，因此其服务在回复中以 `relay_renewed` 回应 `renew_relay`。

关键历史限制为每个会话 1,024 个事件/2 MiB；过期的光标会显式失败，而不是静默丢弃状态。聊天、区域设置和好友观察有单独的尽力保留预算：64 个事件/128 KiB，且不能驱逐关键事件。选项和每位玩家的选择/就绪/地图观察会合并为同一房间内的最新状态。序列出现间隙是允许的；空回复在完全排空后会把光标推进到已丢弃的软事件之后。只有真正驱逐关键历史才会使光标过期。`logout` 可以单独释放其已认证的空闲会话（即使光标丢失或过期），并返回 `{events:[],cursor:0}` 而不排空历史。其命令模式、Bearer 检查、速率限制和活动对局拒绝仍然适用；其他操作保留光标屏障。客户端在丢弃历史已过期的会话之前，会先用现有 Bearer 尝试注销。

频道：`{id,kind,max_users,users,tournament,flags,game_flags,ping,name,ex_info}`。`id` 由大厅自身分配；大厅会忽略 `create` 和 `advertise` 中的 `id`——0.3.6 起的游戏不发送它，旧游戏发送空值，因此在那里它仍是可选的。`kind` 在聊天中为 0，在游戏中为 41。服务端根据房间设置 `flags`，绝不依据创建者：游戏设有密码时为 256，客户端将其显示为锁，并在加入前询问密码；否则为 0。来自 `create` 和房主 `advertise` 的 `max_users`（1–30）是房间的加入上限，绝不会低于当前成员数；超过上限的加入会以 `room_full` 失败。游戏宣传其房间能容纳的最多人数，包括玩家和观战者：即房主的“最大玩家数”，当前版本游戏的房主还会在房间中以“房间大小”修改它并重新广播，最多为房间三十行减去其 AI，关闭观战者时不超过座位数。房主会先给新来者一个空座位，然后是最后一个 AI 的座位，最后是观战者的位置；其大厅把每个房间列为 `users`/`max_users`。房主执行 `kick` 并带 `keep_out:true` 时，会按账户和名称（不区分大小写）将该玩家挡在房间外五分钟：其 `join` 会以 403 `room_kept_out` 失败，客户端在停留大厅期间会显示加入禁令的文本。其他字段只是展示元数据，不构成权限。`name` 唯一标识一个频道，以兼容现有 shell。

成员：`{player_id,name,flags,squad,clan_name,clan_tag}`。标志位 0 表示频道所有者，位 1 表示语音；客户端会加上自己的本地位 32768。服务器根据已认证的成员身份设置身份和标志，绝不依据用户负载。唯一的公共聊天频道是 `name:"Lob_41_2"`（`id:"public"`），现代 UI 显示为 VERA20K Online，旧版 UI 显示其原版名称 German Bunker。除下文“快速匹配”外，其他聊天频道既不列出也不可加入；游戏房间仍可通过 `kind:41` 获得。

命令及其有效负载：

| 操作 | 负载 |
| --- | --- |
| `join` | `{channel:<channel name>,key}` |
| `create` | `{channel:<Channel>,key,ranked?}` |
| `leave` | `{}` |
| `visit_lobby` / `end_visit` | `{}` ([Visiting the lobby](#visiting-the-lobby)) |
| `logout` | `{}` |
| `options` | `{options:<HostOptions>}` |
| `choices` | `{row,slot:<SkirmishLocalSlot>,observer}` |
| `ready` | `{ready,revision,version,rules_digest,map_digest,effective_map_digest,staging_digest}` |
| `map_status` | `{status,revision,version,rules_digest,map_digest,effective_map_digest,staging_digest}` |
| `advertise` | `{channel:<Channel>}` |
| `start` | `{users:[name],revision,version,rules_digest,effective_map_digest,staging_digest}` |
| `finish` | `{match_id,back_to_room?,result?,winners?,ended_ago?,network_quality?}` |
| `relay_ready` | `{match_id}` |
| `latency_ready` | `{match_id,pings:[{source_index,round_trip_ms}]}` |
| `renew_relay` | `{match_id}` |
| `watch` / `renew_watch` / `unwatch` | `{match_id}` ([Watching](#watching)) |
| `map_upload` | `{digest,byte_length,offset,data,resource?}` |
| `chat` | `{text,to:[name],action,visit?}` |
| `ping` | `{}`（不改变任何内容；启动器用它获取未读事件） |
| `locales` | `{names:[name]}` |
| `set_locale` | `{locale}` |
| `buddies` | `{}` |
| `add_buddy` / `remove_buddy` / `locate` | `{name}` |
| `kick` | `{name,keep_out?}` |
| `ladder` | `{names:[name]}` |
| `balance` | `{}` |

`chat` 会到达发送者所在房间的其他成员；带 `visit:true` 时到达其访问的大厅成员；带 `to` 时只到达其中点名的成员（按精确名称）。`to` 未点名任何在场者时，命令仍算成功。在房间外会以 409 `not_in_room` 失败；房间已过大厅阶段时以 409 `match_active` 失败；[快速匹配](#quick-match)的聊天只发给匹配机器人。游戏以 `chat` 加 `to:[name]` 向玩家发送传呼（`/page`、`/reply`、传呼对话框），名称取自其房间或所访问大厅的列表；若玩家不在任何列表中，或正处于对局中，游戏会把传呼显示为失败，且不发送任何内容。

HostOptions 是 `{launch,map_metadata,vacancies,observer_row,cooperative_difficulty,seed}`。槽位的 `color_index` 对原始颜色为 0–7，观战者为 8，游戏的[额外大厅颜色](skirmish-colors.md)为 9–30；大厅原样传递 0–255。

生成地图会附加 `random_map:{start_staging,preview:{source_sha256,byte_length}}`。`start_staging` 是规范的原生 `W` 记录：最多八个起点时为 37 个数字；9–30 人的随机地图，在第八个起点之后每个起点再加 4 个数字，上限 2048 字节。早于此类地图的大厅会拒绝超过 37 个数字或 512 字节的记录，返回 400 `invalid_options`；`staging_digest` 是该记录的小写 SHA-256，创作地图则为空字符串。

合作房间会附加 `cooperative_campaign`，即房主的战役记录，作为游戏的 `C0` 文本（最多 512 字节，以 `C0,` 开头）；访客会先应用它，再应用携带它的选项。其他模式省略该字段。多人战役房间会附加 `campaign`，即创作的房间记录（[多人战役房间](Networking.md#multiplayer-campaign-rooms)），仅在提供 `campaign_rooms` 的大厅上使用；该大厅会在房间修订、开局和 `watch_started` 中保留它。没有该功能时，游戏会拒绝在线战役房间；战役房间选项若收到 400 `invalid_options`，会将其关闭，直到下次登录。

`launch` 是 `SkirmishLaunchSession` 现有的 serde 表示（包括其人类行、AI 行和启动选项）。游戏的测试会保持 `tests/fixtures/lobby/` 为最新：`options.json` 保存房间选项，即游戏在其达到的限制下发送的形式；`start_staging.json` 保存 `W` 记录，并注明游戏是否将其用于对应种子的容量；`game_contract.json` 保存可选设置速度，以及各自对应的 FPS 和地图块大小。

大厅要求 `launch.pre_fill_house_roster`，因为访客会先解码它，再从各行重建。大厅在 `launch.options.game_speed` 中接受设置速度 0–6 和 VERA 的 8。较旧的大厅可能转发其他速度，当前访客会以“无效更新”行拒绝。`launch.options.teams` 是 VERA 房间的 Teams 数量，为 2–15 的可选整数，Teams 关闭时游戏会省略它。早于 Teams 的大厅会以 400 `invalid_options` 拒绝携带它的选项；此时房主的游戏会关闭 Teams，在房间中说明，并在不带该字段的情况下重新发送选项。若选项点名已不在房间中的玩家，则返回 409 `player_not_in_room`，Teams 保持原样。早于 Teams 的游戏在设置 Teams 时无法读取房主选项，会显示“无效更新”行；但该房间的玩家版本本就不同，因此无法开局。

`launch.options.auto_balance` 是 0.3.2–0.3.4 房主的“自动平衡”设置，开启时为 `true`，关闭时省略；这些游戏只在带有 Teams 数量时发送它，当前游戏从不发送。`launch.options.queue` 是 VERA 房间的加入队列，按名称列出等待座位的房间观战者（具有 `Observer` 角色的人类），先到先得、每人一次、最多 30 人；无人等待时游戏省略它，有座位空出时房主的游戏会让第一人入座。早于该字段的大厅会以同样方式拒绝；此时房主的游戏会停止在该房间排队，说明后重新发送选项；若大厅仍拒绝，再关闭 Teams。

`launch.options.host_rules` 是 VERA 房间采用的规则：`{terrain_deformation?:true, superweapon_limit?:2..20, building_production_queue?:true, personal_rules?:<base64>}`，对应房主的地形变形、超级武器限制和建筑生产队列。`personal_rules` 是房主 `VERARULES.INI` 的标准 Base64，最多 8,192 字节（10,924 个字符），来自该文件退役前的游戏；当前游戏从不发送它，并会拒绝带有它的房间。某项关闭时游戏省略该项，全部关闭时省略整个对象；每位玩家的对局会用这些规则替代其自身规则。

早于超级武器限制的大厅会拒绝携带 `superweapon_limit` 的选项；此时房主的游戏会关闭该限制，说明后重新发送选项，并保留其他规则。早于建筑生产队列的大厅会拒绝携带 `building_production_queue` 的选项；由于此类大厅可能会列出对局，房主的游戏只要携带该字段的选项被拒，就会关闭队列，说明后重新发送选项，且优先于其他调整。早于房间规则的大厅会以同样方式拒绝；此时房主的游戏会放弃房间规则，说明后重新发送选项，然后停止排队；若大厅仍拒绝，再关闭 Teams。`watching` 是房间的观看设置，取 `off`、`delayed` 或 `live`（[观看](#watching)）。早于该字段的大厅也会同样拒绝；此时房主的游戏会关闭观看，说明后重新发送选项，且先于其他调整。只有针对最新且仍未变的房间发布、在观看列表上出现新的 404，才能取消不受支持的设置。会列出对局的大厅已理解这些字段，因此它的拒绝会保留房间设置。

`map_metadata` 是 `{display_name,player_capacity,official,byte_length,digest,source_sha256,effective_digest}`。旧版 INI 的 `digest` 仍不同于对物理地图字节取小写 SHA-256；在线 `map_digest` 协议比较的是 `source_sha256`。`effective_digest` 和 `effective_map_digest` 比较完成适用包含扩展后解析出的对局地图，因此相同的根字节无法掩盖不同的本地依赖。游戏在持有已验证地图副本之前，其协议携带地图状态 0、空的 `map_digest` 和 64 个零作为 `effective_map_digest`（0.3.5 及更早版本发送的是未验证副本的摘要）；大厅只检查其形状，因为 `start` 只比较状态为 1 的成员的地图摘要。`vacancies` 是 `open`、`closed`、`observer` 或 `waiting` 的数组。网络地图的显示名称保留旧版 Windows 标点，并须符合大厅的 256 个 UTF-8 字节且不含控制字符。接收方从已认证玩家解析自己的 `launch.local_player_index`，绝不使用房主的。`slot` 使用 `SkirmishLocalSlot` serde。

选项只由房主创作；服务会递增 `revision`，并在实质变更时清除访客的就绪状态。访客的 `choices` 会清除该访客的就绪状态。未变的选项不会发给任何人，因此启动器回应每次选择时都会换一个 `seed`；对局的种子来自 `game_started`。开局至少需要两名参与游戏的参与者，按实际 `launch.opponents` 的 AI 行计算。房主可以选择 AI 对手并单独开局；只有 `ai_player_count` 而没有 AI 行是不够的。AI 玩家可以在观战者观看时进行游戏；有两个或更多 AI 时，房间中的每个人都可以观看。地图的 `player_capacity` 必须容纳每支玩家部队及每个 AI。选择同一编号出生点的玩家只算一次，随机出生点分别计算。合作模式仍保留两个任务位置。启用 Teams（`launch.options.teams`）时，每个有人或 AI 的队伍以及每支没有队伍的部队各需一个出生点。房主的游戏会在发布前检查此限制；超出时，它会告诉房主地图太小，并且不发布任何内容。早于此限制的大厅会以 `invalid_options` 拒绝超出地图容量的选项，并以 409 `not_ready` 拒绝同时有观战者和 AI 的开局；早于纯 AI 对局的大厅会以 409 `not_ready` 拒绝所有人都在观看的开局。`start.users` 恰好包含规范的人类名称（包括观战者），绝不包含 AI 行。

事件类型和负载：

| 类型 | 负载 |
| --- | --- |
| `joined` / `created` | `{channel:<Channel>,members:[Member],visit?}` |
| `channel_left` | `{}` |
| `room_reopened` | `{channel:<Channel>,members:[Member]}` |
| `member_joined` | `{member:<Member>,visit?}` |
| `member_left` | `{name,visit?}` |
| `host_changed` | `{member:<Member>, channel:<Channel>}` |
| `options` | `{revision,options:<HostOptions>}` |
| `choices` | `{from,row,slot,observer}` |
| `ready` | `{from,ready,revision}` |
| `map_status` | `{from,status,revision}` |
| `chat` | `{from:<Member>,text,private,action,sent_at,ansi?,quick_match?,phrases?,visit?}` |
| `game_started` | `{match_id,revision,version,rules_digest,seed,users:[{player_id,name,flags,source_index}],relay:<RelayGrant>}` |
| `start_confirmed` | `{match_id}` |
| `timing_confirmed` | `{match_id,pings:[integer],relay:<RelayGrant>,ranked?}` |
| `relay_renewed` | `{match_id,relay:<RelayGrant>}` |
| `watch_started` | `{match_id,revision,version,rules_digest,staging_digest,seed,tournament,quick_coop,users:[{name,flags,source_index}],options:<HostOptions>,pings:[integer],delay_seconds,playing_since,ranked?,relay:<WatchGrant>}` |
| `watch_renewed` | `{match_id,relay:<WatchGrant>}` |
| `map_available` | `{digest,byte_length,resource?}` |
| `start_rejected` | `{message,phrases?}` |
| `locales` | `{locales:[{name,locale}]}` |
| `buddies` | `{names:[name]}` |
| `located` | `{channel:<Channel or null>}` |
| `kicked` | `{channel:<Channel>,user:<Member>,by:<Member>}` |
| `ladder` | `{season,records:[{name,points,os,rank,wins,losses,disconnects}],high_scores:[{name,points,rank}]}` |
| `balance` | `{teams:[{name,team}]}` |
| `error` | `{code,message}` |

加入或创建频道时会离开原来的频道：`channel_left` 与随后的 `joined` 或 `created` 会一起到达；只有当一次响应已满时，后者才会留到下一次响应。因此，客户端应先读完收到的所有事件，并确认该玩家没有尚未得到答复的加入或创建请求，再把离开房间的玩家带回公共大厅。

`chat` 事件的 `sent_at` 是服务发送该事件时的 Unix 秒时间。游戏会按玩家本地时间，在聊天大厅的每一行前显示它。

大厅自己写的行（来自通知发送者 `VERA20k` 和对局机器人的 `Info` 行）也带有 `phrases`：该行是一组句子 `{key,values?}`，其中 `text` 是各句英文以空格连接的结果（对局机器人行则为第一个词 `Info` 之后的文本）。客户端会把每个句子显示为其语言文件中的 `VERA:Lobby<key>`，并用 `values` 填充 `{name}`；若缺少某个键、句子点名的值在其短语中不存在，或短语或连接后的文本超过 2048 个 UTF-8 字节（聊天上限），则显示 `text`。值可以是字符串、数字、短语、读作“a、b 和 c”的 `{and:[value]}` 列表，或读作“a、b、c”的 `{unit:[value]}` 列表；两种连接方式由语言文件给出。值中含有 `count` 的短语，采用其语言对该数字给出的复数形式。键及其英文位于 `src/i18n/vera20k.en.ini` 的 `VERA:Lobby` 条目中；大厅新增的键需要在那里提供英文行。版本发布后，键的值和含义保持不变，若需更改则使用新键：0.3.6 之前的游戏会把句子点名、但短语中缺失的值显示为其 `{name}`，而所有游戏都会把缺失的键显示为 `text`。运营方通知不携带 `phrases`：若运营方已翻译，它们会以会话语言显示。

`start_rejected` 的 `message` 是英文。0.3.6 起的游戏会匹配大厅发送的四条消息：`A player left before the game started.`、`A player cancelled the game start.`、`A player could not connect to the gameplay relay.` 和 `A player could not complete the peer latency check.`，并按玩家语言显示各自的内容；对于中继消息，若服务已接受该游戏的 `relay_ready`，则显示为另一名玩家的游戏无法到达服务器，否则显示为其自己的游戏无法到达服务器。其他任何消息（包括改写过的）都会显示“对局无法开始”的通用行，旧游戏中的每条消息都如此。因此，大厅在接纳 0.3.6 起的游戏时，会保持这四条消息不变；`tests/fixtures/lobby/start_rejected.json` 列出了它们。

连接超时的开局还会指出是谁拖住了它：此时每个游戏的 `start_rejected` 都携带 `phrases`，其中一条 `StartNotConnected` 包含 `{names:{and:[name]},count}`，即其游戏从未发送 `relay_ready` 的玩家；因此每个游戏都会在自己的行后点名相同的玩家。已经放弃该次开局启动的游戏，会把这些名字作为单独一行显示在房间聊天里；若它已离开房间，则加入它为下一次聊天保留的行。在延迟检查中超时的游戏不点名任何人：游戏只有为每个对等点计时后才会发送 `latency_ready`，因此一条损坏的链路会让所有报告都停下。已发布的游戏只读取 `message`。

RelayGrant 是 `{address,ticket,packet_key,payload_key,source_index,ordering_certificate,federation?}`。`address` 是对局中该用户中继的 `IPv4:port`。服务在开局时选定它，此后每次为该对局授权都会点名同一地址；`ticket` 是签名的中继协议票据，以无填充 base64url 编码；`packet_key` 是同样编码的 32 字节。凭据对每个用户和每场新对局都唯一。`payload_key` 是同样编码的随机 32 字节对局密钥，在引导、定时确认和续期期间保持不变。当前客户端会接受它但不使用：对局批次和 DATA 在每跳 MAC 下以明文传输，中继可以读取（`services/relay/bandwidth-compaction/spec.md` §3）。该字段保留在授权中，因此大厅无需改动；删除它是后续工作。`source_index` 是不可变的规范用户索引，取值 0–29。

`ordering_certificate` 是 66 个 base64url 编码字节：`VO1C`、房间 UUID16、源掩码 LEu32、固定 FPS LEu16、到期 LEu64，然后用域 `VERA20k relay ordering certificate v1\0` 对前 34 个字节计算 HMAC-SHA256。若大厅的每个成员构建都能读取中继速率标记，则可改发 67 字节的 `VO2C` 证书：字段相同，之后是一个标志字节（位 0：房主关闭了中继调速；位 1：中继按下文对这场单源对局排序；位 2：连续调速，绝不与位 0 同时出现，仅当中继和每个已准入构建都能读取时才发出；其他位为零），然后用域 `VERA20k relay ordering certificate v2\0` 对前 35 个字节计算 HMAC-SHA256。一场对局的每次授权都携带相同的版本和标志；客户端会拒绝标志不同的续期。签名掩码包含所有人类来源（包括观战者）；AI 没有来源。对于存储的设置 0–6，FPS 遵循启动速度 `[60,45,30,20,15,12,10]`；VERA 的设置 8 选择 90 FPS。设置 7 不是可选的设置速度。`tests/fixtures/lobby/game_contract.json` 列出了游戏自身表中的这些行，中继不接受其他 FPS（`services/relay-protocol` 中的 `FRAME_RATES`）。证书有效期为 24 小时；每个 UDP 控制仍需要一张实时认证的短期票据。中继会把第一份匹配的启动协议绑定到该名单/时钟，并在它仍在等待的每个签名来源都就绪后启动。来源静默 60 秒后、或首个就绪后 3 分钟时，只要还剩两个其他来源，中继就不再等待它；该来源保留席位，之后仍可就绪（中继 README 的“Missing players”）。通过多个中继联合的对局则会被取消。续期保留时间线和批次 ID。

`federation` 仅出现在联合对局中，且在每次授权中都是相同的 base64url 名单：`VO1F`、房间 UUID16、中继数量（2–6），然后是每个中继的 IPv4、LE 端口和 LE 源掩码，接着是每个中继的 nonce16、wrapped32 和 tag32。掩码划分签名来源；若不匹配，中继会以协议不匹配拒绝就绪。`wrapped` 是对局链接密钥与 HMAC-SHA256（中继票据密钥，`VERA20k relay federation wrap v1\0` ‖ room ‖ nonce）异或的结果；`tag` 是 HMAC-SHA256（中继票据密钥，`VERA20k relay federation roster v1\0` ‖ 经掩码的表 ‖ 索引字节 ‖ nonce ‖ `wrapped`）。客户端会原样把它附加到每个 CONFIRM 中；第一个中继负责协调开局。只有每个人类的登录请求都携带标头 `Vera-Relay-Federation: 1` 时，大厅才会联合一场对局；桌面版和浏览器版都会发送该标头（[登录请求头](#sign-in-headers)）。浏览器只通过网关连接到分配给自己的中继，各中继之间直接交换对局数据。只要有一名玩家未发送该标头，整场对局就使用同一个中继。

中继房间会使用新的 `match_id`，复赛也一样。只有当所有当前参与者都同意修订、版本、规则摘要和地图元数据，并且都已就绪后，服务器才发送 `game_started`。客户端仍会执行已认证的 UDP 准入，并在接受开局前验证本地地图、规则和版本。

客户端会在从现有作业所有者发布最终分配的同时，暂存一次“开始”点击；它不会用较早的修订发送 `start`。发布一旦变更，会清除此前所有就绪/地图确认；每位访客的客户端在拿到已验证地图后，会自行接受最终显示的设置——玩家从不手动就绪。只有匹配的选项修订和每份新确认都到达后，暂存的开始请求才会送达服务器。本地的乐观选择在对应房主选项回显之前不会被接受。请求暂存期间，房主的客户端会保持自己的编辑、踢出新来者并忽略 `balance`；访客更改选择、房主踢出访客以及任何离开都会改变选项，从而取消暂存请求，房主离开也一样。被拒绝或超时的开局会释放正常设置界面以供重试，若仍有请求待处理，则不会重新运行分配。服务会继续执行同一套完整协议。

仅有 HTTP 回复永远不会建立 UDP 对等连接。每个客户端只有在已认证的 UDP 准入完成后才发送 `relay_ready`。每个已准入成员确认同一场对局后，服务器发出 `start_confirmed`。随后客户端通过其可靠的 UDP 所有者测量实际的对等往返。每份 `latency_ready` 报告都恰好包含其他每个规范来源一次；服务会把相同的各来源最大值放进 `timing_confirmed` 发给所有人。对于一名人类对战 AI 的情况，没有远程对等点：延迟报告为 `pings:[]`，确认后的各来源计时为 `pings:[0]`。AI 玩家不会获得来源索引或中继凭据。此类对局在本地运行命令：其授权仍携带排序证书（已发布的客户端需要它），但中继会拒绝单来源证书。唯一例外是观看 AI 对局的人：若其房间开启了观看，其游戏在 `POST /v1/sessions` 上以 `Vera-Watch-AI: 1` 登录，且所选中继同时配置了 `watch: true` 和 `ordered_alone: true`，则证书携带 VO2C 标志位 1。中继会为这一来源排序，以便他人观看（[观看](#watching)）。可选的 `ordered_alone` 标志默认为 false；请在升级中继后启用它。房主和观战者的续期保留开局时作出的决定。

此后才开始加载游戏。每个屏障都有 30 秒超时。超时内，客户端在遇到 429、5xx 或无应答时，会用同一请求 ID 重发 `relay_ready` 和 `latency_ready`；单纯的 UDP I/O 错误不会结束准入。初始票据有效 120 秒；定时确认会提供一张新的 300 秒票据，客户端必须在加载前完成认证。对局期间，客户端在票据寿命过半时续期一次，因此最长 150 秒的大厅中断也不会让进行中对局的票据过期。续期按授权接收时刻在运行时钟上计时，该时钟在睡眠期间继续走，而不是用票据到期时间对照本地墙钟；因此若更改授权寿命，就需要更新客户端。服务器会从已认证的冻结成员关系中选定来源，签发新的 300 秒授权，并延长私有对局租约。客户端会在现有套接字上认证替换票据，然后再提升它；游戏/可靠队列保持不变。

V2 中继票据为 98 字节：版本 2 位于 0；对局 UUID 1..17；来源 17；小端到期时间 18..26；随机 nonce 26..42；稳定的不透明玩家 UUID 42..58；小端非零准入代次 58..66；HMAC-SHA256 66..98。票据域为 `VERA20k relay ticket v2\0`；数据包密钥派生使用 `VERA20k relay packet key v2\0`。服务器只在新对局时以事务方式为每个玩家身份递增持久代次，续期时绝不递增。中继只允许该主体最新的代次/对局，驱逐其较旧的成员关系，并在最长 300 秒票据寿命内保留代次下限。取消开局无法利用两个玩家身份累积长期存在的房间。

地图限制为 8 MiB。只有房间所有者可以上传当前选中的物理 SHA-256，且须按连续的 32,768 字节块发送（最后一块除外）。`data` 为无填充 base64url；完全相同的块重试会被接受。上传完成后，服务会先校验哈希，再发出 `map_available`。已认证的房间成员使用 `GET /v1/maps/<source_sha256>?offset=<32768 的倍数>` 接收 `{digest,byte_length,offset,data,complete}`。未完成的上传返回 `map_pending`（409）；选择已变更返回 `map_changed`（409）。只更改名册/设置修订会保留该 blob；地图变更或房间清理会将其删除。

上传/下载有单独的每玩家每分钟 600 个请求预算；普通命令和事件共享每玩家每分钟 600 个。动作限制还会约束：开局每 10 分钟 12 次，中继续期每分钟 12 次，聊天每分钟 30 条且每分钟 24 KiB，房间聊天每分钟 120 条。控制负载限制为每玩家每分钟 4 MiB，房间扇出为每分钟 128 MiB。房间聊天、控制和扇出限制只约束访客，从不约束房间房主。公共频道每分钟接受 300 次加入和 300 条聊天；游戏房间每分钟接受 60 次加入。重新加入当前房间不计费。地图上传/下载字节各有每玩家每分钟 32 MiB 的预算；服务为校验已完成上传而重读的先前块也同样计入。

规范选项限制为 24 KiB，选择对象必须使用精确的规范槽位模式，未知的请求/选项字段会被拒绝。当有 320 个请求待处理时，actor 会以 429 `busy` 拒绝请求；有 160 个待处理 POST 时拒绝 POST；若已解析的待处理请求体将超过 4 MiB，也会拒绝。单个事件最大 64 KiB。

活动会话、访客资料和公共房间成员关系上限为 320，其中访客最多占四分之三，即 240，以保证账号始终能进入。当访客占满时，来自较小网段的新访客会替换最大网段中静默最久的访客（除非该访客正在对局中），否则拒绝（503 `service_full`）。按地址的限制以客户端网络为单位：IPv4 地址，或 IPv6 /64，并以所在 /48 为网段。新访客条目限制为每地址每小时 40 个、全部每小时 640 个，同时仍应用登录和入口限制。一个网段最多可使用这些大厅级预算的十分之一：32 个会话（503 `network_full`）、每小时 64 个新访客条目、每分钟 30 次公共频道加入和 30 条聊天，以及每日 10,000 次翻译中的 1,000 次（见下文）。超出速率预算的请求会得到 429 `rate_limited`，超出大厅总量则得到 `lobby_busy`，并附带 `retry_after`（该预算恢复前的整秒数），同时作为 `Retry-After` 头发送；每日翻译预算耗尽则改回 503（见下文）。一个名称可在 5 分钟内被占用 30 次；被拒绝的进入不计入。这些是服务准入限制，不是游戏计时器。

客户端会校验并安装到本地缓存，保留已安装的地图，并且仍要求用户确认就绪。生成地图会以 `.SED` 字节作为地图传输，并单独传输原生 PCX 预览，使用 `resource:"preview"`（最大 512 KiB）。预览下载使用所选种子的 URL 并附加 `&resource=preview`；响应的 `digest` 指名该预览。两种资源都遵循相同的所有权、有序块、哈希和清理规则。生成容量等于暂存的起点数量（2–30）；观战者只占用传输槽位。开局准入还会比较规范暂存摘要，因此客户端无法在种子字节一致的情况下使用不同的生成起点单元。

服务可以保留一个地图库：由运营方添加的自定义地图，每张按其 SHA-256 只保存一次。玩家从不添加地图；房间上传不会进入该库。当房主选择库中已有的地图（`source_sha256` 和长度相同，不是 `map_metadata.official`，也不是生成地图）时，服务会在任何上传之前发送带有该设置的 `map_available`，成员通过相同的 `GET /v1/maps/…` 块下载。若服务未复制它（约 2 秒内读不到正确副本，或正忙于复制其他地图），则不发送 `map_available`，房主照常上传。房主若收到针对当前地图的 `map_available`，会停止上传；已经发出的上传仍会被接受。其他自定义地图仍像以前一样从房主传给成员。游戏缺少房间地图的成员会先被询问：选择“下载”会获取并保存到 VERA 自己的 `Maps` 文件夹（与其设置同级，绝不是游戏文件夹）；选择“离开”则退出房间。

`GET /v1/library/catalog` 列出每个库地图：`{revision,maps:[{sha256,name,file_name,players,byte_length,header}]}`。`name` 是地图的 `[Basic] Name=`，`file_name` 是其在目录中的文件名，`header` 是地图自身 `[Basic]`、`[Preview]`、`[PreviewPack]`、`[Waypoints]`、`[Header]` 和 `[RandomMap]` 各行的逐字节 base64。任何两个库地图都不能在不区分大小写时共享 `file_name`：若名称会冲突，或名称中已无内容可保存，则以 `-<SHA-256 前 8 位十六进制>.yrm` 结尾。服务会为旧游戏提供小写的 `.yrm` 目录文件名。当前游戏不区分大小写地接受 `.map`、`.yrm` 和 `.mpr`。它们会跳过扩展名不受支持、包含路径、冒号、控制字符、前导点、尾随点或空格、其他 Windows 禁用字符，或使用 Windows 保留名的条目。

目录携带 `ETag: "lib-<revision>-<16 hex>"`，十六进制取自其内容（更早写入的目录为 `"lib-<revision>"`），并对匹配的 `If-None-Match`（无论强弱或为 `*`）返回 304。`GET /v1/library/maps/<sha256>` 下载一张地图，`GET /v1/library/maps?search=<text>&players=<n>&page=<n>` 搜索地图（最新在前，每页 50 张）。目录和下载也响应 HEAD；库存储失败时返回 503 `service_unavailable`。三者都是公开的，搜索按网络限流；服务不会把玩家、会话或地址与地图关联保存。游戏会在玩家进入在线模式或在遭遇战中选择“在线地图”时读取目录，一旦到达便在整个运行期间保留；读取失败会在本次访问中再试一次，并在下次访问时重试。在遭遇战（无需登录）和允许自定义地图的在线房间中，“选择地图”会在其“在线地图”行下列出玩家尚未拥有的每张地图，带星标的在前。所选模组、游戏文件夹或 VERA `Maps` 文件夹中已有的自定义地图，会按长度和 SHA-256 识别，包括玩家改过名的文件。对缺失地图选择“使用地图”会请求下载，校验长度和 SHA-256，并保存到 VERA 的 `Maps` 文件夹，此后它便是适用游戏类型中的普通地图。新文件会保存为 `<stem>.map`；若名称已被占用，则保存为 `<stem>-<SHA-256 前 8 位十六进制>.map`。完全相同的文件保留现有名称和扩展名。

比赛准入与频道成员资格相互独立，会保留到结束/超时。原版风格的 shell 在开局时离开游戏房间，赛后重新加入聊天，并可在其中创建或加入另一场游戏。VERA 自己的房间在对局期间保持加入状态，其 `finish` 设置 `back_to_room: true`。最后一名玩家完成后，仍在房间中且请求返回的玩家会拿回房间：先收到 `room_reopened`（房主优先），再收到 `options`，其中房主设置和所有就绪状态均已清除。完成后未请求返回的玩家会被静默移出。若房主缺席，则由下一位符合条件的房主（见下文）接管。若没有符合条件的房主，或另一个开放房间占用了该名称，大厅会向每个剩余玩家发送 `channel_left`。对局过期时也会以同一事件关闭其房间。每场复赛都是新对局，并配有新的中继凭据。

房主移交：若游戏房间的所有者在开局前离开（主动离开、退出登录或会话过期），在房间中停留最久的玩家会成为房主；前提是仍在房间中的每个游戏都以标头 `Vera-Host-Handover: 1` 登录——游戏在接管房间后会在 `POST /v1/sessions` 上发送该标头。大厅先发送 `host_changed`，包含新房主的成员对象和房间频道，再为旧房主发送 `member_left`，并清除所有就绪状态；按游戏命名规则命名的房间（`<name>'s_game`）会改为 `<new>'s_game`，除非另一个开放房间已使用该名称。

此后，房间会按新房主的版本列出，并保持创建时的排位或不排位状态。房间的选项、地图上传和广播会保留，直到新房主的游戏发布自己的内容。快速匹配房间，或其中有游戏未发送该标头的房间，会以 `channel_left` 关闭。更早的大厅还会在关闭前发送 `error`，代码为 `host_left`；收到它的游戏会把该请求显示为被拒绝。早于房主移交的大厅会关闭每个房主离开的房间。

成员资格、授权、就绪状态、序列历史和空闲过期均由服务器掌握。空闲大厅访问在 120 秒后过期。未完成对局的成员资格在该空闲间隔内仍会保留，只要对局中还有另一名未完成玩家在线（最近 120 秒内有请求或流确认）；否则可静默 10 分钟，直到明确完成/离开或对局/会话生命周期结束；断网不会移除其游戏来源。因此，崩溃客户端占用的名称会在对局中再无他人在线时释放。

更早释放的情况：来自该会话自身网络的登录，会在会话 30 秒内没有请求且没有打开的流时收回其名称——运行中的游戏至少每 15 秒访问一次大厅，因此这样的会话属于已关闭或崩溃的游戏。其对该局会被判定为完成，其 Bearer 返回 401。大厅中断或过载不算玩家沉默：这些间隔从玩家最后一次请求与大厅在 90 秒后第一次请求两者中较晚者开始计算；这 90 秒内大厅既未处理请求，也未运行每分钟一次的警报，或其最近一次 429 `busy` 拒绝。

在线对局进入实际游戏后，其 `finish` 会附加 `network_quality`：这是该游戏对局运行情况的记录，同时也会以 `Network quality:` 写入日志。未能载入的对局也会附加它，以说明哪一部分失败（见下文 `failure`）。结构为 `{played_seconds,catch_up:{episodes,seconds,max_backlog_frames,skipped_draws},network:{gaps,repair_pulls,command_round_trip_ms,max_jitter_reserve_ms,underruns,underrun_wait_ms,max_underrun_wait_ms,link},performance:{tick_ms_p50,tick_ms_p99,fps_p50,fps_p5,unfocused_seconds},pacing:{slowdowns,slowed_by,slowed_seconds},outcome:{desync_frame,reconnects,started,failure,start_hash}}`。

时间单位为秒，名称含 `_ms` 的则为毫秒；`command_round_trip_ms` 为 `{mean,max,samples}` 或 null；`tick_ms_p50`、`tick_ms_p99`、`fps_p50`、`fps_p5` 和 `desync_frame` 可以为 null；`slowed_by` 列出每次中继减速所指名的 House。`started` 表示中继为该对局启动的时钟。`failure` 为 null，或点名在本游戏中结束该对局的错误：`agreement_mismatch`、`start_cancelled`、`modified_retry`、`invalid_cursor`、`refused`、`history_expired`、`invalid_timeline`、`desync`、`unavailable`、`federation_lost`（被标记的对局在中继失去联系后结束）、`absent`（中继十分钟无应答）、`queue_full`、`newer_client_required`、`local_error` 或 `graphics_lost`（本游戏失去了显卡设备）。对局未能在本游戏载入，或载入后未能开始时，则点名失败的部分：`load_map`、`load_rules`、`load_assets`（游戏或模组的资源包）、`load_graphics`、`load_sidebar`、`load_screen`（载入画面）、`load_network`（网络连接，例如其间中继不再应答）或 `load_other`。因另一名玩家的游戏放弃开局而停止载入的游戏报告 `start_cancelled`，与中继取消开局时相同。这时对局并未进行，报告的其余部分只有 `platform`；若游戏当时正要返回自己的对局，还会说明该对局已经开始（`started`）。以后的游戏可能点名其他错误。

一旦中继时钟启动，`start_hash` 为 null；在此之前，它把本游戏向中继提供的每个开局部分（最多 64 个）映射为 16 个十六进制数字，因此同一对局的两个游戏报告会在实际不同的部分上不同：`setup_*` 各部分、`world` 及其自身各部分、`build`、`rules`，以及由能证明它的游戏提供的 `asset_files`（模拟从图片和模型文件读取的内容）。早于这些字段的游戏不会发送它们。

`fps_p50` 和 `fps_p5` 读取的是动态画面的呈现：停留帧之间的画面不会重绘，而它之后的呈现会开启一个新的间隔。`underruns` 统计等待已到期但尚未收到的帧的次数；`underrun_wait_ms` 累加每个等待帧超过截止时间后到达的延迟，`max_underrun_wait_ms` 是其中最长者，不计以重连或追赶结束的等待。`link` 是游戏中继客户端测得的中继跳，结构为 `{rtt_ms_p50,max_up_loss_permille,up_lossy_seconds,up_congested_seconds,rto_timeouts,gaps_repaired_by_push,max_arrival_jitter_ms}`（`rtt_ms_p50` 可为 null）；没有中继跳时为 null（`services/relay/adaptive-transport/spec.md` §10.1）。较旧的游戏不会发送这三项中的任何一项，因此服务读取报告时须兼容有无它们。

在地图加载完成前就被大厅取消的对局，以及由本机计时的单人对局，都没有该数据。启动器在本大厅的房间中启动的对局（[`[Relay] Room`](spawn.md#online-rooms)）以同样方式发送报告；使用启动器自有对局服务的对局不发送。返回进行中对局的游戏只报告追上进度之后的部分，并把这次返回计入 `reconnects`。服务可以为运营方保留报告，但不含玩家姓名或地址；无法读取的报告会被丢弃，对局仍会正常结束。若服务拒绝该字段，游戏会在不带它的情况下再次发送同一 `finish`。`tests/fixtures/lobby/network_quality.json` 是游戏发送的报告样本，所有字段均已填充，并由游戏测试保持最新。

`POST /v1/translate` 需要 Bearer，精确接受 `{text,target}`，返回 `{text}`：即把 `text` 翻译为 `target`，语言标记如 `en` 或 `zh-Hans`。回复开头可以有一段该语言的短括号注释，说明译文来自哪种语言。当该来源语言也是翻译目标之一时，回复还可携带 `source`（该语言的标记）；客户端会隐藏 `source` 与 `target` 相同的译文。`text` 不能为空白，最多 2048 个 UTF-8 字节，即聊天上限。客户端只有在玩家选择加入后才翻译收到的聊天，并始终保留原文可见。若部署没有翻译器、模型调用失败或耗时超过 10 秒、已有 8 条消息在等待模型时又来新消息，或每日翻译预算（服务总量或某网段份额，见上文）耗尽，则返回 503 `translation_unavailable`；不支持的目标返回 400 `invalid_request`。每位玩家每分钟最多请求 60 次。成功回复按 `target` 和 `text` 缓存 24 小时；同一条消息在翻译期间的其他请求会共享一次模型调用。翻译从不等待或延迟房间命令。

`GET /v1/match/resume?match_id=<UUID>` 需要 Bearer，且该玩家须有自己未完成的对局。它返回 `{match_id,cursor,relay}`，并为现有来源/代次和当前 shell 光标签发新的短期票据。这样可在不跳过游戏内容的情况下恢复已过期的大厅事件光标：错过的命令仍可从中继的完整日志取得。它共享现有的续期动作预算；不能创建成员资格或更改对局身份。

`POST /v1/admin/notice` 适用于操作员，而不是玩家：其承载者是部署的 `ADMIN_KEY`。如果键长度不超过 32 个字符，则返回 404 `not_found`；丢失或不同的持有者返回 401 `unauthorized`。它共享每个地址每分钟 120 个请求的登录入口限制。 `{text,minutes}` 设置当前通知，替换任何较早的通知：最多 2048 UTF-8 字节的非空白文本，保留 1–10080 分钟，以及可选 `translations`：`{<tag>:text}` 最多 40 个 BCP 47 标记，每个文本在相同的限制内，其中每个会话获取其 `Vera-Language` 的文本。 `{minutes:0}` 单独清除它。两者都返回`{notice,delivered}`：通知`{id,text,sent_at,expires_at}`或`null`，以及有多少个会话一次收到它。通知是来自 `{player_id:"00000000-0000-0000-0000-000000000000",name:"VERA20k",flags:1,squad:0,clan_name:"",clan_tag:""}` 的普通公共 `chat` 事件，其 `sent_at` 是其设置时间。公共频道或未启动的游戏房间中的会话在设置时会收到；其他人会在下一次加入公共频道时收到它，直到它过期。每个会话都会收到一次通知。登录拒绝 `VERA20k`，无需使用 409 `name_unavailable`。

`POST /v1/admin/welcome` 采用相同的承载、答案和入口限制。 `{text}` 将登录响应携带的欢迎设置为 `motd`：最多 2048 个 UTF-8 字节的非空白文本，可选 `translations` 作为通知。 `{text:null}` 清除它。两者都返回`{welcome}`、文本或`null`。 `POST /v1/admin/maintenance` 采用相同的承载：`{text}`，一行最多 160 个字符，带有可选的同类 `translations`，关闭登录，`{text:null}` 打开它们。

浏览器网关（`tools/wasm/gateway`）会以自己的地址发送玩家的请求。它可以用 `Vera-Client-Address` 标明玩家地址，并同时提供 `Vera-Gateway-Key`（部署的 `GATEWAY_KEY`）；大厅随后会按该地址计算这次请求的每地址限制。若 `GATEWAY_KEY` 不足 32 个字符，或提供的键不匹配，则指定地址会被忽略，改按请求自身的地址计数。网关若以短于 32 个字符的键启动，会拒绝启动。网关以该键、且不带 `Vera-Client-Address` 时，可自行读取大厅知道的 relay（`POST /v1/gateway/relays`，见 `tools/wasm/gateway/README.md`）。运营者在大厅运行期间添加的 relay，只有在网关表示会转发到那里之后，才会分配给其玩家。

在登录时标明版本的客户端（[登录请求头](#sign-in-headers)），若版本早于 0.2.7，会以 426 `upgrade_required` 被拒绝；早于该版本的客户端无法通过中继的自适应传输（UPLINK，`services/relay/README.md`）进行游戏；未标明版本的客户端不受此限。中继兼容性会接纳该下限起的每个发布版本，`tools/relay_compat.py` 中的 `OLDEST_ADMITTED` 必须与之相等。

若会话版本早于 `https://downloads.vera20k.org/latest.json` 中的 `version`（大厅最多每 10 分钟读取一次），则每有一个更新的发布版本，它就收到一条聊天行，点名两个版本，因为对局只在相同版本之间开始（`ready`、`start`）。这条行像通知一样到达：在公共频道或尚未开局的游戏房间中立即到达，否则在下次加入公共频道时到达。其短语键 `NewRelease` 会让游戏像收到 426 一样重新检查更新。`latest.json` 还会给出该发布版本的 `build`，即其多人构建（[构建检查](Networking.md#build-check)），来源是记录该信息的发布版本（`.github/release/downloads.md`）。若会话处于该发布版本，但登录时标明的构建不同，也会以同样方式收到一行 `NotRelease` 并带 `version`：它的游戏并非该发布版，因此只能与同一构建的玩家一起玩。

若会话仍通过好友的对局或其名称加入另一个版本的游戏房间，则每位成员都会收到来自通知发送者的一条 `chat` 行，点名两个版本（`VersionMismatch`）。版本相同时，该行不点名构建：若 `latest.json` 给出了该版本的 `build`，而两个游戏中只有一个拥有它，则把另一方玩家说成不在发布版上（加入玩家用 `ReleaseMismatch`，房主用 `HostReleaseMismatch`）；否则说明加入玩家的构建与房间不同（`BuildMismatch`）；两者都带 `name` 和 `version`。若因其中一个游戏未标明构建而无法判断，则当某成员的 `ready` 或 `map_status` 标明的版本与房主不同时，房间会收到一次带两个协议 `version` 字符串的 `VersionMismatch`——这样的房间无法开局。

若房主构建上的某成员 `rules_digest` 与房主不同，房间会收到一条点名该成员的线（`LobbyRulesMismatch`，只带 `name`）。大厅会立即比较加入玩家的文件与房主的文件，因此一旦该成员和房主都针对房间设置发送了 `ready` 或 `map_status`（每个游戏在设置到达时都会发送），该成员就会被点名。使用生成地图（`random_map`）时，双方还必须都报告 `map_status` 1：在此之前，其游戏只点名规则，不含地图。在每位成员都答复之前，大厅只会追加这类线，且房主被点名时不追加：尚未答复者可能同意任一方。全部答复后，按 `start` 的比较方式处理：若房主构建上的其他所有玩家共享同一个 `rules_digest`，且人数为两个或更多，而房主的不同，则该线改为点名房主（`LobbyHostRulesMismatch`，同样只带 `name`）；否则点名每个规则不同的玩家，因此只有一个其他玩家时就点名该玩家。于是，在其余玩家表明房主规则才是异类之前，最先不同者会被点名。玩家只有在不再被点名后（规则已匹配，或线在房主与其他玩家之间移动），或离开房间后重新加入时，才会再次被点名；设置变更导致每个游戏重发协议不会触发。

若两个游戏都在登录时标明了相对原版游戏的更改（`Vera-Changes`，见下文），则该线改为说明差异。它以 `LobbyRulesDifferFromHost` 或 `LobbyHostRulesDifferFromOthers`（只带 `name`）开头，与房主比较；若点名的是房主，则与第一个其他玩家比较，其他玩家都共享其规则。随后 `LobbyOnlyHas`（`name`、`changes`）列出只有被点名玩家拥有的更改，`LobbyOnlyHostHas` 或 `LobbyOnlyOthersHave`（`changes`）列出只有另一方拥有的更改。若双方都没有对方缺少的项，则 `LobbyBothHave` 或 `LobbyAllHave`（`name`、`changes`）点名双方都有但副本不同的项；或由 `LobbyNoChangesNamed` 说明 VERA 在双方都未点名任何更改，因此差异来自已安装的游戏文件。`LobbySameRulesToStart` 结束该线。`changes` 是 `LobbyChangeMod`（`name`，模组标题）、`LobbyChangeIniRoots`、`LobbyChangeAresOn`、`LobbyChangeAresOff` 和 `LobbyChangeFiles` 的 `and` 列表；`LobbyChangeFiles` 含 `count` 和 `files`（最多六个文件名的 `unit` 列表），剩余数量由 `LobbyMoreFiles` 带 `count` 表示。若另一方具有不同设置或没有该设置，则模组或 Ares 设置算作不同；文件名比较忽略大小写；若另一方未更改任何文件，则被点名一方 `count` 中的每个文件都算不同。没有对应键的游戏会显示英文 `text`。VERA 会以红色显示这些线以及上面的版本和构建线来标出文件差异警告；早于它的游戏则按大厅其他行显示。

公共频道的每次 `join` 都会在 `joined` 之后，向加入会话发送一条来自通知发送者的 `chat` 行。该行说明在线人数：公共频道中、游戏房间中、正在游戏、正在其版本上进行快速匹配搜索的会话，以及其他位置。它还会计入列表因另一个版本而略去的游戏房间；当列表中没有该会话可加入的游戏房间时，它会说明如何开始游戏。

## 登录请求头 <a id="sign-in-headers"></a>

游戏会在 `POST /v1/sessions` 的请求头中说明自己是什么、能做什么；每个头都是可选的：大厅会忽略缺失或格式错误的头，以及它不认识的旧头。

- `Vera-Version: <MAJOR.MINOR.PATCH>`：其版本。已发布的游戏会在 `User-Agent: VERA20k/<version> multiplayer-client` 中给出该版本；缺少此头时，大厅会读取该名称；浏览器无法设置 User-Agent。
- `Vera-Build: <build>`：其 `ready` 和 `map_status` 携带的协议 `version`（[构建检查](Networking.md#build-check)），由 1–128 个 `0-9A-Za-z.:_+-` 字符组成；同一版本的两个构建（两个 nightly，或一个 nightly 与发布版）不会共享它。
- `Vera-Language: <tag>`：其玩家的语言，为两或三个字母、最多三个子标签的 BCP 47 标签，如 `zh-CN`。运营方的欢迎、通知和维护消息若由运营方撰写，会以该语言显示：先找该标签的译文，再找其纯语言（`zh`），再找该语言其他区域的译文，最后回退到运营方的 `text`；缺失或格式错误的标签也使用 `text`。
- `Vera-Changes: <百分号编码 JSON>`：游戏相对原版游戏所做的更改，房间规则行会点名这些更改。对象含 `mod`（模组标题）；启动规则启用 Kratos 时可带 `kratos: true`，启用 Phobos 时可带 `phobos: true`；`ini_roots: true` 表示 VERA.INI 指定了其他 Rules、Art、AI、模式名单或地图目录文件，或其他 theater 后缀，或开启了 [RA2 模式](ra2-mode.md)；`ares`（`on` 或 `off`，即玩家的 Ares 设置，用于决定打开哪个游戏：除非所选模组本就挂载 `ares.mix`，否则为 On；只有此类模组或规则中含 Ares 键时才为 Off）；以及 `files`，含 `count`（游戏文件夹中会改变网络所比较规则的至多 32 个文件名，共 `count` 个）。未更改的项省略；原版游戏为 `{}`。文本为 1–64 字节的合法 UTF-16，不含控制或格式字符（如双向覆盖）；`count` 至多 65535，整个头至多 8192 个字符；大厅会整体忽略格式错误的头。
- `Vera-Quick-Match: 1`（[快速匹配](#quick-match)）、`Vera-Host-Handover: 1`（房主移交）、`Vera-Watch-AI: 1`（[观看](#watching)）和 `Vera-Relay-Federation: 1`（RelayGrant 的 `federation`）表示它能做什么。浏览器网关会原样转发游戏所声明的功能（`tools/wasm/gateway/server.mjs` 中的 `FORWARDED_HEADERS`）。

两个游戏都会在双方都标明构建时比较构建，否则比较版本。当双方都标明所比较的值且值不同时，它们处于不同版本：它们永远无法一起开局，因此彼此都看不到对方的游戏房间或可观看对局。快速匹配只配对比较值相等的游戏；两个都未标明任何值的游戏视为相等。

<a id="room-list-summaries"></a>
## 房间列表摘要

公共游戏房间列表（`kind=41`）和每个列出的可观看对局还可以携带 `room_summary: {map?, teams?, forming?, observers?, computers?}`。大厅根据房主发布的选项和当前成员关系推导房间数据；进行中的对局使用其冻结选项。这些字段仅用于显示；客户端在创建或广播时绝不发送它们。

`map` 指名地图。`teams` 按队伍编号顺序列出每支队伍占用的座位数，计入参与游戏的人类和 AI。例如 `[0,4,0,4]` 表示第 2 队 4 人、第 4 队 4 人；空数组表示已知的混战。`forming:true` 表示开放房间仍在设置中；若同时带有部分队伍计数，列表会显示“队伍组建中”，列表下方的详情显示已占座位。缺少队伍数据会使布局未知，包括敌对队伍分配共享起始 House 的设置。`observers` 统计已入座的人类观战者，`computers` 统计 AI。远程观战者仍保留在现有的 `watchers` 字段中。旧客户端会忽略额外的摘要；在旧大厅或回滚环境中，新客户端使用其已有的原始地图和占用信息。没有摘要的观看列表仍可在对局本身上提供已入座观战者和 AI 的数量；这些计数不确立任何队伍分配。

## 进入大厅 <a id="visiting-the-lobby"></a>

VERA 游戏房间的成员在开局前可以 `visit_lobby`：他们会同时加入公共大厅并留在房间中，房间照常运行（聊天、选择、就绪、房主变更和开局仍会到达他们）。他们会收到公共大厅的 `joined` 并带 `visit:true`；大厅其他成员则会像任何加入一样收到 `member_joined`。访问期间，公共大厅的 `chat`、`member_joined` 和 `member_left` 会以 `visit:true` 到达访客，而访客带 `visit:true` 的 `chat` 会发往大厅而非房间。`end_visit` 会离开大厅（大厅收到 `member_left`，访客无感）；离开房间、加入或创建另一个房间、退出登录、会话过期，以及房间的 `start`（在其 `game_started` 之前）也会如此。被踢（`kicked`）或房间关闭（`channel_left`）时，访客会留在公共大厅作为其频道；关闭事件属于房间。大厅不再列出的访客会在 `kicked` 后收到 `channel_left`，且不在任何频道中。重复 `visit_lobby` 会再次应答 `joined`；快速匹配房间（即使已首次开局）或已过大厅阶段的房间会拒绝它（409 `room_busy`）。早于该功能的大厅不会在登录的 `features` 中列出 `visit_lobby`，并会把该命令当作未知命令拒绝。`locate` 指名访客所在的房间，而不是大厅。

## 观战 <a id="watching"></a>

大厅中的玩家可以观看正在进行的对局。其游戏会从中继命令流的第一帧开始运行，然后在玩家之后延迟一段时间跟随。观战者不属于对局：它没有来源，不向对局发送任何内容，玩家的游戏也永远不会知道它存在（中继 README，“观战者”）。

`GET /v1/matches` 返回 `{matches:[{match_id,name,map,mode,players,observers,computers,since,names:[name],watchers,max_watchers,delay_seconds,room_summary?}]}`，即调用者可以观看的对局。这些对局须由两个或更多人类参与，且至少一人在玩（观战者的游戏跟随玩家）；或者，对以 `Vera-Watch-AI: 1` 登录的调用者，只有 AI 在玩而所有人都在观看（此时观战者的游戏占用第一个观战者座位），且仅当其证书带有 VO2C 标志位 1 时允许一名人类；此外还须开启观看、房间无密码、中继允许观战者进入、处于调用者版本（如 `kind=41` 列出房间），且调用者不参与其中。氏族房间、生成地图和原版合作任务永远不会列出：观战者的游戏尚无法重建按小队拆分玩家的开局、来自房主地图种子的开局，或原版合作战役的开局。提供 `campaign_rooms` 的大厅可以列出创作的战役对局：其 `watch_started` 选项保留 `campaign` 记录，观战者的游戏会用它对照自己已安装的系列。`name` 是房间名；`map`、`mode`、`players`、`observers`、`computers` 和 `since`（开始游戏的时间，Unix 秒）与仪表盘所示一致；`names` 是参与游戏的人类（只有 AI 时为空）；`watchers` 是当前观战人数，最多 `max_watchers`（10）；`delay_seconds` 是观战者落后玩家的秒数：120，或房主选择 `live` 时为 0。快速匹配和排位对局始终延迟 120 秒；其他房间遵循房主的 `watching`，没有该选项则关闭观看。早于观看功能的大厅返回 404 `not_found`，游戏不会列出任何进行中的对局。

`watch` 回复 `watch_started`：即每位玩家的游戏在开局时得到的内容（`revision`、`version`、`rules_digest`、`seed`、不含 `player_id` 的 `users`，以及该修订的 `options`）、房间的 `staging_digest`（创作地图为空）和 `tournament` 值、快速合作房间（锦标赛 0 的配对房间）的 `quick_coop:true`、`timing_confirmed` 的 `pings`、延迟、`playing_since`、排位对局的 `ranked:true`，以及一份 WatchGrant。调用者无权观看该对局时失败并返回 409 `unknown_match`；调用者正在玩一局时返回 409 `match_active`；对局已有 10 名观战者时返回 409 `watchers_full`。调用者正在游戏时，`match_active` 也会拒绝 `create`、`join` 和 `logout`，以及房间游戏开始后的房间命令。在房间与对局命令中，只有 `watch` 会由游戏说明原因；账户删除也会以此拒绝并显示其消息（[账户](#accounts)）。再次观看同一对局（例如游戏重启后）会保留观战者的位置。同一账户在同一中继上始终是同一对局的同一观战者，其身份是“对局 + 玩家”在中继票据密钥下的 HMAC，因此较新的观战票据会替换其原有中继会话，而不会另占一个位置。对局进行期间，观战者会像房间成员一样下载其地图，并点名该对局：`GET /v1/maps/<source_sha256>?offset=<n>&match_id=<id>`。

WatchGrant 是 `{address,ticket,packet_key,payload_key,ordering_certificate}`。中继是该对局中离观战者最近、且为其服务的中继；即使在联合对局中也只有一个中继。`payload_key` 和 `ordering_certificate` 来自该对局。票据是版本 3 的观战票据（中继 README，“观战者”）：包含对局、到期、nonce、观战者身份和延迟，并用中继票据密钥签名；`packet_key` 像玩家一样从它派生。一次授权持续 300 秒：`renew_watch` 会在同一中继上为同一观战者回复 `watch_renewed` 和新授权，游戏会在其寿命过半时续期。对局对玩家结束后，`renew_watch` 会以 409 `unknown_match` 失败，观战者可用手中授权继续播放到流的末尾，该授权比延迟更持久。`unwatch` 会立即释放观战者位置；停止续期的观战者会在授权耗尽时释放。观战者从不加入对局：`finish`、玩家授权和对局结束都与没有观战者时相同。

早于观看功能的游戏从不请求该列表。对局只向其自身版本列出，且中继会比较观战者的启动协议与玩家的启动协议，因此观战者始终运行玩家的构建。早于观战者的中继会拒绝观战票据，因此大厅只列出位于其已知允许观战者进入的中继上的对局。

## 快速匹配 <a id="quick-match"></a>

1v1，赛季进行期间参与排位（[排位对局](#ranked-games)）；快速合作（`Lob_39_`）没有大厅。玩该模式的游戏会在 `POST /v1/sessions` 上发送 `Vera-Quick-Match: 1`（[登录请求头](#sign-in-headers)）。只有这些会话能在 `GET /v1/channels?kind=0` 的 `Lob_41_2` 之后看到聊天频道 `{id:"quick-match",kind:0,name:"Lob_40_0",max_users:<大厅上限>,users,tournament:0,flags:0,game_flags:0,ping:-1,ex_info:""}`，或 `join` 它（任意键）；对其他会话，它是不存在的频道。其成员即其玩家，最后始终是匹配机器人 `{player_id:"00000000-0000-0000-0000-000000000001",name:"matchbot",flags:1,squad:0,clan_name:"",clan_tag:""}`。登录会以 409 `name_unavailable` 拒绝不区分大小写的 `matchbot`。在那里，玩家唯一的聊天是发给 `matchbot` 的私聊：`{text:"Match COU=<int>, COL=<int>, MBR=<0|1>[, LOC=<int>], RAT=<int>, RES=<int>, ADR=<int>, NAT=<int>, PRT=<int>",to:["matchbot"],action:false}`，即传输字段为 0 的原版请求；COU 和 COL 是玩家为多人游戏保存的阵营与颜色。大厅读取 COU（国家）和 COL（颜色，各 -2 表示随机）；不以 `Match ` 开头的文本会收到私聊 `nack`。匹配机器人的回复是带 `ansi:true` 的 `chat` 事件：立即发送私聊 `Working`（重复请求也会收到，并保留玩家位置）；等待人数变化时公开发送 `Pool <n>`；配对成功时向双方发送私聊 `Start <seed>:<host>,0,0,0,0,0,0,0,<guest>,0,0,0,0,0,0,0`，并带 `quick_match:{seed,host:{name,country,color},guest:{name,country,color}}`、新的随机 u32 种子，以及双方发送的 COU 和 COL。配对只连接同一版本的两名玩家（[登录请求头](#sign-in-headers)）：搜索者会与等待者中能组成最均衡对局的人配对，按双方 OS 权衡（[排位对局](#ranked-games)）；优先选择赛季会评分的对象，其次是不评分的对象；只要热门方胜率不超过 60% 即可，该上限会随两人中较长等待时间放宽，60 秒后任何人都可配对。赛季进行期间，若某次配对不会被评分（访客，或两人在过去 24 小时内已互打三场评分对局），会先向双方发送 `Info This match will not be ranked: <why>.`。大厅每处理一次请求，都会重新为等待时间已允许的人配对；等待更久者担任房主。离开 `Lob_40_0`（离开、注销、过期或加入别处）即离开队列。请求若只把玩家放入队列而未配对，会在 `Working` 之后收到私聊 `Info <text>` 行，游戏会随到随印。这些行说明：
- 当 OS 相近的玩家按下快速匹配时对局开始；等待一分钟后任何玩家都可；
- 没有赛季进行，或玩家以访客身份游戏时，对局不排位；
- 有多少人在另一个版本上等待；
- 有多少公共频道玩家听说了这次搜索；
- 其游戏发送的是上次为多人游戏选择的阵营和颜色。

这些玩家是公共频道中在同一版本上玩快速匹配的会话。每个网络最多每 5 分钟会收到一条来自通知发送者的 `chat` 行：`<name> is looking for a Quick Match. Press Quick Match to play them.`

随后房主的游戏离开并 `create` 两人对局 `<host>'s_game`，带上 `tournament:1` 和 Create 的 `ex_info`；访客留在 `Lob_40_0`，每 100 毫秒列出一次 `kind=41`，最多 30 次，查找该名称（不区分大小写）并加入，从而离开 `Lob_40_0`。桌面启动器最多查找 45 秒。在 2 分钟内，配对房主创建的房间属于该配对：只有配对的访客能看到它列出或加入（其他任何人得到 `room_full`），直到访客已加入。此后运行 v4 房间流程。访客加入时，房主的游戏会根据 `quick_match` 发布选项：房主第 0 行、访客第 1 行、自动开始、第一个模式（战斗）、`seed`，以及其目录中该模式允许的官方两人地图里索引为 `seed % count` 的一张。房主持有的访客颜色会变为随机；随后每个随机值都从 `seed` 抽取：国家来自游戏列表，颜色是另一名玩家未持有的。房主忽略访客的 `choices`；访客的游戏会自行接受选项，房主的游戏在接受后开始。

## 账户 <a id="accounts"></a>

玩家可仅凭名称以访客身份进入，或用名称和密码登录账户。下列请求都是带 JSON 正文的 `POST`；拒绝时的 `{error:{code,message}}` 消息是游戏原样显示的纯文本。

- `/v1/accounts/register` `{name,email,password}` 返回 202，并邮寄 6 位验证码。拒绝时返回 400 `invalid_name`、`invalid_email` 或 `invalid_password`，409 `name_unavailable` 或 `email_in_use`，或 429。名称遵循会话规则；密码为 8–64 个可打印 ASCII 字符；电子邮件最多 254 个字符，形如 `x@y.z`，每个邮箱只能对应一个账户。`tests/fixtures/lobby/accounts.json` 保存处于这些规则边界的名称、密码和邮箱，并注明游戏是否接受；大厅给出的答案与之一致。
- `/v1/accounts/verify` `{name,code}` 返回 200 并创建账户；400 `invalid_code`（5 次尝试）、410 `code_expired`（30 分钟，或尝试次数用尽）。
- `/v1/accounts/forgot` `{name}` 无论该名称是否有账户都返回 202；若有账户，则向其邮箱邮寄验证码。格式错误的名称返回 400，请求过多返回 429。
- `/v1/accounts/reset` `{name,code,password}` 返回 200，设置密码，注销每台记住登录的电脑，并通知所有者。其拒绝条件与验证相同，另加 `invalid_password`。
- `/v1/accounts/forget` `{name,sign_in_token}` 返回 200，并删除该条记住的登录信息。
- `/v1/accounts/delete` 接受 `{name,password}` 或 `{email,password}`，两者都需要当前密码。电子邮件不区分大小写地标识注册账户。按邮箱成功删除会返回 `{name}` 及账户用户名，以便游戏清除该账户记住的登录信息；按用户名删除则保留空的 JSON 成功响应。删除会移除邮箱、记住的登录信息、评分和排名，注销玩家并通知所有者；此后任何人都可使用该名称。排位对局记录为处理争议保留 90 天，且没有任何资料会显示已删除账户的名称。错误密码计入登录限制。未知邮箱和错误密码都返回 403 `wrong_password`；没有账户的名称返回 404 `no_account`。玩家正在对局中，或其排位对局仍在等待结果时，删除返回 409 `match_active`。
- `/v1/accounts/rename` `{name,password,new_name}` 返回 200 `{name}` 及新名称；没有游戏会发送它。新名称遵循会话规则，密码保持不变。评分、排名、过往赛季和排位对局都会转移到新名称；改名会删除所有记住的登录信息，注销以旧名称游戏的玩家，并通知所有者。账户每 30 天最多改名一次；更早返回 429 `rename_too_soon` 并带 `retry_after`。错误密码计入登录限制；登录限制会以 429 `account_locked` 或 `rate_limited` 拒绝改名，与拒绝登录相同。它还会拒绝 400 `invalid_request` 或 `invalid_name`、403 `wrong_password`、404 `no_account`、409 `match_active`（同删除）、409 `same_name`（账户自己的名称，仅改大小写允许），以及 409 `name_unavailable`（名称被保留、占用、属于某账户或正在注册，或有在线玩家、对局或排位对局使用它）。旧名称会为该账户保留 30 天：注册它返回 409 `name_unavailable`，`GET /v1/players/<旧名>` 会以新名称返回该账户资料，删除账户则释放它。仅改大小写不保留旧名。

在 `/v1/sessions`，账户名称需要 `password` 或 `sign_in_token`，绝不能同时提供：两者都没有返回 403 `name_claimed`，提供错误的一项返回 403 `wrong_password`；一小时内 10 次错误密码返回 429 `account_locked`，持续 15 分钟，并通知所有者。一小时内同一网络 30 次错误密码返回 429 `rate_limited`。账户登录的响应含 `account:true`；正确密码加 `remember:true` 会添加 `sign_in_token`（32 字节，无填充 base64url）。对没有账户的名称提供密码或 `sign_in_token` 返回 404 `no_account`；否则该名称以访客身份进入。已改名账户保留的旧名称对密码或 `sign_in_token` 返回同样的 404，并带 `phrases` `AccountRenamed`，其中 `{name}` 为新名称。大厅接纳的每个游戏都会显示它，并且对任何 `no_account` 都会忘记记住的登录信息。使用该名称的访客会收到 409 `name_unavailable`。未配置账户的大厅会以 503 `accounts_unavailable` 拒绝密码。

打开 VERA Online 会提供 **以访客身份玩** 和 **登录并玩**。访客入口会立即以临时名称（如 `Guest04219`）请求会话，无需凭据；若大厅告知该名称已被使用或注册，游戏最多再尝试三个名称。游戏会保留上次登录的账户用户名，供下次登录使用。账户路径接受用户名加密码，或该用户名记住的登录信息。欢迎对话框在进入时显示来自 `GET /v1/stats` 的当前在线人数，并在选择器打开期间每分钟刷新；空大厅显示零，计数不可用时显示破折号。账户表单还会显示最近 24 小时的对局数，省略零值，并提供注册、找回和删除。创建账户要求名称、邮箱和密码，然后输入邮寄的验证码，随后登录。忘记密码要求名称并邮寄验证码，然后要求输入验证码和新密码，随后登录。删除账户接受用户名或注册邮箱，并要求当前密码；成功后忘记该账户记住的登录信息。旧版游戏仍像以前一样发送用户名；大厅回滚时接受按用户名删除。

记住的登录信息保存在 `VERA.INI` 旁的 `Account.json` 中，每个大厅一份，内容为 `{name, sign_in_token}`，仅其所有者可读。账户表单会为记住的用户名显示掩码密码，并可在不输入密码的情况下提交。取消勾选“记住密码”会在此处和大厅忘记它；以密码登录该名称，或记住另一个账户的登录信息，也会如此。对它返回 `wrong_password` 或 `no_account` 同样会忘记它。以另一个名称登录则会保留它。

## 生存排行榜 <a id="survival-leaderboard"></a>

生存榜按账号通关的不同地图数量排名，与赛季和 OS 无关。房主创建公开联机房间时需保留“排位对局”勾选项。
生存对局不会设置 `timing_confirmed.ranked`。玩家需使用《尤里的复仇》官方作战或团队作战规则，
不使用个人规则。所有防守玩家均须登录账号，
同队且不共用起点。唯一的敌方电脑须在地图指定的起点。大厅根据 `source_sha256` 核对
已审核的地图库文件，并检查地图所需的特殊设置。

每位防守玩家的 `finish` 都必须报告 `won`。脚本判胜时可以没有 `winners`，但如有该列表，
就必须与全体防守玩家一致。旁观者不计入。缺少结果、报告冲突、游戏失败或不同步均不计分。
如需中继确认，所有中继都必须确认对局正常结束。服务器根据客户端报告记分，不回放验证。

`GET /v1/leaderboard/survival` 返回 `{updated_at,total,players}`，前 1,000 名玩家各有
`{name,rank,maps,clears}`。通关地图数相同则并列，重复通关只增加 `clears`。
`GET /v1/players/<name>/survival?page=<n>` 返回 `{name,maps,total,page,pages,clears}`。
页码从 1 开始，每页最多 50 次通关，最新的在前。每条记录包含 `{sha256,map,cleared_at,defenders,first_clear}`，
依次是文件哈希、地图名、最后一名防守玩家报告胜利时的 Unix 秒数、真人防守人数和是否首次通关此图。
公开记录随账号改名而迁移，删除账号时一并删除。

## 排位赛 <a id="ranked-games"></a>

运营商运行赛季期间，大厅会对以下对局排名：由两名玩家单独进行的 1v1 快速匹配；游戏房间中至少三名玩家、且各方人数相同的对局——在允许结盟的模式中按队伍，在不允许结盟的模式中每人单独。三支或更多队伍还要求关闭游戏内结盟。游戏必须让各方保持分开：两方的玩家不能选择同一起点（那会让他们共享一个 House），在无联盟模式中也不能选择同一队伍。合作模式（`mode.class`）永不排名。除非每一方都只有一名玩家，否则每一方对其他每一方都至少有 20% 的正面胜率，按每位玩家的 OS 权衡。排位对局没有 AI，每位玩家都登录账户，且相同名单在过去 24 小时内没有互打过三场评分对局。

在“创建游戏”中取消勾选“排位对局”的房主会在 `create` 上发送 `ranked:false`，该房间的对局永不排名；其赔率线会说明原因。勾选该框则不发送任何内容，因为早于该选项的大厅会拒绝此字段。

访客的对局不排名。`timing_confirmed` 中的 `ranked:true` 标记排位对局。运行中的赛季不予排名的快速匹配玩家，会在赛后从 `VERA20k` 听到原因，例如 `This Quick Match was not ranked: Guest plays as a guest.`

对局结束后，`finish` 会附加游戏自己的 `result`：`won`、`lost`、`quit`（玩家离开）或 `disconnected`（游戏失去连接）。在对局已判定其 House 结果后离开的玩家，按该结果上报：被击败后为 `lost`，获胜后为 `won`。当游戏判定对局已分胜负时，`winners` 会点名仍在局中且其 House 获胜的玩家。早于团队梯子的大厅会拒绝 `winners`，游戏随后会在不带它的情况下再次结束。`ended_ago` 是游戏判定 `result` 到它首次发送此 `finish` 之间经过的整秒数，计分画面会延迟发送，因此大厅按玩家游戏的时间、而非关闭计分画面的时间来计算离开；重试会重复该值。早于该字段的大厅会拒绝它，游戏随后会在不带它的情况下再次结束。桌面游戏在对局中或计分画面上关闭时，会在关闭时结束对局并记为 `quit`，除非它已判定该玩家的结果；在对局加载期间关闭的游戏会在没有结果的情况下结束。

`ladder` 最多接受 64 个名称，返回正在运行赛季中参加过评分对局的玩家记录（没有赛季运行时 `season` 为 null、`records` 为空），以及曾经参加过评分对局的玩家的 `high_scores`。每场排位对局——快速匹配、团队或混战——都会为每位玩家移动一个评分，显示为 OS：μ − σ，且不低于 0，与 Beyond All Reason 显示技能的方式相同；新玩家为 16.67。记录的 `os` 是玩家的 OS（保留两位小数），`points` 是四舍五入值，`rank` 是其在本赛季玩家中按 OS、再按胜场排序的位置。高分的 `points` 按其 OS 选取玩家徽章，依据游戏自身的阈值（gamemd `0x00783B80`）：OS 低于 18 为列兵，此后每 4 点 OS 升一级徽章，从 18 的下士（32 分）到 46 的五星上将（1501），以及 OS 46 起本赛季第一名授予的总司令（2001）。其 `rank` 是本赛季名次，未排名时为 0。一次查询会同时填充游戏的两张表：`records` 填梯子表，`high_scores` 填高分表（其分数决定每位玩家的徽章）。游戏会在大厅玩家列表和 VERA 游戏房间的每个名字旁绘制这些徽章，鼠标悬停帮助中还会补充名次和 OS。在运营方启动首个赛季前，没有人有评分，此时 `high_scores` 对每个被查询的名称返回上校的 251 分、`rank` 0；更早的大厅在此阶段不发送它。早于徽章的大厅不发送 `high_scores`，游戏便不显示徽章；早于 `os` 的大厅省略该字段，游戏显示四舍五入后的 OS。

游戏房间加入时，会在同一事务中的成员事件之前立即发送现有的 `ladder` 事件。访客在 `joined` 之前收到名册记录；现有成员在 `member_joined` 之前收到新成员的记录；创建和重新打开会在 `created` 和 `room_reopened` 之前发送名册记录。这些梯子事件与成员事件具有相同的保留策略。传输按顺序送达，因此游戏显示名称时已经拿到徽章。

排位对局结束后，每位玩家都会从 `VERA20k` 听到它的计分方式：新的 OS、本赛季名次以及本局带来的徽章，例如 `Ranked game won: your OS is now 19.57 (+2.90), rank 1 of 2 in season 1. Promoted to Corporal.`；也会说明失败为何如此计分，或对局为何未评分，例如 `This ranked game was not rated: the players' games disagree on who won.` 随后，每个未在对局中的会话都会把评分玩家的记录作为未请求的 `ladder` 事件收到；赛季开始或结束时，还会收到一个无记录、带新 `season` 的事件（排位停止时 `season` 为 null）。看到 `season` 变化的游戏会忘记现有记录和徽章，并重新请求。

运营方启动赛季，长度为 7–366 天或不限；有长度的赛季会按时结束并立即开始同样长度的下一季，除非运营方在其后停止排位。已结束的赛季保留最终排名。

`GET /v1/players/<name>` 返回 vera20k.org 显示的玩家资料：`{name,os,badge,season,rank,ranked,wins,losses,disconnects,games,trend,seasons}`。`badge` 索引十种徽章，从最低开始，玩家首场排位对局前为 null；玩家在本赛季未排名时 `rank` 为 null，`ranked` 是本赛季参与排名的玩家数。`games` 保存其最近 20 场评分对局，每项为 `{ended,season,sides,size,map,mode,teams,won,os,change}`，`teams` 中自己队伍在前，null 表示账户已被删除的玩家；`trend` 是其最近 200 场评分对局后的 OS，最旧在前，每项为 `{ended,season,os}`；`seasons` 是其在每个参加过的已结束赛季中的最终名次，最新在前，每项为 `{season,rank,total,os,badge,wins,losses,disconnects}`。没有账户的名称返回 404，除非它是已改名账户保留的旧名（[账户](#accounts)）。`GET /v1/leaderboard` 返回 vera20k.org 显示的排行榜，每分钟更新一次：`{season,started_at,ends_at,updated_at,total,players,seasons,running}`；没有赛季运行时 `season` 为 null，无结束时间时 `ends_at` 为 null，`total` 是参与排名的玩家数，`players` 是其中按 OS、再按胜场排序的前 1,000 名，每人 `{name,os,rank,wins,losses,badge}`。`seasons` 列出已结束赛季，最新在前，每项 `{number,started_at,ended_at}`；`running` 指名正在运行的赛季。带 `?season=<n>` 时返回该已结束赛季的最终排名，并带 `final: true` 及其 `ended_at`；未知赛季返回 404。

赛季进行期间，若游戏房间的玩家全在队伍中，或处于无联盟模式，房主的选项会附带一条赔率线；每次变化时，房间都会从 `VERA20k` 通知发送者听到它：各方的获胜概率，例如 `Team A 54%, Team B 46%. Ranked.`（混战会点名各玩家），或 `Unranked:` 及原因。快速匹配和合作房间没有赔率线。在游戏房间中，房主的聊天行 `/balance` 是命令，不是聊天。房间会听到其参与游戏的人类被分入 Teams 数量（`launch.options.teams`），或没有该字段时分入两队，按每位玩家的 OS 权衡；房主的游戏会收到 `balance` 事件，包含每位参与游戏人类的 `team`（0 为 A，1 为 B，依此类推）。两队时取最均衡的赔率，并尽可能让更多玩家留在原队。三队或更多时采用败者挑选：从最强玩家开始，每人加入“当前 OS 低于该玩家”的队伍中 OS 总和最低的一队，向上取整；随后每队保留其多数玩家已有的字母，若选秀结果同样均衡则保持不变。房主的游戏会把每个被指名的玩家移到该队，如同其自行选择队伍，并发布选项。忽略该事件的游戏会把队伍留给房主。只有房主会听到“为何没有变化”：快速匹配房间、无队伍模式、存在 AI 玩家、少于两名玩家，或队伍已尽可能均衡。其他任何人输入 `/balance` 都会听到只有房主可以。房主在“快速团队设置”中的“平衡队伍”会在房间聊天中发送 `/balance`。0.3.2–0.3.4 中开启自动平衡的房主，会在上场玩家或 Teams 数量最后一次变化后 5 秒发送 `balance` 命令；大厅按 `/balance` 的方式平衡，但没有变化时不作声，并以 403 `forbidden` 拒绝房主以外的人执行该命令。当前游戏从不发送它。房主还可以手动移动玩家：到另一队、空座位或观战者席。房主的游戏会像 `/balance` 之后那样发布选项，不新增字段；被移动玩家的游戏会在聊天中告知本人。

### 确认联合匹配结果

对于使用三个或更多中继的对局，大厅可以要求这些中继确认它们是否维护了同一份命令历史。每个被选中的中继都必须配置为报告结果，并在大厅的中继集群中以 `settlement: true` 列出。若排位房间将使用三个或更多中继，而任一被选中继缺少该能力，大厅会选择普通的中央中继，并保持房间为排位。已创建的对局保留其开局时的授权和评分策略。

带标记的 `VO1F` 名单使用与普通名单相同的表和包装链接键，只有每个中继的名单认证域改为 `VERA20k relay adjudicated federation roster v1\0`（最后一个字节为零）。已发布的游戏可以原样携带签名名单。带标记的中继使用 `VF2L` 协议。大厅和每个中继都保留大厅所发名单的身份。

每个中继通过 HTTPS 向大厅发送其不可变的最终回执，使用 `POST /v1/relay/outcome` 和 `Content-Type: application/octet-stream`。94 个字节为：

| 字节 | 含义 |
| --- | --- |
| 0–3 | ASCII `VFO1` |
| 4–19 | 对局 UUID，按名单字节顺序 |
| 20–51 | 整个签名名单（含其包装）的 SHA-256 |
| 52 | 该中继在名单中的索引 |
| 53 | 0 表示正常排序关闭，1 表示已确认的联合失败 |
| 54–61 | 发布时间，Unix 秒，小端 |
| 62–93 | 该中继票据密钥下的 HMAC-SHA256，覆盖 `VERA20k relay federation outcome v1\0` 后接字节 0–61 |

大厅对已接受的回执返回 204，包括完全相同的重试。一个中继只能报告该对局的一个结果；冲突报告返回 409。中继会在 7 天内重试网络故障、408、429 或服务器错误。该端点不需要玩家凭据。玩家的断线、认输、质量报告或缺少 `finish` 都不能证明基础设施故障。

一次经过认证的失败会使对局无效，且不改变任何玩家的积分、胜场或负场。**每个**中继都正常关闭后，才发布玩家报告的结果。在等待交付期间，玩家可以完成对局并重新加入房间。若对局结束 7 天后证据仍不完整，大厅会记录未确认结果，但不改变评分。延迟的 `finish` 不能把积分计入其他赛季。

在将集群标记为具备能力之前，先部署接收大厅和负责报告的中继。回滚前，停止发布带标记的名单，并排空带标记的对局和待处理结果。在恢复配置读取器早于该字段的大厅之前，删除可选的集群字段。更早的大厅不会仅凭玩家报告对受保护对局评分。