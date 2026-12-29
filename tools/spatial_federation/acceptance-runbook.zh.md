# Spatial Federation C7 统一源码验收 Runbook

本文件对应 NEXT-01 §15 的 `tools/spatial_federation/accept_all.py` 与 `acceptance_plan.json`。它是源码验收编排器，不是 Rust/GUI/性能运行器，也不会伪造未执行的结果。

## 1. 当前基线

- 上游固定 commit `U = ea6876a01fa17044af703be0c6c7b849aa8715e0`。
- 本轮声明的候选树 `T3 = c7d5fe380d434579f9d87673b5fc0f3634c3fb17`。
- 候选工作区：`E:\Projects\_workspaces\vera20k-r1f-candidate`。
- 该工作区里其他任务的后续改动可能尚未 stage，且新增文件可能是 untracked。`accept_all` 的 preflight 严格要求：
  - `git rev-parse HEAD` 等于 `--upstream-sha`；
  - `git write-tree`（staged index 树）等于 `--expected-tree`；
  - 没有 unstaged 的已跟踪文件改动（`git diff --quiet` 退出 0）；
  - `git ls-files --others --exclude-standard` 必须为空，即**拒绝任何 untracked 文件**（`.gitignore` 忽略的 `__pycache__` 等不计入）。
- 因此，只要还有人改已跟踪文件未 stage，或仓库内有任何未忽略的 untracked 文件（包括 `accept_all.py`/`accept_all_test.py`/`acceptance_plan.json`/`acceptance-runbook.zh.md` 以及本阶段其他任务的新文件），baseline 都会在 preflight 返回 `BLOCKED`，不会以工作区脏状态冒充候选树通过。**必须由操作者先 stage 全部最终文件，再以实际 `git write-tree` 作为 `--expected-tree`；不要沿用旧 T3。**本工具自身绝不执行 `git add`/`commit`/`push`。原 T3 `c7d5fe...` 只有 index 恰好等于它时才适用。

## 2. 默认安全边界

默认不启动 Cargo、不启动真实 GUI、不启动性能基准；默认只执行：

1. 静态 preflight（git 树/补丁重放/工具/磁盘/日志路径/plan 校验）；
2. Python unittest 工具测试；
3. Node test runner 工具测试；
4. 通过临时 `GIT_INDEX_FILE` 做上游树到候选树的完整 diff 正反向重放。

`acceptance_plan.json` 当前状态：

- 18 个 `run_status = ready` gates：3 个 baseline 静态/补丁门 + 9 个 Python 工具测试门 + 6 个 Node 工具测试门，全部属于允许的源码检查。
- 32 个 `run_status = not_run` gates：已有 Rust/Cargo 命名门、新增 41 个 standalone core 合约测试、§15 尚未实现的 runtime/client/topology/scale/perf 门。每个都有 `not_run_reason`，不会执行，也不会记为通过。
- 每个 gate 必须声明：full test name、crate、features、fixture、expected、negative、entry、phase、run_status、log_path、depends_on、required、implemented；`not_run` 还必须有原因。
- 当前阶段运行 `--phase baseline` 的总体结果应为 `PARTIAL`（工具测试真实通过，Rust 门显式 `NOT_RUN`），不可能是 `PASS`；这正是"所有 required 真 passed 才 PASS"的约束。

## 3. 源码阶段命令（无需 Cargo/GUI/性能授权）

PowerShell：

```powershell
$repo = 'E:\Projects\_workspaces\vera20k-r1f-candidate'
$out  = 'E:\Projects\_workspaces\vera20k-r1f-accept-baseline-' + (Get-Date -Format 'yyyyMMdd-HHmmss')
$env:PYTHONUTF8 = '1'
$env:PYTHONIOENCODING = 'utf-8'
Push-Location $repo
python -m py_compile tools/spatial_federation/accept_all.py tools/spatial_federation/accept_all_test.py
python -m unittest -v tools.spatial_federation.accept_all_test
$tree = (git write-tree).Trim()
$upstream = (git rev-parse HEAD).Trim()
python -m tools.spatial_federation.accept_all `
  --repo $repo `
  --expected-tree $tree `
  --upstream-sha $upstream `
  --phase baseline `
  --out $out
$rc = $LASTEXITCODE
Pop-Location
Write-Output "accept_all exit=$rc; report=$out\report.json"
```

Bash（同一工作区）：

```bash
cd /e/Projects/_workspaces/vera20k-r1f-candidate
export PYTHONUTF8=1 PYTHONIOENCODING=utf-8
python -m py_compile tools/spatial_federation/accept_all.py tools/spatial_federation/accept_all_test.py
python -m unittest -v tools.spatial_federation.accept_all_test
tree=$(git write-tree)
upstream=$(git rev-parse HEAD)
python -m tools.spatial_federation.accept_all \
  --repo "$PWD" \
  --expected-tree "$tree" \
  --upstream-sha "$upstream" \
  --phase baseline \
  --out "/e/Projects/_workspaces/vera20k-r1f-accept-baseline-$(date +%Y%m%d-%H%M%S)"
```

`--out` 必须不存在且位于 checkout 之外；`accept_all` 用 `mkdir(exist_ok=False)` 新建，绝不覆盖。也可用推荐固定值检查原始 T3（需工作区无 unstaged 且 index 恰为 T3）：

```powershell
python -m tools.spatial_federation.accept_all --repo $repo `
  --expected-tree c7d5fe380d434579f9d87673b5fc0f3634c3fb17 `
  --upstream-sha ea6876a01fa17044af703be0c6c7b849aa8715e0 `
  --phase baseline --out $out
```

## 4. CLI 与 phase

```
python -m tools.spatial_federation.accept_all
  --repo <checkout> --expected-tree <40-hex tree> --upstream-sha <40-hex commit>
  --phase baseline|core|runtime|client|topology|scale|perf|all
  --out <external fresh dir> [--retail-dir <legal local retail dir>]
  [--allow-gui] [--allow-perf] [--allow-cargo]
```

- `--retail-dir`：可选；只接受已存在的目录。缺失时，声明 `requires: ["retail"]` 的 ready gate 得到明确 `NOT_RUN: retail assets not provided`，不会变成通过。retail 目录内容不会被复制或输出到日志/报告之外。
- `--allow-gui` / `--allow-perf`：显式记录用户授权；当前 plan 没有 ready 的 GUI/perf gate，因此带这些参数也不会启动 GUI/perf，对应门仍按 plan 的 `not_run_reason` 报告 `NOT_RUN`。
- `--allow-cargo`：额外的最小权限开关（不是推荐源码命令的一部分）。仅当某 cargo gate 在 plan 中被明确改为 `run_status=ready` 且声明了已审核的 command 时才会生效；默认永远不启动 Cargo。当前 plan 的全部 cargo gate 都是 `not_run`；其中 `runtime-retail-*` 两个门已声明含 `-- --ignored --format=pretty` 的授权后命令，其余 cargo 门尚未声明 command；即使传入 `--allow-cargo` 仍全部 `NOT_RUN`。
- `--plan <path>`：可选覆盖 plan 路径，但只允许 canonical 路径 `tools/spatial_federation/acceptance_plan.json`；任何其它路径（即使位于 repo 内、已 tracked 且存在于 `--expected-tree` 的 blob 中，例如缩减版 plan）一律在 `_resolve_plan_binding` 阶段被拒绝（`BLOCKED`）。相对路径按 repo 根解析，绝对路径也须落在 repo 内并最终解析到该 canonical 路径。该路径必须在 `--expected-tree` 中存在同名 blob，工作区文件内容在 Git clean/EOL 过滤后必须与 blob 一致（`git hash-object --path` 与 blob oid 对比）；实质修改、untracked 或外部 plan 均拒绝。默认 plan 路径同样必须是 canonical 路径并进入 `git write-tree` 的 expected tree；计划文件修改后必须重新 stage 并更新 expected tree。
- `--phase`：
  - `baseline`：preflight/patch replay/R1-E manifest 静态检查 + Python/Node 工具测试 + 现有 verify.py Rust 命名门（not_run）。
  - `core`：standalone core 的 41 个实际 `spatial_*` 测试（not_run，等待 Cargo 授权）。
  - `runtime`：持久区域/迁移/并发 mutation 计划门与 2 个零售资产门（not_run）。
  - `client`：已有客户端冻结/存档/指令门、远端 committed publication 计划门、真实 GUI 工作流门（not_run）。
  - `topology`：真实 merge/split ownership epoch 计划门（not_run）。
  - `scale`：高席位 authority 计划门、120 席真实 GUI 对局门（not_run）。
  - `perf`：20k 活跃单位 matched 性能门（not_run）。
  - `all`：全部 50 gates。选择某个 phase 会自动把其依赖的其它 phase gate（例如 `baseline-repo-preflight`）加入执行闭包。

## 5. 总体状态与退出码

| 状态 | exit | 条件 |
|---|---:|---|
| `PASS` | 0 | 所有 required 选中 gate 真实 `passed`（至少一个 required）且没有失败/tamper |
| `FAILED` | 1 | 任一门执行失败、测试日志缺失/缺失 expected test/多出 test/0 tests/ignored/error/summary 不符/日志被篡改/报告写入失败 |
| `PARTIAL` | 2 | 没有失败，至少一个 required gate 真实通过，但仍有 required gate `not_run`/`skipped`（缺 Cargo/retail/GUI/perf 授权或未实现） |
| `BLOCKED` | 3 | preflight 阻塞（树/patch/工具/磁盘/out/plan 非法）、所有 required 都未真实通过，或输出目录不可写 |

## 6. 判定与证据规则

- **preflight**：仓库 markers、HEAD/upstream、`git write-tree`/expected tree 类型、无 unstaged tracked 改动、**无 untracked 文件**、工具版本（python/git；需要时 node）、磁盘至少 16 MiB、plan 严格 schema（ready gate 必须 `implemented=true`，禁止 ready 且 implemented=false）、每个 log_path 是 `logs/.../*.log` 且不重复/不逃逸、`--out` 不存在且在 checkout 外。**plan 绑定**：只接受 canonical 路径 `tools/spatial_federation/acceptance_plan.json`（其它 tracked/有效路径也拒绝）；该路径在 `--expected-tree` 中必须为同名 blob，工作区内容经 Git clean/EOL 过滤后与 blob 一致（允许干净的 CRLF 工作区，拒绝实质修改/untracked/外部 plan）。`plan_sha256` 记录 expected-tree blob 原始字节的 SHA-256（不是工作区 EOL 变换后的 sha），同时记录 `plan_worktree_sha256` 与 `plan_eol_normalized`。
- **postflight（写 report 前）**：所有 gates 完成后再次检查 HEAD/upstream、`git write-tree`==expected-tree、无 unstaged tracked 改动、无 untracked 文件；并再次校验所有 retained log 的 SHA-256/字节数。任何 postflight 或日志复核失败都会强制总体 `FAILED`（exit 1），即使各 gate 自身输出看起来全通过。证据写入 `postflight.json`/`postflight.log` 与 `report.json.postflight`。
- **未实现门**：`run_status=ready` 且 `implemented=false` 在 plan 校验阶段直接拒绝；汇总时即使某结果对象被伪造成 `passed` 但 `implemented=false`，也不计入 passed、不能形成 PASS（记为 blocked）。
- **补丁重放**：`git diff --binary --full-index --no-renames <upstream-tree> <expected-tree>` 在临时 `GIT_INDEX_FILE` 中应用到 upstream tree，必须得到 expected tree；反向 diff 应用必须回到 upstream tree。不会触碰工作区/HEAD/refs。
- **测试日志**：
  - Python：解析 unittest `-v` 终端记录，要求 `Ran N tests` 与记录数一致、summary 为纯净 `OK`、0 skipped/FAIL/ERROR；观测到的 full test name 集合必须与 plan 的 `full_test_name` 集合**完全相等**（不接受缺失、额外、重复）。
  - Node：解析 TAP 13 顶层 `ok/not ok` 行与 `# tests/pass/fail/cancelled/skipped/todo` summary；要求 >0、全 pass、无 SKIP/TODO、名称集合完全相等。
  - Cargo（仅授权且 ready 时）：解析 libtest `test ... ok/FAILED/ignored` 与 `test result` summary；要求 0 ignored/failed、数量匹配、名称集合完全相等。对于 plan 命令显式含 `--ignored` 的零售门（`runtime-retail-*`），libtest 必须把 expected 测试实际执行为 `ok` 且 summary ignored=0；若仍输出 `ignored`（未真正执行）按失败处理；普通未声明 `--ignored` 的门仍直接拒绝任何 ignored 记录。
  - 任何 0 tests、缺失 required name、ignored/skipped、error、额外 test、重复记录、非零 exit 均失败。
- **日志篡改**：每次执行后写原始 stdout+stderr 合并字节到 `<out>/<log_path>`，计算 SHA-256 与字节数；解析后立即重读校验，全部 gates 结束后再次对每个 retained log 校验；不一致即 `FAILED`。每个 gate 另有 `logs/<id>.meta.json`。
- **DAG**：plan 校验时拓扑排序并拒绝环/未知依赖/自依赖；运行时如果任一依赖未 `passed`，该后继记为 `skipped` 并写明依赖，不执行；不相关的独立 gate 继续执行和记录。
- **权限不可绕过**：不仅 `kind=cargo/gui/perf`，任何 gate 的 `requires` 只要包含 `cargo`/`gui`/`perf`（即使 kind 是 python/node）在对应权限未授予时都必须 `NOT_RUN`，不得启动其 command；零售资产缺失同理。
- **NOT_RUN**：plan 中 `not_run` 或缺少 Cargo/GUI/perf/retail 权限/资产的 gate 写入 `NOT_RUN: <原因>` 日志和结构化 `reason`，不启动任何子进程，不伪造 exit/command。
- **真实元数据**：每个执行 gate 记录解析后的真实 command（替换 `{python}`/`{node}`/`{cargo}` 后的 argv）、cwd、started_at/finished_at（UTC）、exit_code、duration_ms、工具版本、parser 观测到的 test names/counts、log_sha256/log_bytes；`preflight.json`/`preflight.log` 记录每条 preflight 子命令的 command/cwd/exit/start-end/stdout/stderr/digest。

输出目录结构：

```text
<out>/
  preflight.json        # tree/patch/tools/disk/permissions/plan_rel/plan_sha256/plan_worktree_sha256/plan_eol_normalized/preflight commands
  preflight.log         # preflight 真实命令与输出
  postflight.json       # 写 report 前的树/索引/防脏/log 复核结果
  postflight.log        # postflight 真实命令与输出
  logs/<gate-id>.log    # 每个选中 gate 的原始捕获或 NOT_RUN/SKIPPED 原因
  logs/<gate-id>.meta.json
  report.json           # 总状态、exit_code、summary、tool_versions、plan 绑定、逐 gate 结果
```

## 7. 本机验证命令与当前结果

本任务禁止运行 Cargo/rustc 类型检查/真实 GUI/零售资产/性能测试；本次已执行且仅执行：

```powershell
python -m py_compile tools/spatial_federation/accept_all.py tools/spatial_federation/accept_all_test.py
python -m unittest tools.spatial_federation.accept_all_test
```

结果：39 tests OK（`python -m unittest tools.spatial_federation.accept_all_test`，exit 0）；`py_compile` exit 0。覆盖 fake process（注入 `accept_all.POPEN`）、临时 git 仓库、pass/fail/缺失/0 tests/ignored/error/额外 test、NOT_RUN 原因与 PARTIAL、retail 缺失、DAG 失败跳过后继而独立 gate 继续、拓扑顺序、phase 依赖闭包、fresh/external out 不覆盖、树/上游/脏工作区/untracked/marker/低磁盘/非法 retail/坏 plan preflight、capability 权限绕过回归（python kind 带 requires cargo/gui/perf 被拒绝）、ready+implemented=false 拒绝与 summarize 排除、post-gate untracked/tracked 文件变化与后续 gate 篡改日志的 postflight/final 复核失败、即时日志篡改、默认不启动 Cargo/GUI/perf、真实 Python unittest 子进程、外部/untracked/被修改 plan 覆盖拒绝、expected-tree 内非 canonical tracked reduced plan 拒绝、canonical repo 内 staged plan（含相对路径）正例及 blob 绑定、CRLF 工作区 clean/EOL 归一一致且 `plan_sha256` 等于 blob SHA-256 的测试、cargo `--ignored` 零售门与普通门的严格 ignored 语义、`acceptance_plan.json` 与实际仓库 plan（核心 41 个测试名、零售门命令与 exact names）的校验。

当前工作区注意：其他任务的改动（core 新模块、terrain 多 tile 测试、upgrade/verify/bench 修改等）及本任务四个文件必须全部 stage 且无 untracked 文件；任何未 stage 的新增/修改（包括本任务刚更新的 4 个文件）都会按设计导致 preflight `BLOCKED`。必须全部 stage 后，以实际 `git write-tree` 作为 `--expected-tree` 运行 baseline；不要把此限制当作已通过。

## 8. 用户确认后的授权运行（未在本任务执行）

以下步骤只在项目用户明确授权 Cargo/GUI/性能/零售资产后，由主 Agent 在阶段边界核对源码和树后执行；本工具当前交付不执行它们：

1. **Rust / Cargo**：优先按仓库 `AGENTS.md` 使用 `python -m tools.cargo_run -- ...` 和原有 `python -m tools.spatial_federation.verify` / `build_server.py` 运行定向门。若要让 `accept_all` 编排 cargo gate：先核对 plan 中该 gate 的 `full_test_name` 与 `cargo test ... --list`/真实日志一致、补齐 exact crate/features/command，将 `run_status` 从 `not_run` 改为 `ready` 并移除 `not_run_reason`（必须同时 `implemented=true`，否则 plan 校验直接拒绝），然后仅在明确授权下传 `--allow-cargo`；即使 kind 不是 cargo，只要 `requires` 含 `cargo` 同样必须显式权限，不能绕过。`accept_all` 仍要求真实 exit 0 与 exact test names，不接受手工伪造日志。授权前保持默认，不运行 Cargo。
2. **GUI**：真实原生桌面选择/部署/建造/移动/采集/跨 seam 攻击/胜负门尚未实现自动化（F1D 仍 `GUI_PENDING`）。计划中的 `client-gui-native-workflow-outcome`、`scale-gui-native-120-seat-match` 保持 `not_run`；需用户明确 CUA/GUI 授权后另行执行并保留真实 trace/截图，不能以 diagnostic HTTP 或 fake driver 代替。
3. **性能**：20k 活跃单位 matched 基准需要 `bench.py` 真实 run 样本、release 构建、规定 warmup/measurement/repeats、retail 资产和硬件信息；未获得授权与实测前 `perf-matched-20k-active-units` 保持 `not_run`，不得宣称 TPS/加速比通过。
4. **Retail**：传入合法本机 `--retail-dir` 仅解除对应 gate 的零售资产缺失原因；不会解除 Cargo/GUI/perf 权限，也不会把 `--ignored` 零售测试伪装成普通测试。两个 `runtime-retail-*` 门已声明含 `-- --ignored --format=pretty` 的 command 并保留 exact expected names；授权后将 `run_status` 改为 `ready` 即可由 `accept_all` 执行/判定，仍要求 libtest 把每个 expected 测试实际执行为 `ok`（remaining ignored 仍失败），普通门不因这项支持而放宽 ignored 拒绝。

## 9. 已知限制

- 本工具当前不实现原生 GUI 自动驱动、性能采样或游戏规则；它只校验/编排声明的 gate 并保留证据。
- 当前 plan 的 cargo gate 的 `full_test_name` 集合来自现有 `verify.py` / 源码实际测试名快照；当用户授权 Cargo 且实际 filter 可能匹配更多测试时，必须先用真实日志/ `--list` 对齐 expected 集合，否则 exact-match 会按设计失败（不会放水通过）。
- 测试日志解析依赖 libtest/unittest/TAP 的文本终端记录；并行交错输出会导致记录缺失/重复并失败（保守），需要按仓库验证器约定串行/结构化日志复验。
- 工具不会修改 `verify.py`、`r1e_rust_baseline.json` 或任何源码；不替代既有 `verify.py` 对旧 100 passed/1 ignored baseline 的下限检查（plan 中保留该 manifest 的静态校验和对应 Rust 命名门）。
- plan 绑定通过 Git clean/EOL 过滤后内容一致来比较（`git hash-object --path` 对工作区文件计算 blob oid，与 expected-tree 内 blob oid 对比），因此干净的 CRLF 工作区可匹配 LF blob；`plan_sha256` 始终是 expected-tree blob 字节（`git cat-file blob`）的 SHA-256，另记录工作区原始字节的 `plan_worktree_sha256` 与 `plan_eol_normalized`。plan 文件实质修改、untracked、外部路径或任何非 canonical 路径都会被拒绝；修改 plan 后需重新 stage 并更新 expected tree。
