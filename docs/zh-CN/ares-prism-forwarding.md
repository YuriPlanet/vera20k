---
layout: default
title: "可选的 Ares 光棱转发"
lang: zh-CN
---

# 可选的 Ares 光棱转发

当对局按 Ares 运行（[Ares](ares.md)）时，每个构建都会启用下列键；其他对局忽略它们，保留原版的光棱支援：每次 Mission_Attack 访问只招募一个支援者，加成记在 `+0x664`。

```ini
[ATESLA]                                ; BuildingType
PrismForwarding=yes                     ; yes、no、forward（仅支援）、attack（仅开火）；
                                        ; [General]PrismType 初值为 yes
PrismForwarding.Targets=ATESLA          ; 可支援的类型；默认取自身类型
PrismForwarding.MaxFeeds=8              ; 可向它供能的塔数；否则取 PrismSupportMax；<0 表示不限
PrismForwarding.MaxChainLength=1        ; 该类型开火塔身后的链接数；<0 表示不限
PrismForwarding.MaxNetworkSize=8        ; 一次射击招募的塔数；否则取 PrismSupportMax；<0 表示不限
PrismForwarding.SupportModifier=150     ; 其支援增加的百分比；否则取 PrismSupportModifier
PrismForwarding.DamageAdd=0             ; 其支援（或射击）增加的固定伤害
PrismForwarding.Intensity=-2            ; 被支援光束的粗细：<0 为绝对值，>0 为每条链接
PrismForwarding.ChargeDelay=1           ; 身后每条链接在充能前的帧数（至少 1）
PrismForwarding.ToAllies=no             ; 可支援盟友的塔
PrismForwarding.BreakSupport=no         ; 充能中的支援者仍可自行开火
PrismForwarding.SupportWeapon=SupBeam   ; 写入 2..17 的第一个空槽
PrismForwarding.EliteSupportWeapon=     ; 同上，精英数组
```

## Ares 对局中的行为

- 开火的塔在一次 Mission_Attack 访问中逐级招募整个网络，由近及远：射程内的每座塔（用支援武器的 `Range`/`MinimumRange`，没有则用主武器的 `Range` 加一格）、`ReloadTimer` 已就绪、没有在攻击/建造/出售、未被抽电、未在超时空传送、有电力且有操作员、类型在列表内且同属一个阵营（或带 `ToAllies` 时与之结盟）。
- 链上更远的塔先开始充能，因此每束光都会在射击前恰好抵达。每束光把自己的倍率与 `DamageAdd` 加给它所供能的塔，该塔再把总和传下去；开火塔的弹丸取 `((sum + 100) * 256) / 100`，再加上那笔固定伤害。
- 支援光束会用支援武器的 `ROF=` 或 `PrismSupportDelay=` 重启支援者的 `ReloadTimer`（Techno+1FC，弹药装填时钟）；其武器就绪计时不受影响。
- 支援武器按 `IsLaser=`、`IsRadBeam=`、`IsElectricBolt=` 分别绘制（同时设置多个时会依次画出）。`IsRadBeam=` 使用 `GetBeamColor`（`Beam.Color=`，未设置时有 `Temporal` 弹头取 `ChronoBeamColor`、否则取 `RadColor`），`Beam.IsHouseColor=yes` 时改用所属方的激光色，并采用 `Beam.Duration=` 与 `Beam.Amplitude=`；`IsElectricBolt=` 采用 `Bolt.Color1..3=`、`IsAlternateColor=` 与 Ares 武器扩展，电弧相位取一次 Main 随机数，不绑定发射塔。
- 塔被摧毁、出售、脱离、断电、抽干电力或超时空传送时，会立刻退出网络；被占领的塔也会退出，除非它是带 `ToAllies` 的支援者，且新主人仍与链上各方结盟。
- 每个 `IsAnimDelayedFire=` 建筑的延迟射击都走同一个 `Update_Prism`，上述清理事件会取消它。

## VERA20K 的归属

- `rules/ares_prism_forwarding.rs`：这些键（`Initialize` `100105A0`、`LoadFromINIFile` `10010680`），保留在 `BuildingTypeExtRules` 中；支援武器的槽位、NeverUse 与 C4Warhead 的写入（`100103F0`）在 `rules/native_processing.rs`。
- `sim/world/techno_ai/ares_prism_forwarding.rs`：网络状态（BuildingExt `+0x10`，参与存档与哈希），`Mi_Attack_IsPrism` `100167E0`（钩子 `0x44B2FE`）、`AcquireSlaves` `100185B0`/`10018630`、`ValidateSupportTower` `10018F10`、`SetChargeDelay` `10018CD0`、`Update_Prism` `100169A0`（`0x4503F0`）、`FireLaser` `10016490`（`0x44ABD0`；`IsLaser=`、`IsRadBeam=`、`IsElectricBolt=` 分别交给 `combat/laser.rs`、`combat/radiation_beam.rs`、`combat/electric_bolt.rs`）与 `RemoveFromNetwork` `10018BB0`。
- 钩子挂在各自的所有者里：`GetFireError` `10016360`（`0x447FAE`，`combat/fire_error.rs`）、弹丸加成（`combat/world_fire.rs`）、主光束 `Fire_IsLaser` 的 Intensity `100563D0`（`0x6FF4DE`，`combat/laser.rs`）、`ReceiveDamage` `0x4424EF`、`Sell` `0x447113`、`ChangeOwner` `100163B0`（`0x448277`，同时清除雷达干扰）、`Detach_All` `0x44EBF0`、`UpdatePowered` `0x454B3D`、`Install_Drain_Link` `0x70FD9A`，以及 `TemporalClass::InitiateWarp` `0x71AF76` 与 `UnwarpableA` `0x71AF2B`。`[General]PrismSupportModifier` 在 `rules/ruleset.rs` 中保留 Ares 的百分比修正（`1005D040`，钩子 `0x671152`）。

## 未涵盖

- 医院/军械库对 `Sell` 与 `ChangeOwner` 钩子的驱逐处理。
- 建筑未经 `Detach_All` 就被移除时，BuildingExt 析构函数的清理；网络遍历会跳过这类 id。
