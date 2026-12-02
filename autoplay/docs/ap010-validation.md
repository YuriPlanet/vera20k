# AP-011：原生候选统一验收与分享边界

## 1. 身份

根基线：`7ba408948`，累计 AP-003 至 AP-011。AP-002 基线审计工具仍独立。
不合并上游，不改变 Rules、地图或原生事件协议。`ap010_revision` 是本候选的日志身份，不能代替 Git/二进制哈希。

## 2. 一次安装、一次构建验收

在干净且匹配根基线的工作分支应用累计补丁；已经完整安装 AP-010 的工作区才使用 AP-011 增量。LF 工作区使用 LF 版。先 `git apply --check`，不要强制覆盖自己的修改。建议把整个候选提交到独立本地分支，保留原始基线。

从仓库根目录运行（Python 3.10+、仓库所需的原生 Rust/Cargo 工具链及平台构建依赖）：

```
python -m unittest discover -s tools/tests -p test_autoplay_candidate_check.py -v
python -m tools.autoplay_candidate_check --build-release
```

正式构建身份可加 `--require-clean`。可用 `--out` 指定一个尚不存在的目录，建议放在已忽略的 target 下或仓库外，避免将构建日志当成源码改动。

门控顺序：Git 源码快照 → 工具链身份 → core check → Rust test list → 执行全部预期候选测试 → 构建 GUI 和 match runner → 比较源码快照并计算二进制 SHA256。37 个明确命名的测试来自本次累计源代码，不是只检查输出中有 `ok`；发现缺失、重名、跳过、失败均拒绝通过。任一步失败即停止。默认报告 `target/autoplay-validation/<UTC>/receipt.json`。编译失败时优先提交 receipt 和对应 `.log`，不必先跑游戏。

这是构建与定向测试门，不是全量 Rust 测试、游戏强度或发行资格证明。依赖额外平台库、资源或工具链问题也可能使门控失败。

## 3. 游戏验收

构建门通过之后再使用 receipt 指定的同一对二进制。实际执行的游戏测试必须单独记录：

- 真正 GUI 战役 ALL01–ALL06，保留原生 `ra2.log` 与 replay。重点对照工程师捕获归属、破障交接、间谍渗透效果、断电等待释放、驻军、心控、空海分工、传送后移动/攻击进度。
- `tools.autoplay_campaign.py` 只是把战役地形作为遭遇战 arena；不运行原战役触发器、目标及团队脚本，不能用它证明任务完成。
- 先小批 smoke，确认实际执行与日志。再做同种子、同规则、同并发、同帧上限和 wall-clock cap 的成对遭遇战。分别观察 1v1、1v7、1v119；并非现有 smoke/dev manifest 自动覆盖三种规模，缺失的规模需另行准备合法场景。

现有 benchmark runner 用法（将占位符替换为实际本地路径与并发数）：

```
python -m tools.autoplay_benchmark run --suite smoke --run-dir <new-run-dir> --binary <receipt-runner-path> --ra2-dir <retail-data-dir> --label AP-011 --source-dir <candidate-checkout> --jobs <N>
```

完整 dev 对比：两边各用明确的基线/候选二进制和对应源码目录，采用同一 manifest、120 个 dev 种子、同样的设置和并发。不要把 900 秒与 3600 秒 cap 的胜率当作同口径结果；原合并前 RC12-R11 长测的 89 胜并非已验证的 `7ba408948` 战力。基线必须重新建立。区分真实胜败、帧上限和墙钟超时，固定帧指标与每帧开销一起比较，保留全部 receipts。不要为追求吞吐量修改 Rules 或允许不可见情报。

## 4. 发行准备

fork 专用 `.github/workflows/autoplay-release.yml` 改为手动 workflow_dispatch、只读仓库权限、先测试后构建并上传候选 artifact。不会自动发布 Release，也不会删除已有 tag/release。此 workflow 尚未在 GitHub Actions 执行；若在默认分支找不到手动入口，可以先按 GitHub 的 workflow_dispatch 分支可用性要求配置自己的 fork。保留上游 release.yml 不动。

候选 artifact 仅供验证，并非可直接公开发布的成品。仓库内 LEGAL.md、GPLv3、Ares/Phobos 等原有许可声明必须保留。公开 fork 需要自己独立名称、图标、明确非官方身份及对应完整源码，单纯改 exe 文件名不够；零售游戏数据由用户自己提供。不要未经许可连接或冒充原官方在线服务。本轮未做完整品牌替换、独立 crate API 迁移、许可证合规审计或公开发行。

## 5. 停止堆叠功能的条件

AP-011 是 AP-010 的战役攻坚专项修复候选。先消除编译/定向测试问题，再真实游戏验收。后续根据实际证据修复，不再为了完成版本号盲目增加模块。仍未完成全局统一任务 provenance、所有任务的兜底和最优兵力配置。不能将源码补丁检查等同于编译通过或战力提升。
