# 临时矩阵诊断（旧 runner）

正式基线使用 [固定种子 benchmark](benchmark-v42.1.md)。`tools.autoplay_check` 保留用于临时单局、不同地图/国家或快速复读 CSV；其 `--resume` 不是正式 run receipt，也不能完整保证二进制、资源和配置一致性。

```text
python -m tools.autoplay_check --help
python -m tools.autoplay_check --seeds 0x5EED,19,10
python -m tools.autoplay_check --report target/autoplay-results/matrix.csv
```

矩阵可按实际需要使用 `--maps` / `--map`、`--local`、`--opponent-countries`、`--opponents`、`--credits`、`--units`、`--difficulty`、`--ticks`、`--wall-seconds`、`--jobs`、`--csv` 与 `--resume`。历史 `--countries` 表示对手，不是己方；新调用优先使用明确选项。调用前检查本地实际 `--help` 和资产目录。不要猜测机器最优并发。

该工具的历史 pivot 可能使用已决局为胜率分母。正式报告使用 [acceptance.md](acceptance.md) 的统一口径，明确全部预定样本、实际败局、墙钟与帧上限未决。旧 V41 统计及命令示例保存在清理前档案中。
