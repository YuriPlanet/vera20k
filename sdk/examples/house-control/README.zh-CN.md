# House Control（所属方生产控制）

演示 [RFC 0001](../../../docs/en/rfcs/0001-wasm-extension-modules.zh-CN.md) 0.3.0 新增的所属方生产控制，以及用客户端模块做一个小侧边栏。一个 mod 覆盖全部新接口：

| 面板按钮 | 消息 | 用到的接口 |
| --- | --- | --- |
| 瞬间建造 | 1 | 所属方属性 `InstantProduction`（全部工厂种类） |
| 科技全开 | 2 | 所属方属性 `IgnorePrerequisites` |
| 建造加速 x4 | 3 | 所属方修饰器 `BuildTimeMultiplier` ×0.25（组 7），关闭时 `RemoveModifiers` |
| 全局 BuildSpeed=0.05 | 4 | 对局中 `rules_set("General", "BuildSpeed", ...)`，对所有所属方生效 |
| 本方解锁基洛夫 | 5 | 绑定到 `ZEP` 的 `ProductionAllowed` 决定，回答 2 |

每个开关都在模拟模块里执行：界面只发一字节消息，经命令流到达 `on_message`，所以联机和回放结果一致，也可以随时关掉。开关状态存在所属方变量 `HouseControl.State`（各位）和全局变量 `HouseControl.FastWorld`，界面读取它们来显示“开/关”。

面板下面是一个小侧边栏：

- 列出本玩家能造的前 6 种类型（对类型 `find`，`Buildable=1`），每种显示排队数（`ProductionQueued`）。
- 点击一项就用 `Client::order(Order::queue_production(..))` 排入生产。点击是玩家本人的输入，不需要房间打开“允许自动操作”。
- 进度条和文字显示 `Factory.Building/Infantry/Vehicle.Progress`。
- “放置建筑”在建筑造好时可用，调用 `Local::begin_placement(..)` 进入游戏自己的放置模式；放下或取消后收到 `PlacementEnded`，显示一行提示。

## 构建与安装

```sh
cd sdk/examples/house-control
cargo build --release
```

把 `target/wasm32-unknown-unknown/release/house_control_rules.wasm` 改名为 `rules.wasm`，`house_control_ui.wasm` 改名为 `ui.wasm`，和本目录的 `mod.ini` 一起放进 `Mods/HouseControl/`，然后用 `vera20k --mod HouseControl` 或“选项 → Mods”启用。

## 测试

引擎测试 `sim::ext_modules::message_tests::house_control_demo_switches_its_controls` 加载构建好的两个模块，逐个发送面板消息并检查效果：

```sh
VERA20K_TEST_HOUSE_CONTROL="<rules.wasm 路径>|<ui.wasm 路径>" RA2_DIR=<原版目录> \
  python3 -m tools.cargo_run -- test -p vera20k-core --lib sim::ext_modules::message_tests::house_control
```

## 注意

- 这些开关会改变对局玩法。mod 进入联机房间时所有玩家都会加载它，房间按 mod 文件比对，所以大家用的是同一套规则。
- `BuildTimeMultiplier` 最快到每帧一步（一次生产 54 帧）；要瞬间完成用 `InstantProduction`。
- 全局 BuildSpeed 影响所有所属方，包括电脑。
