---
layout: default
title: "Komforthilfe / 便捷帮助"
lang: de
---

# Komforthilfe / 便捷帮助 <a id="convenience-help-便捷帮助"></a>

[English](../convenience-help.md) · [简体中文](../zh-CN/convenience-help.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Die Komforthilfe ist eine **Informationserweiterung**, keine Gameplay-Funktion. Es sammelt schnelle Statuszeilen, die zuvor fehlten oder vergraben waren, und zeigt sie über Einheiten und Gebäuden an, sodass der Spieler den Status auf einen Blick erkennen kann. Der Simulationsstatus wird nie geändert – die Linien dienen lediglich der Darstellung und werden aus eingefrorenen Fakten pro Frame abgeleitet.

便捷帮助是对**信息的增强**,不是玩法功能.它把原本缺失或藏在深处的关键状态以快捷状态行的形式显示在单位与建筑上方,让玩家一眼就能读到当前状况.它不 改动任何SIM 状态——这些状态行纯属表现层, 取自每帧冻结的事实数据.

## Was heute enthalten ist / 当前包含 <a id="what-is-included-today-当前包含"></a>

- **Detaillierter EVA-Text / EVA 增强** – ausführlichere EVA-Nachrichten für gehörlose und schwerhörige Spieler, eingegrenzt durch eine eigene `Detailed EVA Text`-Option.
- **Reparatur- und Nachlade-Countdowns / 维修与装填倒计时** – Bereitschaftszeit für befreundete Einheiten, die repariert werden, und für Gebäude, die ihre Waffen nachladen.

Die beiden Countdown-Zeilen werden nach den eigenen und verbündeten Objekten des Spielers gefiltert; Die gegnerischen Zeiten werden nie angezeigt.

- **EVA 增强** – 为听障与重听玩家提供更完整的 EVA 文字, 由独立的 `Detailed EVA Text` 选项控制.
- **维修与装填倒计时** – 己方正在维修的单位、正在装填的建筑,显示就绪倒计时。

两条倒计时只对玩家自己和友军的对象显示, 绝不泄露敌方时间信息.

## Umschalten und Persistenz / 开关与持久化 <a id="toggle-and-persistence-开关与持久化"></a>

- Unter Optionen → Benutzeroberfläche → **Komforthilfe**.
- Hotkey **Strg+Alt+H** (VeraX-registrierter Schlüssel `ConvenienceHelp`, erneut bindbar).
- Gespeichert als `[VERA] ConvenienceHelp=` in `VERA.INI`; Der In-Match-Spiegel wird zu Beginn des Matches aus dem Profil gesät.

- Beispiel: Optionen → Schnittstelle → **Komforthilfe**.
- Drücken Sie die Tastenkombination **Strg+Alt+H** (siehe `ConvenienceHelp`, drücken Sie die Tastenkombination).
- 写入 `VERA.INI` 的 `[VERA] ConvenienceHelp=`, 开局从玩家配置载入对局镜像.

## Zukünftiger Geltungsbereich / 后续 <a id="future-scope-后续"></a>

Dieser Schalter ist der Schirm für schnelle Statuszeilen. Im Laufe der Zeit werden darunter weitere Informationszeilen hinzugefügt; Jede neue Zeile dient nur der Präsentation und behält die eigene/verbündete Filterregel bei. Es handelt sich um eine wachsende Oberfläche, nicht um einen festen Satz.

这个开关是快捷状态行的总开关.未来会持续往里补充更多帮助信息行；每条新增信息保持纯表现层,并遵守"只显示自己/友军"的过滤规则.这是一个会持续扩充的信息层,而非固定集合.
