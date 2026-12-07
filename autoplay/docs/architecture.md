# AutoPlay 架构与职责契约

本文件落实 [功能需求 V2.1](spec.md)。逻辑架构已定；当前 AP-012 尚未完成迁移。沿用引擎既有 L3 → L2 → L1 单向依赖，不通过新增独立指挥器绕开约束。

## 1. 系统边界

```text
Human player
    │ Intent / Authorization / Takeover
AutoPlay Host ── status and presentation ──► Player
    │ authorized objective and scope
    ▼
L3 Strategy        objectives + capability demand + priorities
    ▼
L2 Coordination    task contracts + assignments + resource reservations
    ▼
L1 Execution       local decisions + native action proposals
    ▼
Command gateway    scope / legality / budget / receipt
    ▼
Native runtime
    ▲
Observed state and actual outcomes (read-only feedback)
```

共享知识（能力档案、可选 MOD 知识、空间及情报）服务于三层。它不决定最终目标，也不拥有单位或命令。命令网关是运行时边界；现有 `ControlBoard` 位于 L2、`Funnel` 位于 L1，不能为了图示整洁创建第二个准入入口。

外层托管系统只管理人机授权、生命周期和反馈，不是 L4。内层 Bot 可通过同一 `Brain` 接口在 headless 测试中独立驱动一个阵营；实际玩家侧使用仍要受授权约束。

## 2. 从当前代码迁移

| 当前源码位置 | 真实现状 / 目标职责 |
|---|---|
| `src/app/input/dispatch.rs::install_auto_play` | 安装本地阵营会话，默认 AssistBrain；`VERA20K_BRAIN=v2` 选择早期外部策略 crate。保持 Host 边界。 |
| `src/app/match_runtime/autoplay_session.rs`、`src/sim/autoplay/host.rs` | 实际会话、编队范围、每帧步进、侧栏镜像。扩展明确的授权和接管反馈，不写另一套经济/战斗策略。 |
| `src/sim/strategy/assist/` | 当前默认策略，仍混有经济、军团、选敌、专项行动和安全审核。逐链迁移，不按目录名断言已经分层。 |
| `src/sim/control/{brain,board,budget,observation,intent,micro}.rs` | 现有 Brain port、准入、预算、观察与托管表。调度层复用这些端口；先定义契约及所有者，再搬实际状态。 |
| `src/sim/behavior/` | 已有 Goal、Funnel、局部视图和 managed routine。逐步吸收通用执行能力，但遵守不得反向依赖 L2/L3 的限制。 |
| `src/rules/unit_role.rs`、`assist/composition.rs` 等 | 已有规则能力推导及配兵。先找出重复计算和所有者，再抽取共享能力，不重新解析 INI。 |
| `assist/{tasks,tracked,joint_ops,asset_ops}.rs` | 已有任务、主命令、专项协作及进度基础。统一契约时应迁移而非与这些所有者长期并存。 |
| `assist/{terrain,threats,recon,navigation,safety,site_risk}.rs` | 已有空间、威胁、记忆及路线审核能力。共享世界模型必须复用原生观察与精确查询。 |
| `autoplay/src/` | v2 独立策略 crate 与相关工具；不是默认 AssistBrain 的目录。暂不整体搬 crate。 |
| `src/architecture_guards.rs` | 现有代码依赖检查。新接口必须满足它；需要调整时先给出新依赖图和测试，不直接删除守卫。 |

[原有代码层级契约](../../docs/ai-layers.md) 与 [原生命令说明](../../docs/autoplay.md) 保留底层实现背景。两者含旧阶段描述，实际实现以当前源码与架构守卫为准。

## 3. 数据契约（目标设计，不是已存在的 Rust 类型）

| 数据 | 产生者 → 消费者 | 最小语义 |
|---|---|---|
| CapabilityProfile | 原生规则/知识编译 → 全部层 | 规则身份、类型与实际武器模式的基础能力、知识来源、未知项；实时状态另查 |
| WorldView | Observation / 空间所有者 → 全部层 | 观测帧、视野/记忆身份、区域连通、分类威胁、可信度；禁止隐藏实时敌情 |
| StrategicObjective | L3 → L2 | 目标 ID、理由、区域/对象、成功条件、优先级、资源与风险约束、替代方式 |
| TaskContract | L2 → L1 | 任务 ID、所有者/角色、授权范围、协作依赖、目标、成功条件、期限 |
| ActionProposal | L1 或原有迁移适配器 → 原生网关 | 执行者、任务/权限身份、原生 Goal/Intent、预期效果、可关联回执 |
| TaskFeedback | 原生观察与 L1 → L2 → L3 | 实际准入、等待、进展、受阻类型、结果与释放；区分建议和已发生的事 |

结构名和字段可在实现评审中调整；必须保留语义与唯一所有者。现有 `Brain::think`、`Outbox`、原生订单与回执是迁移基础，不在文档变更中声称新增 API。

## 4. 任务执行闭环

1. 战略层选择有可行路径的全局目标，并给出能力需求。
2. 调度层分配唯一主要任务；实际执行者、资源和必要支援不足时不假装准备完成。
3. 执行层在任务范围内选择目标、路线、武器，保持有效攻击，持续处理身边与路径危险。
4. 原生网关按最新玩家授权、归属、合法性、命令预算准入。协同承诺的必要成员缺失时不得虚报合力。
5. 观察实际执行进度。长期无变化时产生原因（不可达、火力不适配、被控制、预算等待、权限变化等），不是只换一个目标 ID。
6. 调度层可以重新配合，战略层可以改变作战方式。任务完成或撤销后释放所有预约。旧任务不能抢回新所有者。

危险和玩家接管都允许立即中断现有计划，但不能跳过原生网关。原生已生效动作、任务预约、已准入命令和实际成功是不同状态。

## 5. 计算策略

- 静态规则及已支持能力按实际规则身份共享；实例的乘员、部署、武器选择、生命、弹药和控制状态不缓存成静态事实。
- 空间：区域图 + 粗粒度分类影响力 + 精确局部查询。先做只读、低频完整粗场重建，测量后再决定是否维护增量脏区。
- 粗场用于筛选、排序、区域级成本和支援需求；**不得以粗场平均值覆盖真实心控或致命风险判断**。
- 确定性工作量预算，稳定遍历顺序，公平轮转。重要危险和权限变化优先，未处理的普通工作可跨帧延续。
- 不为每单位复制整套地图，不为每敌方势力无条件复制全部高精度通道；保留局部阵营身份、联盟关系与情报年龄。
- 计时数据只用于测量；默认不以墙钟截断决定游戏命令。记录每阶段 CPU 时间、候选数、路径查询和积压。

## 6. 迁移纪律

按职责链逐个替换。影子模式不得改变 Outbox、命令预算、随机数状态或原生状态；仅比较决策数据和成本。开启实际新行为前，指出旧责任所有者、切换点、回退开关和对应的功能验证。完成一条迁移后移除被替代的控制路径，不留下两个长期竞争的指挥器。

初期不移动大批文件、不强行拆 crate、不修改游戏规则、不修改网络/回放协议。独立 Bot crate 是后续工程选项，不是新功能的先决条件。
