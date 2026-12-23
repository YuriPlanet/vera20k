# 日志与崩溃诊断

VERA20k 每次运行写一份当前日志。桌面版与 Android 位于 VERA20k 文件夹
（工作目录，Android 为应用数据目录）：

- `logs/ra2.log` —— 本次运行。启动时上一次日志会 gzip 切片为
  `logs/ra2-<UTC>.log.gz`；运行中超过 10 MB 也会同样切片，最多保留最新 20 份。
- `logs/ra2-emergency.log` —— 仅在日志队列溢出或日志写入线程出错时产生。
  这里的内容绕过写入线程直接追写。
- `logs/session.json` 与 `logs/crashes/<run>/` —— 本次会话标记和崩溃报告
  （`report.txt`、`meta.json`、`ra2-tail.log`，Windows 可用时还有 minidump）。
  上次未正常退出的会话会在下次启动时报告。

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

`VERA_DIAGNOSTIC=1` 预留给后续诊断模式（限时的高频心跳与渲染统计）；当前版本
尚未读取该变量。

## 队列、刷盘与溢出

日志先进入 8192 行有界队列，由 `log-writer` 线程批量写入，至少每 50 ms 刷盘；
错误立即刷盘。`Error`/`Fatal` 使用独立的 64 行优先队列。普通队列满时，
`Info`、`Debug`、`Warning`、`Trace` 被丢弃，下一批写入
`dropped N log records (log queue full)` 汇总；优先队列也满时错误直接追写到
`logs/ra2-emergency.log`，随后日志会补记 `error queue overflowed`，崩溃报告则带上
`log_incomplete=true`、`log_dropped_records` 与 `log_error_overflow`。

正常退出刷盘最多等待 2 秒，panic hook 每次刷盘最多等待 5 秒；因此磁盘故障或卡死
不会让游戏或崩溃报告无限挂住。

## 浏览器版

浏览器版不写本地日志、session 或崩溃目录，也不启动 watchdog 与日志写入线程；
日志同时输出到浏览器 console 和固定大小的内存环（最多 256 KiB、4096 行）。
页面底部 **复制诊断信息** 会附带引擎日志，**下载日志** 会保存
`vera20k-browser-log.txt`。panic hook 的 panic 行也进入同一个环，刷新页面即清空。

## 看报告时先查什么

1. 在 `logs/ra2.log` 搜索 `watchdog`（哪个组件停滞、停了多久）以及 `dropped`、
   `error queue overflowed`。
2. 看 `logs/crashes/<latest>/report.txt` 的 `event`、`dump_status`、心跳 JSON 和
   日志是否不完整标记。
3. 查看冻结或退出前最后几行：`logs/ra2.log` 与 `ra2-tail.log`，并随报告一并附上。