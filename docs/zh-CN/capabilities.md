---
layout: default
title: "可选功能"
lang: zh-CN
---

# 可选功能 <a id="optional-capabilities"></a>

[English](../capabilities.md) · **简体中文** · [Deutsch](../de/capabilities.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


引擎附带默认或发布版本无法编译的可选功能标志：`phobos`、`npatch`、`npbug` 和诊断版本（`debug-tools`、`telemetry-dashboard`、`perf`）。它们是正交且可混合的 (`--features phobos,npatch,npbug`)；实施的能力必须与其他在场的人继续合作，而不是假设他们缺席。Ares不在其中：每个版本都拥有它，并且游戏的数据会打开它（[Ares](ares.md)）。一个没有编译的标志是一个等待被首先尝试的人发现的中断——这个差距被跟踪为#2798，而#2789（`telemetry-dashboard`一天内无法从`main`构建）就是它的成本。 `npbug` 是 VERA20K 自己的选择加入错误修复扩展 ([docs/npbug.md](npbug.md))。

## 一份清单 <a id="the-one-list"></a>

功能列表位于 `tools/capability_tests.py` 中，而不是其他地方：`CAPABILITIES` 以其货物功能以及如何运行它来命名每个标志，`COMBINATIONS` 命名编译覆盖的混合。在不注册的情况下向`Cargo.toml` 添加功能会失败`tools/tests/test_capability_tests.py`，功能工作流程在编译任何内容之前运行（Python 套件`python-tools.yml` 运行相同的防护，但是手动的），因此另一个标志不能默默地跳过覆盖范围。 CI 工作流程 `.github/workflows/capability-tests.yml` 每天在 UTC 时间 03:17 在最新的 `main` 提交上运行注册表的 `check` 命令。也可以从 GitHub Actions 手动启动。该守卫还检查`src/Cargo.toml`：必须通过注册的客户端功能或其测试依赖项来启用核心功能。

## 运行一项功能 <a id="running-one-capability"></a>

```
python -m tools.capability_tests list                        # the registry
python -m tools.capability_tests test phobos                 # full suite, phobos on
python -m tools.capability_tests test phobos -- --test-threads=8
python -m tools.capability_tests focus phobos                # dedicated modules only
python -m tools.capability_tests build npatch                # compile coverage only
python -m tools.capability_tests check                       # the CI sequence
```

`test` 是完整的运行：该功能自己的测试被限制在广泛命名的模块内，因此没有任何模块选择器列表可以是详尽的。 `focus` 是专用于该功能的模块的快速传递；它的选择者是顾问性的。本地构建使用 `tools/cargo_run.py` 进行构建协调。 GitHub Actions 作业使用普通的`cargo`，因为它们没有协作的工作树；设置`CARGO_TARGET_DIR`共享本地缓存。

这些套件目前存在早于本报道的故障，因此 `check` 在 CI 中与 `--soft-tests` 一起运行：库和测试编译/链接仍然受阻，当一个 crate 的测试失败时，Cargo 会继续使用另一个 crate。套件故障按功能名称报告，而不会在作业到达时将其变为红色。一旦该列表为空，就删除该标志（`tools/tests/test_capability_tests.py` 固定这两种行为，因此该标志不能悄悄地吞噬编译错误）。

## 测试地图 <a id="test-maps"></a>

对于可重复的地图运行，`tests/maps/` 保存一小部分已提交的专用形状，引擎需要证明每个场景一个，每个由 `tools.scale_map` 命令以相同的字节重新生成其条目记录（由 `tools/tests/test_test_map.py` 固定）。一个入口点运行它们：

```
python -m tools.run_test_map list
python -m tools.run_test_map flat                     # headless march run
python -m tools.run_test_map match --ticks 300        # headless match run
python -m tools.run_test_map battle --ticks 900       # headless battle: [the scale benchmark](scale-benchmark.md) in small
python -m tools.run_test_map flat --interactive       # launch the client on the map
```

规则和档案仍然来自`RA2_DIR`的零售安装；这些跑步不需要松散的地图。命名零售地图的现有测试仍然需要这些文件。映射名称也可以在显式 `play` 子命令之后使用。构建使用`tools/cargo_run.py`，然后在释放构建锁后启动其记录的二进制文件；交互式运行使用 `fast` 配置文件。交互式预览从包括 MCV 在内的小型 YR 部队开始，因此空地图仍可玩。设置`RA2_DEBUG_SPAWN_UNITS` 为不同的规则集选择其他力或类型。
