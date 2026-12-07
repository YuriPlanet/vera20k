# AutoPlay 文档入口

本目录只记录 AutoPlay 的功能、架构、设计和使用方式。构建、运行与玩家托管操作见 [使用指南](handover.md)。

## 功能与设计文档

| 文档 | 职责 |
|---|---|
| [spec.md](spec.md) | 产品定义、三层职责、规则与可选 MOD 知识、玩家授权、通解；需求与行为边界的唯一权威 |
| [architecture.md](architecture.md) | 系统边界、模块职责、数据契约与迁移纪律；代码结构与责任划分 |
| [coverage.md](coverage.md) | 已实现和可观测的游戏功能清单 |
| [autoplay-configuration.md](autoplay-configuration.md) | 环境变量与开关的语义、默认值及实验边界 |
| [autoplay-maintenance.md](autoplay-maintenance.md) | 本目录的维护规则与文档归属 |

## 机器可读数据

- [ap010-tests.json](ap010-tests.json)：`tools/autoplay_candidate_check.py` 读取的原生测试清单，是工具数据，不是文档。

## 引擎内部参考

- [原生命令与操作契约](../../docs/autoplay.md)、[代码层级契约](../../docs/ai-layers.md)：引擎侧技术背景，不是第二份产品需求。

## 维护规则

1. 需求与行为边界只改 `spec.md`；算法调整不另立产品需求。
2. 模块职责与架构只在 `architecture.md` 维护；代码未迁移的目标边界明确标注。
3. 功能清单只在 `coverage.md` 维护，以源码与可观测结果为准。
4. 本目录不记录基准测试、胜率、逐轮验收结果或临时诊断；这类内容属于运行产物与外部档案。
5. 不再新建 `optimization-vNN.md`、`round-N.md`、`status-vNN.md` 等逐轮记录文件。

仓库仍遵守 [AGENTS.md](../../AGENTS.md)、[工具说明](../../tools/README.md) 和 [LEGAL.md](../../LEGAL.md)。
