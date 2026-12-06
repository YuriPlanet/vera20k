# 开发与实机使用指南

本页用于当前工作区，不记录机器私有目录或已失效的缓存路径。新需求见 [spec.md](spec.md)，实际源码与成绩见 [status.md](status.md)。

## 1. 准备

在真实 Git 工作区根目录执行。确认当前分支、HEAD 与修改；保留已能工作的版本，不从旧补丁强制覆盖。游戏零售资源由用户自行提供，`RA2_DIR`、`config.toml` 与 `ini/` 按仓库的本地配置准备。

```text
git status --short
git rev-parse HEAD
git rev-parse --is-shallow-repository
python -m tools.prepare_checkout
```

遵循 [AGENTS.md](../../AGENTS.md) 与 [tools/README.md](../../tools/README.md)。正常 Cargo 开发通过 `python -m tools.cargo_run --` 串行化；定向测试使用正确 crate 和测试组，零售夹具缺失不得算通过。不要同时启动多个构建或 benchmark 占用同一工作区。

## 2. 构建、测试及运行

```text
python -m tools.cargo_run -- build --profile fast --bin vera20k
python -m tools.cargo_run -- test -p vera20k-core --lib sim::strategy::assist::
```

实际二进制位置以构建输出和仓库工具解析为准，而不是猜测本地 `target` 路径。旧 v2 crate 的测试不代表默认 AssistBrain 已通过。

正式候选使用 [构建门控](ap010-validation.md)，其 JSON 名单当前为 AP-020 / 91 个指定测试及 6 项架构守卫。该工具现有实现直接调用 Cargo，须在独立无并发构建的环境运行；AP020延续并强制后续AP编号的指定架构门。仅改 Markdown 时核对内容、链接和实际引用，不必执行 Rust 全量测试。

从可写工作目录运行 GUI，保证日志与录像能够落盘。当前引擎实现有日志 `ra2.log` 和 replay 支持；记录时保存实际输出路径、规则身份、随机种子及版本。没有 startup 或不匹配的规则可能使回放不能重现；不要为通过回放而默默忽略规则差异。

## 3. 当前托管操作（源码确认，未重新实机验证）

| 开关 | 当前含义 |
|---|---|
| Global | 三个工作域有任何一个关闭则全部打开；三个都打开则全部关闭。保持编队范围与已安装会话。 |
| Production | 生产类命令 |
| Forces | 部队类命令 |
| Abilities | 能力类命令（如超武） |
| Group scope | 在「仅非玩家编队成员」和「仅玩家编队成员」之间切换；不打开或关闭三个工作域。 |

当前默认 `grouped_only=false`，AI 只接收不属于玩家 0–9 控制编队的对象级任务；切为 `true` 后相反。这里是玩家编队，而非 Bot 内部战术小队。阵营级生产或超武不因编队范围自动关掉，仍取决于工作域。仅按范围键可建立暂停会话，不会开启其他工作域。实际按键以客户端热键设置为准，不在文档硬编码组合键。

当前另有第六项「AutoPlay：接管／交还选中单位」，需在 VERA20k 键盘设置中自行绑定。
明确接管不随暂停、恢复或编队范围切换失效；混合选择全部接管，全已接管时再按交还。
普通待执行输入只有90帧对象/15帧工作域让行，尚无准确人机来源；AP019 增加直接保留乘员的卸载延期。
当前切换通过 `AutoPlayDomains` 和 `ControlBoard` 生效；原生已经入队或执行的命令不保证自动撤销。因此暂停不是“立刻让所有单位停下”。完整手动接管、取消与恢复仍按 H03/H04 验收。

默认 AssistBrain；`VERA20K_BRAIN=v2` 选择旧策略，仅用于有明确目的的对照。不要不经记录更换默认 Bot。

## 4. 实机反馈和定位

每次只提交与本次运行对应的 `ra2.log`、replay、地图/战役、seed、Rules/资源身份、构建或验证 receipt，并说明玩家手动参与的时间与范围。录像只含命令时，不能自动区分玩家与 AI 或证明全部原生效果。

优先调查日志中的任务/准入/实际结果链，不将一次发出命令视为成功。已有 `AUTOPLAY_U13_PROFILE=1` 阶段计时入口可用于有目的的性能诊断（开启方式取决于本地 shell，记录环境）；不要把整局 tick/s 当作独立 AI CPU 耗时。

## 5. 回归、发行与历史资料

- 固定种子：见 [benchmark-v42.1.md](benchmark-v42.1.md)。
- 战役地形：见 [campaign-baseline.md](campaign-baseline.md)；真实剧情必须在真实战役运行。
- 验收与失败判据：见 [acceptance.md](acceptance.md)。
- 当前 fork 候选工作流 `.github/workflows/autoplay-release.yml` 为手动触发、只读仓库权限，验证后上传 artifact，不自动创建/删除 Release。没有本次实际 CI 执行证据。
- 发布前遵守 [LEGAL.md](../../LEGAL.md)、开源与素材许可、独立品牌和对应源码要求。不要公开零售资源、私人路径、令牌或未经许可的个人研究数据。

历史开发、失败实验和论文入口统一放在 [research/](research/README.md)。新功能不能以重新添加一份长期过时的交接日志取代当前维护。

富裕开局实验在启动进程前设置 `AUTOPLAY_BARRACKS_FIRST=1`，默认关闭。
实验与正常可靠性回归分别建立run目录；不能复用不同策略开关的结果。
原生构建回执记录此设置，但旧benchmark运行身份未完整纳入全部策略开关，
因此仍须显式登记每次运行环境。


### AP020 R3 诊断

`ap020_core_demand`（600帧采样）记录资产、当前威胁、已知HP、
估计ready输出、原生接近数与缺口；`ap020_core_relief` 记录局部增援
提案，`proposed=true` 不等于准入或命令生效。原生反馈和实际资产存活
须独立检查。R3保留兵营优先实验默认关闭，不单独要求用户跑基线。


### AP020 R4 诊断

`ap020_capability_step tick=... obstacle=... unit=... facility=... proposed=true`
说明本次针对具体前置的建筑提案，非建筑落成或单位实际获得证明。
`ap011_shore_choice`仍记录首个长射程岸轰采购选择。对照实际生产队列、
设施完成/原生CanBuild、舰艇实际可用射程、控制事件和任务准入。
缺少原生可达或合法前置证据时该受限补充不发命令，继续普通发展。
R4不要求单独跑基线；R5再统一集成实机验证。


### AP020 R5 集中测试

使用开发包附带的README与`ap020_r5_verify.py`、历史索引文件。
本机Git工作区先合并唯一合适补丁；真实构建门
`python -m tools.autoplay_candidate_check --build-fast --out target/autoplay-validation/ap020-r5-fast`。
未通过不开始120局。旧AP019为fast路径，使用新receipt中的实际match
二进制而非之前target产物。固定历史原manifest及Dev120选样；预检脚本
核对实际文件哈希、当前工作区和构建回执，不启动游戏。普通测试明确启用
UCA/SBE/HONEST/CACHE、关闭PROFILE/SHADOW/BARRACKS_FIRST，不继承旧Bot
与自定义MOD提示。历史环境不完整，当前环境必须真实登记。
测试完保留整个run目录（run.json/results.csv/results/*.json/logs/*.log）、
构建回执、预检报告及本次战役录像。compare模式按seed核对并生成配对报告。


### R5a 集中验证

运行 `python -m tools.autoplay_candidate_check --build-fast --out target/autoplay-validation/ap020-r5a-fast`。
先沿用原runner短开局模式（本包不含runner CLI源码），建议至少4000帧，
选原冻结种子20866、20988、20759（含三阵营），保留真实日志。
包外部工具 `python ap020_r5a_opening_check.py <run-dir> --require-r5a` 识别原版开局
重复电厂与首矿厂未放置，不是实机验收证明。不要将短开局改写成历史
原120局manifest。旧120局历史reference仍用于最终同条件配对。
诊断：`ap020r5a_grid_settle` 为同帧等待而不是新电厂；
`ap020r5a_strike_escape ... proposed=true` 是撤离提案不是成功。
核对前后实际原生目的地、位置、效果、玩家输入、已观测预警和阻塞。


### R5b 验收入口

`python -m tools.autoplay_candidate_check --build-fast --out target/autoplay-validation/ap020-r5b-fast`。
从实际receipt获得新binary。短开局用 `python ap020_r5b_check.py
<run-dir> --mode stock`（一行执行）。受限科技测试用同一脚本
`--mode limited --expected-level 3`，按实际设置替换3；不擅改原
Dev120 manifest。脚本核验R5b标记、stock建造顺序、受限样本的
原生观测上限和可选科技提案，移动采购quote仅诊断不是完成回执。
记录ap020r5b_grid_start/end/core、tech_frontier、research_release、
research_purchase。低科技场景还必须核对实际持续低阶生产、建造
前置、经济及单位任务；不能只以没有高科日志证明不死锁。

### R5d 隔离验收

保持bf27f83b3上游，使用R5b策略（日志batch=R5d）。
保留原冻结Dev120 manifest及runner；不拼接旧成绩。
真实原生构建门通过后，优先用原R5c完整120局相同配置（尤其3600秒/32并发）
对比两个版本；诊断小样本20866、20988、20150、20487可先验证。
低科技探针仍可独立运行，但只是检测而非本轮已经修复低科技限制的证明。
若同上游恢复R5b后仍明显退化，应定位上游原生模拟变化，
不要继续以AutoPlay调参掩盖问题。

### R5e 限制场景验收

用合并父版本 bf27f83b3 的 R5d 与 R5e 进行同上游、同配置的普通
对局配对；再用 TechLevel 3/5/10 探针核对合法低级生产及研究限制。
不能将历史 R5b 的37局和其他版本的胜局拼成新版本120局结果。

R5e 只解除被明确规则禁止的首矿厂全线等待，未解除所有临时生产
受阻状态；完成但无合法站点的付费产品仍保留。没有扩大规则授权。
普通规则下的首矿厂等待、资金优先级和单位选择不得因本次修改
而变化。先核对相同帧的采购提案，再看终局；若同基线仍然退化，
检查首次分歧及上游模拟，不再针对个别种子调参。

### R5f 集中验收（不要求每个小修复跑120局）

应用对应版本的单个累计补丁，先保留当前二进制，构建门：

```
python -m tools.autoplay_candidate_check --build-fast --out target/autoplay-validation/ap020-r5f-fast
```

读取receipt中实际新fast binary。短局探针（默认3阵营×科技3/5/10）
用于在全量回归前快速拒绝明显的规则、开局、版本或终局协议错误：

```
python -m tools.autoplay_stability_probe --binary <new-fast-binary> --ra2-dir <retail> --out target/autoplay-validation/ap020-r5f-probe
```

新增日志为ap020r5f_site_page/income_yield/alternate_income/
strike_stall/strike_clear。它们描述提案、观测状态和分支，不是原生
完成回执。原ap020r5b电网/研究和ap020r5a撤离日志保留。
若原生门通过且短局没有明确程序异常，再一次性运行原冻结Dev120；
不要求为每项修补重复120局。允许合理战败。与历史R5b/R5c比较时保留
不同上游/墙钟/runner条件说明；同上游配对方可定位新增策略的影响。
