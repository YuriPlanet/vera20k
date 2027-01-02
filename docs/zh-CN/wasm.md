---
layout: default
title: "浏览器 WebAssembly 预览版"
lang: zh-CN
---

# 浏览器 WebAssembly 预览版

[English](../en/wasm.md) | [简体中文](wasm.md)

Wasm 是与 macOS、Windows 和 Linux 并列的第四个可选构建目标，复用现有客户端、规则、模拟、菜单和加载模块。默认浏览器包为单机版；可选联机传输使用独立的 `wasm-net` feature。构建成功不代表已经完成浏览器实机游玩验证。

## 构建

需要稳定版 Rust、Python 3.11 或更新版本，以及与 `Cargo.lock` 中 `wasm-bindgen` 版本一致的 `wasm-bindgen-cli`（当前为 0.2.127）。

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.127 --locked
python3 tools/wasm/build.py
```

构建工具使用 `--target wasm32-unknown-unknown --no-default-features --features wasm` 将客户端库构建为 `cdylib`，再将绑定代码、宿主页面、冰面地形和遭遇战地图打包到 `target/wasm-dist/`。默认使用玩家下载的 `wasm` profile：按体积优化、fat LTO、单个 codegen unit、不含符号名，构建耗时是 `fast` 的数倍（2026-11-09 实测：单人版 Wasm 为 16.5 MB，brotli 压缩后 4.6 MB；`fast` 为 45.6 MB 和 10.3 MB）。修改代码时可加 `--profile fast`，也可加 `--profile release`。工具会检查绑定 CLI 与 lockfile 的版本是否一致，并为引擎设置 8 MiB 的 Wasm 栈。它还会先为主机构建 `src/bin/snapshot-layout.rs`：浏览器版引擎把存档布局 ID（`VERA20K_SNAPSHOT_LAYOUT`）编译进去，而不是在运行时追踪存档类型。桌面版的产物类型、默认 feature 和构建命令保持不变。

浏览器版引擎不内嵌任何界面字体。这些字体（Noto Sans、Noto Sans CJK 及 19 种文字的字体，约 30 MB）和 Unifont 的 CJK 字形表连同许可证复制到 `pkg/fonts/`。引擎加载后立即开始获取用于补画 GAME.FNT 缺字的 Noto Sans 和字形表，两者都到达后 `fonts_ready()` 才 resolve：调用 `start_game` 或 `start_spawn` 前需先 await 它，否则这两个函数会报错。其余字体在文字首次需要只有该字体才有的字符时（例如聊天里的泰文名字）才获取。托管该包的站点也必须提供这个目录。每个 URL 带有文件版本，浏览器在引擎更新后仍可沿用已缓存的字体。托管方还需在绑定代码旁提供 `pkg/Terrain/vera_ice.mix` 和 `pkg/Terrain/vera_ice_tiles.ini`。引擎会将它们读入虚拟目录 `/Terrain/`。探测带有 `VeraIce=yes` 的地图前也要等待 `fonts_ready()`。缺少这些文件时，其他地图仍可启动。浏览器版不设置窗口图标。

可选联机版的构建命令：

```sh
python3 tools/wasm/build.py --network
WS_PROXY_URL=wss://gateway.example.com python3 tools/wasm/build.py --network
```

`--network` 选择 `--features wasm-net`。`WS_PROXY_URL` 会编译进该版本，默认值为 `wss://wss.vera20k.com`；修改后需要重新构建。请提供不含路径、查询串、片段或凭据的完整 origin。只有本地开发的回环地址可以使用 `ws://`，例如 `WS_PROXY_URL=ws://localhost:8788`。桌面版和浏览器单机版不使用此设置。两种模式均输出到 `target/wasm-dist/`；重新构建单机包会移除联网专用 JavaScript 及对应导入。

联机包需要单独运行的 [WS/UDP 网关](../../tools/wasm/gateway/README.zh-CN.md)。默认域名只是构建设置，不保证服务已部署。网关将每条二进制 WS 消息作为一份原始 UDP 数据报转发，并代理现有 HTTPS 大厅请求。原游戏协议和服务器保持不变。状态归属、编译边界和运行验收要求见[联机实现说明](wasm-net.md)。

等价的编译命令如下，不包含 JS 打包：

```sh
python3 -m tools.cargo_run -- rustc -p vera20k --lib \
  --target wasm32-unknown-unknown --no-default-features --features wasm \
  --profile fast --locked --crate-type cdylib -- -C link-arg=-zstack-size=8388608
```

## 本地预览

```sh
python3 -m http.server 8000 --bind 127.0.0.1 --directory target/wasm-dist
```

在支持 WebGPU 或 WebGL2 的浏览器中打开 `http://localhost:8000`。页面要求安全上下文，即 HTTPS 或 localhost。请选择直接包含 `ra2.mix` 和 `ra2md.mix` 的《尤里的复仇》游戏文件夹，不要选择上一级目录。启动器会先检查这两个文件，再读取子目录。仅支持目录输入框的浏览器会一次性提供文件列表。联机时房主可能会向房间内的玩家共享所选地图及其预览图，其他游戏资源仍留在本地。点击“开始游戏”时会准备音频，以满足浏览器自动播放策略。托管该页面时需在同级目录一并提供 `assets/` 与 `Maps/` 文件夹。首次启动（或更换文件夹）时，页面会把所选文件复制到源私有文件系统并写入完成标记，后续访问即可直接一键启动而无需重复复制；引擎在游戏需要时从中按需读取（[游戏文件](#游戏文件)），因此安装目录需要同样多的可用磁盘空间，内存只占游戏实际用到的部分。

宿主页面通过当前 origin 的 IndexedDB 恢复设置和存档，并排队保存后续写入。页面会显示存储失败和待写入状态。引擎先完成内存写入，异步存储事务随后才会完成；关闭页面前应等待已保存状态。清除站点数据会删除这些副本。持久化回调只上报 `/saves/` 下的文件，也就是 `restore_user_file` 接受的范围。宿主可在启动前注册 `set_replay_callback((name, bytes) => ...)`。自带页面在单独的 IndexedDB 数据库中保留最近一段诊断录像。导入的零售资源会保留在浏览器存储中，直到清除或更换文件夹。

在支持 File System Access API 的浏览器中，勾选“在此设备上记住该文件夹”后，启动器才会在单独的 `vera20k-wasm-launcher` 数据库中保存只读句柄。下次点击“继续”时会再次检查浏览器权限。旧版本自动保存的文件夹记录将被移除，不会打开对应目录。点击“忘记文件夹并清除副本…”并确认后，将清除本站记住的文件夹和导入的游戏文件副本，保留原始文件、存档、设置、记住的账号和录像。如需撤销文件夹访问权限，请在浏览器的网站设置中操作。

## 多线程构建（实验性）

`--threads` 让每个 tick 在绘制旁边的模拟 Web Worker 上运行，tick 内的并行工作运行在由 Web Worker 组成的 Rayon 线程池上，可以和 `--network`、`--lan` 同时使用。它需要固定版本的 nightly，因为标准库要带 Wasm atomics 重新编译。桌面版和默认浏览器包仍使用 stable。这个选项不计入[构建校验](../en/Networking.md#build-check)：多线程包可以和不带它构建的同一个包联机。

```sh
rustup toolchain install nightly-2026-10-15 --profile minimal --component rust-src --target wasm32-unknown-unknown
python3 tools/wasm/build.py --threads
python3 tools/wasm/serve.py
```

共享内存要求跨源隔离，所以页面必须带上 `Cross-Origin-Opener-Policy: same-origin` 和 `Cross-Origin-Embedder-Policy: require-corp` 响应头。`serve.py` 会发送这两个头；普通的 `http.server` 不会，此时宿主页面会提示缺少响应头。其他宿主同样要发送它们，并在 `init()` 之后等待 `initThreadPool(workers)` 完成；不调用时，这个包会在主线程上串行执行模拟工作。

渲染、音频、输入和网络会话留在主线程，主线程从不等待其他线程，因为在主线程等待会 trap。页面还可以让 tick 在绘制旁边的模拟 Worker 上运行，和桌面版的模拟线程一样（[浏览器](../en/sim-thread.md#the-browser)）。它默认关闭：在 `start_game` 或 `start_spawn` 之前调用 `set_simulation_thread("1")`（自带宿主页面用 `?simulation-thread=1`）。之后 tick 的开销超过发布一帧时，这一帧交给 Worker；`"always"` 把 Worker 能接的每一帧都交给它，`"0"` 保持关闭。tick 运行期间，页面绘制最近发布的帧，并把窗口事件留到 tick 回来后再处理。仍在主线程 tick 的帧（关闭 Worker 时是全部帧；否则是后面还有一轮的追帧、回放、网络恢复）在线程池工作期间自旋等待，不运行引擎代码。结果不依赖线程池大小，也不依赖 tick 在哪个线程运行。模拟 Worker 上的 panic 或 trap，或线程池 Worker 在它的 tick 中的 panic，会在下一帧以 `engine-error` 上报；线程池 Worker 在主线程 tick 中的 panic 仍会让主线程一直自旋，页面会卡死。

## 兼容边界

所有浏览器实现都要求同时启用 `wasm` Cargo feature 和 `wasm32-unknown-unknown` 目标。在桌面目标上启用 `wasm` 仍会选择桌面实现。未启用 `wasm` 的浏览器构建会被拒绝。

- `util::time` 在桌面端重新导出现有标准时钟，在浏览器端导出 `web-time`；模拟 tick 和 RNG 算法不变。
- `util::file_system` 在桌面端重新导出标准文件操作。浏览器中零售文件挂载在 `/retail`，按需读取（[游戏文件](#游戏文件)）；导入的 Mod 位于 `/mods/<文件夹>`，存档位于 `/saves`，配置位于 `/saves/profile`；导入文件的 MIX 归档共享导入字节，不使用内存映射。
- 浏览器通过现有并行工作接口串行执行工作。桌面端仍选择原生 Rayon 和工作线程路径。
- GPU 获取通过现有初始化任务让出执行。渲染使用离屏 sRGB 帧和 canvas 呈现 pass。浏览器纹理上传不会阻塞等待 GPU 完成。
- 没有可用的 WebGPU 适配器时，浏览器构建回退到 WebGL2。WebGL2 没有存储缓冲、计算着色器和重解释格式的纹理视图，因此用到这些能力的渲染器只在该设备上改用等价的渲染目标实现（`render::webgl`、`gpu::webgl_fallback`）；其他设备的路径不变。桌面的 OpenGL 兼容模式请求同样的设备；着色器编译器拒绝存储数组的 Metal 设备（`gpu::storage_array_refusal`）也是如此。原生测试会把这些着色器翻译为 GLSL ES 3.00，设置 `VERA20K_TEST_WEBGL_FALLBACK=1` 可在原生设备上让 GPU 基准测试走回退路径。
- 浏览器入口提供 canvas、状态回调和存储回调；现有 App 继续负责启动和对局生命周期。

只有同时启用 `wasm-net` 和浏览器目标，才会启用 Fetch、WS socket 和延后的联机加载等待。桌面构建（包括启用 `wasm-net` 的构建）仍使用原生 UDP、阻塞 HTTPS 和线程调度。仅启用 `wasm` 的单机包仍会在网络入口明确返回不支持错误。浏览器不支持 LAN 发现和直接 UDP 连接。

联网版在遭遇战和允许自定义地图的在线房间中支持“选择地图 → 在线地图”。宿主页面需在同源的 `/v1/library/` 下提供公共地图库。客户端通过匿名 GET 请求读取 `catalog`（含预览信息，最多 32 MiB）、`index`（2 MiB）和 `categories`（1 MiB）。后两者分别提供地图尺寸和分类，可省略。玩家确认使用地图后，客户端才请求 `maps/<sha256>`，核对长度和 SHA-256 后保存至浏览器配置目录。这些文件可能超过大厅消息的大小限制，应与 WebSocket 网关分开提供。

浏览器版也不支持在独立线程上生成地图的“生成地图”对话框，以及同步 GPU 截图／捕获。页面改用 `generate_map(input)` 生成随机地图文件（[随机地图](../en/spawn.md#random-maps)）：多线程包也在页面线程上生成，因为只有这个线程读取零售文件（[游戏文件](#游戏文件)）。非美式键盘布局中需要 Shift 的标点快捷键尚未完全映射。聊天框通过引擎在激活时加到页面上的隐藏 textarea 接收输入法文字（`src/web/ime.rs`），宿主页面无需为此添加标记。大型图集工作和同步存档准备仍可能阻塞浏览器事件循环；运行和性能验证尚待完成。

## 检查

```sh
python3 -m unittest tools.tests.test_cargo_run
python3 -m tools.cargo_run -- test -p vera20k-util --lib --features wasm util::file_system::tests
python3 -m tools.cargo_run -- test -p vera20k-assets --lib --features wasm assets::mix_archive::external::tests
python3 -m tools.cargo_run -- test -p vera20k-rules --lib --features wasm rules::voxel_asset_catalog::lazy_model::tests
python3 -m tools.cargo_run -- test -p vera20k-sim-execution --lib --features wasm sim::parallel_web_tests
python3 -m tools.cargo_run -- check -p vera20k --lib --bins
python3 -m tools.cargo_run -- check -p vera20k --lib --bins --features wasm
node --test tools/wasm/tests/*.test.cjs
npm --prefix tools/wasm/gateway ci
npm --prefix tools/wasm/gateway test
python3 -m unittest tools.tests.test_wasm_build
```

内存文件系统测试覆盖嵌套资源、归档字节共享、缺失文件、目录创建、排他创建存档、恢复修改时间，以及挂载文件的按范围读取；MIX 测试检查挂载文件中的归档打开时只读索引、每个条目只读一次，并与内存中的同一归档读出相同结果；声明模型测试检查绑定时用一份骨架审核模型，其部件和包围盒与完整模型相同，首次绘制时完整解码文件一次，文件字节已变时不绘制；读取器自己的测试（`tools/wasm/tests/retail_reader.test.cjs`）在 Node worker 线程中运行它的 Worker 协议。串行工作测试将有序结果与原生执行进行比较。独立的手动 Wasm workflow 打包单机和联机版本，不改变桌面 workflow。网络检查覆盖传输边界和平台隔离；完整的浏览器之间及浏览器与桌面之间的对局、状态收敛、重连和对局结束后的重新进入都需要实机游玩验证。浏览器渲染结果、音频、持久化数据重新加载及存档读写也需要运行验证。

## 生命周期回调

在 `init()` 后、`start_game` / `start_spawn` 前注册
`set_lifecycle_callback(callback)`。回调接收结构化 JavaScript 对象：

- `match-ended`：`event.match` 携带结果、退出码、连接模式、对局 ID、本地
  SourceIndex、帧数、时长、对手离开标志及错误原因，并附地图来源、地图名称、
  本地 House、十进制字符串种子和结算快照。每个已开始并结束的对局只通知一次；
  战役重开按 `quit` 结束，局内读档直接替换对局、不发送该事件。原版多人地图通常
  没有 `[Basic] Name`，此时 `map_name` 为 `null`。
  结算快照直接读取模拟已有结果，不额外消耗 RNG；没有快照时 `scores` 为 `null`。
  只有在线 relay 对局附带 `network_quality`：本客户端按墙钟时间观察到的对局时长、
  追帧、网络缺口与修复、指令往返时间、帧耗时与帧率、降速以及失步和重连情况。桌面
  `-SPAWN` 把同一对象写入 `spawn_result.json`，每个客户端也会在对局交还网络传输时
  记录一次 `Network quality:` 日志。
- `engine-exited`：引擎收尾后通知一次，`reason` 为 `quit`、`match-ended` 或
  `error`，`error` 携带错误文本或 `null`。资源加载失败后点击退出也携带原错误。
- `engine-error`：panic 的尽力通知，不能视为已正常收尾。浏览器终止页面或
  没有经过 panic hook 的 Wasm trap 无法保证回调。
- `graphics-lost`：浏览器丢失了画布的 WebGL 上下文，且引擎无法在新设备上重建
  画面：上下文 10 秒内没有恢复、同一页面第四次丢失，或重建失败（对局加载中或
  播放影片时丢失，或重建后的画面遇到 wgpu 错误）。`error` 携带原因。对局仍在
  网络对局中运行但不再绘制，直到宿主重新加载页面并回到对局。引擎自行恢复的
  丢失（`App::recover_graphics`）不发送事件。

外部 `start_spawn` 启动的对局跳过结算页“继续”和战役下一关，在已有网络
finish/leave 收尾完成后发送 `match-ended`，随即请求退出引擎，然后通知
`engine-exited`。普通菜单启动仍保留结算和返回菜单流程。未开始对局的启动
失败不生成虚假的对局结束事件。

旧的 `spawn:finished:<json>` 状态通知保留一次。因 `ExpectedRulesDigest` 不符而被拒的启动，会在该报告中加上 `"failure": "rules_mismatch"` 和本游戏的 `rules_parts`（[规则分项](../en/spawn.md#rules-parts)）。

`engine-exited` 回调返回后，同一页面可以再次调用 `start_spawn`：先用
`import_spawn_file` 导入下一局的文件，调用 `prepare_audio`，并传入新的画布。
已挂载的零售文件会保留；两局之间可以用 `mount_retail` 挂载别的文件。
`restore_user_file`、`probe` 和 `generate_map` 在两局之间可用，每局都会重新读取设置。输出用的
`AudioContext` 也会保留，所以后续启动不需要新的用户手势。一局在 `/spawn` 下的
文件在退出时删除。`can_start_spawn()` 表示能否再次启动；对局运行中、`start_game`
之后和 panic 之后都为 false，这些情况需要新页面/实例。线性内存不会缩小，宿主可在
`memory.buffer.byteLength` 接近 4 GiB 上限时改用新页面。

### 游戏文件

引擎从不下载零售资源，也不把它们放在内存里：页面把它们保存在源私有文件系统（OPFS）中，引擎在游戏需要时读取，和桌面版读取内存映射的归档一样。

- `mount_retail(files)` 接受 `[name, handle]` 数组，`name` 是相对资源路径（`"ra2md.mix"`、`"Taunts/TAUAM05.WAV"`），`handle` 是该文件的 OPFS `FileSystemFileHandle`，返回 Promise。所有文件打开、大小已知后 resolve。另一个页面占用某个文件时（OPFS 同步访问句柄是独占的：游戏在另一个标签页中打开）以消息开头为 `in_use:` 的 `Error` reject，其他情况以浏览器的错误 reject。开始之前或引擎退出之后再次调用，会先关闭上一次的文件；游戏运行时会被拒绝；Promise 结束前的启动也会被拒绝。玩家从自己磁盘选择的文件不在 OPFS 中：先复制进去，自带页面就是这样做的。
- 引擎的 snippet（`src/web/retail_reader.js`）用内联源码（Blob URL，所以限制 Worker 的 Content-Security-Policy 必须在 `worker-src` 中允许 `blob:`）启动一个专用 Worker 并交给它这些句柄；Worker 为每个文件打开同步访问句柄，通过两个 SharedArrayBuffer 响应每次读取，因此页面必须跨源隔离。页面线程不能等待，会自旋到数据就绪（读 1 MiB 不到 1 毫秒）；5 秒内没有回应的读取作为 I/O 错误失败。`pagehide` 时关闭这些文件，供其他页面打开；从往返缓存恢复的页面不能再读取它们，需要重新加载。
- 挂载文件中的 MIX 归档打开时读取头部和索引，每个条目在游戏第一次请求时读取，之后在归档存在期间保留；其中嵌套的归档同样在原位置读取。尚未保留的条目的共享引用（主题音乐、影片）只为该播放者读取，播放完即释放。零散文件（INI、嘲讽语音）在请求时整体读取。游戏读到的字节和桌面版相同，所以规则摘要和文件哈希与桌面玩家一致。读取失败只记录一次日志，该条目视为不存在。
- 只有页面线程读取这些文件：多线程包的线程池 Worker 和模拟 Worker 不能读取，所以 `generate_map` 在页面线程上运行。

### Mod 和分块导入

浏览器构建和桌面一样使用 Mod（`app::mods`、docs/en/modding.md）：Mod 的文件像复制到游戏目录上一样被读取。页面没有玩家自己的 Mods 文件夹，由页面导入一局要用的 Mod：

- `import_mod_file(folder, name, bytes)` 把 Mod 的一个文件放到 `/mods/<folder>/<name>`，和 `import_spawn_file` 一样只能在两局之间调用。
- `set_mod(folder)` 指定下一次 `start_spawn`、`start_game` 或 `probe` 用哪个 Mod（`null` 为不用）。它相当于桌面 VERA.INI 的 `[Paths] Mod`：文件夹不存在或 `Needs=` 高于当前版本时，按原版开局并说明原因。`probe` 会报告该 Mod 的规则摘要和战役。
- `remove_mod(folder)` 在导入下一个 Mod 前把它的文件移出引擎内存。线性内存不会缩小，但下一次导入会复用。
- 同一页面这一局用一个 Mod，下一局可以换另一个或不用。每次启动都会重新设置 Mod 的地图目录（`map::source::set_mod_dir`）。浏览器不保留桌面的启动记录（`mod-start.txt`）：启动失败会结束整个页面。

启动文件和 Mod 文件也可以分块导入，大文件就不必在页面和引擎里各存一份完整副本：`import_begin(kind, name, length)` 在引擎内存里预留空间，`kind` 为 `"spawn"` 或 `"mod:<folder>"`，规则与对应的两个导入函数相同；`import_part(bytes)` 按顺序填入，最后一块写完后返回 `true`。页面可以在块与块之间让出主线程，自己的进度显示就能继续刷新。

### 机器人 <a id="bots"></a>

浏览器的 Bots 文件夹（[机器人座位](spawn.md#bot-seats)，RFC 0001 第 6j 节）是引擎内存中的 `/bots`。页面没有玩家自己的文件夹，由页面导入它保存的机器人：

- `import_bot_file(name, bytes)` 把机器人放到 `/bots/<name>`。`name` 必须是启动可以使用的机器人文件名（字母、数字、`-`、`_`、`.` 和空格，最长 64 字节，以 `.wasm` 结尾），文件最大 8 MiB。和 `import_spawn_file` 一样只能在两局之间调用。
- `remove_bot_file(name)` 移除它，并返回文件夹中原来是否有它。
- `probe` 在 `bots` 中列出该文件夹（每个文件的 `file` 和 `sha256`），遭遇战页面提供其中的机器人，启动的 `[HouseBots]` 也从这里读取。这些文件不会写进页面的存储：页面重新加载后要再次导入。

回调内再次启动会被拒绝。JS 回调抛错不阻止退出，Rust 不等待回调返回的 Promise。

已启动的引擎在 `engine-exited` 之后还会发送状态 `Exited`。示例宿主据此隐藏
游戏、等待 IndexedDB 写入完成后尝试关闭标签页，保存失败时保留警告；网站宿主
可在保存完成后返回自己的大厅。重新加载会关闭已挂载的零售文件。引擎退出也
会暂停 WebAudio。桌面原生启动、结算、退出码和结果文件逻辑保持不变。

完整字段和接入示例见 [英文说明](../en/wasm.md#lifecycle-callbacks)。
