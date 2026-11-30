---
layout: default
title: "Ares 3.0：剩余工作"
lang: zh-CN
---

# Ares 3.0：剩余工作 <a id="ares-30-remaining-work"></a>

[English](../ares-remaining.md) · **简体中文** · [Deutsch](../de/ares-remaining.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


本页列出了 Ares 3.0 端口仍然缺乏的内容，以及每个差距所依赖的 gamemd 逻辑。 [ares.md](ares.md)中列出了支持的链；每个链的地址、配置和较小的残差都在它自己的`docs/ares-*.md`中，而故意跳过的钩子在[ares-skipped-hooks.md](ares-skipped-hooks.md)中。

## 它的立场 <a id="where-it-stands"></a>

- 一切都在每个构建中，并在游戏运行 Ares 时运行 ([ares.md](ares.md))；其他游戏保持其行为。每款游戏都有一个特意的改变：建筑物和飞机不再从`Cloakable=`中隐身（原生香草从来没有这样做过；参见[ares-bugfixes.md](ares-bugfixes.md)）。
- INI 键：恢复的 Ares 源读取 684 个不同的键。引擎读取其中的每个游戏键。仍未读取的键是 UI 和前端键（uimd.ini `[UISettings]`、活动 `HoverSound`、电影列表、`DebugKeysEnabled`、`DirectX.Force`）以及演示键 `DamageSmokeParticleSystems` / `DamageSparksParticleSystems`。 Ares 3.0 本身从不加载`[RadiationTypes]` 或`AttachEffect.Damage`/`.DamageDelay`（DLL 中没有读取器；请参阅[ares-radiation.md](ares-radiation.md) 和[ares-attach-effect.md](ares-attach-effect.md)）。 `ares-src/report/ini_coverage.tsv` 并不详尽；使用“工具”下的按键扫描。
- 挂钩：Ares 3.0 安装了 1448 个（`report/hooks.tsv` 还列出了 3.0 删除的 234 个 0.A 挂钩）。引擎来源引用1060；链文档给了 384 更多的处置（移植到其他地方，等效，不适用，跳过或残留）； 4 个未受影响，列在最后。残差处理仍然是一个缺口：链文档中的所有残差都收集在这个页面上，游戏玩法的残差在[Smaller gameplay residuals](#smaller-gameplay-residuals)下。
- 在添加此页面的提交中进行测试，当时 Ares 仍是一个构建功能（RA2_DIR 设置为零售安装）：除了随后修复的一个固定装置期望（WithConst 测试）之外，失败仅是环境方面的：本地零售安装是繁体中文，因此`rules::campaign_loading::tests::campaign_mission_names_use_physical_mission_and_csf_inputs` 和六个客户端 CSF 测试（selection_navigation x4、`messages::trigger_message_csf_labels_match_original_lookup_through_retail_archive_reader`、`tooltips::retail_ifv_tip_names_its_turret_or_passenger`）与英文文本进行比较。他们在 main 上以同样的方式失败。

## 路过发现库存缺口 <a id="stock-gap-found-in-passing"></a>

没有 Ares 依赖性：当一个房屋没有候选起始单元时，Generate_Starting_Units (0x5D6D80) 会针对后面的每个房屋停止；维拉只跳过那所房子。

## Ares机制部分移植 <a id="ares-mechanisms-ported-in-part"></a>

|机制|缺少什么|哪里 |
|---|---|---|
| `CanMakeStuffUp` | 规则绘制和 90 帧步兵恐慌被移植，写入的值保存在 `AresMadeUpRules` 中，但还没有读取它们：28 个规则字段，大约 110 个读取站点，其中许多是没有模拟的免费功能 | [ares-warhead-residuals.md](ares-warhead-residuals.md) |
| 电磁脉冲 | LaserFencePost 的栅栏重新计算（0x4533A0，VERA 不构建栅栏部分） | [ares-emp.md](ares-emp.md) |
| 炼油厂储存 | Weeder 商店、Removed_From_Game 的 keepTiberium 臂、第五个泰矿槽、存储点（0x44D755、0x709B4E）和 `Message.SilosNeeded` 文本（需要 sim-to-client 消息事件） | [ares-tiberium.md](ares-tiberium.md) |
| 壕沟穿越 | 只有仅选择建筑物才能获得光标并单击； Ctrl+Alt 在友方战壕上保持其默认答案； `GarrisonedIn` 未保留 | [ares-building-hooks.md](ares-building-hooks.md) |
| 风暴区 | 除了切换（覆盖更改，触发操作 40）之外的重新计算写入器以及在风暴期间放置一个部分时，请保留旧的区域类 | [ares-firestorm.md](ares-firestorm.md) |
| DropPod | 负计数（本机循环约 2^32 次尝试）、SetDestination 的序言和传送器臂、脚自身的运动机在吊舱飞行时进行应答、着陆超过 `DropPod=` | 的末端[ares-superweapon-types.md](ares-superweapon-types.md) |
| 猎人探索者 | 隧道内目标的管坐标；面向转换可能会相差一个二进制角度单位 | [ares-hunter-seeker.md](ares-hunter-seeker.md) |
| 地形火灾 | Finish_Fire_Death 的零生命值树崩溃（致命一击首先移除树），在动画步骤之后运行传播 | [ares-combat-sim-hooks.md](ares-combat-sim-hooks.md) |

## 较小的游戏残差 <a id="smaller-gameplay-residuals"></a>

该链记录了其他游戏玩法残留。他们需要一个模组密钥或者在零售数据上处于休眠状态。

|剩余 |挂钩|哪里 |
|---|---|---|
| 飞行航母：生成的飞机保持其发射 Z 轴，生成管理器将它们瞄准其单元格 | `0x414338`, `0x6B783B` | [ares-techno-hooks.md](ares-techno-hooks.md) |
| 使用寄生虫槽挂钩捕获任何武器槽 (TechnoClass Init_1) 上的管理器和寄生虫 | `0x6F407D`, `0x629804`, `0x62A020`, `0x62A7B1` | [ares-techno-hooks.md](ares-techno-hooks.md) |
| 炮手时间交换 | `0x74642C`, `0x74653C` | [ares-techno-hooks.md](ares-techno-hooks.md) |
| 悬停`DeployToLand`着陆 | `0x513EAA`, `0x514A21`, `0x514DFE` | [ares-techno-hooks.md](ares-techno-hooks.md) |
| 占用者 + VehicleThief 目的地到期 | `0x4D9A83` | [ares-techno-hooks.md](ares-techno-hooks.md) |
| The PermaDisguise arm of `InfantryClass::ClearDisguise` has no Rust caller | `0x5227A3` | [ares-combat-sim-hooks.md](ares-combat-sim-hooks.md) |
| `GarrisonedIn` 未保留：一名驻防步兵跳过死亡动画，在 Limbo 和 Unlimbo 上释放 | `0x518434`, `0x51DF38`, `0x51DFFD` | [ares-building-house-hooks.md](ares-building-house-hooks.md) |
| 仍未放置的重新包装的 MCV 会跳过转换尾部 | `0x449FF8` | [ares-bugfixes.md](ares-bugfixes.md) |
| UnInit仅在Limbo失败时才宣布到期； VERA 保留广播及其顺序 | `0x5F6612` | [ares-bugfixes.md](ares-bugfixes.md) |
| Expired Flamer/Scorch anims make no SmallFire/LargeFire anims (needs `MapClass::GetRandomCoordsNear`); retail sets neither key | `0x4250C9`, `0x42511B`, `0x42513F` | [ares-anim-particles.md](ares-anim-particles.md) |
| 零售数据中处于休眠状态：`DeathAnims=` 所有者 Doggie、Mission_Guard 的超级武器大门、ICBM 箱的 Ares Nuke 型、Phobos外的子弹伤害动画的 MakeInfantryOwner | `0x51F628`, `0x518CB3`, `0x51ABD7`, `0x5200C1`, `0x51849A`, `0x449716`, `0x6CEEB0`, `0x469C4E` | [ares-building-house-hooks.md](ares-building-house-hooks.md) |
| 超级武器钱：用`Money.Amount`激活电荷消耗 | 无 | [ares-superweapon-money.md](ares-superweapon-money.md) |
| AttachEffect：`TemporalHidesAnim`和空降半程集合 | 无 | [ares-attach-effect.md](ares-attach-effect.md) |
| 乡村电厂：没有候选人的房子本身就是致命错误（`0x1001DEF6`）； VERA 不拼接任何东西 | 无 | [ares-country-powerplants.md](ares-country-powerplants.md) |
| Phobos 也是如此：Phobos `SuperWeaponSidebar.*Houses` 保留 0x80 缓冲区 | `0x4750EC`, `0x475107` | [ares-bugfixes.md](ares-bugfixes.md) |

不需要在其链文档中保留端口的等效注释：INI `+` 编号和部分缓存 ([ares-ini-syntax.md](ares-ini-syntax.md))、随机地图的城市接收器和主要绘图 ([ares-rmg.md](ares-rmg.md))、国家选择和旗帜 ([ares-country-presentation.md](ares-country-presentation.md)) 以及侧面主题和对话缓存 ([ares-side-defaults.md](ares-side-defaults.md))。

## WaterImage 索引枪 <a id="waterimage-indexed-guns"></a>

`WaterImage=` 被移植：`rules::native_processing::pass_techno` 中的读取 (`715320`, body `10041DC0`)，`app::presentation::instances::units` 中的 VXL 绘制 (`73B4A0`, body `100481E0`)，以及 `app::presentation::instances::units` 中的 SHP 绘制 (`73C5FC`, `73C655`, `73C69D`, `73C702`) `app::presentation::instances::shp`。

Open：一对，其两种类型的 TurretCount 或 IsGattling 不同。 Native 使用实际类型的 TurretCount/IsGattling 来选择绘制模型的基础或索引枪槽，而图集键则从绘制模型中派生它们，因此这样的一对可以显示不同的枪或不显示枪。修复它需要通过体素目录和图集来确定单独的物理槽标识。到目前为止扫描的模组（红色复活的九对）没有这样的对。

[Ares WaterImage specification](https://ares-developers.github.io/Ares-docs/restored/amphibiousimagechanges.html)

## 演示和 UI 未移植 <a id="presentation-and-ui-not-ported"></a>

- 单位艺术仍然需要上面的混合索引枪图。 `Turret=yes` NoSpawnAlt 单位在其 WO 机体 (`0x73B6E3`) 上的炮塔是 [ares-techno-hooks.md](ares-techno-hooks.md) 中的残留物。
- 技术：伤害火花和烟雾粒子系统列表（`DamageSparksParticleSystems`、`DamageSmokeParticleSystems`；`0x6FAD49`、`0x702894`）。请参阅[ares-techno-hooks.md](ares-techno-hooks.md)。
- 侧边栏和屏幕：观察者条形艺术（`0x6AA0CA`、`0x6AA164`；[ares-country-presentation.md](ares-country-presentation.md)）、金钱超级武器工具提示（`0x6A932B`）。
- 调色板：ParticleType 的 `Palette` (`0x62D015`)。请参阅[ares-anim-particles.md](ares-anim-particles.md) 和[ares-bugfixes.md](ares-bugfixes.md)。
- 音频：磁控管下的移动声音（`0x4DAA68`、`0x7101CF`）、两栖水声（`0x51D799`）以及松散的 WAV 样本和额外的音频包（`0x4016F0`）。
- Ares 战役菜单（uimd.ini `[UISettings]` `CampaignList`、`Campaign1`..`Campaign4`、战役键 `DebugOnly`/`HoverSound`/`Summary`）和无限的玩家颜色（`[Colors] Count` 以上 8）。 Ares 的默认设置与引擎匹配。请参阅[ares-sidebar-ui-hooks.md](ares-sidebar-ui-hooks.md)。
- Ares 的 MapSnapshot 键盘命令（钩`0x533058`）； FPSCounter、TogglePower 和调试命令位于[ares-commands.md](ares-commands.md) 中。
- 前端挂钩在以下未触及的部分中：小冲突 MultiEngineer 选项和 uimd.ini 设置。 DLL 管道（校验和、保存流、复制保护、日志、调配、启动和命令行）位于[ares-skipped-hooks.md](ares-skipped-hooks.md) 中。
- 叠加雷达颜色（OverlayTypeClass_GetRadarColor、`1006ACC0`、钩子`0x5FED00`）：Ares 返回 OverlayType 的 `RadarColor` 字段，VERA 在其中读取地图预览的 SHP 帧标题颜色。 `Misc/RMG.cpp` 的其余部分位于[ares-rmg.md](ares-rmg.md) 中。

## 如何继续 <a id="how-to-continue"></a>

证据，按照以下权威顺序：`ares-src/decompiled/functions/<addr>.c`（真实 3.0 DLL 的 Ghidra C）、`ares-src/reference/gamemd_hooks/<addr>.c`（每个钩子周围的 gamemd 函数，钩线标记）、带注释的 gamemd Ghidra 数据库和 `ares-src/src`（恢复源代码，用于定位；如果它与 DLL 不一致，则 DLL 获胜）。这些不在存储库中。

对于每个项目：
- 使用 `read_ares_*` 帮助程序将 INI 读取的内容（节、键、构造函数默认值、Valueable/Nullable、解析器、Find 与 FindOrAllocate、读取顺序）精确地移植到扩展的 `src/rules/ares_*.rs` 读取器中。
- 将钩子移植到引擎的钩子 gamemd 函数的单一所有者处，位于游戏开关后面 `RuleSet::ares`（`RuleSet::ares_form` 仅需要数据规则读取 Ares 方式保持），引用 Ares.dll 函数和 gamemd 钩子地址。
- 新的模拟状态被保存（serde 默认）并在具有规则命名操作的所有者结构中进行世界哈希处理；建筑警卫检查这一点。
- 每个机制一到三个重点测试。已安装的 Ares 钩子更改的库存预言机测试在没有 Ares 的游戏中保持其期望，并且 Ares 案例通过引用钩子获得了 Ares 期望。
- 将项目的行从此页面移动到其链文档中，并将链添加到[ares.md](ares.md)。

## 工具 <a id="tools"></a>

引擎未引用的 Ares INI 键（在 `ares-src/` 和 `vera20k/` 旁边运行）：

```python
import os, re
pat = re.compile(r'(?:Read\w*|Get\w*|\.Read)\s*\(\s*(?:exINI|exArtINI|pINI|pArtINI|INI)?\s*,?\s*'
                 r'(?:pSection|section|pID|pArtSection|sec\w*|pKey|"[^"]+")\s*,\s*"([A-Za-z][A-Za-z0-9_.%]*)"')
keys = {m.group(1) for r, _, fs in os.walk('ares-src/src') for f in fs if f.endswith('.cpp')
        for m in pat.finditer(open(os.path.join(r, f), encoding='latin-1').read())}
src = '\n'.join(open(os.path.join(r, f), encoding='utf-8', errors='replace').read()
                for r, _, fs in os.walk('vera20k/src') for f in fs if f.endswith('.rs')).lower()
quoted = lambda k: ('"' + k.lower().split('%')[0]) in src if '%' in k else ('"' + k.lower() + '"') in src
print(sorted(k for k in keys if not quoted(k)))
```

Ares 3.0 引擎和链文档都没有引用的钩子：

```python
import os, re
def tokens(paths):
    text = '\n'.join(open(p, encoding='utf-8', errors='replace').read() for p in paths).upper()
    return {t.lstrip('0') for t in re.findall(r'[0-9A-F]{5,8}', text)}
src = tokens(os.path.join(r, f) for r, _, fs in os.walk('vera20k/src') for f in fs if f.endswith('.rs'))
docs = tokens(os.path.join('vera20k/docs', f) for f in os.listdir('vera20k/docs')
              if f.startswith('ares') and f != 'ares-remaining.md')
dll = {p[0].upper().lstrip('0'): p[3].upper().lstrip('0')
       for p in (l.rstrip('\n').split('\t') for l in open('ares-src/symbols/hooks_30.tsv', encoding='latin-1')) if len(p) > 3}
rows = [r for r in (l.rstrip('\n').split('\t') for l in open('ares-src/report/hooks.tsv', encoding='latin-1'))][1:]
rows = [r for r in rows if r[2] != 'removed_in_3.0']
keys = lambda r: {r[0].upper().lstrip('0'), dll.get(r[0].upper().lstrip('0'), '')} - {''}
print(sum(bool(keys(r) & src) for r in rows), 'cited in src of', len(rows))
for r in rows:
    if not keys(r) & src and not keys(r) & docs:
        print(r[0], r[1], r[3])
```

gamemd 反编译器：在存储库外部的带注释数据库上的无头 Ghidra 项目。导入一次（`analyzeHeadless <dir>/ghidra-gamemd gamemd -import gamemd-annotated-2026-11-03.gzf`），然后使用调用`DecompInterface.decompileFunction(getFunctionContaining(addr), 120, monitor)`的后脚本反编译包含每个地址的函数。

用于零售测试的零售 INI：将存储库的`extract-ini` 运行到`ini/` 中并设置`RA2_DIR`。

## 未触及的钩子 <a id="untouched-hooks"></a>

这 4 个 Ares 3.0 钩子在引擎或其他链文档中没有引用（上面的钩子脚本跳过此页面）。

| 钩 | Ares.dll | 名称 |来源 |
|---|---|---|---|
| `0x69801A` | `1006AF40` | Game_GetGameTypePrefs_MultiEngineer | `Misc/Skirmish.cpp` |
| `0x699043` | `1006AF00` | GameMode_SaveGameSettings_MultiEngineer | `Misc/Skirmish.cpp` |
| `0x6AEE6A` | `1006B070` | Skirmish_InitializeDialog_MultiEngineer | `Misc/Skirmish.cpp` |
| `0x5FACDF` | `10006030` | Options_LoadFromINI | `Ares.UISettings.cpp` |
