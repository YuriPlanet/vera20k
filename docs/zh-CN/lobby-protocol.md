---
layout: default
title: "VERA20k 大厅协议 v4"
lang: zh-CN
---

# VERA20k 大厅协议 v4 <a id="vera20k-lobby-protocol-v4"></a>

[English](../lobby-protocol.md) · **简体中文** · [Deutsch](../de/lobby-protocol.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


仅限 HTTPS JSON。认证方式为`Authorization: Bearer <token>`；令牌、中继票证和数据包密钥绝不能被记录。名称为 ASCII 字母、数字、`_` 或 `-`，1–24 字节，在活动会话中唯一，不区分大小写。请求体最多 64 KiB，嵌套 64 个容器，5 秒内到达；单个玩家最多同时有 4 个、单个网络最多 8 个请求体正在到达，进一步的 POST 返回 429 `rate_limited`。没有请求体的请求从不等待正在到达的请求体。每个 JSON 字符串和属性名称都必须是格式正确的 Unicode。在创建任何事件或持久状态之前，转义后的孤立代理项将被拒绝，而不是被替换。

`POST /v1/sessions` 完全接受`{nickname,protocol:4,password?,remember?,sign_in_token?}` 并返回`{player_id,nickname,token,expires_at,features?}`，加上`motd`，同时设置了操作员欢迎信息：游戏在聊天大厅中打印的文本，每`\n` 一行。没有它，游戏就不会打印出欢迎信息。 `features` 列出了大厅在协议 4 之外提供的内容，而游戏仅提供其列出的内容：`visit_lobby` ([Visiting the lobby](#visiting-the-lobby)) 和 `campaign_rooms`（下面的 HostOptions `campaign`），VERA 的大厅不提供这些内容。游戏在[sign-in headers](#sign-in-headers)中说明了它是什么以及它可以做什么。每个条目都会收到一个新的随机玩家 UUID 和Bearer 令牌。 `expires_at` 是大厅时钟的 Unix 时间戳（以秒为单位），仅由其决定到期时间； 0.3.6 之前的游戏需要该字段，并会拒绝其本地时钟判定为过期的会话。活动中的名称返回 409 `name_unavailable`；输入其名称永远不会取代该会话。账号的名称只能使用其密码或记住的登录信息进行登录，而没有账号的名称则以访客身份进入 ([Accounts](#accounts))。访客区域设置、好友和中继准入计数器属于该玩家身份，并在注销或到期时随其会话一起删除。如果没有请求或流确认，空闲大厅访问将在 120 秒后过期；已准入玩家在网络中断期间保留其会话，而其比赛的另一名未完成玩家在线，否则通过 10 分钟的静默，直到明确完成/离开或比赛/会话生命周期。之后进入的玩家将获得新的身份和空的偏好。旧的 `POST /v1/accounts` 返回 426 `upgrade_required`。失败的请求返回`{error:{code,message,phrases?,retry_after?}}`；消息不得回显凭据。 `retry_after` 的花费预算为 429（入场限额如下）。游戏向玩家显示的拒绝（登录、账号、版本、大厅已满或繁忙）也会把消息作为 `phrases`，就像大厅线路 (`chat`) 一样。客户端向玩家显示 426 `message`（纯文本，最多 160 个字符）以及下载页面的链接（vera20k.org；旧版本链接 GitHub），因此它应该命名玩家需要的版本；旧客户端显示固定行。 426 还会再次检查已发布的游戏是否有更新，并在其下一个闲置主菜单中提供较新的版本，即使是玩家跳过的游戏也是如此。当运营商关闭登录进行维护时，`POST /v1/sessions` 将返回 503 `maintenance`，其中包含运营商的一行 `message`（最多 160 个字符），客户端将显示该内容以代替“无法连接”文本；其他503表示大厅不可用。已经登录的玩家将保留他们的会话。比赛外大厅中的客户端，其事件轮询失败大约一分钟，告诉其玩家连接已丢失并停止轮询；其下次登录时会首先注销旧会话。 HTTP 路径保留`/v1`。登录需要`protocol:4`；任何其他值都会得到 426 `upgrade_required`。中继票据是Wire 版本 2 和中继数据报信封版本 3，每跳 4 字节 MAC 下的纯文本 (`services/relay/README.md`)；大厅功能和中继 Wire 版本是独立的。 `GET /health` 报告`protocol:4`。 `GET /v1/stats` 不需要 Bearer 令牌并返回`{online,in_game,open_games,games_24h,games_total}`：活动会话、正在比赛中的会话、可加入的游戏室以及在过去 24 小时内开始的游戏。它不指名任何玩家或房间，每个地址（IPv4 地址或 IPv6 /64）每分钟只能发出 30 个请求，并且同一个答案在 10 秒内服务所有读者。

`POST /v1/commands` 接受`{request_id,after,operation,payload}`。请求 ID 在会话中是唯一的，并且重试是幂等的：重试发送相同的有效负载，并且大厅提交的请求 ID 与另一个有效负载重用，会被拒绝，并显示 409 `request_conflict`；被拒绝的请求不会记录任何内容。响应和`GET /v1/events?after=<cursor>` 返回`{events:[{sequence,kind,payload}],cursor}`。序列在会话内增加。即使重复响应，事件也会在逻辑上出现一次。 `GET /v1/channels?kind=0|41` 返回`{kind,channels}`。 `kind=41` 列表遗漏了主机游戏版本与调用者游戏版本不同的游戏室 ([sign-in headers](#sign-in-headers))。大厅中的游戏每 5 秒（之前 30 秒）请求 `kind=41` 列表和 `GET /v1/matches` 列表，每 53 秒请求 `kind=0`。客户端每秒最多轮询一次。响应最多包含 256 个事件和 256 KiB 的 UTF-8 JSON。 `GET /v1/events/stream?after=<cursor>` 具有 WebSocket 升级和 Bearer 认证（400 没有升级），从 `after` 开始，一旦请求、确认或到期添加事件，就会推送与文本帧相同的回复。帧从流的最后一帧继续，因此可以重复已发送或在其后面到达的命令答复的事件；游戏保留较新的光标并删除它所具有的事件。它唯一的消息是 `{"ack":<cursor>}`，每 15 秒一次（最多每分钟 60 条）：它算作空闲到期请求，并用一个帧进行答复，当没有新内容时为空。较新的会话流以 4000 `replaced` 关闭较旧的流；请求现在失败的流会以 4000 加上该状态（4401、4409、...）和错误代码作为其原因关闭。原生游戏流，每当没有流时进行轮询，并在 5 秒后重新连接，加倍到 5 分钟；浏览器构建民意调查。外部启动器启动的游戏绝不会在 `timing_confirmed` 之后每分钟进行一次流式传输和轮询，因此其服务会在回复中使用 `relay_renewed` 来回答 `renew_relay`。每个会话的关键历史记录仅限于 1,024 个事件/2 MiB；过期的游标会显式失败，而不是默默地删除状态。聊天、区域设置和好友观察有单独的尽力而为的 64 个事件/128 KiB 保留预算，并且不能驱逐关键事件。选项和每个玩家的选择/准备情况/地图观察会合并到同一房间内的最新状态。序列间隙有效；空的、完全耗尽的回复将光标推进到丢弃的软事件之前。只有实际的关键历史驱逐才会使游标过期。 `logout` 可以单独释放其经过身份验证的空闲会话（带有丢失或过时的游标），并返回 `{events:[],cursor:0}` 而不耗尽历史记录。其命令模式、Bearer 检查、速率限制和主动匹配拒绝仍然适用；其他操作保留光标屏障。客户端在放弃历史记录过期的会话之前尝试注销其现有 Bearer 令牌。

频道：`{id,kind,max_users,users,tournament,flags,game_flags,ping,name,ex_info}`。 `id` 是大厅自己的；它会忽略 `create` 和 `advertise` 中的一个，其中 0.3.6 开始的游戏将其省略，而较旧的游戏将其发送为空，因此它在那里保持可选。 `kind` 聊天时为 0，游戏时为 41。该服务从房间设置`flags`，而不是从创建者设置：当游戏有密码时为256，客户端将密码显示为锁并在加入之前要求输入，否则为0。 `max_users` (1–30) 来自`create` 和主持人的`advertise` 是房间的加入限制，永远不会低于其当前成员；过去的连接失败并显示`room_full`。游戏会宣传他们的房间容纳的最多人数，玩家和观众：主机的最大玩家数，当前游戏的主机也会在房间中更改房间大小并再次进行广告，最多房间的三十行减去其AI，并且观众不超过其座位。他们的主人给新人一个免费座位，然后是最后一个人工智能的座位，然后是观众的座位，他们的大厅将每个房间列为`users`而不是`max_users`。主持人 `kick` 和 `keep_out:true` 通过帐户和姓名（不区分大小写）让该玩家离开房间五分钟：他们的 `join` 失败并显示 403 `room_kept_out`，客户端在大厅停留时会显示加入禁令的文本。其他字段是表示元数据，而不是权限。 `name` 唯一标识一个通道，以便与现有 shell 兼容。会员：`{player_id,name,flags,squad,clan_name,clan_tag}`。 Flags位0是频道所有者，位1是语音；客户端添加自己的本地位 32768。服务器根据经过身份验证的成员身份设置身份和标志，而不是根据用户有效负载。唯一的公共聊天频道是 `name:"Lob_41_2"` (`id:"public"`)，现代 UI 显示为 VERA20K Online，旧版 UI 显示为零售名称 German Bunker。除下面的“快速匹配”之外，其他聊天频道既不列出也不可加入；游戏室仍然可以通过`kind:41` 获得。

命令及其有效负载：

|操作|有效载荷|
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
| `ping` | `{}`（接受并忽略；仅较旧的游戏发送） |
| `locales` | `{names:[name]}` |
| `set_locale` | `{locale}` |
| `buddies` | `{}` |
| `add_buddy` / `remove_buddy` / `locate` | `{name}` |
| `kick` | `{name,keep_out?}` |
| `ladder` | `{names:[name]}` |
| `balance` | `{}` |

`chat` 到达发件人房间的其他成员，或者`visit:true` 他们访问的大厅，`to` 仅到达其所指定的成员（按确切名称）；当 `to` 没有提到那里的任何人时，它就成功了。在房间外，它会失败，并显示 409 `not_in_room`；在超过大厅阶段的房间中，会失败，显示 409 `match_active`； [Quick Match](#quick-match) 聊天仅与匹配机器人进行。游戏以 `chat` 和 `to:[name]` 的身份寻呼玩家（`/page`、`/reply`、寻呼对话框），名称为他们的房间或访问过的大厅列表；对于既没有列出，也没有在比赛期间的玩家，他们将页面显示为失败并且不发送任何内容。

主机选项是`{launch,map_metadata,vacancies,observer_row,cooperative_difficulty,seed}`。老虎机的`color_index`对于原始颜色来说是0到7，对于观察者来说是8，对于游戏的[extra lobby colours](skirmish-colors.md)来说是9到30；大厅通过 0 到 255 不变。生成的地图添加`random_map:{start_staging,preview:{source_sha256,byte_length}}`。 `start_staging` 是规范的原生 `W` 记录：最多 8 个起始点有 37 个数字，对于 9 到 30 名玩家的随机地图，超过第八个起始点则有 4 个数字，限制为 2048 字节。这些地图之前的大厅拒绝使用 400 `invalid_options` 记录超过 37 个数字或 512 字节； `staging_digest` 是其小写 SHA-256，或者创作地图的空字符串。合作房间添加`cooperative_campaign`，主持人的战役记录作为游戏的`C0`文本（最多512字节，从`C0,`开始）；客人在携带它的选项之前应用它。其他模式省略该字段。多人战役房间添加`campaign`，创作的房间记录（[Multiplayer Campaign rooms](Networking.md#multiplayer-campaign-rooms)），仅在提供`campaign_rooms`的大厅；那个大厅在房间修改、开始和`watch_started` 中保持它。如果没有此功能，游戏将拒绝在线活动房间，并且 400 `invalid_options` 活动房间的选项会将其关闭，直到下次登录。 `launch` 是 `SkirmishLaunchSession` 的现有 Serde 表示（包括其人类行、AI 行和启动选项）。游戏的测试使 `tests/fixtures/lobby/` 保持最新状态：`options.json` 保存房间的选项，因为游戏在其达到的限制发送它们，`start_staging.json` 保存 `W` 记录，每个记录都包含游戏是否将其作为其种子容量，`game_contract.json` 保存每个人的 FPS 和地图块大小的可选设置速度。大厅需要`launch.pre_fill_house_roster`，因为客人在从行重建之前对其进行解码。大厅接受`launch.options.game_speed` 中的设置速度 0 至 6 和 VERA 的 8。较旧的大厅可以转发另一种速度，当前客人会使用无效更新行拒绝该速度。 `launch.options.teams`，VERA 房间的团队计数，是一个从 2 到 15 的可选整数，当团队关闭时游戏会忽略该整数。之前的大厅拒绝使用 400 `invalid_options` 的选项；然后主机的游戏关闭 Teams，在房间里如此说，然后在没有它的情况下再次发送其选项。指定不再在房间中的玩家的选项会返回 409 `player_not_in_room`，这会使 Teams 保持原样。 Teams 之前的游戏无法在 Teams 设置时读取主机的选项，并在房间中显示无效更新行，但无论如何都无法启动，因为其玩家的版本不同。 `launch.options.auto_balance`，0.3.2到0.3.4主机的自动平衡设置，为`true`或关闭时省略；这些游戏仅发送团队计数，而当前游戏从不发送它。 `launch.options.queue`，VERA 房间的加入队列，按名字列出房间等待座位的观众（具有 `Observer` 角色的人），先到先得，每人一次，最多 30 个；当没有人等待时，游戏将其排除在外，并且当有座位空闲时，主机的游戏将占据第一个座位。以前的大厅也以同样的方式拒绝了；然后，主机的游戏会停止在该房间中排队，并再次发送其选项，如果大厅仍然拒绝，则在关闭团队之前。 `launch.options.host_rules`，VERA 房间的游戏规则是`{terrain_deformation?:true, superweapon_limit?:2..20, building_production_queue?:true, personal_rules?:<base64>}`：主机的地形变形、超级武器限制和建筑生产队列。 `personal_rules`，主机的 `VERARULES.INI` 采用标准 Base64，最多 8,192 字节（10,924 个字符），来自文件退役之前的游戏；当前的游戏从不发送它并拒绝拥有它的房间。当游戏关闭时，游戏会忽略每个部分，而当所有部分都关闭时，游戏会忽略该对象；每个玩家的比赛都会用他们来代替自己的比赛。超级武器限制之前的大厅拒绝带有`superweapon_limit`的选项；然后主机的游戏将其关闭，如此说并再次发送其选项，保留其他规则。建筑生产队列之前的大厅拒绝带有`building_production_queue`的选项；由于这样的大厅可能会列出匹配项，因此主机的游戏会在任何拒绝携带它的选项时关闭队列，如此说并在其他任何事情之前再次发送其选项。房间规则之前的大厅也以同样的方式拒绝它们；然后，主持人的游戏会放弃房间的规则，如此说并再次发送其选项，然后停止排队，如果大厅仍然拒绝，则关闭团队。 `watching`，房间的观看者是`off`、`delayed` 或`live` ([Watching](#watching))。以前的大厅也以同样的方式拒绝了；然后，主机游戏关闭“观看”，并在其他任何选项之前再次发送其选项。只有最新的、仍然不变的房间发布的监视列表中的新 404 才能取消不受支持的设置。列出匹配项的大厅已经了解这些字段，因此它的拒绝会保留房间设置。 `map_metadata`是`{display_name,player_capacity,official,byte_length,digest,source_sha256,effective_digest}`。旧版 INI `digest` 在物理映射字节上仍然与小写 SHA-256 不同；在线`map_digest`协议与`source_sha256`进行比较。 `effective_digest`和`effective_map_digest`在适用的包含扩展之后比较解析的游戏地图，因此相同的根字节不能隐藏不同的本地依赖关系。在游戏拥有经过验证的地图副本之前，其协议会携带地图状态 0、一个空 `map_digest` 和 64 个零作为 `effective_map_digest`（0.3.5 及更早版本发送未经验证副本的摘要）；大厅只检查它们的形状，因为 `start` 仅比较状态 1 的成员的地图摘要。 `vacancies` 是`open`、`closed`、`observer` 或`waiting` 的数组。网络地图的显示名称保留旧版 Windows 标点符号，并适合大厅的 256 UTF-8 字节，不带控制字符。接收者从经过身份验证的播放器解析自己的`launch.local_player_index`；它从不使用主机的。 `slot` 使用`SkirmishLocalSlot` serde。选项仅由房主创作；该服务增加`revision`并清除客人对重大变更的准备情况。开始需要至少两个参与游戏的参与者，计算实际的 `launch.opponents` AI 行数。主机可以选择AI对手并单独开始； `ai_player_count` 没有 AI 行是不够的。 AI 玩家可以在观察者观看的同时进行游戏，并且如果有两个或更多 AI，房间中的每个人都可以观看。地图的 `player_capacity` 必须覆盖每个玩家和 AI 行，或者设置团队 (`launch.options.teams`)，其中团队的玩家共享其基地，每个有玩家或 AI 的团队都有一个起始位置，而没有团队的每个游戏参与者都有一个起始位置。主机的游戏在发布前会检查此限制；超过它，它告诉主机地图太小并且不发布任何内容。在此之前的大厅拒绝使用`invalid_options`超出地图容量的选项，并从观察者和AI开始使用409`not_ready`；之前的一款纯人工智能游戏拒绝了每个人都以 409 `not_ready` 观看的开始。 `start.users` 完全包含规范的人类姓名，包括观察者，并且从不包含 AI 行。

事件类型和负载：

|善良|有效载荷|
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

`chat` 事件的 `sent_at` 是服务发送该事件的 Unix 时间（以秒为单位）。游戏会在玩家当地时间的聊天大厅的每一行之前显示它。

大厅自己写的行，来自通知发送者（`VERA20k`）和火柴机器人的`Info`行，也带有`phrases`：该行作为句子`{key,values?}`的列表，其中`text`是由空格连接的英文（对于火柴机器人行，是其第一个单词`Info`之后的文本）。客户端将每个句子显示为其语言文件的`VERA:Lobby<key>`，其中`{name}`由`values`填充，并在缺少其中一个键、句子命名其短语缺少的值、或者短语或连接填充超过2048个UTF-8字节（即聊天限制）时显示`text`。值是字符串、数字、短语、`{and:[value]}` 列表（“a、b 和 c”）或 `{unit:[value]}` 列表（“a、b、c”）；语言文件给出了两个连接。值包含 `count` 的短语采用其语言给出的复数形式。按键及其英文是`src/i18n/vera20k.en.ini`的`VERA:Lobby`条目，大厅添加的按键需要其英文行。一旦版本发布，键就会保留其值和含义，而更改则需要一个新键：0.3.6 之前的游戏将其句子名称和缺少的短语显示为其 `{name}`，而每个游戏都会显示 `text` 作为其缺少的键。操作员通知不包含`phrases`：当操作员翻译它们时，它们以会话语言显示。

`start_rejected` 的`message` 是英语。从0.3.6开始，游戏匹配大厅发送的四个消息：`A player left before the game started.`、`A player cancelled the game start.`、`A player could not connect to the gameplay relay.`和`A player could not complete the peer latency check.`，并以玩家的语言显示每条消息；对于中继消息，服务采用 `relay_ready` 的游戏表示另一个玩家的游戏无法到达服务器，而任何其他玩家则表示自己的游戏无法到达服务器。任何其他消息，包括改写的消息，都会显示比赛无法开始的总路线，就像旧游戏中的每条消息一样。因此，从0.3.6开始，大厅在允许游戏的同时，保持这四个消息不变； `tests/fixtures/lobby/start_rejected.json` 列出了它们。

超时连接的开始也表明是谁阻止了它：每个游戏的`start_rejected`然后携带`phrases`，一个`StartNotConnected`携带`{names:{and:[name]},count}`，其游戏从未发送过`relay_ready`的玩家，因此每个游戏都在自己的线路后命名相同的玩家。开始时就放弃的游戏会将名字添加到为下一次聊天保留的行中。在延迟检查中超时的情况无人指出：游戏仅在对每个对等点进行计时后才发送`latency_ready`，因此一个损坏的链接会停止每个报告。已发布的游戏只读`message`。

RelayGrant 是`{address,ticket,packet_key,payload_key,source_index,ordering_certificate,federation?}`。地址为匹配中用户中继的`IPv4:port`。该服务在开始时选择它，并且以后每次为该匹配授予名称时都会对其进行命名；票证是签名的中继协议票证，编码为base64url，没有填充，packet_key 也是以相同方式编码的 32 字节。凭证对于每个用户和每个新匹配都是唯一的。 `payload_key` 是一个以相同方式编码的随机 32 字节匹配密钥。通过引导、定时确认和更新，它保持不变。当前的客户端接受它但不使用它：游戏批次和数据在每跳 MAC 下以纯文本形式传输，并且中继可以读取它们（`services/relay/bandwidth-compaction/spec.md` §3）。该字段保留在拨款中，因此大厅不需要改变；删除它是后续操作。 `source_index` 是不可变的规范用户索引，0–29。 `ordering_certificate` 是 66 个 base64url 编码字节：`VO1C`、房间 UUID16、源掩码 LEu32、固定 FPS LEu16、到期 LEu64，然后在前 34 个字节上使用域 `VERA20k relay ordering certificate v1\0` 的 HMAC-SHA256。每个成员构建读取中继速率标记的大厅可能会颁发 67 字节 `VO2C` 证书：相同的字段，然后是标志字节（位 0：主机关闭中继调速；位 1：中继命令此单源匹配，如下；位 2：连续调速，从不使用位 0，仅在中继和每个承认的构建读取它时发出；其他位为零），然后在前 35 个字节上使用 HMAC-SHA256 域`VERA20k relay ordering certificate v2\0`。一场比赛的每一次授权都带有相同的版本和标志；客户端拒绝标志不同的续订。签名掩码包括所有人员（包括观察员）；人工智能没有来源。对于存储的设置 0–6，FPS 遵循启动速度 `[60,45,30,20,15,12,10]`； VERA 的设置 8 选择 90 FPS。设置 7 不是可选择的设置速度。 `tests/fixtures/lobby/game_contract.json` 列出了游戏自己的表中的这些行，并且中继不接受其他 FPS（`services/relay-protocol` 中的`FRAME_RATES`）。证书有效期24小时；每个 UDP 控制仍然需要一个实时验证的短期票证。中继将第一个匹配的启动协议绑定到该名册/时钟，并在每个剩余的签名源准备就绪后启动。从未就绪的源在静默 60 秒后或第一个就绪后 3 分钟后在第一帧中离开；相反，通过多个接力赛联合的比赛将被取消。续订保留时间线和批次 ID。 `federation` 仅出现在联合匹配中，在每次授权中都是相同的 base64url 名册：`VO1F`、房间 UUID16、中继计数 (2–6)，然后是每个中继 IPv4、LE 端口和 LE 源掩码，然后是每个中继 nonce16、wrapped32 和 tag32。掩码划分签名源；当它们不准备就绪时，中继会拒绝就绪，因为协议不匹配。 `wrapped` 是匹配链接密钥与 HMAC-SHA256 异或（中继票密钥，`VERA20k relay federation wrap v1\0` ‖ room ‖ nonce）； `tag`是HMAC-SHA256（中继票据密钥，`VERA20k relay federation roster v1\0` ‖表通过掩码‖索引字节‖随机数‖包裹）。客户端将其原封不动地附加到每个 CONFIRM 中；第一个继电器协调启动。仅当每个人的登录请求都带有标头 `Vera-Relay-Federation: 1` 时，大厅才会联合一场比赛，桌面游戏在转发名单后就会发送该标头。浏览器游戏则不然 ([sign-in headers](#sign-in-headers))，因此与浏览器玩家的比赛将保留在一次接力上。

接力室使用新鲜的`match_id`，包括复赛。仅当所有当前参与者都同意修订、版本、规则摘要和地图元数据并准备就绪后，服务器才会发送`game_started`。客户端仍然执行经过身份验证的 UDP 准入，并在准许启动之前验证其本地映射/规则/版本。客户端在发布现有作业所有者的最终作业时会进行“开始”单击。它不会发送带有早期版本的`start`。更改后的出版物会清除所有先前的准备/地图确认，并且每个客人的客户端在拥有经过验证的地图后自行接受最终显示的设置；球员们从来没有用手做好准备。只有在匹配选项修订和每个新确认到达之后，保留的启动请求才会到达服务器。在主机选项回显之前，本地乐观选择不能被接受。当请求被暂存时，主机的客户端保留自己的编辑，踢掉新来者并忽略`balance`；客人改变的选择、主人对客人的踢以及任何离开都会改变选项，这会取消暂存的请求，就像主人离开一样。拒绝或超时启动会释放正常设置屏幕以进行重试，而无需在请求挂起时重新运行分配。该服务继续执行相同的完整协议。

仅 HTTP 回复永远不会建立 UDP 对等连接。每个客户端仅在经过身份验证的 UDP 准入完成后才发送 `relay_ready`。在每个接纳的成员确认相同的匹配之后，服务器发出`start_confirmed`。然后，客户端通过其可靠的 UDP 所有者测量实际的对等往返。每个`latency_ready` 报告都包含彼此的规范源一次；该服务将 `timing_confirmed` 中相同的每个源最大值发送给每个人。对于一个与人工智能对战的人来说，没有远程对等点：延迟报告是`pings:[]`，确认的每个源计时是`pings:[0]`。 AI 玩家不会收到源索引或中继凭证。这样的匹配在本地运行其命令：它的授权仍然带有发布客户端所需的排序证书，但中继拒绝单源证书。一个例外是一个观看 AI 比赛的人：当其房间正在观看时，其游戏在 `POST /v1/sessions` 上使用 `Vera-Watch-AI: 1` 登录，并且所选中继配置了 `watch: true` 和 `ordered_alone: true`，证书携带 VO2C 标志位 1。中继命令一个源，以便其他人可以观看 ([Watching](#watching))。可选的 `ordered_alone` 标志默认为 false。升级继电器后启用。主机和观察者续约保留比赛开始时做出的决定。只有这样游戏才会开始加载。每个障碍都有 30 秒的超时时间。在其中，客户端在 429、5xx 或无应答后在同一请求 ID 下重新发送 `relay_ready` 和 `latency_ready`，并且仅 UDP I/O 错误不会结束准入。初始门票持续 120 秒；定时确认提供了一个新的 300 秒票证，客户端必须在加载之前对其进行身份验证。在比赛期间，客户端会在生命周期的一半过去后进行续订，因此大厅中断长达 150 秒不会使正在运行的比赛门票过期。续订是从正常运行时间时钟上的授权接收开始计时的，该时钟在睡眠期间一直计数，而不是根据本地挂钟的票证到期时间，因此更改后的授权生命周期需要客户端更新。服务器从经过身份验证的冻结成员资格中选择来源，发出新的 300 秒授权并延长私人匹配租约。客户端在升级之前验证现有套接字上的替换；游戏/可靠队列保持不变。

V2 中继票有 98 个字节：版本 2 为 0；匹配 UUID 1..17；来源17；小尾数法到期 18..26；随机数 26..42；稳定的不透明播放器 UUID 42..58；小端非零准入生成 58..66； HMAC-SHA256 66..98。票证域名为`VERA20k relay ticket v2\0`；数据包密钥派生使用`VERA20k relay packet key v2\0`。服务器仅在新比赛中以事务方式为每个玩家身份增加持久代，而不会在续订时增加持久代。中继仅允许委托人最新一代/匹配，驱逐其较旧的成员，并在最长 300 秒的票证生命周期内保留生成楼层。取消开始无法使用两个玩家身份累积长期存在的房间。

地图限制为 8 MiB。只有房间所有者可以上传当前选择的物理 SHA-256，以连续的 32,768 字节块（最终块除外）。 `data` 是未填充的 base64url；接受相同的块重试。已完成的上传会在 `map_available` 之前进行哈希检查。经过身份验证的房间成员使用`GET /v1/maps/<source_sha256>?offset=<multiple of 32768>`来接收`{digest,byte_length,offset,data,complete}`。未完成的上传返回`map_pending` (409)；更改后的选择将返回 `map_changed` (409)。仅更改名册/设置修订版会保留 blob。地图更改或房间清理会将其删除。上传/下载有单独的 600 个请求/分钟/玩家预算；普通命令和事件共享600/分钟/玩家。另外，操作限制开始为每 10 分钟 12 次，中继更新为 12 次/分钟，聊天为 30 次/分钟和 24 KiB/分钟，房间聊天为 120 次/分钟。控制有效负载限制为 4 MiB/分钟/玩家，房间扇出限制为 128 MiB/分钟。房间聊天、控制和扇出限制约束的是客人，而不是房间的主人。公共频道每分钟有 300 个加入和 300 个聊天线；游戏室每分钟需要 60 人加入。重新加入当前房间是免费的。地图上传/下载字节每个都有 32 MiB/分钟的播放器预算，服务重新读取以检查完成的上传的早期块也是如此。规范选项限制为 24 KiB，选择对象使用精确的规范槽模式，并且拒绝未知的请求/选项字段。当 320 个请求处于待处理状态时，Actor 会拒绝一个请求，其中包含 429 `busy`，当 160 个请求处于待处理状态时，该操作者会使用 POST 拒绝请求，并且主体会将已解析的主体挂起超过 4 MiB；一个事件最多 64 KiB。活跃会话、宾客资料和公共房间会员人数上限为 320 人，其中宾客最多拥有四分之三，即 240 人，以便帐户始终适合。当客人持有所有客人时，来自较小范围的新客人将取代最大范围中沉默时间最长的客人，除非该客人在比赛中，否则会被拒绝（503`service_full`）。客户端网络上的每个地址限制键：IPv4 地址或 IPv6 /64，以封闭的 /48 作为范围。每个地址每小时的新访客数量限制为 40 人，每小时总共 640 人，同时还适用登录和进入限制。一个范围最多可以使用这些大厅范围预算的十分之一：32 个会话 (503 `network_full`)、每小时 64 个新来宾条目、每分钟 30 个公共频道加入和 30 条聊天线，以及 10,000 条每日翻译中的 1,000 条（如下）。超过费率预算的请求将获得 429 `rate_limited`，或 `lobby_busy` 超过大厅范围内的总数，`retry_after`，直到预算重新填满之前的整秒，也作为 `Retry-After` 标头发送；花费的每日翻译预算则回答 503（如下）。一个名字5分钟内可取30次；被拒绝的条目不算数。这些是服务准入限制，而不是游戏计时器。客户端验证并安装到本地缓存中，保留现有已安装的地图，并且仍然需要用户做好准备。生成的地图将 `.SED` 字节作为地图传输，并使用 `resource:"preview"`（最大 512 KiB）传输单独的原生 PCX 预览。预览下载使用所选种子的 URL 加上 `&resource=preview`；响应 `digest` 命名预览。两种资源都使用相同的所有权、有序块、哈希和清理规则。生成容量等于分阶段启动计数 (2–30)；观察者仅消耗传输时隙。开始准入还会比较规范的暂存摘要，因此客户端在使用不同生成的起始单元时无法就种子字节达成一致。

该服务可能会保留一个地图库：运营商添加的自定义地图，每个地图在其 SHA-256 下保存一次。玩家从不添加地图；房间上传不受影响。当主机选择图书馆保存的地图（相同的`source_sha256`和长度，不是`map_metadata.official`，不是生成的地图）时，服务在任何上传之前发送带有设置的`map_available`，并且成员通过相同的`GET /v1/maps/…`块下载它。当服务不复制它时（它无法在大约 2 秒内读取正确的副本，或者正忙于复制其他副本），它不会发送 `map_available` 并且主机照常上传。听到`map_available`当前地图的主机停止上传；无论如何发送的上传都会被接受。其他自定义地图像以前一样从主持人到成员。首先询问其游戏缺少房间地图的会员：下载获取它并将其保存在 VERA 自己的 `Maps` 文件夹中（除了其设置之外，绝不是游戏文件夹）；离开房间。

`GET /v1/library/catalog` 列出每个库地图：`{revision,maps:[{sha256,name,file_name,players,byte_length,header}]}`，其中 `name` 是地图的 `[Basic] Name=`，`file_name` 是其目录文件名，`header` 是地图自身的 `[Basic]`、`[Preview]`、`[PreviewPack]`、`[Waypoints]`、 `[Header]` 和 `[RandomMap]` 线，逐字节。没有两个库映射共享一个不区分大小写的`file_name`：其名称将以`-<first 8 hex of its SHA-256>.yrm` 结尾，或者其名称下没有任何内容可保存。该服务为旧游戏提供小写 `.yrm` 目录文件名。目前的游戏在任何情况下都接受`.map`、`.yrm` 和`.mpr`。它们会跳过带有不受支持的扩展名、路径、冒号、控制字符、前导点、尾随点或空格、Windows 禁止的其他字符或 Windows 保留的名称的条目。该目录带有`ETag: "lib-<revision>-<16 hex>"`，其内容中的十六进制（之前编写的目录：`"lib-<revision>"`），以及对匹配的`If-None-Match`（弱与否）或`*`的答案304。 `GET /v1/library/maps/<sha256>` 下载一张地图，`GET /v1/library/maps?search=<text>&players=<n>&page=<n>` 搜索它们（最新的在前，每页 50 个）。当库存储失败时，目录和下载也会回答 HEAD 和 503 `service_unavailable`。这三个都是公开的，并且每个网络的搜索都受到限制；该服务不会在地图上保留玩家、会话或地址。当玩家上线时，游戏会读取目录，并在上线后保留它以供运行；失败的读取会在该访问中再次尝试，并在下一次访问中再次尝试。在在线房间（不是只使用官方地图的房间）中，“选择地图”在其“在线地图”行下列出了玩家没有的每张地图，首先是加星标的地图。所选模组、游戏文件夹或 VERA 的 `Maps` 文件夹中的现有自定义地图通过其长度和 SHA-256 进行标识，包括玩家重命名的文件。在丢失的地图上使用地图要求下载它，检查其长度和 SHA-256，并将其保存在 VERA 的 `Maps` 文件夹中，其中它是适用游戏类型中的普通地图。取名后，游戏会将新文件保存为`<stem>.map`或`<stem>-<first 8 hex of its SHA-256>.map`。相同的文件保留其现有名称和扩展名。

比赛入场权的保留与频道会员资格无关，直至结束/超时。原始风格的 shell 在开始时离开游戏室，赛后重新加入聊天，它可以在其中创建或加入另一个游戏。 VERA 自己的房间在比赛中保持连接状态，并且其`finish` 设置了`back_to_room: true`。当最后一个玩家完成后，仍在房间中请求的玩家将其取回：`room_reopened`（所有者优先），然后`options`，主机的设置和所有准备情况均已清除。没有询问就完成的玩家将被默默地从其中删除。如果房主缺席，下一位符合条件的房主（如下）将获得房间。如果没有符合资格的主持人或另一个开放房间使用了其名称，大厅将向每个剩余的玩家发送`channel_left`。过期的比赛将关闭具有相同事件的房间。每场复赛都是一场全新的比赛，拥有全新的接力证书。

主机移交：当游戏房间的所有者在开始前离开（离开、退出或过期会话）时，在房间中呆得时间最长的玩家将成为其所有者，前提是仍在房间中的每个游戏都使用标头 `Vera-Host-Handover: 1` 登录，游戏在接管房间后会在 `POST /v1/sessions` 上发送该标头。大厅发送`host_changed`与新所有者的成员和房间的频道，然后发送`member_left`给旧的，并清除所有准备情况；名为游戏名称房间 (`<name>'s_game`) 的房间将变为`<new>'s_game`，除非另一个开放房间具有该名称。从那时起，房间将被列为新所有者的版本，并且它在创建时保持排名或不排名。房间的选项、地图上传和广告都会保留，直到新主人的游戏发布自己的游戏为止。快速匹配房间或游戏未发送标题的房间会以 `channel_left` 结束。早些时候，游说者还在收盘前发送了`error`和代码`host_left`，该代码发布了显示为拒绝请求的游戏。移交前的大厅会关闭主人离开的每个房间。成员资格、授权、准备情况、序列历史记录和空闲到期时间均归服务器所有。空闲大厅访问会在 120 秒后过期。当比赛的另一个未完成的玩家在线时（最后 120 秒内的请求或流确认），未完成的比赛会员资格将在空闲间隔中生存，否则将经历 10 分钟的静默，直到明确完成/离开或比赛/会话生命周期；丢失的互联网并不会删除其游戏源。因此，一旦比赛中没有其他人在线，崩溃的客户所持有的名字就免费。很快，一旦会话在 30 秒内没有发出请求并且没有打开的流，从会话自己的网络登录就会收回其名称：正在运行的游戏至少每 15 秒到达大厅，因此该会话属于已关闭或崩溃的游戏。它的比赛已经结束，它的承载者回答 401。 大厅中断或过载不是玩家沉默：这些间隔从玩家的最后一个请求和大厅在 90 秒后的第一个请求中较晚的一个开始计算，在 90 秒内大厅既没有处理请求，也没有运行每分钟一次的警报，或者最近的 429 `busy` 拒绝。

在线比赛进入比赛状态的游戏会将 `network_quality` 添加到该比赛的 `finish` 中：它自己的比赛进行情况记录，也记录为 `Network quality:`。它是`{played_seconds,catch_up:{episodes,seconds,max_backlog_frames,skipped_draws},``network:{gaps,repair_pulls,command_round_trip_ms,max_jitter_reserve_ms,underruns,``underrun_wait_ms,max_underrun_wait_ms,link},``performance:{tick_ms_p50,tick_ms_p99,fps_p50,fps_p5,unfocused_seconds},``pacing:{slowdowns,slowed_by,slowed_seconds},outcome:{desync_frame,reconnects,started,failure,start_hash}}`。时间是秒，或者是毫秒（顾名思义）； `command_round_trip_ms` 为 `{mean,max,samples}` 或 null，`tick_ms_p50`、`tick_ms_p99`、`fps_p50`、`fps_p5` 和 `desync_frame` 可能为 null，`slowed_by` 列出了每个继电器减速命名的 House。 `started` 表示比赛接力时钟开始。 `failure` 为空，或命名结束本场比赛的错误：`agreement_mismatch`、`start_cancelled`、`modified_retry`、`invalid_cursor`、`refused`、`history_expired`、`invalid_timeline`、`desync`、`unavailable`、`federation_lost`（标记的比赛结束继电器失去联系后）、`absent`（继电器十分钟内没有应答）、`queue_full`、`newer_client_required` 或`local_error`。一旦继电器时钟启动，`start_hash` 为空；在此之前，它将游戏开始时的每个部分（最多 64 个）映射到 16 个十六进制数字，因此一场比赛的两个游戏的报告在不同部分有所不同：`setup_*` 部分、`world` 与世界自己的部分、`build`、`rules` 以及来自证明它的游戏的`asset_files`（模拟从图片和模型中读取的内容）文件）。这些字段之前的游戏均不发送。 `fps_p50`和`fps_p5`读取了一幅运动图像的呈现：站在帧之间的呈现不再被绘制，并且在它开始新的间隔之后呈现。 `underruns` 计算等待但尚未收到的帧的次数； `underrun_wait_ms` 总结每个等待帧在其截止日期之后到达的时间，`max_underrun_wait_ms` 是最长的，忽略以重新连接或追赶而结束的等待。 `link` 是游戏中继客户端测量的中继跳，`{rtt_ms_p50,max_up_loss_permille,up_lossy_seconds,up_congested_seconds,rto_timeouts,` `gaps_repaired_by_push,max_arrival_jitter_ms}`（`rtt_ms_p50` 可能为空），或者没有 1 的空（`services/relay/adaptive-transport/spec.md` §10.1）。较旧的游戏不会发送这三项中的任何一项，因此服务会读取包含或不包含它们的报告。比赛前取消开始，并且外部启动器形成的比赛不发送任何信息。该服务可能会为其运营商保存没有玩家姓名或地址的报告；无法读取的内容将被丢弃，比赛仍会结束。拒绝该字段的服务在没有它的情况下会再次获得相同的结果。 `tests/fixtures/lobby/network_quality.json` 是游戏发送的报告，每个字段都已填充，游戏的测试会保持最新状态。

`POST /v1/translate` 与持有者完全接受`{text,target}` 并返回`{text}`：`text` 翻译成`target`，语言标记，如`en` 或`zh-Hans`。回复可以以该语言的短括号注释开始，命名其翻译来源的语言。当它是翻译目标之一时，它还可以携带`source`，即该语言的标签；客户端隐藏其 `source` 为其 `target` 的翻译。 `text` 是非空白的，最多 2048 个 UTF-8 字节，即聊天限制。仅在玩家选择加入后，客户端才会翻译收到的聊天内容，并始终保持原始内容可见。没有翻译器的部署、模型调用失败或调用时间超过 10 秒、一条新消息而另外 8 个模型正在等待模型、或花费了每日翻译预算、服务或某个范围的份额（上图），则返回 503 `translation_unavailable`；不受支持的目标返回 400 `invalid_request`。每个玩家每分钟可以询问 60 次。 `target` 和 `text` 会将成功的回复缓存 24 小时，并且在翻译时请求同一消息的读者共享一个模型调用。翻译从不等待或延迟房间命令。

`GET /v1/match/resume?match_id=<UUID>`需要持有者和它自己的未完成的比赛。它返回 `{match_id,cursor,relay}` 以及现有源/生成和当前 shell 游标的新的短期票证。这将恢复过期的大厅事件光标，而不会跳过游戏：错过的命令仍然来自中继的完整日志。它共享现有的更新行动预算；它无法创建会员资格或更改匹配身份。

`POST /v1/admin/notice` 适用于操作员，而不是玩家：其承载者是部署的 `ADMIN_KEY`。如果密钥长度不超过 32 个字符，则返回 404 `not_found`；丢失或不同的持有者返回 401 `unauthorized`。它共享每个地址每分钟 120 个请求的登录入口限制。 `{text,minutes}` 设置当前通知，替换任何较早的通知：最多 2048 UTF-8 字节的非空白文本，保留 1–10080 分钟，以及可选 `translations`：`{<tag>:text}` 最多 40 个 BCP 47 标记，每个文本在相同的限制内，其中每个会话获取其 `Vera-Language` 的文本。 `{minutes:0}` 单独清除它。两者都返回`{notice,delivered}`：通知`{id,text,sent_at,expires_at}`或`null`，以及有多少个会话一次收到它。通知是来自 `{player_id:"00000000-0000-0000-0000-000000000000",name:"VERA20k",flags:1,squad:0,clan_name:"",clan_tag:""}` 的普通公共 `chat` 事件，其 `sent_at` 是其设置时间。公共频道或未启动的游戏房间中的会话在设置时会收到；其他人会在下一次加入公共频道时收到它，直到它过期。每个会话都会收到一次通知。登录拒绝 `VERA20k`，无需使用 409 `name_unavailable`。

`POST /v1/admin/welcome` 采用相同的承载、答案和入口限制。 `{text}` 将登录响应携带的欢迎设置为 `motd`：最多 2048 个 UTF-8 字节的非空白文本，可选 `translations` 作为通知。 `{text:null}` 清除它。两者都返回`{welcome}`、文本或`null`。 `POST /v1/admin/maintenance` 采用相同的承载：`{text}`，一行最多 160 个字符，带有可选的同类 `translations`，关闭登录，`{text:null}` 打开它们。

浏览器网关 (`tools/wasm/gateway`) 从它自己的地址发送玩家的请求。它可以将玩家的地址命名为`Vera-Client-Address`以及`Vera-Gateway-Key`，部署的`GATEWAY_KEY`；然后，大厅将请求的每个地址限制键入指定地址。如果没有至少 32 个字符的`GATEWAY_KEY`，或使用其他键，则指定的地址将被忽略，并且请求自己的地址将被计数。网关拒绝以短于 32 个字符的密钥启动。

命名早于 0.2.7 的版本 ([sign-in headers](#sign-in-headers)) 的客户端在使用 426 `upgrade_required` 登录时被拒绝，因为它之前的客户端无法通过中继的自适应传输（UPLINK、`services/relay/README.md`）进行播放；没有指定版本的版本则不是。中继兼容性播放本层的每个版本，`OLDEST_ADMITTED` 中的 `tools/relay_compat.py` 必须相等。其版本早于 `https://downloads.vera20k.org/latest.json` 中的 `version` 的会话（大厅最多每 10 分钟读取一次），每个较新版本都会收到一条这样的聊天线，命名两个版本，因为匹配仅在相同版本（`ready`、`start`）之间开始。它以通知的方式到达：立即在公共频道或尚未开始的游戏室中，否则在下一个公共频道加入。它的短语键 `NewRelease` 使游戏再次检查更新，就像 426 一样。 latest.json 还从记录它的版本 (`.github/release/downloads.md`) 中命名该版本的 `build`、其多人游戏版本 ([build check](Networking.md#build-check))。发行版版本上的会话，其登录名另一个版本会以相同的方式接收一行，`NotRelease` 和 `version`：它的游戏不是发行版，因此它只与使用自己版本的玩家一起玩。如果会话仍然通过好友的游戏或其名称从另一个版本加入游戏室，则每个成员都会听到来自通知发送者的 `chat` 行，其中指定了两个版本 (`VersionMismatch`)。当版本相同时，该行没有命名构建：其中latest.json将该版本命名为`build`，并且两个游戏中只有一个拥有该版本，它会将另一个游戏的玩家命名为不在版本中（`ReleaseMismatch`表示加入的玩家，`HostReleaseMismatch`表示主机），否则表示加入的玩家具有与房间不同的另一个构建（`BuildMismatch`）；每个都有`name` 和`version`。加入无法判断的地方，因为其中一个游戏没有构建名称，当成员的 `ready` 或 `map_status` 命名另一个游戏而不是主机时，带有两个协议 `version` 字符串的 `VersionMismatch` 会进入房间一次，因为这样的房间无法启动。主持人构建中的 `rules_digest` 与主持人的 `rules_digest` 不同的成员使房间听到一条线命名他们（`LobbyRulesMismatch`，其中只有 `name`）。由于 CnCNet 客户端会立即将加入玩家的文件与主机的文件进行比较，因此一旦他们和主机发送 `ready` 或 `map_status` 房间设置，该成员就会被命名，每个游戏在设置到达时都会这样做。对于生成的地图（`random_map`），两者还必须报告`map_status` 1：在其之前，其游戏命名规则而无需地图。在每个成员都回答之前，大厅只会添加这样的台词，而在主持人被指定时不会添加任何台词：未回答的人可以同意任何一方。一旦全部拥有，正如 `start` 比较它们一样：当主机构建上的每个其他玩家共享一个 `rules_digest`、两个或多个，并且主机与其不同时，该行会命名主机（`LobbyHostRulesMismatch`，也只有 `name`）；否则，每个规则不同的玩家都会被命名，因此对于另一个玩家，该玩家也是如此。因此，第一个不同的玩家将被命名，直到其余玩家表明东道主的规则是奇怪的。只有在玩家停止被命名（他们的规则匹配，或者主持人和其他人之间的线路移动）或者他们离开房间并再次加入之后，玩家才会被再次命名，而不是当设置的更改使每个游戏再次发送其协议时。

两款游戏都在登录时命名了与原始游戏相比的更改（`Vera-Changes`，如下），而该行则说明了不同之处。它以`LobbyRulesDifferFromHost`或`LobbyHostRulesDifferFromOthers`（仅`name`）开始，与主机比较，或者当主机被命名时，与第一个其他玩家相比，其他玩家共享其规则。然后 `LobbyOnlyHas` (`name`, `changes`) 列出只有指定玩家拥有的东西，以及 `LobbyOnlyHostHas` 或 `LobbyOnlyOthersHave` (`changes`) 只有另一方拥有的东西。当双方都没有对方缺少的东西时，`LobbyBothHave`或`LobbyAllHave`（`name`，`changes`）命名双方在副本中拥有的内容不同，或者`LobbyNoChangesNamed`表示VERA名称没有变化，因此他们安装的游戏文件不同。 `LobbySameRulesToStart` 关闭线路。 `changes` 是`LobbyChangeMod`（`name`，mod 标题）、`LobbyChangeIniRoots`、`LobbyChangeAresOn`、`LobbyChangeAresOff` 和`LobbyChangeFiles` 的`and` 列表（`count` 和`files`，最多包含六个文件名的`unit` 列表，然后`LobbyMoreFiles` 和 `count` 左边）。当对方有另一个或没有时，mod 或 Ares 设置会有所不同；文件名比较忽略大小写，当对方没有更改文件时，指定方`count`的每个文件都不同。没有按键的游戏显示其英文`text`。 VERA 以红色显示这些行以及上面的版本和构建行，因为 CnCNet 客户端显示其修改文件警告；之前的一场比赛就显示他们是大厅里的其他队伍。

公共通道的每个 `join` 都会在其 `joined` 之后向加入会话提供来自通知发送者的一行 `chat` 行。该行显示有多少玩家在线：在公共频道、游戏室、玩游戏、在其版本上进行快速匹配搜索的会话以及其他地方。它还会计算列表中为另一个版本留下的游戏房间，并且当列表中没有包含会话的游戏房间时，它会说明如何开始游戏。

## 登录标题 <a id="sign-in-headers"></a>

一款游戏在 `POST /v1/sessions` 的标题中说明了它是什么以及它可以做什么，每个选项都是可选的：大厅会忽略丢失或格式错误的大厅，以及它不知道的旧大厅。

- `Vera-Version: <MAJOR.MINOR.PATCH>`：它的版本。已发布的游戏将其命名为`User-Agent: VERA20k/<version> multiplayer-client`，当此标头不存在时，大厅会读取该名称；浏览器无法设置其用户代理。
- `Vera-Build: <build>`：协议`version`、其`ready` 和`map_status` 携带([build check](Networking.md#build-check))、`0-9A-Za-z.:_+-` 的1–128 个字符，一个版本的两个构建（两个nightly，或一个nightly 和发布版）不共享。
- `Vera-Language: <tag>`：其玩家的语言，两个或三个字母的 BCP 47 标签，最多三个子标签，例如`zh-CN`。操作员的欢迎、通知和维护消息在操作员编写时以该语言显示：该标签的翻译，或者单独的语言 (`zh`)，或者该语言的另一个区域的翻译，或者操作员的 `text`，这是丢失或格式错误的标签得到的。
- `Vera-Changes: <percent-encoded JSON>`：游戏相对于原始游戏的变化，房间的规则行名称：带有`mod`（模组标题）的对象，当启动规则启用Kratos时可选`kratos: true`，`ini_roots: true`（config.toml命名其他规则，艺术，AI，模式名册或地图目录文件，或其他剧院后缀，或者[RA2 Mode](ra2-mode.md)打开）， `ares`（`on` 或 `off`，玩家的 Ares 设置，决定打开哪个游戏：打开，除非选定的 mod 安装 `ares.mix`，只有这样的 mod 或持有 Ares 密钥的规则才关闭）和 `files` 和 `count`（最多 32 个更改网络比较规则的游戏文件夹文件名称， `count`)，每个未更改时均被省略：`{}` 为原始游戏。文本为 1-64 字节的格式正确的 UTF-16，不带控制或格式字符（例如 bidi 覆盖），`count` 最多 65535 个字符，标头最多 8192 个字符；大堂忽略了一个畸形的整体。
- `Vera-Quick-Match: 1` ([Quick Match](#quick-match))、`Vera-Host-Handover: 1` (主机切换)、`Vera-Watch-AI: 1` ([Watching](#watching)) 和`Vera-Relay-Federation: 1` (RelayGrant 的`federation`)：它能做什么。浏览器游戏会发送除最后一个标头之外的所有标头，其网关也不会转发该标头（`tools/wasm/gateway/server.mjs` 中的`FORWARDED_HEADERS`）。

两款游戏会比较它们的构建，当它们都命名一个时，否则它们的版本。他们处于另一个版本，双方都说出了他们所比较的内容，但情况有所不同：他们永远无法一起开始比赛，因此两人都看不到对方的游戏室或比赛。快速匹配仅配对比较值相等的游戏，其中两个没有名称的游戏相等。

## 房间清单摘要 <a id="room-list-summaries"></a>

公共游戏室列表（`kind=41`）和每场列出的可观看比赛也可以携带`room_summary: {map?, teams?, forming?, observers?, computers?}`。大厅根据主持人发布的选项和当前会员资格得出房间的数据。正在运行的比赛使用其冻结选项。这些字段仅供显示。客户绝不会在创建或广告时发送它们。

`map` 为地图命名。 `teams` 按球队编号顺序列出每支球队的占用座位，计算参加比赛的人类和人工智能。例如，`[0,4,0,4]` 表示第 2 组有 4 个，第 4 组有 4 个。空数组表示已知的混战。 `forming:true`表示开放房间仍在搭建中。如果还包含部分团队计数，则列表会显示“团队形成”，并且列表下方的详细信息显示已占用的席位。缺少球队数据导致布局未知，包括敌对球队分配共享起始房屋的设置。 `observers` 计算坐着的人类观众，`computers` 计算人工智能。远程观察者仍保留在现有的 `watchers` 字段中。老客户会忽略额外的摘要；在较旧的大厅或回滚中，新客户端使用其拥有的原始地图和占用信息。没有摘要的观察名单仍然可以提供坐在座位上的观众，并且人工智能可以根据比赛本身进行判断。这些计数没有确定团队分配。

## 参观大堂 <a id="visiting-the-lobby"></a>

VERA 游戏室的成员在开始之前可能会`visit_lobby`：他们也会加入公共大厅并留在房间里，一切都像以前一样进行（聊天、选择、准备、主机更改和开始都到达他们）。他们通过 `visit:true` 获得公共大厅的 `joined`，对于任何加入，大厅的其他人获得 `member_joined`。当访问持续时，公共大厅的`chat`、`member_joined` 和`member_left` 到达标记为`visit:true` 的访客，并且他们的`chat` 和`visit:true` 前往大厅而不是房间。 `end_visit` 离开大厅（`member_left` 在那里，对访客没有任何影响）；离开房间、加入或创建另一个房间、注销、过期会话以及房间的`start`（位于`game_started` 之前）也是如此。踢球 (`kicked`) 或房间关闭 (`channel_left`) 会将访客留在公共大厅作为他们的通道。关闭事件属于房间。大厅不再列出的访客在`kicked`之后获得`channel_left`并且不在任何频道中。重复的`visit_lobby`再次回答`joined`；快速匹配房间，也在其第一次启动后，或经过大厅阶段后拒绝它（409`room_busy`）。之前的大厅在登录的 `features` 中没有列出 `visit_lobby`，并以未知为由拒绝该命令。 `locate` 命名访客的房间，而不是大厅。

## 观看 <a id="watching"></a>

大厅里的玩家可以观看正在进行的比赛。他们的游戏从中继命令流的第一帧开始运行它，然后在玩家后面跟随它一段时间。观察者不是比赛的一部分：它没有来源，不向其中发送任何内容，并且玩家的游戏永远不会知道它的存在（中继自述文件，“观察者”）。

`GET /v1/matches` 返回`{matches:[{match_id,name,map,mode,players,observers,computers,since,names:[name],watchers,max_watchers,delay_seconds,room_summary?}]}`：调用者可以观看的比赛。这些是两个或多个人之间进行的比赛，至少其中一个人在玩（观察者的游戏跟随玩家），或者，对于使用 `Vera-Watch-AI: 1` 登录的调用者来说，其中只有 AI 在每个人观看时玩（观察者的游戏然后占据第一个观察者的座位），只有当其证书带有 VO2C 标志位 1 时才有一个人；在一个没有密码的房间里，在一个中继上，让观察者进入并在调用者的版本上（如 `kind=41` 列出房间），调用者不参与其中。氏族房间、生成的地图和库存合作任务永远不会列出：观察者的游戏尚无法重建按小队分裂玩家的开始，来自主机的地图种子或来自库存合作活动。提供 `campaign_rooms` 的大厅可以列出编写的战役匹配：其 `watch_started` 选项保留 `campaign` 记录，观察者的游戏会根据其自己安装的系列进行检查。 `name`是房间的； `map`、`mode`、`players`、`observers`、`computers` 和 `since`（比赛开始时，Unix 秒）如仪表板显示的比赛； `names` 是玩游戏的人类（没有只有人工智能玩的地方）； `watchers` 计算现在观看的人数，最多 `max_watchers` (10)； `delay_seconds` 是观察者看到它落后于玩家的距离：120，或者当主机选择 `live` 时为 0。快速匹配和排位赛总是落后120秒；其他房间遵循主人的`watching`，没有它的选项离开观看。之前观看的大厅回答 404 `not_found`，并且游戏没有列出正在运行的比赛。

`watch`回复`watch_started`：每个玩家的游戏在开始时得到的（`revision`，`version`，`rules_digest`，`seed`，`users`，没有`player_id`，以及该版本的`options`），房间的`staging_digest`（空的一个创作的地图）和`tournament`值，`quick_coop:true`用于快速合作房间（与锦标赛0配对的房间），`timing_confirmed`的`pings`，延迟，`playing_since`，`ranked:true`用于排名游戏，以及WatchGrant。当调用者无法观看那场比赛时，它会失败，返回 409 `unknown_match`；当调用者玩一场比赛时，返回 409 `match_active`；当比赛有 10 名观看者时，返回 409 `watchers_full`。 `match_active` 还会在呼叫者玩游戏时拒绝 `create`、`join` 和 `logout`，以及游戏开始后房间的命令。房间和比赛命令，游戏说为什么只针对`watch`；帐户删除也拒绝并显示其消息（[Accounts](#accounts)）。在比赛重新开始后再次观看同一场比赛，将保留观看者的位置。帐户始终是中继上比赛的同一个观察者，其身份是比赛的 HMAC 以及中继票证密钥下的玩家，因此较新的观察票会取代它所拥有的中继会话，而不是占据另一个位置。比赛进行时，观众会像房间成员一样下载地图，并将其命名为：`GET /v1/maps/<source_sha256>?offset=<n>&match_id=<id>`。

WatchGrant 是`{address,ticket,packet_key,payload_key,ordering_certificate}`。接力赛是距离观看者最近的比赛接力赛，即使在联合比赛中也是一个接力赛。 `payload_key` 和 `ordering_certificate` 是匹配的。该票证是版本 3 的观察票证（中继自述文件，“观察者”）：匹配、到期、随机数、观察者的身份和延迟，使用中继的票证密钥进行签名； `packet_key` 是从它派生出来的，作为玩家的。一次授权持续 300 秒：`renew_watch` 在同一个观察者的同一中继上回复 `watch_renewed` 一个新的授权，并且游戏将在其生命周期的一半处更新。一旦比赛结束，`renew_watch` 的玩家就会失败并返回 409 `unknown_match`，观察者将使用其所持有的授权继续播放到流的末尾，这会比延迟更持久。 `unwatch`立即释放了观察者的位置；当观察者的授权用完时，停止更新的观察者会释放它。观察者从不参加比赛：`finish`，球员的资助和比赛的结束就像没有他们一样。

之前观看的比赛从来不会询问名单。比赛仅列出其自己的版本，并且中继会将观察者的启动协议与玩家的启动协议进行比较，因此观察者始终运行玩家的构建。观察者之前的中继拒绝观察票，因此大厅仅列出它知道允许观察者进入的中继上的比赛。

## 快速匹配 <a id="quick-match"></a>

1v1，赛季进行期间排名（[Ranked games](#ranked-games)）；快速合作社 (`Lob_39_`) 没有大厅。玩它的游戏会在`POST /v1/sessions` ([sign-in headers](#sign-in-headers)) 上发送`Vera-Quick-Match: 1`。只有那些会话才能看到 `GET /v1/channels?kind=0` 列表，`Lob_41_2` 之后，聊天频道 `{id:"quick-match",kind:0,name:"Lob_40_0",max_users:<lobby cap>,users,tournament:0,flags:0,game_flags:0,ping:-1,ex_info:""}` 或 `join`（任意键）；对于其他人来说，这是一个未知的渠道。它的成员就是它的玩家，然后总是最后的比赛机器人`{player_id:"00000000-0000-0000-0000-000000000001",name:"matchbot",flags:1,squad:0,clan_name:"",clan_tag:""}`。登录拒绝 `matchbot`，无需输入 409 `name_unavailable`。玩家唯一的聊天是 `matchbot` 私有的：`{text:"Match COU=<int>, COL=<int>, MBR=<0|1>[, LOC=<int>], RAT=<int>, RES=<int>, ADR=<int>, NAT=<int>, PRT=<int>",to:["matchbot"],action:false}`，传输字段为 0 的零售请求； COU 和 COL 是玩家为多人游戏保存的边和颜色。大厅显示COU（国家）和COL（颜色，每个-2代表随机）；不以 `Match ` 开头的文本将获得私有 `nack`。比赛机器人的回复是`chat`事件与`ansi:true`：一次私人`Working`，也对重复请求，这保留了玩家的位置；每当等待的号码发生变化时，公共`Pool <n>`；并在将私人 `Start <seed>:<host>,0,0,0,0,0,0,0,<guest>,0,0,0,0,0,0,0` 与 `quick_match:{seed,host:{name,country,color},guest:{name,country,color}}` 与两个玩家配对时，发送一个新鲜的随机 u32 种子以及每个玩家的 COU 和 COL。配对将同一版本的两名玩家加入（[sign-in headers](#sign-in-headers)）：搜索者与等待中的游戏表现最均匀的玩家配对，通过他们的操作系统（[Ranked games](#ranked-games)）权衡每个人，一个赛季会将他们排名在前一个，只要最喜欢的获胜机会最多为 60%，这一限制会随着两人等待时间的延长而扩大，直到 60 秒后，任何人配对。当一个赛季运行时，不会排名的配对（一位客人，或在过去 24 小时内互相打了三场评级比赛的两名玩家）首先发送`Info This match will not be ranked: <why>.` 大厅的每个请求都会再次为那些现在等待允许的配对提供服务；服务员主持的时间越长。离开`Lob_40_0`（离开、注销、到期或其他加入）会离开队列。将玩家放入队列而不进行配对的请求会在 `Working` 之后获得私有 `Info <text>` 行，游戏会在它们到来时打印这些行。这些说：
- 当靠近其操作系统的玩家按下“快速匹配”时，比赛开始，或者任何玩家等待一分钟后开始；
- 当没有赛季进行，或者他们作为客场比赛时，比赛将不会排名；
- 还有多少人在等待另一个版本；
- 有多少公共频道玩家听说过这次搜索；
- 他们的游戏发送了多人游戏最后选择的边和颜色。

这些玩家是在同一版本上玩快速比赛的公共频道会话。每个网络最多每 5 分钟从通知发送者 `<name> is looking for a Quick Match. Press Quick Match to play them.` 收到一条 `chat` 线路。

然后，主机游戏离开`create`，与Create的`tournament:1`和`ex_info`进行两人游戏`<host>'s_game`；来宾停留在`Lob_40_0`，针对该名称（不区分大小写）列出`kind=41`最多30次，间隔100毫秒并加入它，从而留下`Lob_40_0`。在 2 分钟内，配对主机创建的房间是配对的：只有配对的客人才能看到它列出或可以加入它（其他任何人`room_full`），直到客人加入为止。 v4 房间流程从那里开始运行。当客人加入时，主机的游戏会发布从`quick_match`构建的选项：主机第0行，客人第1行，自动开始，第一个模式（战斗），`seed`，以及该模式承认的目录中索引`seed % count`的官方两人地图。主人持有的客人颜色变为随机；然后，每个随机数都是从 `seed` 中抽取的，这是游戏列表中的一个国家，并且是其他玩家不持有的颜色。主机忽略访客的`choices`；客人的游戏自行接受选项，主机的游戏一旦接受就开始。

## 账户 <a id="accounts"></a>

玩家仅凭姓名以访客身份进入，或使用其姓名和密码登录帐户。下面的每个请求都是一个带有 JSON 正文的`POST`；拒绝的`{error:{code,message}}`消息是游戏显示的纯文本。

- `/v1/accounts/register` `{name,email,password}` 返回 202 并邮寄 6 位代码。它拒绝 400 `invalid_name`、`invalid_email` 或 `invalid_password`、409 `name_unavailable` 或 `email_in_use` 或 429。名称遵循会话规则；密码为 8–64 个可打印 ASCII 字符；电子邮件最多为 `x@y.z` 形状的 254 个字符，每个帐户一个帐户。 `tests/fixtures/lobby/accounts.json` 在这些规则的边缘保存着姓名、密码和电子邮件，每项都表明游戏是否接受；大厅给了每个人相同的答案。
- `/v1/accounts/verify` `{name,code}` 返回 200 并创建帐户：400 `invalid_code`（5 次尝试）、410 `code_expired`（30 分钟，或尝试次数已用完）。
- 无论该名称是否有帐户，`/v1/accounts/forgot` `{name}` 都会返回 202，如果有帐户，则会将代码邮寄到该帐户的电子邮件中。它拒绝格式错误的名称 (400) 和过多的请求 (429)。
- `/v1/accounts/reset` `{name,code,password}` 返回 200，设置密码，注销每台记住的计算机并向所有者发送邮件。它像验证一样拒绝，并使用`invalid_password`。
- `/v1/accounts/forget` `{name,sign_in_token}` 返回 200 并删除记住的登录信息。
- `/v1/accounts/delete` 接受`{name,password}` 或`{email,password}`。两者都需要当前密码。电子邮件不区分大小写地标识注册帐户。通过电子邮件成功删除会返回 `{name}` 以及帐户的用户名，以便游戏可以清除该帐户记住的登录信息。按用户名删除会保留其空的 JSON 成功响应。删除会删除电子邮件、记住的登录、评分和排名、注销玩家并向所有者发送邮件。任何人都可以使用这个名字。排名游戏记录会因争议而保留 90 天，并且没有个人资料显示已删除账号的名称。错误的密码将计入登录限制。未知的电子邮件和不正确的密码都会返回 403 `wrong_password`。没有账号的名称将返回 404 `no_account`。当玩家正在进行比赛或他们的排名游戏仍在等待结果时，删除将返回 409 `match_active`。
- `/v1/accounts/rename` `{name,password,new_name}` 使用新名称返回 200 `{name}`；没有游戏发送它。新名称遵循会话规则，密码保持不变。收视率、排名、过往赛季和排名比赛均转移至新名称；重命名后会删除所有记住的登录信息，注销所有以旧名称玩游戏的人，并向所有者发送邮件。帐户在 30 天内最多重命名一次：更快返回 429 `rename_too_soon` 和 `retry_after`。错误的密码会计入登录限制，拒绝使用 429 `account_locked` 或 `rate_limited` 重命名，因为它们拒绝登录。它还会像删除一样拒绝 400 `invalid_request` 或 `invalid_name`、403 `wrong_password`、404 `no_account`、409 `match_active`，409 `same_name` 表示帐户自己的姓名（仅允许更改大小写），409 `name_unavailable` 表示帐户名称保留、持有、帐户或正在注册、或有在线玩家、其下的比赛或排名游戏。帐户的旧名称保留 30 天：注册会返回 409 `name_unavailable`，`GET /v1/players/<old name>` 会以其新名称回答帐户的个人资料，删除帐户会释放它。案件的改变没有任何意义。

在`/v1/sessions`，账号的名称需要`password`或`sign_in_token`，不能两者兼而有之：两者都没有，则返回403 `name_claimed`，错误则返回403 `wrong_password`，一小时内10次错误密码返回429 `account_locked` 15分钟，然后邮寄给所有者。一小时内来自一个网络的 30 次错误密码返回 429 `rate_limited`。帐户的登录响应中包含`account:true`，并且具有正确密码的`remember:true` 会添加`sign_in_token`（32 字节，base64url，无填充）。没有账号的名称的密码或 `sign_in_token` 返回 404 `no_account`；否则该名字将作为访客进入。重命名的帐户持有的旧名称将相同的 404 返回到密码或 `sign_in_token`，`phrases` `AccountRenamed` 持有 `{name}`（新名称）。大厅承认的每个游戏都会显示它，并且对于任何`no_account`，都会忘记记住的登录信息。使用该名称的客人会收到 409 `name_unavailable`。未设置帐户的大厅拒绝使用 503 `accounts_unavailable` 的密码。

打开 VERA Online 提供 **以访客身份玩** 和 **登录并玩**。访客进入后会立即以临时名称（例如`Guest04219`）请求会话，无需凭据。如果大厅显示该名称已被使用或注册，游戏将尝试最多三个名称。它会保留上次登录的帐户用户名。帐户路径采用用户名和密码或记住的该用户名的登录信息。欢迎对话框显示输入时来自 `GET /v1/stats` 的当前在线玩家计数，并在选择器打开时每分钟刷新一次。空大厅时显示零，计数不可用时显示破折号。帐户表格还显示最近 24 小时的游戏，省略零计数，并提供注册、恢复和删除。创建帐户要求输入姓名、电子邮件和密码，然后输入邮寄的代码，然后登录。忘记密码要求输入姓名并邮寄其代码，然后要求输入新密码和新密码，然后登录。删除帐户接受用户名或注册电子邮件并要求输入当前密码。成功后，它会忘记该帐户记住的登录信息。较旧的游戏像以前一样发送用户名。大厅回滚接受用户名删除。

每个大厅的`VERA.INI` 旁边的`Account.json` 中都有一个记住的登录信息，只有其所有者可读。帐户表单显示记住的用户名的隐藏密码，并且可以在不输入密码的情况下提交它。取消选中“记住密码”会在这里和大厅忘记它，使用该名称登录的密码或记住的其他帐户的登录也会忘记它。 `wrong_password` 或 `no_account` 的答案也会忘记它。用另一个名字登录就可以了。

## 排名游戏 <a id="ranked-games"></a>

当运营商运行一个赛季时，大厅会对由两名玩家单独进行的 1v1 快速匹配配对进行排名，以及游戏室中至少三名相同规模玩家的比赛：团队，在允许玩家结盟的模式中，或每个玩家单独，在不允许玩家结盟的模式中。三支或更多队伍也需要在游戏中结盟。游戏必须保持双方分开：双方的玩家不能选择相同的开始，这使得他们共享一个房子，也不能在没有联盟的模式下选择同一个团队。合作模式（`mode.class`）永远不会排名。除非每一方都是一名玩家，否则每一方至少有 20% 的机会与其他玩家正面交锋，并根据操作系统权衡每个玩家。排名赛没有AI，每个玩家都登录一个帐户，并且相同的名单在过去24小时内没有进行过三场评级比赛。

在“创建游戏”中取消勾选“排名游戏”的主持人会在`create`上发送`ranked:false`，并且该房间的游戏永远不会排名；它的赔率线说明了原因。勾选的框不会发送任何内容，因为选择之前的大厅拒绝该字段。

客人的比赛不排名。 `timing_confirmed`中的`ranked:true`标志着一场排名赛。快速比赛的球员在一个赛季中没有排名听其后的`VERA20k`，例如`This Quick Match was not ranked: Guest plays as a guest.`

玩完后`finish`会添加游戏自己的`result`：`won`、`lost`、`quit`（玩家离开）或`disconnected`（游戏失去连接）。游戏结束后离开的玩家决定他们的众议院报告结果：`lost`一旦被击败，`won`一旦获胜。当比赛结果确定时，`winners` 会列出仍在比赛中的球队获胜的球员。团队梯子之前的大厅拒绝`winners`；然后游戏将在没有它的情况下再次结束。 `ended_ago` 是在它第一次发送这个 `finish` 之前多少秒，游戏决定了它的 `result`，分数屏幕阻止了它，所以大厅根据玩家的游戏时间计算玩家离开的时间，而不是他们关闭分数屏幕的时间；重试会重复它。之前的大厅拒绝了场地，然后游戏在没有它的情况下再次结束。桌面游戏在比赛期间或计分屏幕上结束时，比赛结束时会显示`quit`，除非它已经决定了玩家的结果；一场比赛在比赛加载时关闭，但没有结果。

`ladder` 最多有 64 个名字，回答了正在运行的赛季中参加过评级比赛的记录（`season` 是 `null`，`records` 在没有赛季运行时为空），以及曾经参加过一场比赛的`high_scores`。每个排名游戏，无论是快速匹配、团队游戏还是混战，都会对每个玩家移动一个评分，显示为 OS：μ − σ，永远不会低于 0，正如《Beyond All Reason》显示的技能一样，新玩家为 16.67。一条记录的`os`是其球员的操作系统的百分之一，`points`四舍五入，`rank`他们在本赛季操作系统球员中的位置，然后获胜。高分的`points`从他们的操作系统中选择玩家的徽章，因为游戏自己的阈值（gamemd `0x00783B80`）读取了它们：低于操作系统18的私人，然后每4个操作系统获得一个徽章，从18分的下士（32分）到46分的五星级将军（1501），以及来自操作系统46的总司令（2001）运行赛季的第一名。 `rank`是他们本赛季的位置，未排名时为0。一次查找就填满了游戏的两个表格：来自`records`的梯子表，以及来自`high_scores`的高分表，其分数选择每个玩家的徽章。游戏会在大厅的玩家列表中以及 VERA 游戏室中的每个名字旁边绘制这些徽章，而名字指针下的帮助会添加等级和操作系统。在运营商开始第一季之前，没有人有评级，`high_scores` 给出了上校 251 分的每个名字，`rank` 为 0；之前的大厅现在没有发送任何信息。之前徽章的大厅没有发送`high_scores`，然后游戏就不会显示任何内容； `os` 之前的一款将其省略，游戏显示了圆形操作系统。

游戏室加入会在同一事务中的会员事件之前立即发送现有的 `ladder` 事件。客人在`joined`之前收到名册记录。现有会员在`member_joined`之前收到新会员的记录。创建和重新打开在`created`和`room_reopened`之前发送名册记录。这些天梯活动与会员活动具有相同的保留率。传输器按顺序传送它们，因此游戏在显示名称时就已经有了徽章。

在一场排名赛结束后，每个玩家都会从`VERA20k`那里听到它的计数方式：他们的新操作系统、他们在赛季中的位置以及游戏为他们带来的徽章，例如`Ranked game won: your OS is now 19.57 (+2.90), rank 1 of 2 in season 1. Promoted to Corporal.`，以及为什么失败算作失败，或者为什么游戏没有评分，例如`This ranked game was not rated: the players' games disagree on who won.` 未参加比赛的每个会话都会获得评分玩家的记录，作为未询问的`ladder`事件，以及当赛季开始或结束时没有记录和新的`season`（`null`当排位赛停止时）。看到 `season` 发生变化的游戏会忘记它所拥有的记录和徽章，并再次请求它们。

运营商开始一个季节，长度为 7 至 366 天或无；具有一定长度的一场比赛按时结束，下一场比赛则开始，同样长，除非操作员在其之后停止排名比赛。赛季结束后，其最终排名将保持不变。

`GET /v1/players/<name>` 回答了 vera20k.org 显示的玩家个人资料：`{name,os,badge,season,rank,ranked,wins,losses,disconnects,games,trend,seasons}`。 `badge` 对十个徽章进行索引，从最低的开始，`null` 位于玩家的第一个排名游戏之前； `rank`是`null`，当他们在运行赛季中没有排名时，`ranked`是它排名的球员数量。 `games`拥有他们的20个最新评分的游戏，每个`{ended,season,sides,size,map,mode,teams,won,os,change}`，他们自己的团队首先在`teams`，其中`null`代表帐户已被删除的玩家； `trend` 他们的操作系统在他们的 200 个最新评级游戏之后，最旧的在前，每个 `{ended,season,os}`； `seasons` 他们在每个结束的赛季中的最终排名，最新的在前，每个`{season,rank,total,os,badge,wins,losses,disconnects}`。没有账号的名称会回答 404，除非它是重命名帐户的旧名称 ([Accounts](#accounts))。 `GET /v1/leaderboard` 回答 vera20k.org 显示的排行榜，每分钟更新一次：`{season,started_at,ends_at,updated_at,total,players,seasons,running}`，`season` 是 `null`（当没有赛季运行时），`ends_at` `null` 没有结束，`total` 球员在其中排名，`players` 其中按操作系统排名最好的 1,000 名球员，然后获胜，每个`{name,os,rank,wins,losses,badge}`。 `seasons` 列出已结束的赛季，最新的在前，每个 `{number,started_at,ended_at}`，`running` 命名正在运行的赛季。 `?season=<n>` 回答了赛季结束后的最终排名，`final` true 及其`ended_at`；未知季节回答404。

当一个赛季进行时，主持人对玩家都在球队中的游戏室或处于无联盟模式的游戏室的选项给出一条赔率线，该赔率线每次发生变化时房间都会从`VERA20k`通知发送者那里听到：双方获胜的机会，例如`Team A 54%, Team B 46%. Ranked.`（免费为所有球员命名）或`Unranked:`以及原因。快速匹配和合作房间没有。在游戏室中，主持人的聊天线路`/balance`是命令，而不是聊天。房间里听到玩家被分成团队计数 (`launch.options.teams`)，或者分成两个没有团队的团队，通过操作系统对每个玩家进行权衡，主机的游戏会收到一个 `balance` 事件，其中每个玩家的 `team`（0 代表 A，1 代表 B，依此类推）。两支球队的赔率最均等，尽可能多地保留球员。三个或更多的失败者选择：从最强的玩家开始，每个人都加入迄今为止在团队中低于玩家的玩家中操作系统最少的团队，向上取整；然后，每支球队都会保留其大多数球员所拥有的字母，并且即使选秀权也保持不变。主机的游戏将每个指定的玩家移动到该团队，就像他们自己的团队选择一样，并发布选项。忽略该事件的比赛将球队留给东道主。只有主持人才能听到为什么没有任何移动：快速匹配房间、没有团队的模式、AI 玩家、少于两名玩家或已经尽可能均匀的团队。其他任何输入 `/balance` 的人都会听到只有主机可以。主持人的平衡团队在“快速团队设置”中，在房间聊天中发送`/balance`。 0.3.2 到 0.3.4 上自动平衡的主机在谁上场或球队计数最后更改后 5 秒发送 `balance` 命令；大厅与`/balance`保持平衡，但当没有任何移动时什么也不说，并拒绝除了主机之外的任何人的命令403`forbidden`。目前的游戏从不发送它。主持人还可以手动将球员移动到另一支球队、空出的座位或观众席上。主机的游戏按照 `/balance` 之后的方式发布选项，没有新字段，移动玩家的游戏会在聊天中告诉他们。

### 确认联合匹配结果 <a id="confirming-a-federated-match-result"></a>

对于三个或更多中继的比赛，大厅可以要求中继确认它们是否保留了一个命令历史记录。每个选定的中继必须配置为报告结果，并在大厅的中继队列中以 `settlement: true` 列出。如果排名房间将使用三个或更多家庭，并且任何选定的中继缺乏该功能，则大厅会选择普通的中央中继并保持房间排名。已创建的比赛保留其开始时的资助和评分政策。

标记的`VO1F`名册使用与普通名册相同的表和包装的链接密钥。仅每个中继名册认证域更改为`VERA20k relay adjudicated federation roster v1\0`（最后一个字节为零）。已发行的游戏可以保持签约名单不变。标记的继电器表示`VF2L`。大厅和每个家庭都保留大厅发布的名册的标识。

每个家庭通过 `POST /v1/relay/outcome` 和 `Content-Type: application/octet-stream` 通过 HTTPS 将其不可变的终端收据发送到大厅。这 94 个字节是：

|字节 |意义|
|---|---|
| 0–3 | ASCII `VFO1` |
| 4–19 | 按名册字节顺序匹配 UUID |
| 20–51 | 20–51整个签名名单（包括其包装）的 SHA-256 |
| 52 | 52主页在该名册中的索引 |
| 53 | 53 0 表示正常排序关闭，1 表示已确认的联合失败 |
| 54–61 | 发布时间（以 Unix 秒为单位，小端字节序） |
| 62–93 | 该家庭的票证密钥下的 HMAC-SHA256，通过 `VERA20k relay federation outcome v1\0` 后跟字节 0–61 |

大厅返回204以获取已接受的收据，包括相同的重试。主场只能报告一场比赛的一个结果。冲突报告收到 409。中继在 7 天内重试网络故障、408、429 或服务器错误。端点不需要玩家凭证。球员的断线、让步、质量报告或未完成比赛不能确定基础设施故障。

一次经过验证的失败将使比赛无效，并且不会改变任何玩家的积分、胜利或失败。比赛结束后，**每个**主场都会正常关闭，发布普通球员报告的结果。在交付等待期间，玩家可以完成并重新加入他们的房间。如果比赛结束 7 天后证据仍然不完整，大厅将记录未经确认的结果，但不会更改评分。延迟完成比赛不能将积分应用于其他赛季。

在标记舰队有能力之前，先推出接收大厅和报告中继。在回滚之前，停止发布标记名单并排出标记的比赛和待处理的结果。在恢复其配置读取器早于它的大厅之前删除可选的舰队字段。早期的大厅不会仅根据玩家报告对受保护的比赛进行评分。
