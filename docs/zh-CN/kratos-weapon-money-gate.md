---
layout: default
title: "武器金钱门控"
lang: zh-CN
support:
  - extension: Kratos
    state: implemented
    optional: true
---

# 武器金钱门控

在 `[WeaponType]` 写 `NoMoneyNoTalk`，开火阵营的资金不够就无法开火；写负数则是「钱太多就不
打」，超过该数值的绝对值时拒绝：

```ini
[GoldShell]
NoMoneyNoTalk=1000
```

同一段写 `DontNeedMoney=yes` 跳过该检查。数值在每次请求开火时读取，所以阵营攒够钱后下一次
尝试就能开火。

Kratos 在 `TechnoStatus::CanFire_CheckWeapon` 里做这件事，运行于 `TechnoClass::CanFire`
钩子（`0x6FC339`，拒绝返回 `0x6FCB7E` = ILLEGAL），并且它的 AE 也能提供该数值
（`src/Ext/TechnoType/Status/CanFireCheck.cpp`）。VERA 在 `kratos_read` 里读取这两个武器键，
并在 `sim::combat::fire_error` 中与同一钩子的其它分支并列判定。Kratos
AttachEffect 的 `NoMoneyNoTalk` 也会提供这一数值：武器自身未写 `NoMoneyNoTalk`
时，读取开火者 AE 折叠后的最大值。
