---
layout: default
title: "玩家存档兼容性"
lang: zh-CN
---

# 玩家存档兼容性

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

原版桌面游戏从 v0.3.8 起支持玩家存档。匹配的存档走普通加载流程。受支持旧布局的存档在载入时会在内存中转换为当前构建的布局，因此直接选择“加载”即可，原文件保持不变；下一次普通存档会写入当前布局。任一加载菜单中的“转换”仍可用于另存一份升级后的槽位：存档对话框会打开，选中空槽位，原描述可以直接编辑。用它创建新槽位，或选择一个兼容存档并确认覆盖。较旧的存档仍会保留可见，供参考。转换会备份原文件，并在加载列表中选中结果。转换过程中确认覆盖后，目标槽位先前的内容可以从 `saves/backups/replaced/` 恢复。

存档列表会在描述末尾显示存档记录的构建版本，例如 `(v0.5.3)`。新存档和“转换”写出的存档会在快照头中记录写入它的构建版本；没有该字段的旧存档回退到其布局对应的发布版本，本构建自己的布局显示当前构建版本。该标记只用于显示，不会写入存档描述。`build_version` 只记录游戏构建版本，不存储 mod 名称和版本。mod 对局的存档保存已处理规则（包括该对局运行时的扩展开关与输入），普通 Wasm 模块槽位保存模块二进制与状态，因此恢复时使用存档中保存的模块代码，而不是当前安装的 `rules.wasm`。加载仍需要已安装的 mod 提供与之匹配的资源（固定 ART 会与存档校验），因此请用相同的 mod 和资源加载 mod 存档。

加载需要存档所用的资源。普通单机读档使用存档内保留的已处理规则；保存的规则摘要只作为来源记录，当前构建计算出不同摘要时仍会载入并记录警告。离线作弊配置仍要求摘要完全一致。转换后的存档记录 `CONVERTED_RULES_HASH`，其下一次普通存档会记录当前摘要。来自改装游戏的存档应使用安装时相同的 mod 加载或转换。

## 更改存档格式

用 `snapshot-layout --describe` 比较源和目标，查看保存的字段、类型和枚举变体顺序。也要核对这些内容的含义，因为相邻发布可能共享布局 ID 和描述。规则摘要的变更不需要转换步骤：普通单机读档会使用存档自身保留的已处理规则，即使当前摘要不同也仍可载入；转换后的存档携带 `CONVERTED_RULES_HASH`。

每种存档布局在[存档历史](../../src/sim/snapshot/migration/history.rs)的 `HISTORY` 中都有且只有一个 `Writer` 条目。它写明该布局基于哪个布局、增加了什么，以及新增字段在旧存档中读作什么值（不为零时）。旧存档缺少哪些内容由该表推出。如果保存的布局改变而没有对应条目，会有一个测试失败，并打印出要加在末尾的条目。旧条目保持不变：它们描述的是玩家手中已有的文件。

把已发布写入器的输入保留在[发布夹具](../../tools/save_compatibility/fixtures/README.md)中。每当信封或布局发生变化，都要加入一个来自新写入器的冻结文件。对于本构建写入的布局，该 README 中的一条命令会把最新的冻结存档转换为该布局，以布局编号命名文件并登记其校验和；测试按布局找到它，无需其他步骤。对于已发布写入器的文件，记录发布或预发布修订版、构建配置和复现命令。在[矩阵](../../src/sim/snapshot/release_save_tests.rs)中登记该文件及其线格式标识。保留旧行，并用新构建逐行验证。即使某版本的写入器与前一版本共享布局，也要为每个版本保留自己的行。

要更改字段含义，请添加一个包含该状态的存档，并检查加载后的行为。可选值或重复值内部的更改，需从历史写入器保留空案例和填充案例。矩阵中的示例包括一个在下一帧生效的排队速度更改，以及一个必须离开地图隧道并恢复其单元格归属的单位。v0.4.0 的发光用例保留一个存活和一个过期的 AlphaShape。转换会把它们的动画侦听器标志设为 false，保留其位置和所有权，并允许下一个 tick 只删除已过期的发光。普通 v0.4.0 存档覆盖空集合。`eb05f451e` 的预发布写入器使用布局 `0xFD54FFFF`。它保存的对象图像早于备用地形 ART 标志，转换时该标志为关闭。`41f140f93` 写入器的布局 `0xCB545137` 早于高桥桥面高度固定和 Fly 的 EMP 旋转；其桥接单元格在无固定桥面时转换。`6d6caa108` 写入器的布局 `0xCADF6067` 早于地图阵营的 Ares `Degrades=`；其阵营在无该值时转换，并保留其所属国家的答案。`ffe8b25af` 写入器的布局 `0xD6C75D57` 早于火风暴冰链；其世界在无冰时转换。`93ab2ce86` 写入器的布局 `0xAFC7F643` 早于待处理的地形凹痕；转换时没有待处理项。`06789b62b` 写入器的布局 `0x82C32EA4` 早于 Tiberian Sun 的附着雷；其对象转换时没有附着雷。`8d55b4a73` 写入器的布局 `0xF6127DC1` 早于 Tiberian Sun 的 BounceSound 和 ExpireSound；其动画类型转换时两种声音都没有。`8852f7a76` 写入器的布局 `0x9441E8D8` 早于 Kratos 步兵射击偏移。其存档在 Kratos 关闭时转换，与当时比赛的运行方式一致。`bc55c35e7` 写入器的布局 `0x9F1BD701` 早于 Tiberian Sun 蛛网；其步兵在无蛛网时转换。`30e9a0f38` 写入器涵盖布局 `0xF215BF3A` 的直接加载。`272bc4f52` 写入器的布局 `0xD7451610` 早于额外的并发雷暴（`LightningStorm::more`，[并发雷暴](../en/lightning-storm-concurrency.md)）。较旧的存档转换时都没有雷暴，与当时只打一场雷暴的对局一致。`96902ab33` 写入器的布局 `0xE1C54EBA` 增加了每个阵营所玩的 AI（`HouseState::ai_profile`，[VERA AI](vera-ai.md)）。较旧的存档转换时所有阵营都在原版 AI 上，与那些对局的玩法一致。`a37147b3f` 写入器的布局 `0xC6F91C13` 增加了每个已处理规则层的 [`PhobosInputs`](../../src/rules/phobos_switch.rs)——即各处理遍读取的 `[General]` 键——以及启动设置。旧存档两者都不保存，并且早于新的 `[General] Ares`、`[General] Kratos` 与 `[General] Phobos` 总开关：转换会恢复空的读取列表与 Auto 设置，并让这些旧游戏沿用它们自己的键所决定的答案，而不是让存档 INI 中的总开关开启某个扩展。已保存的世界保留这些键所决定的答案（`RuleSet::phobos`），因此在不同的 `[VERA] Phobos=` 下继续的游戏仍玩它保存的那个答案。

布局 `0x84A0D500` 保存 Phobos AutoDeath 与 PassengerDeletion 状态：每个对象的护盾和放置历史、AutoDeath 与 PassengerDeletion 计时器、待死亡与退出时回退标志、每个阵营独立的 limbo 计数、DigitalDisplay 形状历史、每个动画的 invoker 与 invoker 阵营，以及场景的 AutoDeath 对象登记表。`0x914E4CE9` 存档转换时这些字段为空或关闭，与那些对局的玩法一致；其已有对象、阵营和弹体回退阵营保留存档状态。

布局 `0xE22F31C7` 保存 Phobos 的阵营强制与队伍移动参数：每个阵营的 `OnlyTargetHouseEnemy` 覆盖（禁用、强制关或开，或已保存的随机抽取结果），以及每个队伍脚本的 `CloseEnough` 距离与 `MoveMissionEndStatus`（0 队长、1 任一成员、2 全部成员）。`0x84A0D500` 存档转换时该覆盖为禁用、距离未设置，因此这些对局仍由队伍级 `OnlyTargetHouseEnemy=` 决定阵营强制、由 `[General] CloseEnough=` 决定距离，并保留仅队长到达的判定。其已有对象、阵营和队伍脚本保留存档状态。

布局 `0xB868EF26` 将 Phobos AttachEffect 列表与 Extra Upgrade Crates 写入器合并。布局 `0xE0D664DC` 增加 Phobos 超级武器侧边栏的折叠标志（`SavedSidebarOrder::sw_sidebar_expanded`）。`0xB868EF26` 或任何保存了侧边栏顺序的更旧布局转换时，侧边栏均为展开；转换器会插入缺失的标志，而不是猜测折叠状态。没有保留侧边栏顺序的存档也仍以展开状态开始新场景。

布局 `0xF7DB4561` 将 Phobos PipScale 的阵营杂草储存、自定义徽章与每个喷气机的 `CrashROT=` 合并保存：保存的 `JumpjetFlightParams.crash_rot` 在非负时替代原版 `0x2D00` 的每帧坠毁旋转。自定义徽章写入器 `0xF14A5A5B`、PipScale 写入器 `0xB79B9874`、矿车生成器写入器 `0xCD11912E` 及所有更旧存档缺少该值；转换读取 `-1`，因此这些喷气机保留原版旋转。新存档在加载后同时保留杂草储存、徽章和坠毁旋转。

布局 `0x85527908` 保存超过 254 的[覆盖物](map-format.md)编号：每个 `OverlayCell` 保留所有更旧写入器保存的那一个字节作为编号低字节，并在其旁新增 `overlay_id_high`。单字节编号只能是 0..=254，永远不需要高字节，因此工厂限制写入器 `0x954F3458` 及所有更旧布局转换时高字节读作 0，其围墙、矿石和木箱保留保存时的编号。

布局 `0xA335AD26` 新增 `ActionHeld::routines`，用于保存由 Wasm 模块 `AttachRoutine`（1043，RFC 0001 0.6.5 版）挂载的引擎侧微操例程；所有更旧布局转换时该表为空。

布局 `0xF88A2CE0` 在快照及其头部记录写入构建的版本（`build_version`）。布局 `0x97E304EA` 将该变更与 Kratos AttachEffect 布局合并，布局 `0x9B2E75EB` 将其与主线的隐身字段布局 `0xC0F5D3D6` 合并，布局 `0xD86A0673` 将其与 VERA 的电脑接管布局 `0xE94AE689` 合并；这些合并布局不新增保存字段。更早的存档转换时该字段为空，转换器随后在转换后的快照中写入当前构建版本；列表中未改动的旧文件仍按布局回退到对应发布版本。

用以下命令运行菜单和兼容性测试。

```sh
python -m tools.cargo_run -- test --locked -p vera20k-sim-snapshot --no-default-features --features test-support --lib sim::snapshot::release_save_tests::
python -m tools.cargo_run -- test --locked -p vera20k --no-default-features --lib app::persistence::save_write_tests::
python -m tools.cargo_run -- test --locked -p vera20k-ui -p vera20k-i18n --lib -- ui::shell::saved_file_input:: i18n::tests::shipped_languages_are_complete
```

这些测试使用可再分发的自制数据。它们覆盖桌面仓库与备份、与 GPU 无关的常规资源准备和存档世界、运行中的模拟、当前写入器，以及第二次冷恢复。表现层上传和渲染可以在游戏内单独验证。

要检查随发布交付的布局和编入测试可执行文件的布局，请构建无测试特性的原版 `snapshot-layout` 二进制，并把 `VERA20K_STOCK_WRITER_LAYOUT` 设为其输出；随后测试会将它与最新的冻结存档比较。
