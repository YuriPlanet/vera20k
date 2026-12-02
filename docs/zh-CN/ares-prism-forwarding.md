---
layout: default
title: "可选的 Ares Prism 转发"
lang: zh-CN
---

# 可选的 Ares Prism 转发

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

当游戏玩 Ares ([Ares](ares.md)) 时，每个版本都会按下下面的键。其他游戏会忽略它们并保留原版的 Prism 支持：每次 Mission_Attack 访问都会招募一名支持者，奖金计入`+0x664`。

```ini
[ATESLA]                                ; BuildingType
PrismForwarding=yes                     ; yes、no、forward（仅支援）、attack（仅开火）；
                                        ; [General]PrismType 起始为 yes
PrismForwarding.Targets=ATESLA          ; 可支援的类型；默认自身类型
PrismForwarding.MaxFeeds=8              ; 可喂给它的塔；否则 PrismSupportMax；<0 无
PrismForwarding.MaxChainLength=1        ; 此类型开火塔身后的链接；<0 无
PrismForwarding.MaxNetworkSize=8        ; 一发招募的塔；否则 PrismSupportMax；<0 无
PrismForwarding.SupportModifier=150     ; 其支援增加的百分比；否则 PrismSupportModifier
PrismForwarding.DamageAdd=0             ; 其支援（或射击）增加的固定伤害
PrismForwarding.Intensity=-2            ; 被支援光束的粗细：<0 绝对值，>0 每条链接
PrismForwarding.ChargeDelay=1           ; 身后每条链接充能前的帧数（至少 1）
PrismForwarding.ToAllies=no             ; 可以支援盟友的塔
PrismForwarding.BreakSupport=no         ; 充能中的支援者仍可自己开火
PrismForwarding.SupportWeapon=SupBeam   ; 写入 2..17 的第一个空槽
PrismForwarding.EliteSupportWeapon=     ; same, elite array
```

## Ares游戏中的行为

- 发射塔在一次Mission_Attack访问中招募其整个网络，逐步进行，从最近的开始：射程内的每个塔（支持武器的`Range`/`MinimumRange`，其他主武器的`Range`加一个单位），在其ReloadTimer上重新武装，不攻击，建造，出售，耗尽，扭曲，未通电或未操作，属于所列类型和同一家族（或与`ToAllies`结盟）。
- 链下游的塔首先开始充电，因此每束光束都在射击之前到达。每个光束将其修改器和`DamageAdd`添加到它所馈送的塔中，塔将总和传递下去；发射塔的子弹受到`((sum + 100) * 256) / 100` 和平坦伤害。
- 支援光束通过支援武器的`ROF=`或`PrismSupportDelay=`重新启动支援者的ReloadTimer（Techno+1FC，弹药重装时钟）；它的武器重新武装计时器未受影响。
- 被摧毁、出售、分离、断电、耗尽或扭曲的塔会立即离开其网络；被捕获的人会离开它，除非它是 `ToAllies` 支持者，并且其新所有者与该链保持结盟。
- 每个`IsAnimDelayedFire=`建筑物的延迟射击都会经过相同的Update_Prism，并且上面的清理事件将其取消。

## VERA20K 拥有它的地方

- `rules/ares_prism_forwarding.rs`：键（Initialize `100105A0`、LoadFromINIFile `10010680`），保留在`BuildingTypeExtRules`中；支持武器的插槽，NeverUse和C4Warhead在`rules/native_processing.rs`中写入（`100103F0`）。
- `sim/world/techno_ai/ares_prism_forwarding.rs`：网络状态（BuildingExt `+0x10`，保存并散列）、Mi_Attack_IsPrism `100167E0`（钩子`0x44B2FE`）、AcquireSlaves `100185B0`/`10018630`、ValidateSupportTower `10018F10`、SetChargeDelay `10018CD0`、Update_Prism `100169A0` (`0x4503F0`)、FireLaser `10016490` (`0x44ABD0`) 和RemoveFromNetwork `10018BB0`。
- 挂接它们的所有者：GetFireError `10016360` (`0x447FAE`, `combat/fire_error.rs`), 子弹奖励 (`combat/world_fire.rs`), 主光束的强度火力_IsLaser `100563D0` (`0x6FF4DE`, `combat/laser.rs`), ReceiveDamage `0x4424EF`, Sell `0x447113`, ChangeOwner `100163B0`（`0x448277`，雷达干扰器清除）、Detach_All `0x44EBF0`、UpdatePowered `0x454B3D`、Install_Drain_Link `0x70FD9A` 和 TemporalClass::InitiateWarp `0x71AF76` 与 UnwarpableA `0x71AF2B`。 `[General]PrismSupportModifier` 在`rules/ruleset.rs` 中保留其Ares百分比修复（`1005D040`、钩`0x671152`）。

## 未涵盖

- `IsRadBeam=` 和 `IsElectricBolt=` 支持武器不绘制任何内容；他们的`Report=` 和`ROF=` 仍然适用。
- 医院/军械库驱逐 Sell 和 ChangeOwner 钩子。
- BuildingExt 析构函数对未使用 Detach_All 删除的建筑物进行清理；网络行走会跳过此类 ID。
