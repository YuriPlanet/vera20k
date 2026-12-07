# 开发与实机使用指南

本页说明当前工作区的构建、运行与托管操作。新需求见 [spec.md](spec.md)，架构边界见 [architecture.md](architecture.md)，功能覆盖见 [coverage.md](coverage.md)。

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

原生候选的指定测试与架构守卫由 `tools/autoplay_candidate_check.py` 读取机器清单执行；该工具直接调用 Cargo，须在无并发构建的环境运行。仅改 Markdown 时核对内容与链接即可。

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

## 5. 发布注意事项

- fork 候选工作流 `.github/workflows/autoplay-release.yml` 为手动触发、只读仓库权限，验证后上传 artifact，不自动创建或删除 Release。
- 发布前遵守 [LEGAL.md](../../LEGAL.md)、开源与素材许可、独立品牌和对应源码要求。不要公开零售资源、私人路径、令牌或未经许可的个人研究数据。
- 富裕开局实验通过启动前设置 `AUTOPLAY_BARRACKS_FIRST=1` 开启，默认关闭。实验与正常运行分开记录，不复用不同开关下的运行结果。
