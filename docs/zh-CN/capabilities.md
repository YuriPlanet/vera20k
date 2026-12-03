---
layout: default
title: "可选能力"
lang: zh-CN
---

# 可选能力

引擎提供若干可选功能开关，默认构建与发布构建都不会编译它们：诊断构建（`debug-tools`、`telemetry-dashboard`、`perf`）与回放导出视频工具（`video`，[replay-video.md](../en/replay-video.md)）。它们彼此正交、可以混用（`--features debug-tools,perf`）；已实现的能力必须在其他能力同在时照常工作，不能假设它们不存在。Ares 与 NPatch 不在此列：每个构建都包含两者，由对局数据分别开启（[Ares](ares.md)、[NPatch](npatch.md)）；NPatch 还承载 NPExt 的缺陷修复链。Phobos 与 VeraX 同样不在此列：没有构建会编译仍留在 `cfg(feature = "phobos")` 或 `cfg(feature = "verax")` 之后、等待移植的代码（[Phobos](phobos.md)、[VeraX](verax.md)）。一个谁都不编译的标志，就是等着第一个尝试者撞上的断裂——这个缺口记在 #2798，#2789（`telemetry-dashboard` 曾有一天无法从 `main` 构建）正是它的代价。

## 唯一的一份清单

能力清单只存在于 `tools/capability_tests.py`，别处没有：`CAPABILITIES` 记录每个标志的名称、对应的 cargo 特性与运行方式，`COMBINATIONS` 记录已纳入编译覆盖的组合。往 `Cargo.toml` 添加特性却不登记，会让 `tools/tests/test_capability_tests.py` 失败；能力工作流在编译任何东西之前就运行它（Python 套件 `python-tools.yml` 跑同样的守卫，但需手动触发），因此另一个标志无法悄悄跳过覆盖。CI 工作流 `.github/workflows/capability-tests.yml` 每天 03:17 UTC 在最新的 `main` 提交上运行注册表的 `check` 命令，也可以从 GitHub Actions 手动启动。守卫还会检查 `src/Cargo.toml`：核心特性必须经由已登记的客户端能力或其测试依赖开启。

## 运行单项能力

```
python -m tools.capability_tests list                        # 注册表
python -m tools.capability_tests test perf                 # 完整套件，开启 perf
python -m tools.capability_tests test perf -- --test-threads=8
python -m tools.capability_tests focus perf                # 仅专用模块
python -m tools.capability_tests build npatch                # 仅编译覆盖
python -m tools.capability_tests check                       # CI 序列
```

`test` 是完整运行：能力自身的测试分散在名字宽泛的模块里，任何模块选择器列表都不可能穷尽。`focus` 是对该能力专用模块的快速过一遍，其选择器仅供参考。本地构建用 `tools/cargo_run.py` 协调编译。GitHub Actions 作业用裸 `cargo`，因为它们没有协作中的工作树；可设置 `CARGO_TARGET_DIR` 共享本地缓存。

这些套件目前还带着早于本次覆盖的失败，因此 `check` 在 CI 中以 `--soft-tests` 运行：库与测试的编译/链接仍然阻断，但当某个 crate 的测试失败时，Cargo 会继续处理其他 crate。套件失败按能力名报告，不会一上来就把作业标红。等那份清单清空后就去掉该标志（`tools/tests/test_capability_tests.py` 对两种行为都有断言，因此该标志无法悄悄吞掉编译错误）。

## 测试地图

为便于重复跑图，`tests/maps/` 里提交了一小批专门制作的地图，引擎需要验证的每个场景各一张；每张都由其条目录下的 `tools.scale_map` 命令逐字节重生成（由 `tools/tests/test_test_map.py` 锁定）。统一由一个入口运行：

```
python -m tools.run_test_map list
python -m tools.run_test_map flat                     # 无头行军跑图
python -m tools.run_test_map match --ticks 300        # 无头对局跑图
python -m tools.run_test_map battle --ticks 900       # 无头战斗：小规模版的[规模基准](scale-benchmark.md)
python -m tools.run_test_map flat --interactive       # 在该地图上启动客户端
```

规则与归档仍通过 `RA2_DIR` 取自原版安装；这些跑图不需要原版的散装地图。命名原版地图的既有测试仍需那些文件。地图名在显式 `play` 子命令之后同样可用。构建走 `tools/cargo_run.py`，然后在释放构建锁之后启动它记录的二进制；交互式运行使用 `fast` 配置。交互式预览会带一支含 MCV 的原版小型部队开局，因此空地图也能玩。设置 `RA2_DEBUG_SPAWN_UNITS` 可为不同规则集另选部队或单位类型。
