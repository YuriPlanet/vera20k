# 日志与崩溃诊断

VERA20k 每次运行写一份当前日志。桌面版与 Android 位于 VERA20k 文件夹
（工作目录，Android 为应用数据目录）：

- `logs/ra2.log` —— 本次运行。启动时上一次日志会 gzip 切片为
  `logs/ra2-<UTC>.log.gz`；运行中超过 10 MB 也会同样切片，最多保留最新 20 份。
- `logs/ra2-emergency.log` —— 仅在日志队列溢出或日志写入线程出错时产生。
  这里的内容绕过写入线程直接追写；每次启动重新创建，单次运行最多 1 MiB，
  放不下的记录改写 stderr，并在崩溃报告中标明。
- `logs/map-picture-<UTC>-<pid>.log`、`logs/map-picture-<UTC>-<pid>-emergency.log`
  与 `logs/map-picture-<UTC>-<pid>-session.json` —— 隐藏的 `--map-picture` 辅助进程
  每次运行使用独立的日志流、应急日志和会话文件，与主游戏及其他并行辅助进程相互
  隔离。每次辅助运行还写入独立的 `logs/crashes/<run>/`，因此并行服务不会共享日志、
  互相轮转或清理文件、共享会话、互相标记异常或裁剪 `logs/crashes/`；辅助崩溃目录
  不占主游戏的崩溃目录保留名额，全局崩溃目录保留和上次未正常退出的恢复由主游戏
  负责。辅助进程会解析诊断模式并安装原生崩溃处理器；桌面辅助进程经共用启动入口
  也会启动 watchdog，Android 辅助进程自行初始化日志，不启动 watchdog。超过 7 天的
  `map-picture-*` 日志、应急日志、归档和会话文件（包括旧版固定文件
  `map-picture.log`、`map-picture-emergency.log` 与 `map-picture-session.json`）
  会在之后任意一次启动中清理；超过 7 天的 `map-picture-*` 崩溃目录由主游戏或捕获
  启动清理。
- `logs/capture-<UTC>-<pid>.log`、`logs/capture-<UTC>-<pid>-emergency.log` 与
  `logs/capture-<UTC>-<pid>-session.json` —— 捕获运行（`--shell-capture`、
  `--tactical-capture`、`--replay-video`）每次启动使用独立的日志流、应急日志和
  会话文件，因此并行捕获不会轮转、截断或清理 `ra2.log` 及其会话。捕获运行不裁剪
  主游戏的崩溃目录；`capture-*` 与 `map-picture-*` 崩溃目录不占主游戏的崩溃目录
  保留名额，全局崩溃目录保留由主游戏负责。超过 7 天的捕获日志文件会在之后任意
  一次启动中清理；超过 7 天的 `capture-*` 与 `map-picture-*` 崩溃目录会在之后的
  主游戏或捕获启动中清理。
- `logs/session.json` 与 `logs/crashes/<run>/` —— 本次会话标记和崩溃报告
  （`report.txt`、`meta.json`、`ra2-tail.log`，可用时还有 `minidump.dmp`；
  辅助进程超时的崩溃回退另写 `minidump-fallback.dmp`；
  卡死时另有 `hang-<n>.txt` 与 Windows 转储 `hang-<n>.dmp`）。
  上次未正常退出的会话会在下次启动时报告。上次会话的 `run_id` 必须是
  `logs/crashes/` 下的单个普通目录名；带路径分隔符、盘符前缀、`.` 或 Windows
  设备名的值会被拒绝并记录警告，不会用来创建或写入崩溃目录。崩溃文件、会话文件、
  `system.txt`/`report.txt`、`replay.txt`、tail 镜像以及崩溃处理器/辅助进程写入的
  `signal.txt`、`report.txt`、minidump 和卡死转储目标均拒绝符号链接和其他重解析点：
  已有目标以不跟随末级链接的方式打开，新文件与临时名使用独占创建，读取上次会话记录
  使用同样的不跟随检查，`--crash-history` 也会忽略符号链接形式的崩溃文件。
  当前 `ra2.log` 与捕获日志、对应应急日志、根目录 `except.txt`、panic 追加日志
  和日志归档轮转同样遵循不跟随规则：符号链接目标会被拒绝，不会截断或追加到
  链接目标；候选归档名只要已被任何目录项占用（包括悬空链接）就跳过；不是普通
  文件的当前日志会保留原处，不会被改名成归档。`--crash-summary` 同样拒绝
  符号链接或重解析点路径，并忽略崩溃目录内的链接项。
  只有包含真实崩溃证据的目录才占用崩溃保留名额并进入诊断导出：非空
  `signal.txt`、非零 `.dmp`、`hang-*` 或
  `panic-*` 文件，或 `report.txt` 含 `status=crash`、`status=panic`、
  `status=unclean` 或崩溃事件（`native-crash`、`native-signal`、
  `native-fastfail`、`native-abrupt-exit`、`panic`）。正常干净退出的目录会在
  后续主游戏启动时清理，普通启动不会挤掉真实崩溃历史。

## 原生崩溃捕获

Windows 上，致命硬件异常（访问冲突、非法指令、栈溢出、整数除零）在主线程由
MSVC UCRT 的顶层异常过滤函数 `_seh_filter_exe` 接住：只有内部 SEH 帧都不处理时
才会调用它，因此被 SEH 恢复的异常不会进入崩溃捕获。工作线程没有这个回调，由安装
在向量异常处理器（VEH）列表末尾的处理器接住；它排在 wasmtime 等库用于处理自身
异常的靠前处理器之后，只处理致命异常代码，并且只对工作线程生效。处理器安装时为
主线程预留栈空间以支持栈溢出的报告路径，Rust panic 走 panic hook。两个入口共享
同一次捕获状态，同一次异常仍只有一条路径写报告。预启动的 `--crash-helper` 进程
生成 `logs/crashes/<run>/minidump.dmp` 并更新 `signal.txt`/`report.txt`。若辅助
进程 10 秒内未完成，崩溃进程改写独立的
`logs/crashes/<run>/minidump-fallback.dmp`，并在报告中记录
`dump_file=minidump-fallback.dmp`，避免辅助进程稍后重命名覆盖该文件。
交互式启动时，辅助进程写完转储后会显示原生崩溃窗口，列出错误类型、崩溃地址、
线程 ID、转储文件和崩溃目录，并提供关闭、打开崩溃目录与导出诊断包三个操作；
左下角的“项目主页”文本链接会在默认浏览器中打开仓库主页，不会上传任何内容；
导出在后台线程生成 `.zip` 压缩包，期间窗口显示“正在导出诊断包”并保持响应，
完成后在同一窗口显示压缩包路径和文件大小，不再弹出第二个消息框。捕获、`-SPAWN`
及其他自动化启动不弹窗。辅助进程在通知崩溃中的游戏之后才显示窗口，因此异常处理
器不会等待用户点击；辅助进程在设置目录的语言加载前启动，所以窗口使用系统语言。
正常启动会在读取配置、启动工作池和事件循环之前创建崩溃会话、安装 panic hook、
原生处理器与 watchdog；会话在轮转 `ra2.log` 前就已就绪，因此早期启动阶段的崩溃
同样有报告和转储。Windows 上 C 运行库的 `abort()` 通过 UCRT 的 `SIGABRT` 分派
进入同一套捕获流程并生成 minidump；Rust 的 `std::process::abort()` 直接走
fast-fail，绕过用户态异常处理器，此时辅助进程在父进程以 `0xC0000409` /
`0xC0000602` 等致命状态退出后，向 `signal.txt` 和 `report.txt` 追加
`event=native-fastfail`（其他致命退出码记为 `native-abrupt-exit`）和
`dump_status=unavailable`；交互式启动仍会显示崩溃窗口，但进程内存已随退出释放，
无法为这类 fast-fail 生成 minidump。`report.txt` 的 `panic_notified=` 行记录
panic 弹窗是否已经实际显示：主线程 panic（或主线程重新抛出的工作线程 panic）
弹窗后会记下该状态，辅助进程据此避免重复报告和重复弹窗；仅记录、未弹窗的工作
线程 panic 之后若进程以致命状态退出，辅助进程仍会追加 `event=native-fastfail` /
`event=native-abrupt-exit` 并显示原生崩溃窗口。

崩溃前面包屑保存在内存中的固定 32 槽环形缓冲里，记录 `startup/*`、
`lifecycle/*`、`screen/*`、`loading/*`、`save/*`、`load/*` 等低频节点（标签为
不超过 32 字节的 ASCII，`detail` 为整数）。`report.txt`、`hang-<n>.txt`、panic
报告以及原生崩溃行都会附带最多最近 16 条
`breadcrumb={"age_ms":...,"label":"...","detail":...}` 行；信号与异常处理器只从
固定缓冲区复制，不分配内存。致命的 wgpu 未捕获错误会追加一条 `gpu/oom` 或
`gpu/error` 面包屑。

致命的 wgpu 错误在 panic 前会向日志和 panic 消息追加一段有界的
`gpu_memory_snapshot:` 信息（因此会进入 `panic-*.txt` 和崩溃窗口）：wgpu 错误
及来源、适配器信息、设备 limits、后端支持时 wgpu 分配器报告的汇总（总分配/保留
字节、分配与内存块数量以及最大的 8 个分配），以及每个 HD 图片流的页数、字节数、
预算、常驻/解码中/等待帧数和停止状态。`frame` 是页数/字节数发布时的 hook 时钟，
`counts_frame` 是帧计数所来自的最近一次周期汇总的时钟。创建 HD 图片页时遇到的
显存耗尽会被 wgpu 的 `OutOfMemory` 错误作用域接住：该流释放全部 HD 页（用 1x1
占位页替换以保持图集页索引有效），继续绘制游戏像素图片，记录
`gpu/hd_oom_fallback`，不会结束游戏；如果占位页也创建失败，日志会说明旧页仍被
绑定而不会虚报已释放，该流同样停止。游戏内会一次性静默提示玩家：高清图片细节
耗尽显存，本次游戏将改用普通像素图片显示。每流与所有流合计的 HD 图片预算
（`VERA_PICTURE_HD_BUDGET_MB`）见 `docs/en/picture-model-art.md`。致命的 wgpu
显存耗尽还会触发当前运行的 OS GPU 事件查询。

卡死没有异常可抓，由 watchdog 单独记录：主循环超过 10 秒无心跳（Loading 阶段超过
60 秒，或 `sim_expected_long` 的模拟超过 30 秒）且尚未恢复时，watchdog 会在本次
运行的崩溃目录写入 `hang-<n>.txt`（包含卡死类别 `kind`、持续时间、阶段心跳快照和
`stall=` 行），并请求同一个预启动的辅助进程为仍在运行的游戏写全线程转储
`hang-<n>.dmp`。handoff 线程超过阈值仍未完成，或模拟任务超过阈值没有新的
`sim_progress` 时，即使主循环仍在处理窗口事件，watchdog 也会按独立线程卡死分别
报告 `gpu-handoff` / `sim-tick`（日志写 `worker stalled ...`），不再要求主循环
先停住；Loading 阈值、`sim_expected_long` 阈值以及模态对话框、最小化等待和退出
阶段的抑制同样作用于独立线程。同一次连续卡死只捕获一次，恢复后再次卡死会生成新的序号文件。
单次运行最多生成 3 个卡死转储，且新转储开始前要求已有卡死转储加上单文件 64 MB
上限不超过 128 MB；超出后只写 `hang-<n>.txt` 并记 `dump_status=skipped_run_limit`。
辅助进程写完卡死转储后继续等待后续真正的崩溃请求；辅助进程不可用或返回失败时
尝试进程内转储。辅助进程超时则本次不回退（避免与辅助进程写同一文件竞争），并
停用后续卡死请求的辅助进程通道，后续卡死改用进程内转储。转储失败、超时或跳过
大小限制都会写回 `hang-<n>.txt` 的 `dump_status=`。卡死捕获不会结束游戏；
Windows 交互式启动时，辅助进程写完 `hang-<n>.txt` 与 `hang-<n>.dmp` 后会打开与
崩溃弹窗同风格的原生窗口，标题为“VERA20k 没有响应”，显示卡死类型、无响应时长、
卡死报告与转储信息，按钮为继续等待、打开崩溃目录和导出诊断包。窗口在辅助进程的
独立线程中显示，辅助进程仍会继续响应后续的转储与崩溃请求。非交互式启动以及没有
辅助进程的平台不弹窗；Linux、macOS 与 Android 只写 `hang-<n>.txt`，不生成转储。
模态对话框、最小化等待和正常退出阶段不会触发卡死捕获。

Linux、macOS 与 Android 上，`SIGSEGV`、`SIGBUS`、`SIGILL`、`SIGFPE` 与 `SIGABRT`
由信号处理器写入 `logs/crashes/<run>/signal.txt`（包含信号编号、`si_code`、地址与线程号），随后
进程以非零状态退出。启动时会在崩溃目录预写一份 minidump 模板 `minidump.tmp`，
其中包含系统信息、模块列表（Linux/Android 读取 `/proc/self/maps`，macOS 读取
dyld 镜像）和一个线程条目。致命信号到来时，处理器先把信号行与面包屑写入
`signal.txt`，并向 `report.txt` 追加 `status=crash` 及同样的事件与面包屑，然后
才处理转储：保持异步信号安全的处理器只用 `pwrite` 修补模板中的异常流、线程号和
x64 或 arm64 寄存器上下文，同步文件后重命名为
`logs/crashes/<run>/minidump.dmp`；最后向 `report.txt` 追加
`dump_status=ok (minidump.dmp)`，若模板准备、写入或重命名失败则记为
`failed` / `unavailable`，并同步两个描述符。Unix 致命信号路径与 Windows 原生
崩溃路径在信号行、报告事件/面包屑和转储状态都完整写入时，会在 `report.txt`
末尾记录 `write_status=ok`；任一环节不完整时记录 `write_status=failed (...)`，
并指明缺失的是信号、报告还是一般崩溃证据。因此转储卡住或阻塞时，信号与报告
证据已经先写入文件。另有一行独立的 `durability_status=ok|failed` 记录最后
`fsync`/`FlushFileBuffers` 是否完成；它与 `write_status` 分开，因为写入成功
仍可能未能到达存储。该状态行在刷新之后追加，本身为尽力写入，刷新失败时可能缺失或未落盘。信号映射为 Windows 异常码
（`0xC0000005` 访问冲突、
`0xC0000006` 页内错误、`0xC000001D` 非法指令、`0xC0000094` 整数除零、
`0xC0000409` fail-fast）。模板为 Linux/Android 预留 64 KiB 栈区，致命信号到来时
处理器从页对齐的栈指针起通过 `/proc/self/mem` 读取最多 64 KiB，写入转储的
MemoryList 流并修补内存描述符；macOS 没有等价接口，转储仍只含寄存器上下文和
模块列表。正常退出会删除未使用的 `minidump.tmp`。所有平台的 Unix 转储都不含
其他线程的栈；需要完整内存转储时请使用外部调试器（例如 gdb 捕获信号后
`gcore`）。`signal.txt` 还会记录 x64 或 arm64 寄存器和 Linux 主程序加载偏移
`image_bias`；对 PIE 构建用 `addr2line`/`llvm-symbolizer` 解析 `rip` 前先减去
`image_bias`。信号处理器记录后直接以 `128+signal` 退出，因此这些已捕获的信号
不会再走系统的默认 core dump 流程。

在 Windows 上，发生致命错误（包括 Rust panic）或启动失败时，使用与原生崩溃窗口相同的
自绘窗口布局：消息的第一段作为副标题，其余细节自动换行显示在面板中；存在崩溃目录时
显示崩溃目录行及复制、打开崩溃目录按钮，底部提供导出诊断包与关闭按钮以及左下角的
项目主页链接；窗口保持与原生崩溃窗口相同的固定尺寸，内容超出面板时可用鼠标滚轮、方向键或
Page Up/Page Down 滚动，不会被截断；选择导出后在同一窗口显示压缩包路径和大小。其他平台或 Windows 窗口创建
失败时，错误对话框会直接显示日志与崩溃目录的路径，并询问是否立即导出一份诊断包；
选择导出后会显示诊断包保存路径。也可以随时使用下面的命令行方式导出。

## 行格式

```text
[2026-12-22T21:24:31.482Z +8493.412 I main f=234772 t=119252 vera_ai] message
```

- `2026-12-22T21:24:31.482Z`：UTC 墙钟时间，毫秒精度。
- `+8493.412`：进程启动以来的单调秒数，与 watchdog 心跳使用同一时钟；即使系统
  时间被调整，也能把日志行与 watchdog 报告对齐。
- `I`：级别（`E` 错误、`W` 警告、`I` 信息、`D` 调试、`T` 跟踪）。
- `main`：线程名。VERA20k 自建线程包括 `main`、`sim`、`handoff`、`audio`、
  `log-writer`、`watchdog`；第三方未命名线程显示 `unnamed`。
- `f=234772 t=119252`：可选的渲染帧号与模拟 tick 号；帧或 tick 运行过之后才出现，
  启动日志不带。
- `vera_ai`：日志 target。拆分后的 crate 名称会映射回拆分前的稳定 target，
  原 `RUST_LOG` 规则继续有效。
- `] ` 之后为消息正文。

## 用 `RUST_LOG` 过滤

文件日志默认 `info,wgpu_hal=error`，启动前可设 `RUST_LOG` 覆盖，语法与
`env_logger` 相同：

- `RUST_LOG=debug` —— 全部 debug 日志。
- `RUST_LOG=warn,vera_ai=debug` —— 全局 warning，同时打开 `vera_ai` 决策细节。
- `RUST_LOG=vera20k_core::sim=trace,wgpu_hal=error` —— 最长 target 前缀优先。
- `RUST_LOG=info/desync` —— 只保留消息含 `desync` 的行（按正文过滤）。

VERA AI 的决策细节（`vera_ai`）已降为 debug，默认级别不可见；团队协调姿态切换等
低频里程碑保留 info。依赖的 HTTP/WebSocket 客户端（`ureq`、`tungstenite`）即使
设为 `trace` 也封顶在 info，不会记录凭据。

## 诊断模式

设置 `VERA_DIAGNOSTIC=1` 或用 `--diagnostic` 启动，可临时开启高频诊断：watchdog
每秒写一条 `heartbeat` INFO 日志（target 为 `diagnostic`），渲染 pass 汇总周期从
60 秒降到 5 秒。需要更细的模块日志时再配合 `RUST_LOG`。

诊断模式默认在 600 秒或新增 10 MB 日志后自动关闭，先到者生效。
`VERA_DIAGNOSTIC_TTL=<秒>` 可覆盖时间上限，范围钳制为 30–3600 秒。关闭时日志会写
`diagnostic mode auto-disabled after <N>s`；`session.json`、`meta.json`、崩溃报告和
导出的诊断包都会记录诊断模式是否仍在生效（`"diagnostic"` / `diagnostic_mode=`）。
该模式不改变游戏规则或联机内容。

## 系统事件（`system.txt`）

上次会话未正常退出时，下次启动会在后台 `diagnostics-<run>` 线程查询崩溃时间窗内
的操作系统 GPU/显示事件：从上次日志最后写入前 60 秒到本次启动后 30 秒。本次会话
发生 GPU device lost 时也会为当前运行触发一次收集。单次查询最多等待 10 秒；命令退出
后收集 stdout/stderr 各最多额外等待 0.5 秒，以免孙进程仍占着管道时无限阻塞。首选
方式失败时可能再执行一次同预算的回退查询（最多约 22 秒）；最多保留 200 条匹配事件，
不阻塞启动、不弹控制台黑框。

- **Windows：** 首选 Event Log API（`EvtQuery`/`EvtRender`），失败时降级为
  `wevtutil ... /f:xml`；provider 包括 `nvlddmkm`、`Display`、`dxgkrnl`、
  `WHEA-Logger` 与 `Kernel-Power`。
- **Linux：** `journalctl -k --since @<epoch> --until @<epoch>`（UTC），不可用时
  退化读取 `/var/log/kern.log` 尾部并筛选 NVRM/Xid、amdgpu、i915、DRM、Wayland、
  PipeWire 等行。
- **macOS：** 通过 `log show` 查询 IOAccelerator/GPU/Metal/NVRM 消息；首选
  `--timezone utc`，不支持时把查询窗口换算为本地时间再回退，并在报告中标记
  `time_zone=local`。

`logs/crashes/<run>/system.txt` 头部始终写明 UTC 查询窗口、数据源、事件时间戳时区
（`time_zone=UTC|local`）和状态；本地时区回退还会在 `note=` 中说明时间戳处理方式。内容为匹配
事件、明确的 `no matching events in the query window`，或带原因的
`status=unavailable`（例如 permission denied）。没有匹配事件本身也是证据：某些驱动
冻结不会留下 Xid/TDR，应结合 watchdog 行和 GPU 驱动版本判断。

## 导出诊断包

在 VERA20k 目录运行游戏可执行文件：

```text
vera20k --export-diagnostics [压缩包] [--quiet] [--include-replay] [--no-dumps]
```

不指定压缩包时输出到 `logs/diagnostics-<UTC>.zip`。指定的路径没有 `.zip` 后缀时会
自动补上；如果指定的是已有目录，则在该目录中生成默认文件名。成功时 stdout 只输出
一行 JSON：

```json
{"exported_to":".../logs/diagnostics-<UTC>.zip","files":["logs/ra2.log","..."],"size_bytes":12345}
```

`exported_to` 是压缩包的绝对路径，`size_bytes` 是压缩包本身的字节数。人类可读摘要写到
stderr；`--quiet` 只抑制该摘要。失败时返回非零退出码、错误写到 stderr，stdout
不输出任何半截 JSON。导出时先在目标目录旁的临时目录收集内容，再写入同目录的临时
ZIP 文件，完成后才替换目标文件；失败时只清理临时文件，不会删除或截断已有诊断包。
导出拒绝符号链接形式的日志目录、日志/会话文件、崩溃目录入口、`replay.txt` 引用
和 `VERA.INI`。输入文件通过逐级目录句柄锚定的不跟随链打开，因此导出期间把
`logs/`、`crashes/` 或 `replays/` 的父目录重命名为符号链接/重解析点也无法把
读取重定向到别处；Unix 上只预先解析根目录下由 root 管理的系统级链接（例如 macOS 的
`/var`、`/tmp`），其他父级符号链接仍会被拒绝。所有平台都会直接拒绝包含 `..` 的路径
而不会按词法折叠；诊断暂存文件使用同样的最终句柄检查。

诊断包收集当前运行的实时日志（`ra2.log`，或正在使用的
`map-picture-<UTC>-<pid>.log`／`capture-<UTC>-<pid>.log`）、其他存在的固定日志流
（`ra2.log`、旧版 `map-picture.log`）、`logs/` 中最多 4 条最近写入的
`map-picture-*` 与最多 4 条 `capture-*` 日志流（因此独立运行
`--export-diagnostics` 也会带上最近的辅助与捕获日志）、存在时各自的应急日志、
最近最多 5 份 `.log.gz` 归档（合计，解压并脱敏为文本；超过 8 MiB 的归档只保留
最新 8 MiB，并从完整日志行边界开始；压缩输入超过 64 MiB 或解压工作量超过
64 MiB 时省略）、
`session.json`/`*-session.json`、
最近最多 3 个主游戏崩溃目录（当前会话优先）和最多 2 个辅助/捕获崩溃目录（含
minidump）、环境信息、`VERA.INI` 中选定的图形/音频/
网络字段，以及说明各文件用途的 `README.txt`。包内正文总量上限为 256 MiB；超出
上限的文件会被省略并列出在 `README.txt` 中（优先保留文本证据，minidump 排在
后面）。超过 8 MiB 的实时 `.log` 文件只保留最新 8 MiB 尾部（尽可能从完整日志行
边界开始，并在开头加上 `[diagnostics log head truncated]` 标记）；其他超过 8 MiB
的文本文件保留前 8 MiB，并在末尾加上 `[diagnostics text truncated]` 标记。
游戏每次保存 replay 时会把相对游戏根目录的路径（例如
`replays/replay_tick123_1760000000.vrep`；旧版 `.json`、`.json.gz` 和 `.rep`
引用仍可识别）写入
`logs/replay.txt` 和当前崩溃目录的 `replay.txt`，并向本次运行的 `report.txt`
追加 `replay=recorded (see replay.txt)` 作为状态提示；实际导出读取的是独立的
`replay.txt` 中的路径，而不是 `report.txt`。只有指定 `--include-replay`
才复制 replay 文件，单文件最大 64 MiB，并且同样受包总量上限约束；超过 64 MiB 的
replay 会被省略并列出在 `README.txt` 中，否则只保留该引用。导出只接受位于游戏
自身 `replays/` 目录内的引用，拒绝绝对路径、`..`、符号链接和非 replay 后缀。
`--no-dumps` 会省略二进制 minidump 与卡死转储，但仍保留文本
报告、崩溃目录文件清单，并在 `README.txt` 中注明转储按请求省略。原生崩溃或卡死
窗口中点击“导出诊断包”使用弹窗预设：在同样上限内同时包含 replay 文件与二进制
转储。家目录前缀替换为 `~`；URL 用户信息（例如
`https://user:pass@host/`）以及 `Authorization`/`Basic`/`Bearer`、`launch`
ticket、relay grant 和 token/password/secret 等疑似凭据值替换为
`<redacted>`。OS 事件文本仍
可能包含主机名、地址、进程名或硬件标识；二进制 minidump 按原样复制，分享前请
检查 `system.txt` 和二进制 minidump。诊断包不会自动上传。

## 本地崩溃摘要

```text
vera20k --crash-summary <崩溃目录 | dmp 文件>
```

`--crash-summary` 只读地把本地摘要输出到 stdout；路径不存在、参数错误或转储格式
损坏时在 stderr 说明并以非零状态退出。传入崩溃目录时，它列出目录文件、`report.txt`
与 `hang-<n>.txt` 的关键状态行（`status`、`event`、`kind`、`stalled_s`、
`dump_status`、`write_status`、`durability_status` 及崩溃 `code`/`addr`/`tid`），并摘要目录中的每个
`.dmp`。传入
minidump（Windows 或 Unix）时，它不依赖调试器，直接读取 MDMP 头、系统架构、
异常流、x64 或 arm64 寄存器上下文与模块列表，输出异常码、地址、线程号，
以及 `module.dll+0xOFFSET` 形式的 `crash_location`；转储带 MemoryList 流时还会
输出 `memory: <字节数> in <段数> range(s) ...` 摘要。辅助进程写的崩溃转储以及
辅助进程超时后的进程内回退转储可能没有异常流；此时目录模式会从 `report.txt` 的
`event=native-crash`（以及
`event=native-fastfail` / `event=native-abrupt-exit`）行读取 `code`/`addr`/`tid`
并注明来源，仍会用转储的模块列表解析地址。卡死转储没有异常流，会标注为活动进程
转储。损坏或截断的转储会被当作错误拒绝而不会 panic；不会上传或修改任何文件。
符号链接或重解析点路径以及崩溃目录内的链接项会被拒绝或忽略；超过 64 MB 写入
上限的转储会在读取前按文件大小直接拒绝，不载入内存。把输出的地址或模块偏移
交给下方对应平台的本地符号化命令即可解析源码行。

## 本地崩溃历史

```text
vera20k --crash-history [--limit N] [--dir <logs/crashes>] [--json]
```

`--crash-history` 只读地列出 `logs/crashes/`（或用 `--dir` 指定的目录）中最近的
崩溃、卡死、panic 与未正常退出会话，默认显示最新 10 条，`--limit` 可取 1–100。
每条记录给出一行摘要（时间、类型、`event`/`code`/`addr`/`tid`、挂起次数、转储文件
与大小、运行 ID，存在非 `ok` 的 `write_status`/`durability_status` 时也会显示
失败原因）以及崩溃目录路径；`--json` 输出同样字段的机器可读结果，并包含
`write_status` 与 `durability_status` 字段（未记录时为 `null`）。卡死记录的
`event` 取自最新的 `hang-<n>.txt`，而不是会话初始的
`event=running` 或之后的 `clean-exit`。正常退出且没有卡死记录的会话不会列出。

## 发布符号

`.github/workflows/release.yml` 的发布构建会在最后一次 `shipping` PGO 编译中保留
函数名与行表（`-Cdebuginfo=1`），随后把调试信息单独归档并从发布程序中剥离：

| 平台 | 归档符号 | 符号化命令 |
|---|---|---|
| Windows | `vera20k.pdb` | `llvm-symbolizer --obj=vera20k.exe --pdb=vera20k.pdb 0xADDRESS` |
| macOS | `vera20k.dSYM` | `atos -o vera20k.dSYM/Contents/Resources/DWARF/vera20k -arch arm64 -l LOAD_ADDRESS 0xADDRESS` |
| Linux | `vera20k.debug`（由 `objcopy --only-keep-debug` 生成） | `addr2line -e vera20k.debug -f -C 0xADDRESS` |

Linux x64 的最后一次编译还会设置 `-Cstrip=none`，否则 Cargo 会在链接游戏时剥离
行表。如果该归档中没有游戏本身的行表，或发布程序中仍残留行表，发布构建就会失败。
Linux ARM64 归档只能给出函数名，没有行号：带行表编译时，其 16 GB 构建机很可能
耗尽了内存。

符号作为工作流产物 `symbols-vera20k-<version>-<platform>-<stamp>-<sha>` 上传，
保留 90 天；工作流产物的访问范围随仓库权限。本仓库是公开仓库，因此这些产物
仍是可下载的工作流产物，但不要把它们附到 release 或 issue。
`metadata.json` 记录 target、version、build、commit、签名前构建产物的程序与
符号 SHA-256，以及原生调试标识（PDB GUID/age、Mach-O UUID 或 ELF build-id）。
`README.txt` 列出对应平台的命令。平台签名步骤可能在归档后改变可执行文件字节；
符号化时按调试标识（PDB GUID/age、Mach-O UUID 或 ELF build-id）匹配，签名会
保留这些标识。安装包不包含 PDB、dSYM 或 `.debug` 文件。符号可能
暴露源码路径和内部名称，把它当作可选构建产物而非随游戏发布的文件。

## 队列、刷盘与溢出

日志先进入 8192 行有界队列，由 `log-writer` 线程批量写入，至少每 50 ms 刷盘；
错误立即刷盘。`Error`/`Fatal` 使用独立的 64 行优先队列。普通队列满时，
`Info`、`Debug`、`Warning`、`Trace` 被丢弃，下一批写入
`dropped N log records (log queue full)` 汇总；优先队列也满时错误直接追写到
`logs/ra2-emergency.log`，随后日志会补记 `error queue overflowed`，崩溃报告则带上
`log_incomplete=true`、`log_dropped_records` 与 `log_error_overflow`。应急日志
达到 1 MiB 上限后，后续溢出记录改写 stderr，报告标记
`log_emergency_capped=true`。

日志文件写入失败会增加 `log_write_failures` 与 `log_lost_write_lines`，刷盘失败会
增加 `log_write_failures`，两者都会使 `log_incomplete=true`。刷盘会分别等待普通队列
与优先队列：请求之后写入的优先错误记录不能顶替仍在排队的更早普通记录。日志写入线程
panic 或应急日志完全无法写入时，报告会分别标记 `log_writer_panicked=true` 或
`log_emergency_failed=true`，并使 `log_incomplete=true`。即使队列为空，只要
日志写入线程在刷盘阶段卡住超过两秒，watchdog 也会写应急告警。

正常退出刷盘最多等待 2 秒，panic hook 每次刷盘最多等待 5 秒；因此磁盘故障或卡死
不会让游戏或崩溃报告无限挂住。

## 浏览器版

浏览器版不写本地日志、session 或崩溃目录，也不启动 watchdog 与日志写入线程；
日志同时输出到浏览器 console 和固定大小的内存环（最多 256 KiB、4096 行）。
页面底部 **复制诊断信息** 会附带引擎日志，**下载日志** 会保存
`vera20k-browser-log.txt`。panic hook 的 panic 行也进入同一个环，刷新页面即清空。

## 看报告时先查什么

1. 在 `logs/ra2.log` 搜索 `watchdog`（哪个组件停滞、停了多久）以及 `dropped`、
   `error queue overflowed`、`diagnostic mode auto-disabled`。
2. 看 `logs/crashes/<latest>/report.txt` 的 `event`、`dump_status`、`diagnostic`、
   心跳 JSON 和日志不完整标记。开头一行是 `status=running`，之后追加或重写的
   `status=`（`crash`、`panic`、`clean` 或 `unclean`）才是本次运行的最终状态。
3. 打开 `logs/crashes/<latest>/system.txt`，核对 UTC 查询窗口、数据源和匹配到的
   GPU/显示事件（或明确的无匹配/不可用原因），再对照 GPU 驱动版本、厂商修复和已知
   Xid/TDR 报告。
4. 查看冻结或退出前最后几行：`logs/ra2.log` 与 `ra2-tail.log`。提交问题时附上
   `logs/ra2.log`、`logs/session.json`、`logs/crashes/<run>/report.txt` 与
   `system.txt`，或者用 `--export-diagnostics` 在本地导出诊断包后手动附上（工具不会
   自动上传）。