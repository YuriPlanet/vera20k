---
layout: default
title: "信号弹放置选项"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 信号弹放置选项

所有构建都包含这两个 Phobos 功能，并通过 Phobos 开关启用。第一个让放置信号弹的热键在战役与遭遇战中也能用；第二个让名额已满时的再次放置改为替换最早的那一个，而不是直接失效。

```ini
[General]                             ; rulesmd.ini
AllowBeaconHotKeyInSinglePlayer=false  ; 布尔，默认否
AutoRemoveEarliestBeacon=no            ; 布尔，默认否
```

原版给热键 `BeaconPlacementCommandClass::Execute` 加了 `GameMode != 0 && GameMode != 5` 的判定，因此战役与遭遇战玩家只能用侧边栏的“信号弹”按钮进入放置模式。按钮本身没有这道门，但离线放置是无声的：`PlaceBeacon` 的呈现门在这两种模式下什么都不显示。

`AllowBeaconHotKeyInSinglePlayer=yes` 会跳过热键的 GameMode 判定，让热键在单人与遭遇战中像在联机里一样进入放置模式。

`AutoRemoveEarliestBeacon=yes` 在某个 House 的三个名额都已占用时生效：进入放置模式时先移除该 House 最早放置的那一个，为接下来的点击腾出位置。热键与侧边栏按钮共用这条规则，因为两者都经过 `SetPlaceBeaconMode`。移除走的是普通的 `DeleteBeacon`：清掉记录、重画雷达，联机时还会广播删除，其他玩家同时失去该信号弹。

“最早”由 Phobos 在槽位旁维护的放置顺序决定：新记录取当前最大值加一，删除后把比它大的顺序号依次减一。只有本地玩家自己的 House 会触发移除。

Phobos 生效时，`PlaceBeacon` 的呈现门也不再检查 GameMode，因此离线放置会像联机一样给出信号弹帮助文本、EVA 语音和音效。这一条不依赖上面两个键，而是跟随 Phobos 开关——Phobos 二进制是无条件打这个补丁的。

读取上述任一键都算 Phobos 输入，会为该局打开 Phobos。`[General] Phobos=no` 即使写了这些键也保持关闭，启动设置是更外层的答案。存档、回放和联机中的每位玩家都随规则携带同一份解析结果。

## 原版行为

Phobos 关闭，或 `AllowBeaconHotKeyInSinglePlayer=no` 时，热键在战役与遭遇战中不生效。侧边栏按钮仍能进入模式并放置信号弹，但全程无声：没有帮助文本、EVA 语音和音效。每个 House 仍以三个信号弹为上限，第四次点击直接失效，不会改动已有信号弹。

`AutoRemoveEarliestBeacon=no` 时移除逻辑从不运行，名额已满的 House 即使打开了另一个键也保持原版的拒绝行为。

## 原生位置

- 热键：`BeaconPlacementCommandClass::Execute 0x005370A0` 在前五个字节内判定 GameMode；Phobos `AllowBeaconHotKeyInSinglePlayer` 让它返回到 `0x005370AE`，跳过判定。热键随后进入 `Enter_Beacon_Placement_Mode 0x00731A30`。
- 模式：`DisplayClass::SetPlaceBeaconMode 0x004AC960` 在目标字节已经相同或有建筑放置待定时提前返回（`+0x11A8`），只有要打开模式时才在 `0x004AC9AD` 调用 `CanPlaceBeacon 0x00430F30`。
- 移除：Phobos `AutoRemoveEarliestBeacon` 挂在 `0x004AC9B2`（名字写作 `MouseClass_ToggleBeaconMode_AllUsed`，地址其实在 `SetPlaceBeaconMode` 内）。它先取消全选，再选中放置顺序为 1 的记录，然后调用 `DeleteBeacon(-1, -1)`；正是这次搜索（`0x004311EF..0x0043121F`）把删除广播出去。
- 顺序：`0x430C64`（己方 House）与 `0x430E5D`（接收到的记录）写入 `max + 1`，`0x43131B` 清掉被删记录的顺序号并把更大的顺序号减一。隐藏友军信号弹的分支在 `0x43131B` 之前返回，所以隐藏不会改动顺序。
- 呈现：`PlaceBeacon` 的门在 `0x00430CD4..0x00430CF3`；Phobos 用 `DEFINE_JUMP(LJMP, 0x430CD4, 0x430CEA)` 把 `0x430CD4` 直接跳到 `0x430CEA`。

来源：`src/Ext/Beacon/Hooks.cpp` 与 `src/Ext/House/Hooks.cpp`（作者 TaranDahl）。

## VERA20K 中的归属

- `rules/phobos_globals.rs`：两个 `[General]` 键，经由 `phobos_switch::phobos_read` 读取。
- `app/match_runtime/beacons.rs`：每个 House 槽位旁的放置顺序（`HouseBeacons::order`）、`earliest`，以及 `remove_earliest_beacon`；后者复用共享的 `delete_beacon`，使网络包与雷达重画和手动删除完全一致。`hotkey_allowed` 是热键 GameMode 判定叠加开关，`placement_feedback` 接收 Phobos 的门移除。
- `app/input/beacon.rs`：`execute_command` 读取热键键，`set_place_beacon_mode` 在提前返回与字节写入之间执行移除，`EarliestBeaconRemoval` 携带广播所需的 session。侧边栏按钮与热键都经过 `enter_placement_mode`。
- `rules/ruleset/config_hash.rs`：两个键属于 `PhobosGlobals`，其非默认值以 `phobos-globals-v3` 标签进入摘要，因此设置任一键的局会把它带进联机规则摘要。

## 与 Phobos 的差异

- 没有记录带顺序号 1 时，VERA 保持原版的拒绝，放置模式保持关闭；原生会
  把模式字节留在开状态，因此可能显示一个放不下任何信号弹的放置模式。
  进入模式时的 `Unselect_All` 也不会执行，已有选择会保留。
- VERA 只在顺序号为 1 的槽仍保有记录时才认定它是最早的；原生不检查该槽
  就直接选中，丢包造成槽为空时那里没有记录可删。

## 适用范围与实现

- 移除只作用于本地玩家的 House，与原版读取 `PlayerPtr` 的 House 一致。
  观战者或被击败的玩家没有移除。
- 呈现变化跟随 `rules.phobos()`，不跟随上面两个键，因为 Phobos 是无条件
  打补丁。只开了其他 Phobos 键的局，离线按钮放置同样会有呈现。
- 顺序是信号弹记录旁的客户端本地状态：不存档、不读档、不发送。对端只会
  收到一次普通的删除。
- 原生在选中最早记录之前会调用 `MapClass::UnselectAll`。VERA 只清信号弹
  的选中标志；正常进入模式时，随后的 `unselect_all` 会清空物体选择，
  玩家看到的结果相同。

## 兼容性

- 两个键都随 `PhobosGlobals` 进入规则摘要，其标签现为
  `phobos-globals-v3`。在此改动之前构建的版本，对任何设置了非默认
  `PhobosGlobals` 值的局都会算出不同的摘要，旧版本会以规则不一致拒绝该局。
