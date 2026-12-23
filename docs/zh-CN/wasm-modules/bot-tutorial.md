---
layout: default
title: "机器人教程"
lang: zh-CN
---

# 教程：操控一个电脑座位的机器人

[English](../../en/wasm-modules/bot-tutorial.md) | [简体中文](bot-tutorial.md)

这份教程带你从一个空项目开始，写出一个机器人：一个在 VERA20K 里操控一个电脑玩家的 Wasm 模块。它可以和游戏自带的 AI 或别人写的机器人对战，你在一旁观看。这个机器人会建基地、训练部队，并进攻它看得见的目标。

- 适合谁：写过一点 Rust 的人。[模拟模块教程](rust-tutorial.md)把基础（项目、`log`、编译）讲得更慢一些；这份教程假定你已经会了。
- 参考：机器人能调用什么见 [Rust SDK 参考](rust-sdk.md#机器人)，[指南](guide.md#机器人)有机器人的概述，设计见 [RFC 0001 第 6j 节](../rfcs/0001-wasm-extension-modules.md#6j-机器人座位)。
- 预览：接口还是 `0.x` 预览版，在版本 1 之前名字和编号仍可能改动。

## 目录

1. [机器人是什么](#1-机器人是什么)
2. [准备](#2-准备)
3. [第一个机器人：找到自己的座位](#3-第一个机器人找到自己的座位)
4. [在游戏里观看](#4-在游戏里观看)
5. [自己的单位和建筑](#5-自己的单位和建筑)
6. [建基地](#6-建基地)
7. [训练和进攻](#7-训练和进攻)
8. [领域：游戏 AI 还管什么](#8-领域游戏-ai-还管什么)
9. [不超出预算](#9-不超出预算)
10. [公平：`Visible` 和 `Revealed`](#10-公平visible-和-revealed)
11. [确定性](#11-确定性)
12. [日志](#12-日志)
13. [测试：无界面运行和 `spawn.ini`](#13-测试无界面运行和-spawnini)
14. [机器人不能做的事](#14-机器人不能做的事)
15. [完整代码](#15-完整代码)

## 1. 机器人是什么

机器人是一个模拟模块，和 mod 的 `rules.wasm` 是同一种 `.wasm`，用同一个 SDK 编写。它不属于任何 mod 或地图：玩家把它放到一个电脑座位上，它就像玩家一样操控这个座位的阵营。

- **它的阵营。** 对局开始时，游戏把座位的阵营交给机器人，并关掉这个阵营的游戏自带 AI。
- **它做什么。** 它读取游戏状态，给自己的阵营下指令：建这个、放在那里、移动这些单位、进攻那里。
- **它不能做什么。** 它不能直接改变游戏（不能造成伤害、凭空造单位），也碰不到其他阵营。它只能帮自己的阵营：给自己钱、让自己的生产立即完成、跳过自己的前置条件（第 14 节）。两个机器人按同样的规则对战：不论座位是什么难度，机器人的阵营都按玩家的经济规则玩，拿不到电脑额外的资金和采矿收益。
- **机器人对战。** 每个电脑座位都可以放不同的机器人。玩家选“观战者”观看时，不同的人写的机器人就能互相对战。
- **每台机器都一样。** 联机时，每名玩家同步运行同样的机器人字节：对局用文件名和 SHA-256 指明每个机器人，文件不同的游戏会拒绝开局。

## 2. 准备

从 <https://rustup.rs> 安装 Rust，再添加 WebAssembly 目标：

```sh
rustup target add wasm32-unknown-unknown
```

获取 SDK，它在单独的仓库里：

```sh
git clone https://github.com/YuriPlanet/wasm-sdk.git
cd wasm-sdk
```

复制最小的示例来做机器人项目。复制会保留它的 `.cargo/config.toml`，这个文件让编译器只生成游戏接受的 WebAssembly 特性：

```sh
cp -R examples/rust/minimal-rules examples/rust/first-bot
```

在 `examples/rust/first-bot/Cargo.toml` 里把 `name` 改成 `"first-bot"`。SDK 依赖保持不变（`path = "../../../rust/vera20k-sdk"`）；如果项目放在别处，就让路径指向 SDK。

## 3. 第一个机器人：找到自己的座位

把 `src/lib.rs` 换成：

```rust
#![no_std]

use vera20k_sdk::prelude::*;
use vera20k_sdk::{Global, get};

fn start() {
    // SeatHouse is the house this bot plays. Look the property up by name
    // once: it is newer than some SDK copies' constant tables.
    let seat = Prop::named("SeatHouse").and_then(|prop| get(Global, prop));
    match seat {
        Ok(house) if house != 0 => log("I have a seat"),
        _ => log("no seat: this module is not a bot here"),
    }
}

vera20k_sdk::on_scenario_start!(start);
```

`on_scenario_start` 在对局第一帧运行一次，此时阵营都已存在。`SeatHouse` 是一个全局属性：机器人从这里读到自己阵营的引用，mod 和地图的模块读到 0。机器人的阵营在整局里都保持这个引用，被击败后也一样。

编译：

```sh
cd examples/rust/first-bot
cargo build --release
```

机器人是 `target/wasm32-unknown-unknown/release/first_bot.wasm`。把它改成玩家认得出的名字，比如 `first-bot.wasm`：遭遇战按文件名列出机器人。

## 4. 在游戏里观看

1. 找到 VERA20K 文件夹，也就是放 `VERA.INI` 的那个：

   | 系统 | VERA20K 文件夹 |
   | --- | --- |
   | Windows | VERA20K 的安装文件夹，`vera20k.exe` 所在处 |
   | macOS | `~/Library/Application Support/VERA20k/` |
   | Linux | `~/.local/share/VERA20k/` |

2. 在 `Maps` 和 `Mods` 旁边建一个 `Bots` 文件夹，把 `first-bot.wasm` 放进去。
3. 打开**遭遇战**。每个电脑行的列表末尾，在简单、普通、困难之后，多出 **机器人 · first-bot**。给一行选它，另一行选普通。
4. 在自己那一行的阵营列表里选**观战者**：你观看，电脑对战。
5. 开始。聊天栏显示 `first-bot.wasm (seat 2): I have a seat`（座位号就是这一行的编号）。

机器人文件名只能包含字母、数字、`-`、`_`、`.` 和空格，最长 64 字节，以 `.wasm` 结尾，其他名字不会列出。页面在打开时读取文件夹。

## 5. 自己的单位和建筑

把阵营存在一个 static 里：模块内存随对局存档并计入哈希，所以普通的 static 就是安全的状态。`find` 列出对象，`.owned_by(me)` 只保留机器人自己的：

```rust
static ME: AtomicI64 = AtomicI64::new(0);

fn me() -> House {
    House(ME.load(Relaxed))
}

/// The first object of `ty` that `house` owns.
fn owned(house: House, ty: TypeRef) -> Techno {
    if ty.is_none() {
        return Techno(NO_HANDLE);
    }
    Techno(Find::objects().owned_by(house).of_type(ty).first())
}
```

类型引用用名字查，在开始时查一次：`TypeRef::techno_type("SMCV")`。完整的机器人为每个阵营方（苏军和盟军）保存一张小表：基地车、建造厂、电厂、兵营、矿厂、战车工厂、步兵、坦克；它根据自己拥有的基地车或建造厂判断自己是哪一方。

`find` 也会列出不在地图上的对象：工厂里等着放置的建筑、运输工具里的单位。用 `OnMap` 属性只保留地图上的：

```rust
fn standing(building: TypeRef) -> bool {
    Find::objects()
        .owned_by(me())
        .of_type(building)
        .where_prop(on_map(), Op::Eq, 1)
        .first()
        != NO_HANDLE
}
```

`on_map()` 就是 `Prop::named("OnMap")`，在 `start` 里查一次。

## 6. 建基地

指令通过阵营下达：`me().order(&Order::...)`。游戏在下一帧执行指令，按这个阵营的玩家输入检查。

展开基地车：

```rust
fn deploy() {
    let mcv = owned(me(), ty(MCV));
    if !mcv.is_none() {
        let _ = me().order(&Order::deploy_mcv(&[mcv]));
    }
}
```

建筑工厂的状态是阵营属性：`Factory.Building.Ready`（有建筑等着放置）、`Factory.Building.Queued` 和 `Factory.Building.Type`。排下一个缺少的建筑；放置造好的建筑：

```rust
fn build(yard_cell: Cell) {
    let house = me();
    if get(house, Prop::Factory_Building_Ready).unwrap_or(0) != 0 {
        let product = TypeRef(get(house, Prop::Factory_Building_Type).unwrap_or(0));
        place(product, yard_cell);
        return;
    }
    if get(house, Prop::Factory_Building_Queued).unwrap_or(0) != 0 {
        return;
    }
    if let Some(next) = (BUILD..BUILD + 4).map(ty).find(|&b| !b.is_none() && !standing(b)) {
        let _ = house.order(&Order::queue_production(next));
    }
}
```

放置时，在建造厂附近找放得下这个建筑的格子。`Placeable` 是一个视角属性：`.seen_by(me())` 按机器人的阵营来问，`.of_type(building)` 指明建筑：

```rust
let mut find = Find::cells()
    .near(yard_cell, 12 * 256) // 12 cells; 256 leptons are one cell
    .of_type(building)
    .seen_by(me())
    .where_prop(Prop::Placeable, Op::Eq, 1);
```

翻页找出格子，挑一个，下 `Order::place_ready_building(building, cell)`。指令执行时放置仍可能被拒绝，比如有单位走到了那个格子上。用 `OrderRefused` 触发器听到这件事，下次放得更远一些：

```rust
const ON_REFUSED: i32 = 1;

// in start():
let _ = Trigger::on(Event::ORDER_REFUSED).enqueue(ON_REFUSED).done();

fn on_refused(r: &EventRecord) {
    if r.house == ME.load(Relaxed)
        && r.value == Command::PlaceReadyBuilding as i64
        && r.value2 == 7 // RefuseReason: cannot place
    {
        PLACE_FAILS.store(PLACE_FAILS.load(Relaxed) + 1, Relaxed);
    }
}

vera20k_sdk::on_events!(ON_REFUSED => on_refused);
```

机器人的触发器只能把记录投递给机器人自己（`enqueue`，也就是 `Module` 动作）；带其他动作或做决策的触发器会被拒绝。

## 7. 训练和进攻

单位工厂也一样：`Factory.Infantry.Queued` 和 `.Ready`，`Factory.Vehicle.Queued` 和 `.Ready`。用 `Order::queue_production` 排单位，用 `Order::take_product(kind)` 把造好的单位放出工厂（2 是步兵，3 是车辆）：

```rust
if get(house, Prop::Factory_Infantry_Ready).unwrap_or(0) != 0 {
    let _ = house.order(&Order::take_product(2));
}
if get(house, Prop::Factory_Infantry_Queued).unwrap_or(0) < 2 {
    let _ = house.order(&Order::queue_production(ty(INFANTRY)));
}
```

用分页的 `find` 把部队收进一个最多 `ORDER_UNITS`（64）个单位的数组，再命令它们攻击移动到一个格子：

```rust
let mut army = [Techno(NO_HANDLE); vera20k_sdk::ORDER_UNITS];
let len = collect(ty(INFANTRY), &mut army, 0);
let len = collect(ty(VEHICLE), &mut army, len);
if len >= ATTACK_SIZE {
    let _ = me().order(&Order::attack_move(&army[..len], target));
}
```

`target` 选哪里？接下来两节讲怎样公平地选。其他阵营指令有 `move_to`、`stop`、`attack`、`guard`、`set_rally`、`sell` 和 `launch_super_weapon`（[Rust SDK](rust-sdk.md#任务与所属方指令)）。一个模块每帧最多发 256 条指令、4,096 个单位条目。

## 8. 领域：游戏 AI 还管什么

阵营的 `ControlDomains` 表示模块从游戏 AI 手里拿走了哪些决策，每个领域一位：

| 位 | 领域 | 游戏 AI 不再做的事 |
| --- | --- | --- |
| 1 | `Production` | 选择建什么、放置建筑、展开基地车 |
| 2 | `Forces` | AI 触发器、小队、进攻和防守 |
| 4 | `Abilities` | 部署、进驻建筑、工程师、间谍、C4 |
| 8 | `SuperWeapons` | 选择和发射超级武器 |

机器人的阵营开局时四位全有（15），都归机器人。单位仍会自己反应：按规则选目标、还击、采矿和部署。

要把一个领域交还，就写入你保留的位。只能写自己的阵营：

```rust
const SUPER_WEAPONS: i64 = 1 << 3;
// The game's own AI chooses and fires the superweapons from now on.
let _ = set(me(), Prop::ControlDomains, 15 & !SUPER_WEAPONS);
```

再写 15 就能拿回来。其他模块不能认领你阵营的领域，你也不能认领别的阵营的。

命令工程师占领或命令 C4 单位安放炸药时，要保留 `Forces`。没有它，游戏的 AI 会在单位出发前把它派去 Hunt。

命令单位攻击自己或盟友的对象时，也要保留 `Forces`。有它，单位会像玩家强制攻击一样保留这个目标并开火；没有它，游戏的 AI 会让单位在下一次轮到它时放掉这个目标。

## 9. 不超出预算

每个机器人的预算都一样：每帧 500,000 次运算，32 MiB 内存。搜索和读取都要花运算；一次调用用完预算或者陷入陷阱的机器人会被停止（第 12 节）。

- **少跑几次。** `on_frame!(every = 15, tick)` 在正常速度下每秒调用一次 `tick`，对战略来说足够了。
- **每次只做一件事。** 把工作分到不同的帧里，而不是一次全做完：

  ```rust
  fn tick() {
      let visit = VISITS.load(Relaxed);
      VISITS.store(visit + 1, Relaxed);
      match visit % 3 {
          0 => build(yard_cell),
          1 => train(),
          _ => attack(yard_cell),
      }
  }
  ```

- **搜索要窄。** 在 `.where_prop` 之前先加 `.owned_by`、`.of_type` 和 `.near`，分页读取，够了就停。名字只查一次，保存 ID。
- **内存。** static 里的定长数组就够用；没有分配器的 `no_std` 机器人不会意外耗尽内存。

## 10. 公平：`Visible` 和 `Revealed`

机器人能读取整个游戏：引擎不会隐藏它的阵营看不到的东西。公平的机器人只用它的玩家能看到的信息。引擎为每个机器人的阵营维护一张视野图，和玩家一样，所以两个视角属性会如实回答：

- `Visible`（对象）：机器人的阵营现在看得见这个对象，算上迷雾、隐形和伪装。
- `Revealed`（格子）：机器人的阵营已经揭开了这个格子。

用 `.seen_by(me())` 加一个条件来问：

```rust
let seen = Find::objects()
    .owned_by(enemy)
    .seen_by(me())
    .where_prop(Prop::Visible, Op::Eq, 1)
    .where_prop(Prop::Category, Op::Eq, Category::Building as i64)
    .first();
```

看不到敌人时，教程里的机器人改去侦察地图的起点。每名玩家都知道起点在哪里，路径点 0 到 7 就是起点：

```rust
let start = get(Waypoint::number(n), Prop::Cell).map(Cell);
```

侦察时要盯住同一个起点，直到部队真正走到那里。如果每隔几秒发一次进攻命令、每次都换下一个起点，部队还没走到就被派往别处；在大地图上，它会在几个起点之间来回奔波，始终看不到敌人。完整代码里的机器人会一直保留当前的侦察目标，直到部队里有单位走到离它几格以内（`ARRIVED`），或者对到不了的起点等满 `SCOUT_TIMEOUT` 帧，才换下一个起点。看得见的敌方建筑仍然优先。

对局前和其他机器人的作者约定好公平规则；引擎不会强制执行。

## 11. 确定性

联机对局里，每台机器都同步运行机器人，所以机器人必须在每台机器上从同样的局面得出同样的决定：

- 模块里没有时钟，也没有外部随机数。用 `frame()` 计时，用 `random(lo, hi)` 取随机数。每个机器人有自己的随机数流，它抽的数不会影响游戏或其他机器人的随机数。
- 状态放在模块内存里（static）。它随对局存档、读档时恢复，并计入联机同步检查的哈希。
- 浮点数可以用，而且在每台机器上结果一致，但游戏数值用整数更简单。
- 不要依赖游戏之外的任何东西：在不同机器上表现不同的机器人会让对局不同步。

## 12. 日志

`log(text)` 把一行写进游戏的日志文件（VERA20K 文件夹里的 `logs/ra2.log`），并显示在聊天栏里。机器人显示的每一行都会标明它是谁，例如 `first-bot.wasm (seat 2): frame 1785: attack with 6 at 40,80`，所以没有机器人能冒充游戏或其他机器人说话。游戏每帧最多显示 8 行模块输出，所有模块共用；日志文件全部保留，格式是 `Bot(1): ...`（座位所在行从 0 开始编号）。

`core::fmt` 会引入引擎不加载的代码，所以完整代码用一个小的 `Line` 辅助类型拼接日志行，而不用 `format!`。

机器人陷入陷阱或用完预算时，会在所有机器上的同一帧停止。所有人都会看到是哪个机器人、在哪个座位、因为什么停止。之后游戏 AI 接管它的阵营，接手它留下的基地、单位和资金，一直打到对局结束，所以机器人之间的对局总能打完。机器人排在队列里的生产会被取消并退款。这个阵营仍是机器人的座位，其他模块不能认领它。要把停止算作输的比赛，可以看这条停止提示。

## 13. 测试：无界面运行和 `spawn.ini`

**无界面运行。** `vera20k-play` 可以不开窗口玩一局遭遇战（[它的说明](../../../src/play_cli/README.md)）。从 VERA20K 源码编译它，把两个机器人放在同一个文件夹里，让对手 1 和 2 由机器人操控，你来观看：

```sh
vera20k-play --map Dustbowl.mmx --opponents 2 --spectate \
  --bot 1=bots/first-bot.wasm --bot 2=bots/rival.wasm --max-ticks 40000
```

在标准输入里发送 `{"cmd":"tick","ticks":4096}` 行；只剩一个机器人时，最后的回答是带 `match_ended` 的 `finished`。用同样的种子跑两次，`state_hash` 一样。如果不一样，说明机器人不具备确定性。

**批量对局和报告。** `sim-bench` 不开窗口、不用输入就能打完一整局遭遇战，速度只受机器限制，适合评估和回归测试。它的 `--bot N=FILE` 让机器人操控第 N 个电脑阵营（从 1 开始），可以重复以安排多个座位；和 `vera20k-play` 一样，所有机器人文件必须在同一个文件夹里。在 VERA20K 源码里编译优化版本；它从 `--ra2-dir` 或 `RA2_DIR` 读取游戏文件：

```sh
python3 -m tools.cargo_run -- build --profile fast -p vera20k-core --bin sim-bench
sim_bench="$(python3 -m tools.cargo_run --resolve sim-bench --profile fast)"
"$sim_bench" --map amazon.mmx --scenario skirmish --computers 2 \
  --bot 1=bots/first-bot.wasm --seed 1 --ticks 3000
```

这里电脑 2 由游戏 AI 操控；加上 `--bot 2=bots/rival.wasm` 就是机器人对机器人。要打完整局，加上 `--watchers 1`（对局分出胜负时结束运行）和更大的 `--ticks`，例如 40000。座位的 `--difficulty` 决定机器人停止后由哪种 AI 接管。每条日志在它所在的帧之后输出为 `module_log tick=N ...`，除非一帧里超过 256 行，否则不会丢失；每个机器人座位在运行结束时输出两行：

```text
bot seat=1 house=Computer1 launch_seat=2 file=first-bot.wasm sha256=<64 位十六进制> stopped=no stop_tick=- frames=3000 ops_p50=67 ops_p99=1550 ops_max=15786 domains=0xf domains_seen=0xf reason=-
bot_audit seat=1 add_money=0 add_money_credits=0 ignore_prerequisites=0 instant_production=0 ignore_prerequisites_end=0 instant_production_end=0x0
```

- `bot`：文件和它的 SHA-256；机器人是否停止、停在哪一帧、原因（JSON 字符串；还在运行时为 `-`）；它运行了多少帧；它的 `on_frame` 用掉的操作数（中位数、99 百分位和最大值，每帧上限 500,000）；它的阵营在结束时和整局中出现过的 `ControlDomains`。`launch_seat` 是游戏提示和日志里使用的座位号。
- `bot_audit`：机器人给自己阵营加钱（`AddMoney` 的次数和请求的总金额）以及打开 `IgnorePrerequisites`、`InstantProduction` 的次数，和这两项在结束时的值。争夺成绩的机器人这里都应该是零，或者事先约定同样的帮助。

最后的 `final_hash` 是对局的状态哈希：同样的种子和机器人跑两次，输出相同。

**用 `spawn.ini`。** 启动器用 `[HouseBots]` 安排机器人，并在 `[HouseBotDigests]` 里写每个文件的 SHA-256（[外部启动](../spawn.md#bot-seats)）。文件放在玩家的 Bots 文件夹里：

```ini
[HouseBots]
Multi2=first-bot.wasm
Multi3=rival.wasm
[HouseBotDigests]
Multi2=<64 hex digits>
Multi3=<64 hex digits>
```

计算摘要：

| 系统 | 命令 |
| --- | --- |
| macOS | `shasum -a 256 first-bot.wasm` |
| Linux | `sha256sum first-bot.wasm` |
| Windows（PowerShell） | `Get-FileHash -Algorithm SHA256 first-bot.wasm` |

十六进制字母大写小写都可以。`vera20k --probe` 也会列出 Bots 文件夹和每个文件的摘要（`bots`）。

## 14. 机器人不能做的事

下面这些对机器人返回 `Refused`：

| 调用 | 被拒绝的情况 |
| --- | --- |
| `order` | 自己以外的任何阵营 |
| `set` | 除自己阵营的 `ControlDomains`、`IgnorePrerequisites` 和 `InstantProduction`，自己单位的 `Mission`，自己触发器的 `Enabled` 以外的所有属性 |
| `action` | 除对自己阵营的 `AddMoney` 以外的所有动作 |
| `modify`、`unmodify`、`var_set`、`rules_set`、`send_notify` | 总是 |
| `trigger_create` | 带 `Module` 以外的动作，或带决策的触发器 |
| `trigger_remove`、`trigger_bind`、`trigger_unbind` | 其他模块的触发器 |
| `ini_register` | 总是 |

导出 `on_rules` 或声明了变量（`vera.vars`）的机器人不会被安排上座位，对局不会开始。所有读取都允许。完整的表见 [Rust SDK 参考](rust-sdk.md#机器人)。

机器人可以像开发者训练器帮玩家那样，帮自己的阵营做玩家做不到的事：`Action::add_money(me, amount)` 给自己钱（负数是扣钱，余额可能变成负数）；`set(me, Prop::InstantProduction, kinds)` 让自己这些工厂种类的生产立即完成（每一步照常付钱；位 0 `Building` … 位 5 `Aircraft`）；`set(me, Prop::IgnorePrerequisites, 1)` 让自己能造科技还不允许的东西。游戏不会提示这些调用，所以要和第 10 节的公平规则一样，在对局前约定好。这些调用是机器人仅有的加成：不论什么难度，它的阵营都按玩家的经济规则玩，没有电脑的开局资金、虚拟精炼器和全额出售退款。

## 15. 完整代码

整个机器人不到 500 行。按第 3 节的方法编译；它会展开基地车，建电厂、兵营、矿厂和战车工厂，训练步兵和坦克，进攻看得见的目标，看不到时就侦察起点。把 `GIVE_BACK_SUPER_WEAPONS` 改成 `true` 可以试第 8 节。

```rust
//! The bot tutorial's bot (docs/en/wasm-modules/bot-tutorial.md): it plays
//! the one computer seat the game gives it (RFC 0001 section 6j). It deploys
//! its MCV, builds a power plant, a barracks, a refinery and a war factory,
//! trains infantry and tanks, and attacks what its house can see, scouting
//! the start positions when it sees nothing.
#![no_std]

use core::sync::atomic::{AtomicI64, Ordering::Relaxed};

use vera20k_sdk::prelude::*;
use vera20k_sdk::{Global, NO_HANDLE, get, set};

// ------------------------------------------------------------ Constants

/// `Domain` bits of `ControlDomains` (appendix 8.3, enum 25).
const PRODUCTION: i64 = 1 << 0;
const FORCES: i64 = 1 << 1;
const ABILITIES: i64 = 1 << 2;
const SUPER_WEAPONS: i64 = 1 << 3;
const ALL_DOMAINS: i64 = PRODUCTION | FORCES | ABILITIES | SUPER_WEAPONS;

/// Set to `true` to let the game's own AI run the superweapons.
const GIVE_BACK_SUPER_WEAPONS: bool = false;

/// Units an attack waits for, and frames between attack orders.
const ATTACK_SIZE: usize = 6;
const ATTACK_EVERY: i64 = 450;
/// A scouted start counts as reached once a unit of the army is this many
/// cells from it; the army tries the next start only then, or after
/// `SCOUT_TIMEOUT` frames (a start it cannot reach).
const ARRIVED: i64 = 6;
const SCOUT_TIMEOUT: i64 = 3000;
/// `RefuseReason` "cannot place" (appendix 8.3, enum 26).
const REASON_CANNOT_PLACE: i64 = 7;
/// `Factory.<Kind>` indices `TakeProduct` takes.
const KIND_INFANTRY: i64 = 2;
const KIND_VEHICLE: i64 = 3;
/// The dispatch key of the bot's one trigger.
const ON_REFUSED: i32 = 1;

// --------------------------------------------------------------- Memory
// Module memory is saved with the match and hashed, so plain statics are
// safe state.

fn ld(a: &AtomicI64) -> i64 {
    a.load(Relaxed)
}

fn st(a: &AtomicI64, value: i64) {
    a.store(value, Relaxed)
}

/// The house the bot plays (`SeatHouse`), 0 until it is known.
static ME: AtomicI64 = AtomicI64::new(0);
/// The side's row in `SIDES`, -1 until the bot sees its MCV or yard.
static SIDE: AtomicI64 = AtomicI64::new(-1);
/// `OnMap`'s property ID, looked up by name.
static ON_MAP: AtomicI64 = AtomicI64::new(-1);
/// Visits so far: which job this visit does.
static VISITS: AtomicI64 = AtomicI64::new(0);
static DEPLOY_FRAME: AtomicI64 = AtomicI64::new(0);
static PLACE_FAILS: AtomicI64 = AtomicI64::new(0);
static ATTACK_FRAME: AtomicI64 = AtomicI64::new(0);
/// The start position the army scouts next.
static SCOUT: AtomicI64 = AtomicI64::new(0);
/// The start the army is scouting now (a `Cell`, 0 for none), and the frame
/// it was chosen.
static SCOUT_TARGET: AtomicI64 = AtomicI64::new(0);
static SCOUT_SINCE: AtomicI64 = AtomicI64::new(0);

fn me() -> House {
    House(ld(&ME))
}

fn on_map() -> Prop {
    Prop(ld(&ON_MAP) as i32)
}

// ---------------------------------------------------------------- Sides

struct Side {
    mcv: &'static str,
    yard: &'static str,
    /// Power plant, barracks, refinery, war factory.
    build: [&'static str; 4],
    infantry: &'static str,
    vehicle: &'static str,
}

const SIDES: [Side; 2] = [
    Side {
        mcv: "SMCV",
        yard: "NACNST",
        build: ["NAPOWR", "NAHAND", "NAREFN", "NAWEAP"],
        infantry: "E2",
        vehicle: "HTNK",
    },
    Side {
        mcv: "AMCV",
        yard: "GACNST",
        build: ["GAPOWR", "GAPILE", "GAREFN", "GAWEAP"],
        infantry: "E1",
        vehicle: "MTNK",
    },
];

const MCV: usize = 0;
const YARD: usize = 1;
const BUILD: usize = 2;
const BARRACKS: usize = BUILD + 1;
const WAR_FACTORY: usize = BUILD + 3;
const INFANTRY: usize = BUILD + 4;
const VEHICLE: usize = INFANTRY + 1;
const SLOTS: usize = VEHICLE + 1;

/// Type references by side and slot, looked up once.
static TYPES: [[AtomicI64; SLOTS]; 2] = [const { [const { AtomicI64::new(0) }; SLOTS] }; 2];

fn ty(slot: usize) -> TypeRef {
    let side = ld(&SIDE).max(0) as usize;
    TypeRef(ld(&TYPES[side][slot]))
}

// -------------------------------------------------------------- Searches

/// The first object of `ty` that `house` owns.
fn owned(house: House, ty: TypeRef) -> Techno {
    if ty.is_none() {
        return Techno(NO_HANDLE);
    }
    Techno(Find::objects().owned_by(house).of_type(ty).first())
}

/// The side whose MCV or yard `house` owns.
fn side_of(house: House) -> Option<usize> {
    (0..SIDES.len()).find(|&side| {
        let mcv = TypeRef(ld(&TYPES[side][MCV]));
        let yard = TypeRef(ld(&TYPES[side][YARD]));
        !owned(house, mcv).is_none() || !owned(house, yard).is_none()
    })
}

/// Whether a `building` of the bot's stands. `find` also lists the one the
/// building factory holds off the map, so only those on the map count.
fn standing(building: TypeRef) -> bool {
    !building.is_none()
        && Find::objects()
            .owned_by(me())
            .of_type(building)
            .where_prop(on_map(), Op::Eq, 1)
            .first()
            != NO_HANDLE
}

/// The bot's units of `ty` on the map, appended to `army` from `len`.
fn collect(ty: TypeRef, army: &mut [Techno], mut len: usize) -> usize {
    let mut find = Find::objects()
        .owned_by(me())
        .of_type(ty)
        .where_prop(on_map(), Op::Eq, 1);
    let mut page = [NO_HANDLE; 16];
    let mut after = 0;
    while len < army.len() {
        let Ok((count, next)) = find.page(&mut page, after) else {
            break;
        };
        for &unit in &page[..count] {
            if len < army.len() {
                army[len] = Techno(unit);
                len += 1;
            }
        }
        if next == 0 {
            break;
        }
        after = next;
    }
    len
}

fn distance2(a: Cell, b: Cell) -> i64 {
    let dx = i64::from(a.x()) - i64::from(b.x());
    let dy = i64::from(a.y()) - i64::from(b.y());
    dx * dx + dy * dy
}

// ----------------------------------------------------------------- Start

fn start() {
    for (side, names) in SIDES.iter().enumerate() {
        let mut all = [""; SLOTS];
        all[MCV] = names.mcv;
        all[YARD] = names.yard;
        all[BUILD..BUILD + 4].copy_from_slice(&names.build);
        all[INFANTRY] = names.infantry;
        all[VEHICLE] = names.vehicle;
        for (slot, name) in all.iter().enumerate() {
            if let Ok(found) = TypeRef::techno_type(name) {
                st(&TYPES[side][slot], found.0);
            }
        }
    }
    st(&ON_MAP, Prop::named("OnMap").map_or(-1, |p| i64::from(p.0)));
    // The house this bot plays.
    let seat = Prop::named("SeatHouse").and_then(|prop| get(Global, prop));
    let Ok(house) = seat.map(House) else {
        log("no seat: this module is not a bot here");
        return;
    };
    if house.is_none() {
        log("no seat: this module is not a bot here");
        return;
    }
    st(&ME, house.0);
    let domains = get(house, Prop::ControlDomains).unwrap_or(0);
    Line::new()
        .text("seated on house ")
        .num(get(house, Prop::Index).unwrap_or(-1))
        .text(", domains ")
        .num(domains)
        .log();
    if GIVE_BACK_SUPER_WEAPONS {
        // The game's own AI chooses and fires the superweapons from now on.
        let _ = set(house, Prop::ControlDomains, ALL_DOMAINS & !SUPER_WEAPONS);
    }
    let _ = Trigger::on(Event::ORDER_REFUSED).enqueue(ON_REFUSED).done();
}

fn on_refused(r: &EventRecord) {
    if r.house == ld(&ME)
        && r.value == Command::PlaceReadyBuilding as i64
        && r.value2 == REASON_CANNOT_PLACE
    {
        st(&PLACE_FAILS, ld(&PLACE_FAILS) + 1);
    }
}

// ---------------------------------------------------------------- Frames

/// Every 15 frames: one job a visit, so no visit does all the work.
fn tick() {
    let house = me();
    if house.is_none() || get(house, Prop::IsDefeated).unwrap_or(1) != 0 {
        return;
    }
    if ld(&SIDE) < 0 {
        match side_of(house) {
            Some(side) => st(&SIDE, side as i64),
            None => return,
        }
    }
    let yard = owned(house, ty(YARD));
    if yard.is_none() {
        deploy();
        return;
    }
    let Ok(yard_cell) = get(yard, Prop::Cell).map(Cell) else {
        return;
    };
    let visit = ld(&VISITS);
    st(&VISITS, visit + 1);
    match visit % 3 {
        0 => build(yard_cell),
        1 => train(),
        _ => attack(yard_cell),
    }
}

/// Deploys the MCV, once a second at most.
fn deploy() {
    let mcv = owned(me(), ty(MCV));
    let frame = i64::from(frame());
    if mcv.is_none() || frame - ld(&DEPLOY_FRAME) < 60 {
        return;
    }
    if me().order(&Order::deploy_mcv(&[mcv])).is_ok() {
        st(&DEPLOY_FRAME, frame);
    }
}

/// Places what the building factory finished, else queues the next missing
/// building of the build order.
fn build(yard_cell: Cell) {
    let house = me();
    if get(house, Prop::Factory_Building_Ready).unwrap_or(0) != 0 {
        let product = TypeRef(get(house, Prop::Factory_Building_Type).unwrap_or(0));
        place(product, yard_cell);
        return;
    }
    if get(house, Prop::Factory_Building_Queued).unwrap_or(0) != 0 {
        return;
    }
    if let Some(next) = (BUILD..BUILD + 4).map(ty).find(|&b| !b.is_none() && !standing(b)) {
        let _ = house.order(&Order::queue_production(next));
    }
}

/// Places `building` on a `Placeable` cell near the yard, further out after
/// each refused placement.
fn place(building: TypeRef, yard_cell: Cell) {
    let target = 20 + 12 * ld(&PLACE_FAILS).min(8);
    let mut find = Find::cells()
        .near(yard_cell, 12 * 256)
        .of_type(building)
        .seen_by(me())
        .where_prop(Prop::Placeable, Op::Eq, 1);
    let mut cells = [NO_HANDLE; 64];
    let mut best = NO_HANDLE;
    let mut best_score = i64::MAX;
    let mut after = 0;
    for _ in 0..8 {
        let Ok((count, next)) = find.page(&mut cells, after) else {
            break;
        };
        for &raw in &cells[..count] {
            let score = (distance2(Cell(raw), yard_cell) - target).abs();
            if score < best_score {
                best = raw;
                best_score = score;
            }
        }
        if next == 0 {
            break;
        }
        after = next;
    }
    if best != NO_HANDLE {
        let _ = me().order(&Order::place_ready_building(building, Cell(best)));
    }
}

/// Keeps a barracks and a war factory busy, and lets finished units out.
fn train() {
    let house = me();
    let lines = [
        (BARRACKS, INFANTRY, KIND_INFANTRY, Prop::Factory_Infantry_Queued, Prop::Factory_Infantry_Ready),
        (WAR_FACTORY, VEHICLE, KIND_VEHICLE, Prop::Factory_Vehicle_Queued, Prop::Factory_Vehicle_Ready),
    ];
    for (factory, unit, kind, queued, ready) in lines {
        if !standing(ty(factory)) {
            continue;
        }
        if get(house, ready).unwrap_or(0) != 0 {
            let _ = house.order(&Order::take_product(kind));
        }
        if get(house, queued).unwrap_or(0) < 2 {
            let _ = house.order(&Order::queue_production(ty(unit)));
        }
    }
}

/// Sends the army at the nearest enemy building the bot's house can see,
/// else at a start position to scout, once it is big enough.
fn attack(yard_cell: Cell) {
    let frame = i64::from(frame());
    let last = ld(&ATTACK_FRAME);
    if last != 0 && frame - last < ATTACK_EVERY {
        return;
    }
    let mut army = [Techno(NO_HANDLE); vera20k_sdk::ORDER_UNITS];
    let len = collect(ty(INFANTRY), &mut army, 0);
    let len = collect(ty(VEHICLE), &mut army, len);
    if len < ATTACK_SIZE {
        return;
    }
    let target = match visible_enemy(yard_cell) {
        Some(cell) => {
            // A building in sight comes first; scouting starts afresh once
            // no enemy building is in sight.
            st(&SCOUT_TARGET, 0);
            cell
        }
        None => match scout_target(&army[..len], yard_cell, frame) {
            Some(cell) => cell,
            None => return,
        },
    };
    if me().order(&Order::attack_move(&army[..len], target)).is_ok() {
        st(&ATTACK_FRAME, frame.max(1));
        Line::new()
            .text("frame ")
            .num(frame)
            .text(": attack with ")
            .num(len as i64)
            .text(" at ")
            .num(i64::from(target.x()))
            .text(",")
            .num(i64::from(target.y()))
            .log();
    }
}

/// The nearest building of another playing house that the bot's house sees
/// now (fair play: `Visible` for its own viewpoint).
fn visible_enemy(from: Cell) -> Option<Cell> {
    let mut houses = [NO_HANDLE; 32];
    let (count, _) = Find::houses().page(&mut houses, 0).ok()?;
    let mut best: Option<Cell> = None;
    for &raw in &houses[..count] {
        let other = House(raw);
        if raw == ld(&ME) || side_of(other).is_none() {
            continue;
        }
        let seen = Find::objects()
            .owned_by(other)
            .seen_by(me())
            .where_prop(Prop::Visible, Op::Eq, 1)
            .where_prop(Prop::Category, Op::Eq, Category::Building as i64)
            .first();
        if seen == NO_HANDLE {
            continue;
        }
        let Ok(cell) = get(Techno(seen), Prop::Cell).map(Cell) else {
            continue;
        };
        if best.is_none_or(|b| distance2(cell, from) < distance2(b, from)) {
            best = Some(cell);
        }
    }
    best
}

/// The start the army scouts: the same one until a unit of the army is
/// within `ARRIVED` cells of it, or `SCOUT_TIMEOUT` frames have passed, so
/// the army is not sent on before it gets there; then the next one.
fn scout_target(army: &[Techno], own: Cell, frame: i64) -> Option<Cell> {
    let current = ld(&SCOUT_TARGET);
    if current != 0 {
        let cell = Cell(current);
        let reached = army.iter().any(|&unit| {
            get(unit, Prop::Cell)
                .map(Cell)
                .is_ok_and(|at| distance2(at, cell) <= ARRIVED * ARRIVED)
        });
        if !reached && frame - ld(&SCOUT_SINCE) < SCOUT_TIMEOUT {
            return Some(cell);
        }
    }
    let next = next_start(own)?;
    st(&SCOUT_TARGET, next.0);
    st(&SCOUT_SINCE, frame);
    Some(next)
}

/// The next of the map's start positions (waypoints 0 to 7) away from the
/// bot's own yard: every player knows where the starts are.
fn next_start(own: Cell) -> Option<Cell> {
    for _ in 0..8 {
        let n = ld(&SCOUT) % 8;
        st(&SCOUT, n + 1);
        let Ok(cell) = get(Waypoint::number(n as u32), Prop::Cell).map(Cell) else {
            continue;
        };
        if distance2(cell, own) > 20 * 20 {
            return Some(cell);
        }
    }
    None
}

// ------------------------------------------------------------------ Text

/// A log line without an allocator (`core::fmt` pulls in code the engine
/// does not load).
struct Line {
    buf: [u8; 160],
    len: usize,
}

impl Line {
    fn new() -> Self {
        Self {
            buf: [0; 160],
            len: 0,
        }
    }

    fn text(mut self, text: &str) -> Self {
        let mut end = text.len().min(self.buf.len() - self.len);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        self.buf[self.len..self.len + end].copy_from_slice(&text.as_bytes()[..end]);
        self.len += end;
        self
    }

    fn num(self, value: i64) -> Self {
        let mut digits = [0u8; 20];
        let mut at = digits.len();
        let mut rest = value.unsigned_abs();
        loop {
            at -= 1;
            digits[at] = b'0' + (rest % 10) as u8;
            rest /= 10;
            if rest == 0 {
                break;
            }
        }
        let line = if value < 0 { self.text("-") } else { self };
        line.text(core::str::from_utf8(&digits[at..]).unwrap_or("?"))
    }

    fn log(&self) {
        if let Ok(text) = core::str::from_utf8(&self.buf[..self.len]) {
            log(text);
        }
    }
}

vera20k_sdk::on_scenario_start!(start);
vera20k_sdk::on_frame!(every = 15, tick);
vera20k_sdk::on_events!(ON_REFUSED => on_refused);
```

### 改进机器人的思路

- 扩张：第二个矿厂、更多矿车、基地防御。
- 让部队成组行动，把受损单位撤回（`HealthPercent`）。
- 进攻前用 `Engage` 检查部队打不打得到目标。
- 用 `Visible` 看清敌人的部队，造克制它的单位。
