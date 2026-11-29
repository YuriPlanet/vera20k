---
layout: default
title: "可选的 Ares Prism 转发"
lang: zh-CN
---

# 可选的 Ares Prism 转发 <a id="optional-ares-prism-forwarding"></a>

[English](../ares-prism-forwarding.md) · **简体中文** · [Deutsch](../de/ares-prism-forwarding.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


当游戏玩 Ares ([Ares](ares.md)) 时，每个版本都会按下下面的键。其他游戏会忽略它们并保留库存的 Prism 支持：每次 Mission_Attack 访问都会招募一名支持者，奖金计入`+0x664`。

```ini
[ATESLA]                                ; BuildingType
PrismForwarding=yes                     ; yes, no, forward (support only), attack (fire only);
                                        ; [General]PrismType starts at yes
PrismForwarding.Targets=ATESLA          ; types it may support; default its own type
PrismForwarding.MaxFeeds=8              ; towers that may feed it; else PrismSupportMax; <0 none
PrismForwarding.MaxChainLength=1        ; links behind a firing tower of this type; <0 none
PrismForwarding.MaxNetworkSize=8        ; towers one shot recruits; else PrismSupportMax; <0 none
PrismForwarding.SupportModifier=150     ; percent its support adds; else PrismSupportModifier
PrismForwarding.DamageAdd=0             ; flat damage its support (or shot) adds
PrismForwarding.Intensity=-2            ; supported beam thickness: <0 absolute, >0 per link
PrismForwarding.ChargeDelay=1           ; frames per link behind it before charging (at least 1)
PrismForwarding.ToAllies=no             ; may support allied towers
PrismForwarding.BreakSupport=no         ; a charging supporter may still fire itself
PrismForwarding.SupportWeapon=SupBeam   ; written to the first free slot of 2..17
PrismForwarding.EliteSupportWeapon=     ; same, elite array
```

## Ares游戏中的行为 <a id="behaviour-in-ares-games"></a>

- 发射塔在一次Mission_Attack访问中招募其整个网络，逐步进行，从最近的开始：射程内的每个塔（支持武器的`Range`/`MinimumRange`，其他主武器的`Range`加一个单元），在其ReloadTimer上重新武装，不攻击，建造，出售，排干，扭曲，未通电或未操作，属于所列类型和同一家族（或与`ToAllies`结盟）。
- 链下游的塔首先开始充电，因此每束光束都在射击之前到达。每个光束将其修改器和`DamageAdd`添加到它所馈送的塔上，塔将总和传递下去；发射塔的子弹受到`((sum + 100) * 256) / 100` 和平坦伤害。
- 支援光束通过支援武器的`ROF=`或`PrismSupportDelay=`重新启动支援者的ReloadTimer（Techno+1FC，弹药重装时钟）；它的武器重新武装计时器未受影响。
- 被摧毁、出售、分离、断电、耗尽或扭曲的塔会立即离开其网络；被捕获的人会离开它，除非它是 `ToAllies` 支持者，其新所有者与该链保持结盟。
- 每个`IsAnimDelayedFire=`建筑物的延迟镜头都会经过相同的Update_Prism，上面的清理事件会取消它。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/ares_prism_forwarding.rs`：键（Initialize `100105A0`、LoadFromINIFile `10010680`），保留在`BuildingTypeExtRules`中；支持武器的插槽，NeverUse 和 C4Warhead 在 `rules/native_processing.rs` 中写入 (`100103F0`)。
- `sim/world/techno_ai/ares_prism_forwarding.rs`：网络状态（BuildingExt `+0x10`，已保存并散列）、Mi_Attack_IsPrism `100167E0`（挂钩`0x44B2FE`）、AcquireSlaves `100185B0`/`10018630`、ValidateSupportTower `10018F10`、SetChargeDelay `10018CD0`、Update_Prism `100169A0` (`0x4503F0`)、FireLaser `10016490` (`0x44ABD0`) 和RemoveFromNetwork `10018BB0`。
- 钩住它们的主人：GetFireError `10016360` (`0x447FAE`, `combat/fire_error.rs`), 子弹奖励 (`combat/world_fire.rs`), 主光束的 Fire_IsLaser Intensity of Fire_IsLaser `100563D0` (`0x6FF4DE`, `combat/laser.rs`), ReceiveDamage `0x4424EF`, Sell `0x447113`, ChangeOwner `100163B0` (`0x448277`, 带雷达干扰器清除）、Detach_All `0x44EBF0`、UpdatePowered `0x454B3D`、Install_Drain_Link `0x70FD9A` 和 TemporalClass::InitiateWarp `0x71AF76` 与 UnwarpableA `0x71AF2B`。 `[General]PrismSupportModifier` 在`rules/ruleset.rs` 中保留其Ares百分比修复（`1005D040`，钩`0x671152`）。

## 未涵盖 <a id="not-covered"></a>

- `IsRadBeam=` 和`IsElectricBolt=` 支持武器不绘制任何内容；他们的`Report=`和`ROF=`仍然适用。
- 医院/军械库驱逐 Sell 和 ChangeOwner 挂钩。
- BuildingExt 析构函数对未使用 Detach_All 删除的建筑物进行清理；网络行走会跳过此类 ID。
