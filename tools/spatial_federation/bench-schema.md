# VERA20k Spatial Federation benchmark profile schema (`vera20k.bench.v1`)

`tools/spatial_federation/bench.py` 的离线输入输出契约。该工具只解析/校验已保存的
profile、计算统计量并比较 matched workload；**不运行 Cargo、不启动原生引擎、不运行真实
性能测试，也不补造缺失数据**。所有真实性能结论仍须在获得授权后由原生 frame_profile
实测产生。

## 1. 状态与 CLI 退出码

| 状态 | 含义 | 退出码 |
|---|---|---|
| `VALID` | `validate`：schema/语义/正确性校验通过且至少有 1 个 committed frame | 0 |
| `OK` | `summarize`：全部 profile 有效且每个 repeat 满足样本下限 | 0 |
| `PASS` | `compare`：样本完整、matched 且 45 TPS 与 >=1.25x 门槛同时通过 | 0 |
| `BELOW_TARGET` | `compare`：样本完整且 matched，但 45 TPS 或 speedup 门槛未通过 | 1 |
| `INVALID` | 格式/哈希/字段/正确性/负载凑数/重复样本/场景不匹配等错误 | 1 |
| `NOT_RUN` | 样本缺失或不足（文件不存在、空 profile、无 frame、帧数/时长/repeat 不足、缺模式） | 2 |

判定优先级：`INVALID` 高于 `NOT_RUN`，结构错误/不匹配优先报告；无错误但样本不足时报告
`NOT_RUN` 且不输出 gate 指标（`speedups`/`targets`/`aggregate` 为 `null`）。

```sh
python -m tools.spatial_federation.bench validate PROFILE [PROFILE ...] [--json-out report.json]
python -m tools.spatial_federation.bench summarize PROFILE [PROFILE ...] [--json-out report.json]
python -m tools.spatial_federation.bench compare \
  --ordinary A.jsonl B.jsonl C.jsonl \
  --regional-serial A.jsonl B.jsonl C.jsonl \
  --regional-parallel A.jsonl B.jsonl C.jsonl \
  [--json-out report.json]
```

`compare` 也接受 `--serial` / `--parallel` 别名；每个选项可用 `action=extend` 形式一次传多个
文件或重复传参。标准输出和 `--json-out` 都是同一份完整 JSON report（ASCII 转义，合法 JSON）。

`--json-out` 只接受**尚不存在的 fresh 文件路径**，并以独占创建（`open(..., "x")`）写入，
绝不覆盖既有证据：若目标文件已存在（包括空文件）、目标是目录或符号链接，或父目录不存在，
工具在真正执行前即拒绝，输出 `status=INVALID` 的 JSON error report（含 `errors` 与 `json_out`），
退出码 1，原文件/目录保持不变。每次需要保留新证据时请传入新的输出路径。

## 2. Profile 文件格式

一个 profile 文件对应一个 measured run（一次 repeat）。支持 JSONL 与 CSV，字段语义完全一致。

### 2.1 JSONL

- 每个非空行是一个 JSON object；空行忽略；拒绝 `NaN`/`Infinity`。
- 第一个记录必须是唯一的 `{"record":"run","metadata":{...}}`，且先于所有 frame。
- 后续记录为 `{"record":"frame",...}`；字段集合见第 4 节；未知字段按格式错误拒绝。
- 文件为空/仅空白 -> `NOT_RUN`（`empty_profile`）；有 row 但缺 run record 或出现多个 run record -> `INVALID`。

示例：

```json
{"record":"run","metadata":{"schema":"vera20k.bench.v1","profile_id":"par-20k-r1","mode":"regional_parallel","build":{"revision":"c7d5fe380d434579f9d87673b5fc0f3634c3fb17","lock_sha256":"<64-hex>","binary_sha256":"<64-hex>","release_flags":["opt-level=3"],"toolchain":{"rustc":"rustc 1.99.1","cargo":"cargo 1.99.1","target":"x86_64-pc-windows-msvc","profile":"release"}},"hardware":{"cpu_model":"...","physical_cores":8,"logical_cpus":16,"memory_bytes":34359738368,"os":"Windows 11"},"map":{"name":"fixture.map","sha256":"<64-hex>","width":512,"height":512},"seed":24301,"rules":{"name":"retail","sha256":"<64-hex>"},"commands":{"sha256":"<64-hex>","count":1200},"rng_policy":"separated_turn_stream","ai_difficulty":"hard","cpu_budget":{"logical_cpus":16,"max_threads":4,"affinity":"0-15","cache_policy":"warm"},"execution":{"worker_threads":4,"pacing":"real_paced","target_tps":45,"warmup_committed_frames":300,"snapshot":"disabled","network":"disabled","trace":"minimal"},"workload":{"name":"cluster_combat","seat_count":8,"activity":{"active_units":20000,"eligible":20000,"logic_visited":20000,"meaningful_active":20000,"moving":6000,"attacking":5000,"mining":4000,"producing":5000,"structures":600,"projectiles":1500,"dead":0,"limbo":0,"dummy":0,"static":0,"synthetic":0}}}}
{"record":"frame","frame":301,"committed":true,"wall_start_ns":1000000000,"native_tick_wall_ns":10000000,"phase_ns":{"movement":5000000,"combat":5000000},"cpu_percent":750.0,"rss_bytes":2147483648,"correctness_ok":true,"error":null}
```

### 2.2 CSV

固定列（顺序任意，但列集合必须精确一致，无重复列；header 必需）：

```text
record,metadata,frame,committed,wall_start_ns,native_tick_wall_ns,phase_ns,cpu_percent,rss_bytes,error,correctness_ok
```

- `record=run` 行：`metadata` 必须是非空 JSON object 字符串；其余列必须为空。
- `record=frame` 行：`metadata` 必须为空；`phase_ns` 是 JSON object 字符串；
  `committed` / `correctness_ok` 用 `true`/`false`（`correctness_ok` 留空等价 `true`；
  `error` 留空等价 `null`）；整数/浮点列严格解析，不接受 NaN/Infinity。
- 扩展名 `.csv` 强制 CSV；`.jsonl`/`.ndjson`/`.json` 强制 JSONL；其他扩展名按首个非空白字符
  是否为 `{` 嗅探。

## 3. Run metadata 字段

metadata 为严格 schema（拒绝未知字段，除注明可选者外全部必填）：

| 字段 | 规则 / 含义 |
|---|---|
| `schema` | 必须为 `"vera20k.bench.v1"` |
| `profile_id` | 非空字符串；同一点各 repeat 必须唯一 |
| `mode` | `ordinary` / `regional_serial` / `regional_parallel`；必须与 compare 分组一致 |
| `created_at` | 可选，非空字符串；不参与匹配 |
| `build.revision` | 40 位小写十六进制 Git SHA |
| `build.lock_sha256` | 64 位小写十六进制 SHA-256 |
| `build.binary_sha256` | 64 位小写十六进制 SHA-256 |
| `build.release_flags` | 非空字符串数组（如 `["opt-level=3","lto=thin"]`） |
| `build.toolchain` | object：`rustc`、`cargo`、`target`、`profile` 均非空字符串 |
| `hardware` | object：`cpu_model`、`os` 非空字符串；`physical_cores`、`logical_cpus`、`memory_bytes` 正整数 |
| `map` | object：`name` 非空字符串；`sha256` 64-hex；`width`、`height` 正整数 |
| `seed` | 非负整数 |
| `rules` | object：`sha256` 64-hex；可选 `name` 非空字符串 |
| `commands` | object：`sha256` 64-hex；`count` 非负整数 |
| `rng_policy` | 非空字符串（所有模式必须同值） |
| `ai_difficulty` | 非空字符串 |
| `cpu_budget` | object：`logical_cpus`、`max_threads` 正整数；`affinity`、`cache_policy` 非空字符串 |
| `execution.worker_threads` | 正整数，且 `<= cpu_budget.max_threads`；**模式间允许不同**（如 serial=1, parallel=4） |
| `execution.pacing` | `real_paced` 或 `unpaced` |
| `execution.target_tps` | 正有限数（例如 45） |
| `execution.warmup_committed_frames` | 非负整数；标准要求 `>=300` 或提供 `warmup_note` |
| `execution.warmup_note` | 可选，非空字符串；记录预先指定的稳定状态 |
| `execution.snapshot` / `network` / `trace` | 非空字符串（条件标识，必须一致） |
| `workload.name` | 非空字符串（工作负载类别，必须一致） |
| `workload.seat_count` | 正整数（实际席位，必须一致） |
| `workload.activity` | 见 3.1 |

交叉校验：`hardware.physical_cores <= hardware.logical_cpus`；
`cpu_budget.logical_cpus <= hardware.logical_cpus`；
`cpu_budget.max_threads <= cpu_budget.logical_cpus`；
`execution.worker_threads <= cpu_budget.max_threads`。

### 3.1 `workload.activity`（真实合法活跃度，禁止凑数）

必填整数（均 >=0，除 `active_units` 必须 >0）：

`active_units`, `eligible`, `logic_visited`, `meaningful_active`, `moving`, `attacking`,
`mining`, `producing`, `structures`, `projectiles`。

可选但**若出现必须为 0**：`dead`, `limbo`, `dummy`, `static`, `synthetic`。
任何非零值或未知 activity 字段都会使 profile 为 `INVALID`。`structures` 与 `projectiles` 单列，
不计入 `active_units`。

约束：

- 窗口指标均为**逐帧峰值并发**（不是窗口 distinct 并集）：`eligible` 为当帧存活且有 locomotor 的 mobile 峰值，`logic_visited` 为其中当帧实际在原生 Logic order 中的峰值，`meaningful_active` 为当帧真正执行 move/attack(fire)/mining 的峰值。
- `active_units == meaningful_active`：报告的头条单位数是测量窗口内某一实际 committed 帧上真正执行有意义原生工作的 mobile 单位峰值；不能把 idle/static/dead/limbo/dummy/synthetic 行算入，也不得用跨帧 distinct ID 并集放大。
- `meaningful_active <= logic_visited <= eligible`：三者都是逐帧峰值；`eligible`/`logic_visited` 是独立观测值，可以大于 `active_units`。
- `moving`、`attacking`、`mining` 为逐帧同时执行该动作的 mobile 单位峰值，各自 `<= active_units`；`producing` 为当帧运行中原生 factory holder 峰值（结构侧，不计入 mobile `active_units`，可独立大于或小于它）；四者之和必须 `>0`。
- `structures`、`projectiles >= 0`。

## 4. Frame 记录与不变量

JSONL frame / CSV frame 行字段（未知字段拒绝）：

| 字段 | 规则 |
|---|---|
| `frame` | 非负整数；同一 profile 内必须从任意起点开始**严格连续 +1 且唯一**（重复、乱序、跳号 -> `INVALID`） |
| `committed` | 必须 `true`；`false` 视为未提交记录 -> `INVALID` |
| `wall_start_ns` | 非负整数；本 tick 开始的单调时钟纳秒时间戳；后续 frame 不得与前一 tick 重叠：`start[i] >= start[i-1] + native_tick_wall_ns[i-1]` |
| `native_tick_wall_ns` | 正整数；包含 global/ordered/commit/publish 的完整原生 tick wall time |
| `phase_ns` | 非空 object：phase 名非空字符串，值为非负整数纳秒；所有 frame 的 phase 集合必须一致；各 phase 之和 `<= native_tick_wall_ns` |
| `cpu_percent` | 非负有限数，且 `<= cpu_budget.logical_cpus * 100` |
| `rss_bytes` | 正整数 |
| `correctness_ok` | 可选（默认 `true`）；`false` -> `INVALID`（正确性失败的 run 无效，原始 trace 保留） |
| `error` | 可选（默认 `null`）；任何非空字符串 -> `INVALID` |

profile 中只应保留 warmup 之后的**实际 committed 测量窗口帧**；warmup 帧数记录在 metadata
`execution.warmup_committed_frames`。

## 5. 统计定义

- 百分位使用线性插值（同 numpy 默认 / Excel `PERCENTILE.INC`）：排序后
  `rank = (n-1) * p`，在相邻样本间线性插值。报告 `min`、`p50`、`p95`、`p99`、`max`、
  `mean`（`tick_wall_ms` 单位为毫秒，`ns / 1e6`，保留 6 位小数）。
- 单 repeat 的 wall span：`(last.wall_start_ns + last.native_tick_wall_ns) - first.wall_start_ns`。
- `wall_tps = committed_frames / total_wall_seconds`：真实节拍下的已提交帧率（real-paced TPS）。
- `compute_tps = committed_frames / sum(native_tick_wall_ns)`：去掉帧间等待/节拍间隙的
  unpaced compute throughput。
- `wall_to_compute_ratio = wall_span_ns / sum(native_tick_wall_ns)`（即 wall/compute）。
- overrun：以 `target_tps`（标准 45）对应预算 `1000/45 ≈ 22.222222 ms` 判定，
  `native_tick_wall_ns * target_tps > 1_000_000_000` 记为一次 overrun；报告次数、比例与
  `all_within_budget`。overrun 是诊断指标，不替代或改写 45 TPS 主门槛。
- 每个 phase 报告 `min/p50/p95/p99/max/mean/sum_ms` 及 `share_of_tick`（该 phase 总耗时 / tick
  总耗时）。
- CPU/RSS 报告逐帧样本的 `min/p50/p95/p99/max/mean`；`rss_mib_max` 为最大 RSS（MiB）。
- 重复样本汇总（`aggregate_metrics`）：所有 repeat 的全部 committed frames 合并计算分位数与
  phase/CPU/RSS；wall/compute 时长为各 repeat 之和；同时保留 `per_repeat`（每个 repeat 的
  TPS、分位数、overrun）与 `repeat_spread`（min/max/mean）。**不挑选最快 repeat**。
- 共享场景的固定字段与 `activity` 会复制到 metrics 输出便于审计。

## 6. 匹配比较器（`compare`）

### 6.1 样本完整性

- 必须同时提供 `ordinary`、`regional_serial`、`regional_parallel` 三组；缺任一组 -> `NOT_RUN`
  （`missing_mode`）。
- 每组至少 `repeat >= 3` 个**不同** profile；少于 3 -> `NOT_RUN`（`insufficient_repeats`）。
- 每个 profile 必须：>=3000 committed frames 且 wall span >=60s；不足 -> `NOT_RUN`
  （`insufficient_committed_frames` / `insufficient_wall_seconds`）。
- 任一 profile 文件缺失/不可读 -> `NOT_RUN`；空文件 -> `NOT_RUN`（`empty_profile`）。
- 格式/schema/正确性错误 -> `INVALID`；未提交/失败帧 -> `INVALID`。
- warmup 规则在 profile 校验阶段强制：`warmup_committed_frames >= 300` 或提供非空
  `warmup_note`；否则 `INVALID`。

### 6.2 重复样本与篡改检测

- 同一组内任意两个 profile 的 `profile_id`、源文件 SHA-256、`frames_sha256`（规范化帧内容摘要）
  或解析后的 source 路径重复 -> `INVALID`（`duplicate ... across samples`）。
- 同一 profile 内重复/不连续 frame index -> `INVALID`。
- 同一点各 repeat 的元数据（除 `profile_id`、`created_at` 外，包含 `execution.worker_threads`）
  必须一致；不一致 -> `INVALID`，`mismatches` 给出 `scope=repeats:<mode>` 与字段路径。

### 6.3 三模式匹配字段

跨模式必须完全一致（`mismatches` 带 `scope=modes`）：

- `build`：`revision`、`lock_sha256`、`binary_sha256`、`release_flags`、`toolchain`
- `hardware`：全部字段（CPU/核心/内存/OS）
- `map`：`name`、`sha256`、`width`、`height`
- `seed`
- `rules`：`sha256`（以及存在时的 `name`）
- `commands`：`sha256`、`count`
- `rng_policy`、`ai_difficulty`
- `cpu_budget`：`logical_cpus`、`max_threads`、`affinity`、`cache_policy`
- `execution`：`pacing`、`target_tps`、`warmup_committed_frames`、`warmup_note`（若存在）、
  `snapshot`、`network`、`trace`
- `workload`：`name`、`seat_count`、`activity` 全部字段（真实单位数、动作拆分、structures、
  projectiles、零凑数项）
- `schema`

明确**不**要求跨模式相等：`mode`、`profile_id`、`created_at`、`execution.worker_threads`
（但 worker_threads 必须 `<= cpu_budget.max_threads`）。禁止用不同席位、不同活跃单位数、
不同命令/种子/规则/RNG/AI 难度/CPU 预算或 dead/limbo/dummy/static 凑数来比较 speedup。
任何不匹配 -> `INVALID`、`matched=false`、`passed=false`，不计算 speedup/targets。

### 6.4 Speedup 与门槛

- Speedup 基于 unpaced `compute_tps`（native tick wall 口径），避免 real-paced 45Hz 节拍封顶：
  - `speedups.parallel_vs_ordinary = compute_tps(parallel) / compute_tps(ordinary)`
  - `speedups.parallel_vs_serial = compute_tps(parallel) / compute_tps(serial)`
  - `speedups.serial_vs_ordinary = compute_tps(serial) / compute_tps(ordinary)`
- `targets.target_tps = 45`；`targets.budget_ms ≈ 22.222222`。
- `targets.tps_45_met`：`regional_parallel` 的聚合 `wall_tps >= 45`（真实持续 45 TPS 口径）；
  各模式另报告 `targets.modes.<mode>.tps_45_met` 与 overrun。
- `targets.speedup_met`：**同时**满足 `parallel_vs_ordinary >= 1.25` 且
  `parallel_vs_serial >= 1.25`（相对普通/区域串行均有有效提升）。
- `targets.passed = tps_45_met and speedup_met`；通过时 compare 状态 `PASS`，否则 valid 实测
  但未达标报 `BELOW_TARGET`（仍保留完整统计与门槛报告）。

## 7. JSON report 结构

所有 report 共同包含：`tool`、`schema`、`command`、`status`、`policy`、`limitations`。

- `validate`：`valid`、`profiles[]`（`path`、`format`、`profile_id`、`mode`、`status`、
  `errors`、`reasons`、`committed_frames`）、`errors[]`、`reasons[]`。
- `summarize`：`ok`、`profiles[]`（含 `metrics` 或 `null`、`observed_frames`、
  `observed_wall_s`、`errors`、`reasons`）、`aggregate`（`null` 或完整 pooled metrics）、
  `mismatches[]`、`errors[]`、`reasons[]`。
- `compare`：`passed`、`matched`（`true`/`false`/`null`）、`mismatches[]`（每项含 `scope`、
  `field`、`values`）、`errors[]`、`reasons[]`、`modes.<mode>`（`status`、`repeats`、
  `profiles[]`、`aggregate` 或 `null`）、`speedups`（通过样本门槛后存在，含 `basis`）、
  `targets`（含 `modes`、`tps_45_met`、`speedup_met`、`passed`）。
  `modes.<mode>.status` 只聚合该模式自身 entries：有任一 `INVALID` entry -> `INVALID`；
  否则有任一 `NOT_RUN` entry -> `NOT_RUN`；否则若 entries 非空 -> `VALID`；
  **entries 为空（缺失模式，`repeats=0`）必须为 `NOT_RUN`，绝不能为 `VALID`**。
  顶层因跨模式 metadata mismatch 或重复样本为 `INVALID` 时，自身 entries 均有效的模式仍可显示
  `VALID`，但 `aggregate` 为 `null` 且顶层 `passed=false`。

## 8. 限制与未验证风险

- 该工具是离线静态校验/统计工具；未运行 Cargo、Rust 检查、真实 GUI、零售资产或性能测试，
  不代表任何实际性能已达成或 45 TPS / >=1.25x / 20k 活跃单位 / 120 席已通过。
- 所有 metadata、硬件、revision/lock、commands 与 activity 由产生 profile 的 harness 提供；
  本工具校验内部一致性与防凑数约束，不能密码学证明来源真实。
- frame 时间戳/phase/CPU/RSS 的可信度取决于生产者埋点；`raw trace` 需随 run 保留并由审核者
  核对。
- 真实性能验收仍需：授权后的 native `frame_profile` 实测、相同硬件/构型重复运行、保留原始
  日志与报告，以及独立审核。
