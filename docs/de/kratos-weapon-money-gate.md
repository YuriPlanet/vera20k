---
layout: default
title: "Waffengeldtor"
lang: de
support:
  - extension: Kratos
    state: implemented
    optional: true
---

# Waffengeldtor

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

`NoMoneyNoTalk` auf einem `[WeaponType]` verhindert, dass der Schuss startet, bis das Schießhaus so viel Geld hat; ein negativer Wert lehnt ab, solange das Haus mehr als seine Größe enthält:

```ini
[GoldShell]
NoMoneyNoTalk=1000
```

`DontNeedMoney=yes` im selben Abschnitt überspringt den Test. Der Wert wird jedes Mal abgelesen, wenn der Schuss angefordert wird, sodass ein Haus, das das Geld verdient, beim nächsten Versuch feuern kann.

Kratos führt es in `TechnoStatus::CanFire_CheckWeapon` an seinem `TechnoClass::CanFire` Hook aus (`0x6FC339`, Ablehnung `0x6FCB7E` = ILLEGAL), und seine AE kann stattdessen den Wert liefern (`src/Ext/TechnoType/Status/CanFireCheck.cpp`). VERA liest die beiden Waffenschlüssel in `kratos_read` und beantwortet sie in `sim::combat::fire_error` neben den anderen Zweigen dieses Hakens. Ein Kratos-AttachEffect `NoMoneyNoTalk` liefert den Wert ebenfalls: Fehlt `NoMoneyNoTalk` an der Waffe selbst, wird das gefaltete AE-Maximum des Schützen verwendet.
