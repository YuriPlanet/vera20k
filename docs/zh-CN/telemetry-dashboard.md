---
layout: default
title: "遥测面板与 AI 观战对局"
lang: zh-CN
---

# 遥测面板与 AI 观战对局

用 `--features telemetry-dashboard` 构建出的，是一个本地只读的对局监视台：整张地图、人口、生产、AI 队伍、帧耗时和进程日志都在这里。这是开发构建的功能：普通发行版不含它；没有 `VERA_TELEMETRY_ADDR` 时它不启动服务；面板能让引擎做的只有开始、暂停或继续、结束对局，每一个都是游戏自己菜单里的同一条命令。

```sh
python -m tools.cargo_run -- build --locked --profile fast -p vera20k --features telemetry-dashboard --bin vera20k
VERA_TELEMETRY_ADDR=127.0.0.1:9741 "$(python -m tools.cargo_run --resolve vera20k --profile fast)"
```

在检出根目录、且上面已经构建过之后，这一段能把整套启动做完——停掉上一局、设好环境、启动游戏、等地址文件出现、打开页面：

```powershell
cd <检出目录>                                        # 就是你构建的那个检出
Get-Process vera20k -ErrorAction SilentlyContinue | Stop-Process -Force
Remove-Item logs\dashboard-url.txt -ErrorAction SilentlyContinue

$env:RA2_DIR = '<零售版目录>'                        # 例如 H:\Red-Alert-2-Yuris-Revenge
$env:VERA_TELEMETRY_ADDR = '127.0.0.1:9741'
$env:RA2_QUICKPLAY = 'GoldSt.mmx'                    # 任意遭遇战地图
$env:RA2_QUICKPLAY_AI_COUNT = '3'

$exe = python -m tools.cargo_run --resolve vera20k --profile fast
Start-Process -FilePath $exe -WorkingDirectory (Get-Location)

$deadline = (Get-Date).AddSeconds(90)
while (-not (Test-Path logs\dashboard-url.txt) -and (Get-Date) -lt $deadline) {
    Start-Sleep -Seconds 2
}
Start-Process (Get-Content logs\dashboard-url.txt)
```

游戏加载后停在第一帧，在页面里点「开始对局」；加上 `$env:RA2_HOLD_MATCH_START = '0'` 则加载即开始。

启动时终端会打印 `Read-only telemetry dashboard: <url>`，每次启动也会把同一个地址写进 `logs/dashboard-url.txt`——双击启动、窗口化启动这类没有终端可读的场合，就看这个文件。地址片段里是本次会话的凭证：页面会消费掉它，所以刷新要重新用完整地址。服务只回应匹配的本机 Host、Origin 与凭证，只提供固定页面资源，并拒绝绑定到非回环地址。这个地址等于当前对局及其日志的访问权；关掉游戏即失效。

## 看 AI 互打

`RA2_QUICKPLAY` 配合 `RA2_QUICKPLAY_AI_COUNT=N`（`N >= 2`），会把快捷开局变成纯 AI 对局：本地席位是一个不参战、没有基地、没有初始兵力的观察者。第 1 帧观察者进入 `MPlayer_Defeated` 后会在游戏窗口和面板里同时揭开整张地图。

这次启动加载的对局会停在第一帧，等面板让它开始，这样录像就从对局自己的第 0 帧开拍。`RA2_HOLD_MATCH_START=0` 让它加载即开始（显式 `1`/`0` 说了算；旧名 `RA2_QUICKPLAY_HOLD` 仍然有效）。读档和联机对局从不等待。

## 无头 AI 对局记录与对比

`sim-bench --scenario skirmish` 不需要窗口和渲染器就能跑纯 AI 对局。加上 `--ai-report-dir <目录>`（仅 skirmish，不能与 `--record-skirmish-replay`、`--state-isolation-report` 同时使用）以及可选的 `--ai-sample-every <tick>`（默认约模拟 1 秒），会写出结构化记录：

- `meta.json`：地图、种子、输入参数、阵营和最终 tick/哈希/状态。
- `samples.jsonl`：每个采样间隔一行的快照，包含各阵营资金、电力、人口/兵种、工厂与队列、队伍编成和基地规划。
- `events.jsonl`：AI 决策原因码（`team_creation.*`、`building.*`、`production.*`），带 tick、阵营、主体和三个细节数字，另有从快照观察到的 `derived.*` 状态转换标记。
- `summary.json`、`digest.json` 和 `digest.md`：终局统计、胜负、降采样曲线和原因码计数，便于批量对比或直接把摘要发给分析模型。

至少安排两台电脑并加上 `--watchers 1`，当场上只剩一方时，报告会记录获胜电脑的席位。没有观察者的离线基准测试只统计指定时长内的数据，不判定胜负。每次运行请选择新的报告目录，已有的报告文件不会被覆盖。

旁观遭遇战时，在战报参数中加上 `--ticks 6000 --keep-vrep match.vrep`，就能保存同一局的可跳转回放。请选择新文件。计时包含录像开销。可另跑 `--verify-replay-seeks match.vrep` 检查跳转和播放。只录回放时，用 `--ticks 6000 --record-skirmish-replay match.vrep --live-vrep`，可加 `--verify-recording` 逐帧校验。使用检查点时仍需 JSON 格式。

记录器只观察模拟过程，不改变命令、计时器或随机数序列。要对比两套 AI 配置，可将下面的示例保存为 `experiment.json`，与待测的 AI 参数文件放在同一目录。

```json
{
  "map": "GoldSt.mmx",
  "computers": 2,
  "ticks": 9000,
  "seeds": [1, 2, 3],
  "swap_seats": true,
  "base_args": ["--difficulty", "vera"],
  "contestants": {
    "baseline": [],
    "candidate": ["--seat-vera-ai-ini", "{seat}:candidate.ini"]
  }
}
```

设置 `RA2_DIR` 或在 JSON 中指定 `ra2_dir`，然后运行 `sim-bench --ai-batch experiment.json --out comparison`。输出目录必须是新目录。加上 `--dry-run` 只查看对局计划，`--jobs 2` 同时运行两场，`--seeds 2,3` 指定种子。每场对局都使用同一个基准测试程序，设一名观察者。双方各占一半电脑席位，每个种子再交换席位打一场。用 `{seat}` 指定各自的席位参数。INI 路径相对于实验配置文件解析。

`batch_report.md` 汇总对比结果，`batch_summary.json` 列出各场的席位分配、决策次数和统计数据。超时与平局分开统计。若有对局运行失败，程序会返回非零退出码，计算胜率和平均值时会排除失败的对局。

## 四个按钮

- **开始对局**：放行开局前的挂起；对局已经在跑时忽略。
- **暂停 / 继续**：走游戏自己的暂停，世界、资金时钟和音频泵都停下，画面继续推流。对仍在挂起的对局发暂停请求会被忽略，所以「等开局」和「跑到一半暂停」始终分得清。
- **录制**：把可见画面（30 帧/秒）和扬声器听到的同一路混音一起录成一个 `.webm`（VP9/Opus，失败退回 VP8）。Chromium 的文件选择器把每两秒的分片直接写盘；没有它的浏览器改为留在内存，到 512 MB 自动停。整个录制期间标签页必须开着。录制跟随世界而不是跟随按钮：任何暂停——面板的、游戏 Esc 菜单的、联机的——都会暂停 `MediaRecorder`，文件时间线因此就是对局的时间线。对局还在等开局时按下它，会先选文件并待命，帧零照样能录进去。
- **结束对局**：按游戏「中止任务」确认后的行为离开对局，随即进入积分页。四秒内要按两次，录像随之收尾，因为积分页不属于对局。

## 整图画面

第五个标签页把整个战场在**一帧**里渲染进固定的 1920x1080 目标，再裁到零售版相机能到达的矩形，所以宽地图能填满画面、上下不留黑边。它是观战模式，不是第二台相机：有观看者订阅时，战术相机固定在角落，迷雾与黑幕被揭开，侧栏不画；游戏窗口只显示一行提示，不画玩家视角。关掉标签页就恢复玩家原来的相机、缩放和可见度。每帧都是一张完整的图、一个 WebSocket 帧发出；回读异步进行，几 MB 的读回不会占用渲染循环；同一路共享混音随画面推给观看者，听到的就是本机实际输出的声音。

这些都不碰模拟：画面模式从不暂停、步进或改写世界。有观看者时整图渲染大约给 `render.world_ms` 增加 4.7 ms，没有观看者时什么都不做。

## 普通构建里的已知风险

面板的实时音频要的是引擎自己的混音，所以 `src/audio/tap_output.rs` 取代 rodio 的 `MixerDeviceSink`，成为**所有构建**的桌面音频输出，带不带 feature 都一样。没有面板时它应当与过去一致——同样的设备选择、窗口失焦同样静音、音效同样是 512 帧周期——但这是这套功能里普通玩家唯一可能听出差别的地方，而且它没有被编译开关隔离。

如果共享输出打不开——设备拒绝固定的 512 帧周期、默认格式既不是 F32 也不是 I16、或根本没有设备——两个播放器都退回 rodio 的默认 sink：声音还在，但可能落在系统默认设备上而不是选项里选的那台，这段时间面板也拿不到音频流。本机验证的是 Windows、48 kHz F32、512 帧周期；其他设备与采样率、独占模式、播放中拔设备、Linux 与 macOS 后端都没实测。

有一处是设计而不是缺陷：面板订阅音频时，本机扬声器静音、零售配乐停止，推流里只有对局的音效和 EVA。

## 限制

快照最多每秒十次，暂停时也如此；面板的明细上限是 32 个阵营、20000 个地图对象、每阵营 16 种名册、8 条生产线、16 支 AI 队伍、每阵营 32 个基地节点。慢客户端会跳过快照。这个构建没有修改器，也没有步进控制；它显示的每个数值都描述当前这次带插桩的运行，插桩成本计算在内。

更深的参考——推流架构、合成数据的 `telemetry-serve`、离线调试工具构建和前端命令——见 [tools/telemetry-dashboard/README.md](../../tools/telemetry-dashboard/README.md)。
