# 固定种子基线与成对回归

保留原文件名以兼容 `tools/autoplay_benchmark.py` 和既有链接。这里是当前正式遭遇战回归执行协议；历史版本 V42.1 的控制补丁与特定恢复建议不再是现行要求。

## 1. 清单与口径

[`autoplay/benchmarks/v41.json`](../benchmarks/v41.json) 为历史冻结清单，从 V41 的 CSV 与对应日志恢复。不要为了新结果好看而修改历史 outcome。当前 runner 的固定 config 为：

| 项目 | 值 |
|---|---|
| 对局 | 1v1 hard |
| 开局 | 己方 10000、敌方 50000，双方各 1 个对象（校验首个 census） |
| 最大 tick | 200000 |
| 每帧命令预算 | 512 |
| progress | 1800 tick |
| 墙钟限制 | 3600 秒（当前源码；旧版本有 900 秒） |
| 并发 | `--jobs` 显式固定；选择实际机器可承受的值 |

| Suite | 样本 |
|---|---:|
| smoke | 24 |
| dev | 120（含 smoke） |
| holdout | 982（dev 的补集） |
| all | 1102 |

Smoke/Dev 按历史结果与覆盖有意选择，不能将其胜率视为总体随机分布。历史 Holdout 结果曾被观察，只是前瞻性调参分离；最终论文若需要真正未见留出，应另行冻结。V41 历史全体为 293 胜、709 负、97 墙钟未决、3 帧上限未决；旧可执行文件和资源身份不完整，不能视为同引擎因果对照。

## 2. 构建后执行

先按照 [构建门控](ap010-validation.md) 或仓库标准构建流程取得实际 `autoplay-match` 二进制。以下示例把所有占位路径和 `N` 换成本机真实值；不预设本机并发或盘符。

```text
python -m tools.autoplay_benchmark run --suite all --stage smoke --run-dir target/autoplay-results/candidate --label CANDIDATE --source-dir "SOURCE_PATH" --binary "BINARY_PATH" --ra2-dir "RETAIL_PATH" --jobs N
```

同一 `--suite all` 与相同身份，可只改 `--stage smoke` 为 `dev`、`holdout` 或 `all` 扩展；已完成 case 不重跑。中断后用完全相同身份恢复。不要在运行过程中替换 exe 或资源。不同设置使用新目录。每次 run 保留 `run.json`、`results/<seed>.json`、原始 logs、`results.csv`；CSV 由 receipts 重建。

仅在确认没有该 run 的真实活跃进程后才处理遗留 `RUNNING.lock`，不删除其他进程的锁。正式版本必须检查缺项、异常、开局不符与日志身份。

## 3. 同引擎配对

对照与候选分别在真实构建源码目录使用不同的运行目录；固定相同 manifest、引擎版本（除待比较策略）、规则/资源、资金、种子、帧上限、墙钟、并发、运行环境。先基线与候选各完成 smoke，再比较：

```text
python -m tools.autoplay_benchmark compare --suite smoke --before target/autoplay-results/control --run-dir target/autoplay-results/candidate --output target/autoplay-results/candidate/smoke-ab.csv
```

扩展 dev 后用 `--suite dev`，按需在冻结候选上验证 holdout。`compare` 不同运行身份参数会拒绝或排除不兼容结果；仍应人工核对源码差异和运行环境，不能只凭相同 HEAD 推断实际构建相同。不给历史 run 改 metadata 以强行通过。`compare` 不带 `--before` 会比较历史 V41，不能代替同引擎 A/B。

运行元数据中的 `wall_seconds` 必须相同。900 秒与 3600 秒的 RC12-R11 使用过同一二进制，胜局却为 34 与 89；该事实已经说明墙钟预算的重要性。

## 4. 结果解读

报告四类实际结果和异常，固定 tick 内的确认胜利、旧胜转败/旧败转胜、长期停滞、任务及生产进度、整局吞吐。墙钟截断的最后采样 tick 不一定等于精确停止帧；整局 tick/s 不等于独立 Bot 耗时。

当前 `tools/autoplay_acceptance.py` 是历史数值门控，含 16 jobs 等特定要求，不代表新架构的接受标准。正式门槛在 [验收协议](acceptance.md) 和 [实验登记](research/experiments.md) 中预先定义。

历史数据、日志身份与 AP010 比较见 [研发报告](research/development-history.md)。`tools.autoplay_check` 的临时矩阵用途见 [matrix.md](matrix.md)；战役地图用途见 [campaign-baseline.md](campaign-baseline.md)。
