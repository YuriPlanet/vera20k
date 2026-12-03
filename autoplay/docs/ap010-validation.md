# 当前原生候选构建门控

保留历史文件名以兼容现有链接；当前源快照的候选标识为 **AP-020**，不是 AP-010 或 AP-011。实际预期测试名由 [ap010-tests.json](ap010-tests.json) 读取（当前 91 个）。

## 执行

在真实 Git 工作区根目录运行，先确认正确的原生 Rust/Cargo 工具链与构建依赖。该既有候选检查器直接调用 Cargo，应在无其他构建的独立环境中执行；仓库日常开发使用 `tools.cargo_run`。

```text
python -m unittest discover -s tools/tests -p test_autoplay_candidate_check.py -v
python -m tools.autoplay_candidate_check --build-release
```

提交候选并需要严格身份时加 `--require-clean`。可用 `--out` 指定一个尚不存在的结果目录，推荐忽略的 `target/` 或仓库外。

门控按现有脚本执行：Git 工作区身份 → 工具链 → core check → 定向测试发现 → 指定测试实际运行 → 可选原生 GUI / match runner release 构建 → 前后源码一致性及产物哈希。测试缺失、重名、跳过或失败不能认作通过。默认记录 `target/autoplay-validation/<UTC>/receipt.json` 及步骤日志。构建失败先提供 receipt 和失败日志，不必开始游戏测试。

**这只是构建与定向测试门。** 它不证明完整功能、游戏强度、性能或无障碍用户体验；即使成功，`gameplay_verified` 与 `performance_verified` 也不能由此改为 true。候选测试数随源码真实名单维护，不使用历史固定数字判断下一版。

正式游戏验收见 [acceptance.md](acceptance.md) 和 [固定种子基线](benchmark-v42.1.md)；发行要求见 [handover.md](handover.md)。

## 影子一致性（AP013/014）

默认关闭新诊断。使用同一原生构建、同规则/种子/输入/授权序列分别关闭和开启
`AUTOPLAY_INTELLIGENCE_SHADOW=1`；两轮均记录相同完整帧范围的录像。
实际保存完整构建与环境身份，不能用相同录像的两个副本作为A/B。
可用 `python -m tools.autoplay_shadow_compare OFF_REPLAY ON_REPLAY`
检查完整头部、逐行tick、命令数组及状态哈希；支持 .json 与 .json.gz，
保留合法的终局追加同帧记录。不同终局范围、空命令或无状态哈希不会通过。
该工具不启动游戏、不判断胜率、不验证完整内部状态或机器性能。
性能需另外采集 `ap013_shadow elapsed_us` 与现有分阶段计时。
AP019实际验收时才集中提交本机结果。

## 自主交战定向验收（AP-015）

同一候选、同一合法输入序列、规则和种子，对照默认 `AUTOPLAY_UCA` 与
`AUTOPLAY_UCA=0`（启动前设置，另起进程）。与影子ON/OFF不同，两种实际策略命令
可以不同。检验弱直接火力有明显优质就绪移动目标时的临时换靶；强攻击、单轮可完成、
未知效果、多武器槽、正在保护的任务及近期瞄准不应被新增主动换靶破坏。
没有更优目标时保留可用火力；不因评分进入危险路线或离开战略军团。
记录实际目标、原生准入、任务连续性、有效伤害和阶段性能，而非只统计debug提案。
51项 Rust 名称包含5个新评价用例；仍须实际执行，并另行执行适用架构守卫。

## AP-016 专项交接验收

五个新增 Rust 候选用例：拒绝与准确任务关联、未确认不误判成功/重试、
运输交接准确回执、延期不计原生拒绝、撤回后晚到回执不复活任务。
这些是定向状态/账本测试，不是原生 IFV 集成运行。

实际场景核对 actor/carrier/target/tick：已装载→实际退出→可用原生位置→
合法 Capture 提案→Queued/Standing 或 Refused/Deferred/Filtered→真实所有权。
另查任务过期、占领目标改变、玩家接管、载具失效、重复预约、拒绝耗尽，
确保不会因等待交接无限保留运输或让旧任务覆盖新任务。
本批没有独立运行时回退开关；使用已验证的 AP015→016 增量反向补丁，
或从版本控制恢复准确父版本。全域任务与权限验证仍需后续。

## AP-017 战略棋盘验收

五项新增定向候选测试覆盖：未知/控制区不被视作安全，资源和敌资产方针差异，
持续停滞采样及真实闲置门槛，唯一核心及近距离压力条件，核心报警抢占扩张
和释放应急预算。仍需真实原生场景，不是游戏集成测试的替代。

用同构建 `AUTOPLAY_SBE=0` 与默认策略进行实际策略对照，不要求命令相同；
影子 ON/OFF 的独立一致性测试仍要求相同命令及状态哈希。
验证唯一生产核心受到有效攻击时的真实援兵、修理准入与预算，警报清除后不永久
停止发展；与旧版已有 raid 和军团进攻隔离一起检查。连续空闲但无普通前线时，
岸轰候选必须有实际舰艇或现有合法生产者的水路正证据；保留占领目标、
紧急反潜/防御和其他原生任务，不能将负面路线样本判成全局不通。
检查 `ap017_board`、`ap017_core_alarm` 与真实效果、原生回执及阶段耗时。
测试至少包括已有核心丢失/岛屿未决诊断场景；未测或无合法机会另行记录。

## AP-018 共享控制验收

新增8个 Rust 候选测试：明确预约及范围变化、输入期限和工作域独立性、
明确交还清除短期预约、输出过滤、多执行者/域让行、禁止非托管命令、
合成原生门与观察一致、暂停期间待执行输入优先。须实际运行，名称核对不算通过。

在实际离线战役/遭遇战的键盘设置 VERA20k 类别绑定
「AutoPlay：接管／交还选中单位」。用同一候选构建记录以下操作：
1. 托管全部开启，选择部分己方单位明确接管；验证之后新AI命令不涉及
   这些直接执行者，其他合法单位继续工作；旧原生动作的继续执行另记。
2. 暂停、恢复、切换三个工作域及编队范围；明确接管仍保留。混合选择
   全部接管，再对全已接管选择交还；关闭的域不得被交还自动开启。
3. 普通移动/攻击、生产、能力和多生产者集合点输入；核对 pending 的
   真实发送者/解码、90/15帧期限及命令准入；选择/编队操作本身不应
   锁定单位。观察延迟旧Bot命令可能触发的保守让行和吞吐影响。
4. 接管已预约的工程师、运输载具或军团成员；确认其旧AI任务释放且
   其他任务不误完成，交还后从实际状态重新分配。检查必需攻击 cohort。
5. 观察死亡、归属变化、暂停、回放/联机拒绝和会话结束边界。
   另列间接效果（乘员、超武范围等）、存档、长期提示及语言/键盘可用性缺口。

记录 `ap018_manual_reservation`、`ap018_authority`、`ap018_revision` 与实际
原生同步命令、任务回执、权限变化帧。不要只依靠提示行断言实际权限。
没有原生取消保证；普通输入让行自动过期，长期接管必须明确交还。
没有独立运行时回退开关，源码回退至准确AP017父版本。

## AP-019 统一构建入口

同一个 `python -m tools.autoplay_candidate_check --build-release` 现要求
正确规则/执行/调度/战略组中的77项当前指定测试，并另行编译客户端 tests-root，
精确运行机器清单的6个 `architecture_guards`。任一缺项、重复、忽略、失败或
明确跳过阻止候选构建通过。`architecture_verified` 仅指这6个测试，
不是所有架构守卫或全量引擎测试。`gameplay_verified` 和 `performance_verified`
保持false。实际测试结果、构建源码身份和二进制位置从 receipt 读取。

AP019 新候选测试覆盖直接乘员预约集合判断；实际场景还必须验证：
运输/驻军成员已被明确接管或有短期输入优先时，Bot 不能新发全体卸载，
交还后才允许正常原生准入。已经生效的原生任务仍可能继续。
此处仅新增直接列表的卸载保护，不能宣称所有间接控制权都已隔离。

本次 `tools.group_tests check` 仍报告原始快照中的8处旧分组问题，
前后对照见交付包 `checks/test-groups.log`。不把该检查称为全部通过。

## AP020 R1

新增3个Rust候选：固定控制记忆退役条件、Capture圆形移动火力/固定硬危险反例、
选址memo与原查询一致且借用局部。AP019及后续AP编号均强制6项指定架构守卫。
未编译或执行Rust测试；实际运行按 [plan.md](plan.md)。

## AP020 R2a

新增四项候选：富裕开局资金条件、近期控制源优先权期限、被过滤的矿厂不阻塞合法兵营候选、
未列入[AI]命名偏好的已拥有RADAR组建筑计数。夹具验证仅是规则/规划单元测试，
不等于真实禁止建造地图、完整跨阵营科技树或已付费队列恢复测试。
保持6项指定架构守卫；本次未执行Rust构建/测试。


R3 新增 `ap020_r3_core_credit_is_not_an_approach_receipt`、
`ap020_r3_remote_depth_preserves_native_work_not_new_chases`。
这两项为源码内定向逻辑测试，尚未运行；新增数不等于通过数。
完整门控保持79项名字与原有6项架构守卫，集中留到R5实机验证。


R4 新增 `ap020_r4_direct_requirement_is_specific_and_bounded`、
`ap020_r4_shore_route_cannot_cross_a_known_controller`、
`ap020_r4_capability_budget_covers_facility_and_future_unit`。
现在预期82项（包括原79项）。本次只核对源码测试登记、父版本哈希、
补丁应用和Python工具测试；Rust、实际架构守卫和游戏未运行。


R5 新增 `ap020_r5_bounded_core_selection_matches_full_sort`，合计83项。
新增互斥 `--build-fast`，保留 `--build-release` 和原定向/架构门；
receipt登记build_profile与二进制实际位置/哈希、前后源码快照、
已知运行/编译环境。Python工具测试含fast回执的mock构建正例，不代表
Cargo实际执行。当前投影未包含完整Rust项目，真实构建与定向测试留待用户。


R5a新增 `ap020_r5a_generator_placement_is_not_a_second_purchase`、
`ap020_r5a_foundation_separation_uses_edges`、
`ap020_r5a_strike_exit_cannot_enter_second_blast`，当前86项登记。
保留6项架构守卫与fast构建门。开局检查工具对历史360局重现
0/0/107重复电厂，16项Python原有工具测试通过；Rust及R5a游戏未运行。


R5b新增5项：`ap020_r5b_grid_wait_is_bounded_and_receipt_scoped`、
`ap020_r5b_first_core_can_use_commissioning_window`、
`ap020_r5b_declared_cap_never_unlocks_research`、
`ap020_r5b_research_appointment_does_not_renew_same_type`、
`ap020_r5b_restricted_optional_tree_yields_to_native_core`。
登记91项；69项定义在投影中，22项未包含，原6架构守卫保留。
16项Python工具测试实际通过。新增日志审计对真实R5a37局重现
35局重复电厂，对合成受限科技日志验证1正3负；未运行Rust或新游戏。
