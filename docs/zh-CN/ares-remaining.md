---
layout: default
title: "Ares 3.0：剩余工作"
lang: zh-CN
---

# Ares 3.0：剩余工作

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

本页列出 Ares 3.0 端口仍然缺什么，以及每一处缺口所依赖的 gamemd 逻辑。已支持的链见 [ares.md](ares.md)；每条链的地址、处置与较小的残留写在各自的 `docs/ares-*.md` 里；有意跳过的钩子见 [ares-skipped-hooks.md](ares-skipped-hooks.md)。

## 现状

- 一切都编进每个构建，并在游戏运行 Ares 时生效（[ares.md](ares.md)）；其他游戏保持原有行为。对所有游戏都有一处刻意的改动：建筑和飞机不再因 `Cloakable=` 获得隐身（原版从来不会；见 [ares-bugfixes.md](ares-bugfixes.md)）。
- INI 键：恢复的 Ares 源码读取 684 个不同的键。其中的游戏玩法键引擎全部读取。仍未读取的是 UI 与前端键（uimd.ini 的 `[UISettings]`、战役的 `HoverSound`、影片列表、`DebugKeysEnabled`、`DirectX.Force`）以及表现层键 `DamageSmokeParticleSystems` / `DamageSparksParticleSystems`。Ares 3.0 自己从不加载 `[RadiationTypes]` 或 `AttachEffect.Damage`/`.DamageDelay`（DLL 里没有读取器；见 [ares-radiation.md](ares-radiation.md) 与 [ares-attach-effect.md](ares-attach-effect.md)）。`ares-src/report/ini_coverage.tsv` 并不完整；请用“工具”一节的键扫描。
- 钩子：Ares 3.0 安装 1448 个（`report/hooks.tsv` 还列出 3.0 移除的 234 个 0.A 钩子）。引擎源码引用其中的 1060 个；链文档又为 384 个给出处置（移植到别处、等效、不适用、跳过或残留）；4 个未触及，列在最后。标为残留仍然算缺口：链文档里的每一处残留都汇总在本页，属于玩法的那部分放在[较小的玩法残留](#smaller-gameplay-residuals)下。
- 测试：在加入本页的那个提交上，Ares 还是构建特性（`RA2_DIR` 指向一份原版安装）。除了一处随后修好的夹具期望（WithConst 测试），失败都只来自环境：本地的原版安装是繁体中文，于是 `rules::campaign_loading::tests::campaign_mission_names_use_physical_mission_and_csf_inputs` 和六个客户端 CSF 测试（selection_navigation 四个、`messages::trigger_message_csf_labels_match_original_lookup_through_retail_archive_reader`、`tooltips::retail_ifv_tip_names_its_turret_or_passenger`）会拿英文文本做比较。它们在 main 上也以同样的方式失败。

## 顺带发现的原版缺口

与 Ares 无关：只要有一个阵营没有候选起始单位，Generate_Starting_Units（0x5D6D80）就会让后面所有阵营都不再生成；VERA 只跳过那一个阵营。

## 只移植了一部分的 Ares 机制

| 机制 | 缺什么 | 位置 |
|---|---|---|
| `CanMakeStuffUp` | 规则抽取与 90 帧步兵恐慌已经移植，写入的值也保存在 `AresMadeUpRules` 里，但还没有任何代码读取它们：涉及 28 个 Rules 字段、约 110 处读取点，其中不少位于没有 Simulation 的自由函数中 | [ares-warhead-residuals.md](ares-warhead-residuals.md) |
| EMP | 一处 LaserFencePost 的栅栏重算（0x4533A0；VERA 不构建栅栏段） | [ares-emp.md](ares-emp.md) |
| 炼油厂储存 | `Weeder` 的储存、Removed_From_Game 的 keepTiberium 分支、第五个泰伯利亚矿槽、储存格（0x44D755、0x709B4E）以及 `Message.SilosNeeded` 文本（需要一条 sim 到客户端的消息事件） | [ares-tiberium.md](ares-tiberium.md) |
| 壕沟穿越 | 只有纯建筑选择才能拿到光标和点击；在友方壕沟上按 Ctrl+Alt 仍得到原版的回答；`GarrisonedIn` 未保留 | [ares-building-hooks.md](ares-building-hooks.md) |
| 风暴区 | 除开关之外的重新计算写入者（覆盖层变化、触发动作 40），以及在风暴期间放置一段，都会保留旧的区域类别 | [ares-firestorm.md](ares-firestorm.md) |
| DropPod | 负数计数（原生会循环约 2^32 次尝试）、SetDestination 的前导与传送器分支、吊舱飞行期间 Foot 自身的移动器仍会应答、越过 `DropPod=` 末尾的着陆 | [ares-superweapon-types.md](ares-superweapon-types.md) |
| HunterSeeker | 隧道内目标的管道坐标；朝向换算可能相差一个二进制角度单位 | [ares-hunter-seeker.md](ares-hunter-seeker.md) |
| 地形火焰 | Finish_Fire_Death 对零生命值树木的崩塌（致命一击会先移除树木）、传播在动画步骤之后运行 | [ares-combat-sim-hooks.md](ares-combat-sim-hooks.md) |

## 较小的玩法残留 <a id="smaller-gameplay-residuals"></a>

链文档里其余的玩法残留。它们要么需要 mod 键，要么在原版数据上处于休眠状态。

| 残留 | 钩子 | 位置 |
|---|---|---|
| 飞行航母：生成的飞机保持发射时的 Z 值，生成管理器把它们对准所在单元格 | `0x414338`, `0x6B783B` | [ares-techno-hooks.md](ares-techno-hooks.md) |
| 任意武器槽上的捕获管理器与寄生虫（TechnoClass Init_1），以及寄生虫槽的钩子 | `0x6F407D`, `0x629804`, `0x62A020`, `0x62A7B1` | [ares-techno-hooks.md](ares-techno-hooks.md) |
| 炮手的时间交换 | `0x74642C`, `0x74653C` | [ares-techno-hooks.md](ares-techno-hooks.md) |
| 悬停单位 `DeployToLand` 的着陆 | `0x513EAA`, `0x514A21`, `0x514DFE` | [ares-techno-hooks.md](ares-techno-hooks.md) |
| 占用者 + VehicleThief 的目的地到期 | `0x4D9A83` | [ares-techno-hooks.md](ares-techno-hooks.md) |
| `InfantryClass::ClearDisguise` 的 PermaDisguise 分支没有 Rust 调用者 | `0x5227A3` | [ares-combat-sim-hooks.md](ares-combat-sim-hooks.md) |
| `GarrisonedIn` 未保留：驻防步兵被跳过的死亡动画，以及它在 Limbo 与 Unlimbo 时的释放 | `0x518434`, `0x51DF38`, `0x51DFFD` | [ares-building-house-hooks.md](ares-building-house-hooks.md) |
| 重新打包但仍未放置的 MCV 会跳过转换的收尾 | `0x449FF8` | [ares-bugfixes.md](ares-bugfixes.md) |
| UnInit 只在 Limbo 失败时宣布到期；VERA 保留两次广播及其顺序 | `0x5F6612` | [ares-bugfixes.md](ares-bugfixes.md) |
| 过期的 Flamer/Scorch 动画不会生成 SmallFire/LargeFire 动画（需要 `MapClass::GetRandomCoordsNear`）；原版两个键都没有设置 | `0x4250C9`, `0x42511B`, `0x42513F` | [ares-anim-particles.md](ares-anim-particles.md) |
| 在原版数据上休眠：Doggie、`DeathAnims=` 的所有者、Mission_Guard 的超级武器门、ICBM 箱的 Ares 核弹类型、Phobos 之外的子弹伤害动画 MakeInfantryOwner | `0x51F628`, `0x518CB3`, `0x51ABD7`, `0x5200C1`, `0x51849A`, `0x449716`, `0x6CEEB0`, `0x469C4E` | [ares-building-house-hooks.md](ares-building-house-hooks.md) |
| 超级武器资金：用 `Money.Amount` 激活充能消耗 | 无 | [ares-superweapon-money.md](ares-superweapon-money.md) |
| AttachEffect：`TemporalHidesAnim` 与空中半程收集 | 无 | [ares-attach-effect.md](ares-attach-effect.md) |
| 国家电厂：没有候选的阵营在原生下是致命错误（`0x1001DEF6`）；VERA 不做拼接 | 无 | [ares-country-powerplants.md](ares-country-powerplants.md) |
| 与 Phobos 同用时：Phobos 的 `SuperWeaponSidebar.*Houses` 保留 0x80 缓冲区 | `0x4750EC`, `0x475107` | [ares-bugfixes.md](ares-bugfixes.md) |

无需移植的等效说明仍留在各自的链文档里：INI 的 `+` 编号与节缓存（[ares-ini-syntax.md](ares-ini-syntax.md)）、随机地图的城市接收器与 Main 绘制（[ares-rmg.md](ares-rmg.md)）、国家选择与旗帜（[ares-country-presentation.md](ares-country-presentation.md)），以及阵营主题与对话框缓存（[ares-side-defaults.md](ares-side-defaults.md)）。

## WaterImage 的索引炮位

`WaterImage=` 已移植：读取（`715320`，函数体 `10041DC0`）在 `rules::native_processing::pass_techno`，VXL 绘制（`73B4A0`，函数体 `100481E0`）在 `app::presentation::instances::units`，SHP 绘制（`73C5FC`、`73C655`、`73C69D`、`73C702`）在 `app::presentation::instances::shp`。

未决：两种类型在 TurretCount 或 IsGattling 上不同的一对。原生用实际类型的 TurretCount/IsGattling 来选择所绘制模型的基准炮位或索引炮位，而图集键是从所绘制的模型推导出来的，因此这样一对可能显示成另一门炮，或者根本不显示。要修好，需要让体素目录与图集携带各自独立的物理槽位标识。目前扫描过的 mod（红色复活的九对）没有这种情况。

[Ares WaterImage 规范](https://ares-developers.github.io/Ares-docs/restored/amphibiousimagechanges.html)

## 表现层与 UI 未移植

- 单位美术仍需要上面的混合索引炮绘制。`Turret=yes` 的 NoSpawnAlt 单位把炮塔画在它的 WO 车体上（`0x73B6E3`），这是 [ares-techno-hooks.md](ares-techno-hooks.md) 中的一处残留。
- 科技对象（Technos）：伤害火花与烟雾的粒子系统列表（`DamageSparksParticleSystems`、`DamageSmokeParticleSystems`；`0x6FAD49`、`0x702894`）。见 [ares-techno-hooks.md](ares-techno-hooks.md)。
- 侧边栏与界面：观战者条的美术（`0x6AA0CA`、`0x6AA164`；[ares-country-presentation.md](ares-country-presentation.md)）、Money 超级武器的工具提示（`0x6A932B`）。
- 调色板：ParticleType 的 `Palette`（`0x62D015`）。见 [ares-anim-particles.md](ares-anim-particles.md) 与 [ares-bugfixes.md](ares-bugfixes.md)。
- 音频：磁控管下的移动音效（`0x4DAA68`、`0x7101CF`）、两栖单位的水声（`0x51D799`），以及散装的 WAV 采样与额外的音频包（`0x4016F0`）。
- Ares 的战役菜单（uimd.ini `[UISettings]` 的 `CampaignList`、`Campaign1`..`Campaign4`，以及战役键 `DebugOnly`/`HoverSound`/`Summary`）与不限数量的玩家颜色（`[Colors] Count` 大于 8）。Ares 的默认值与引擎一致。见 [ares-sidebar-ui-hooks.md](ares-sidebar-ui-hooks.md)。
- Ares 的 MapSnapshot 键盘命令（钩子 `0x533058`）；FPSCounter、TogglePower 与调试命令在 [ares-commands.md](ares-commands.md) 中。
- 下面“未触及”清单里的前端钩子：遭遇战的 MultiEngineer 选项与 uimd.ini 设置。DLL 管道（校验和、存档流、复制保护、日志、swizzling、启动与命令行）见 [ares-skipped-hooks.md](ares-skipped-hooks.md)。
- 覆盖层雷达颜色（OverlayTypeClass_GetRadarColor、`1006ACC0`、钩子 `0x5FED00`）：Ares 返回 OverlayType 的 `RadarColor` 字段，而 VERA 为地图预览读取的是 SHP 帧头颜色。`Misc/RMG.cpp` 的其余部分见 [ares-rmg.md](ares-rmg.md)。

## 如何继续

证据，按权威性从高到低：`ares-src/decompiled/functions/<addr>.c`（真实 3.0 DLL 的 Ghidra C）、`ares-src/reference/gamemd_hooks/<addr>.c`（每个钩子周围的 gamemd 函数，钩住的那一行有标记）、带注释的 gamemd Ghidra 数据库，以及 `ares-src/src`（恢复的源码，仅供定位；与 DLL 冲突时以 DLL 为准）。这些都不在仓库里。

对每个条目：

- 用 `read_ares_*` 辅助函数，把 INI 读取原样移植进扩展的 `src/rules/ares_*.rs` 读取器（节、键、构造函数默认值、Valueable/Nullable、解析器、Find 与 FindOrAllocate、读取顺序）。
- 把钩子移植到引擎中该 gamemd 函数的唯一所有者处，放在游戏开关 `RuleSet::ares` 之后（只需持有 Rules 以 Ares 方式读取的那部分数据时用 `RuleSet::ares_form`），并注明 Ares.dll 函数与 gamemd 钩子地址。
- 新的模拟状态要保存（serde 默认值），并由一个带规则命名操作的所有者结构参与世界哈希；架构守卫会检查这一点。
- 每个机制一到三个聚焦测试。已安装 Ares 钩子会改变结果的原版预言机测试，在没有 Ares 的游戏里保留原期望；Ares 用例则取 Ares 的期望值，并注明钩子。
- 把该条目在本页的整行移到它的链文档，并把该链加进 [ares.md](ares.md)。

## 工具

引擎未引用的 Ares INI 键（在 `ares-src/` 与 `vera20k/` 旁边运行）：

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

引擎和任何链文档都没有引用的 Ares 3.0 钩子：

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

gamemd 反编译器：仓库之外、架在带注释数据库上的无头 Ghidra 项目。只需导入一次（`analyzeHeadless <dir>/ghidra-gamemd gamemd -import gamemd-annotated-2026-11-03.gzf`），再用一个后处理脚本反编译包含各地址的函数，脚本调用 `DecompInterface.decompileFunction(getFunctionContaining(addr), 120, monitor)`。

原版测试用的原版 INI：把仓库的 `extract-ini` 跑进 `ini/`，并设置 `RA2_DIR`。

## 未触及的钩子

这 4 个 Ares 3.0 钩子在引擎和其他链文档中都没有引用（上面的钩子脚本会跳过本页）。

| 钩子 | Ares.dll | 名称 | 来源 |
|---|---|---|---|
| `0x69801A` | `1006AF40` | Game_GetGameTypePrefs_MultiEngineer | `Misc/Skirmish.cpp` |
| `0x699043` | `1006AF00` | GameMode_SaveGameSettings_MultiEngineer | `Misc/Skirmish.cpp` |
| `0x6AEE6A` | `1006B070` | Skirmish_InitializeDialog_MultiEngineer | `Misc/Skirmish.cpp` |
| `0x5FACDF` | `10006030` | Options_LoadFromINI | `Ares.UISettings.cpp` |
