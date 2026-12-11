---
layout: default
title: "Phobos: Techno-Typen als andere Teammitglieder"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos: Techno-Typen als andere Teammitglieder

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

`[TechnoType] TeamMember.ConsideredAs=` listet andere TechnoTypes, für die eine Einheit beim Aufnehmen von Teammitgliedern einspringen kann. Der Schlüssel gilt sowohl für die Teammitgliederwerbung der KI als auch für die Skriptaktion `Create Team`. Nur Technos, die bereits auf der Karte stehen, sind betroffen: Der Schlüssel sorgt nie dafür, dass die KI den aufgelisteten Typ von sich aus will oder produziert.

```ini
[SOMETECHNO]
TeamMember.ConsideredAs=OTHER,ANOTHER  ; Liste von TechnoTypes
```

Die TaskForce wird in Eintragsreihenfolge durchsucht. Ein Eintrag akzeptiert das Objekt, wenn sein Typ dem eigenen Typ des Objekts entspricht oder wenn sein Typ in der Liste des Objekts steht. Ein Objekt belegt bei einer Rekrutierung genau einen Eintrag; ein aufgelisteter Typ kann daher einen früheren Eintrag belegen und den eigenen Typ des Objekts für einen späteren Eintrag übriglassen. Dieselbe Regel wählt den Eintrag, den ein Mitglied beim Verlassen seines Teams freigibt. Die Liste behält die INI-Reihenfolge.

Wenn ein Team fragt, welche Mitglieder noch fehlen, wird ein vorhandenes Mitglied zuerst von seinem eigenen Typ abgezogen. Erst wenn dieser Typ nicht mehr gebraucht wird, entscheidet die Liste: Der erste noch fehlende aufgelistete Typ wird verbraucht. Die Produktionszählung der KI verwendet für Objekte auf der Karte dieselbe Reihenfolge, zuerst den eigenen Typ und dann die Liste; deckt der betrachtete Typ den letzten Bedarf, bleibt kein Produktionskandidat übrig. Ein Objekt unterliegt weiterhin den gewöhnlichen Rekrutierungsprüfungen (Besitz, Auftrag, noch in keinem Team, Karten- und Team-Rekrutierungsflags); der Schlüssel ändert nur die Typprüfung.

Die Zuordnung wird beim Installieren der Teamdefinitionen aus dem aktuell wirksamen Phobos-Schalter aufgebaut ([der Phobos-Schalter](phobos.md#the-phobos-switch)). Ist Phobos aus oder steht die Starteinstellung auf **Off**, behalten die verarbeiteten Regeln die Liste, die Teamdefinitionen verwenden sie aber nicht, und die native Rekrutierung bleibt bei der exakten Typidentität.

Quelle: Phobos liest `TechnoTypeExt::TeamMember_ConsideredAs` in `src/Ext/TechnoType/Body.cpp` (das Feld steht in `src/Ext/TechnoType/Body.h`) und hakt vier native Stellen in `src/Ext/Team/Hooks.cpp` ab:

- `TeamClass_CanAddMember_Consideration @ 0x006EA6BE` — `Can_Add_Member` findet den ersten TaskForce-Eintrag, dessen Typ dem eigenen Typ des Objekts entspricht oder in seiner Liste steht.
- `TeamClass_LiberateMember_Consideration @ 0x006EA8E7` — beim Verlassen eines Teams findet dieselbe Suche den Eintrag, den das Mitglied belegt hat.
- `TeamClass_RecruitMember_Consideration @ 0x006EAD73` — bei der Rekrutierung wird ein Objekt akzeptiert, wenn der aktuelle Eintragstyp seinem eigenen Typ entspricht oder in seiner Liste steht.
- `TeamClass_GetTaskForceMissingMemberTypes_Consideration @ 0x006EF57F` — die Suche nach fehlenden Mitgliedern nimmt zuerst den eigenen Typ des Objekts, geht dann die Liste in INI-Reihenfolge durch und entfernt den ersten noch fehlenden Typ.

## Zuständigkeit in VERA20K

- `rules/object_type.rs` — die Zeichenkettenliste `team_member_considered_as` pro Typ, in INI-Reihenfolge.
- `rules/object_type/reader.rs` — die Phobos-Lesung von `TeamMember.ConsideredAs` über den INI-Puffer von `0x800` Bytes; leere Einträge werden verworfen.
- `sim/teams/definitions.rs` — die Zuordnung `member_considered_as` und ihre Operationen `considered_as`, `accepts`, `entry_slot` und `remove_needed`.
- `sim/teams/registry_install.rs` — baut die Zuordnung beim Installieren der Teamdefinitionen aus den Regeln, nur solange `RuleSet::phobos()` Phobos als wirksam meldet.
- `sim/teams/saved.rs` — die Zuordnung wird in den gespeicherten Teamdefinitionen mitgeschrieben; eine Speicherung ohne das Feld liest sie als leer.
- `sim/team_script_vm/mod.rs` — `needed_types` zieht ein vorhandenes Mitglied über `remove_needed` ab.
- `sim/team_script_vm/membership.rs` — `Can_Add` und die Rekrutierung wählen den ersten akzeptierten TaskForce-Eintrag; die Live-Pfade für Unit, Infantry und Aircraft verwenden dieselbe Typprüfung.
- `sim/team_script_vm/parallel_team.rs` — die vorindizierten Rekrutierungs-Buckets führen jedes Objekt unter seinem eigenen Typ und jedem aufgelisteten Typ und entfernen Duplikate.
- `sim/team_script_vm/roster.rs` — beim Verlassen eines Teams wird der Eintrag über `entry_slot` gefunden.
- `sim/team_script_vm/ai_team_creation.rs` — ein Kampagnenteam ohne Fabrik lässt einen Eintrag über ein vorhandenes Objekt zu, das als Typ dieses Eintrags betrachtet wird.
- `sim/ai_unit_choice.rs` — die Produktionszählung gibt jedem Kartenobjekt zuerst seinen eigenen Typ und dann die aufgelisteten Typen in INI-Reihenfolge und verbraucht höchstens einen Bedarf pro Objekt.

## Abweichungen

- Es werden nur Ziele derselben Klasse installiert. Die native Rekrutierung durchläuft nur das Klassenarray des Typs im TaskForce-Eintrag; ein Vehicle, das ein InfantryType auflistet (oder umgekehrt), wird von den von VERA portierten Pfaden nicht erreicht. Die Installation verwirft eine solche Zuordnung, statt eine Zuordnung zu behalten, die kein Rekrutierungspfad nutzen kann.
- `TeamMember.ConsideredAs` wird wie die anderen Phobos-Wertelisten über denselben INI-Puffer von `0x800` Bytes gelesen; ein längerer Wert wird an diesem Puffer abgeschnitten.
- Eine Speicherung, die vor diesem Feld entstanden ist, lädt ihre gespeicherten Teamdefinitionen mit einer leeren Zuordnung und behält damit die exakte Typübereinstimmung. Eine Speicherung mit dieser Funktion behält die Zuordnung, mit der sie geschrieben wurde.
