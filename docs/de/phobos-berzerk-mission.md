# Berserk-Mission

`[CombatDamage] BerzerkMission=` legt die Mission fest, die ein Ziel nach
einem Psychedelic-Treffer erhält, der es in den Berserk-Zustand versetzt.
Standard `Hunt`.

```ini
[CombatDamage]
BerzerkMission=Area Guard
```

Phobos liest den Wert als `Valueable<Mission>` (`Ext/Rules/Body.cpp:615`,
`Ext/Rules/Body.h:513,1010`, Konstruktor `Hunt`) über die
`[MissionControl]`-Namenstabelle: leere oder unbekannte Namen behalten den
bisherigen Wert.

## Native-Belege

Der Originalblock reiht Hunt bei `0x701DAE` ein (`push 0; push 0xF; call
vt+0x1E8`). Phobos ersetzt diese sechs Bytes
(`Ext/Techno/Hooks.ReceiveDamage.cpp:543-553`, Rückkehr `0x701DBA`) durch
`SetDestination(NULL, false)` — vt+0x480 Modus 0, das NavCom leert und NavQueue
behält — gefolgt von `QueueMission(BerzerkMission, false)`.
`MissionClass::Queue_Mission @ 0x005B35E0` schreibt bei `commence_now=0` nur
den Warteschlangeneintrag und kehrt zurück, ohne ihn zu beginnen, wie VERAs
verzögerte Warteschlange. Das Ziel selbst
wird durch das vorherige `vt+0x3C8(0)` bei `0x701DA0` geleert, das Original und
Phobos beide ausführen.

## Zuständigkeit in VERA20K

- `rules::phobos_globals::PhobosGlobals::berzerk_mission`.
- `sim::combat::world_receiver` schließt den Berserk-Nachlauf ab: leert das
  Ziel, ruft `Simulation::assign_destination_keeping_queue` mit `None` auf
  (nur Phobos) und reiht die konfigurierte Mission ein (Hunt ohne Phobos).
- Der Digest-Teil `phobos-berzerk-mission-v1` faltet eine abweichende Mission,
  solange Phobos aktiv ist.
- Tests liegen in `sim::combat::combat_tests::damage_response_tests`.
