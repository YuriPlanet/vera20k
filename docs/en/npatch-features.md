# NPatch features and NPExt fixes

This page documents the NPatch feature paths, including extra sides without Ares, and indexes the NPExt bug-fix chains.
The master switch, save and network behavior, original project and
cross-extension rules are in [NPatch compatibility](npatch.md).

## Feature paths

`[General] VehicleParachute=` chooses the canopy for airdropped non-infantry, falling back to
`Parachute=` when unset. Infantry keeps `Parachute=`. The name uses the retained animation
reference and asset-loading owners, including empty-layer retention and `none` clearing.
This follows NPSE 2.0 #359's ReadGeneral (`0xC31005..0xC31017`) and ObjectClass::Paradrop
(`0x5F5ADD`, `0xC2B0E4`, `0xC2FA75`, `0xC2F939`) from the
[author-linked release drive](https://zhytat.ysepan.com/). Parachuted bombs and their `IsBomb=`
branch remain outside the current descent implementation.

A SuperWeaponType's `Action=` naming `NewIronCurtain`, `NewChronoSphere` or
`NewChronoWarp` is kept verbatim. NPatch Extended ext173 replaces the tail of
`ReadAction474EE0` at `0x474F2E` with a jump to its own table at `0xB93E00` and
accepts these names; the release lookup matches the same string, so the stock
`None` fallback would make the cameo fire at cell (0,0) with its charge spent.
The name is also an NPatch feature key, so `NPatch=Off` and `[General] NPatch=no`
drop it and a stock game keeps `None`. The cursor uses the stock
IronCurtain/Chronosphere frames; NPatch's animated cursor frames remain a
residual outside YR's mouse-shape atlas.

Per-building `AIPlanningCount=` repeats eligible base-plan candidates before seed selection
(`0x5056C1 → 0xC2C331`). The reader stores one byte; the native signed loop comparison repeats
counts 1–127, while zero and high-bit counts retain one entry. The existing planner and RNG
owners handle the resulting candidate vector.

Per-type `AIBuildLimit=` limits AI production using the existing tracked and produced-count
owners (`Factory_AI`, `0xC335A0..0xC33726`). Positive limits include limbo factory objects;
non-positive limits compare the magnitude against both counters, and zero blocks the type.
Reaching a cap clears the standing choice, without advancing the base plan. A capped building
can therefore stall construction.

NPSE's naval vehicle choice uses the existing mobile-choice owner. House Update asks the
land and naval channels in order (`0xC33AB0`), sharing the harvester decision and team
chooser. Suggest_New_Object reads the producer's channel (`0xC2F130`); exit, abandonment
and build-limit rejection clear the corresponding choice (`0xC33940`, `0xC33B50`,
`0xC33570`). These paths run when the game's data turns NPatch on (`rules::npatch_switch`).

The legacy `[General] EnableAIBuildLimitation=yes` switch applies the same comparison to
`BuildLimit=` (NPExt ext173 reader `0xC2D132`, gate `0xC2CF67`). It defaults to no. This is
compatibility with the [older NPExt release](https://ppmforums.com/topic-29537/npatch-extended-finally-released/);
NPSE #359 replaced the global switch with `AIBuildLimit=`. If a VERA ruleset explicitly sets
both, both constraints apply before production starts. Clearing a choice does not skip an
unsatisfied building-plan node or guarantee the mobile chooser selects an uncapped type.

`[General] DisableParallelAIQueues=` defaults to no; its key turns NPatch on.
NPatch Extended (ext173) spells the same global switch
`DisableAIParallelProduction=` ("whether we should prevent AI factories from
'cloning' units"). ext173's `ReadGeneral` hook reaches the reader at
`0xC2BDDA..0xC2BDE7`, which writes `Rules+0x640`, immediately before
`EnableAIBuildLimitation` at `Rules+0x641`; `0xC2D482` gates the same five
counters. VERA reads the NPSE name first and falls through to the ext173 name
when it is absent or unparsable. The 2022-era revision that
[PR #2877](https://github.com/YuriPlanet/vera20k/pull/2877) discusses sets the
name per type; only `[General]` is consulted here, so a type-section key stays
unread instead of driving this global switch. The NPSE native reader preserves
the current byte (`0xC30303..0xC3031A`); the Rules constructor zeroes it
(`0x66569B`). With yes, Factory_AI reserves one of five House
production counters before compatibility, allocation and construction (`0xC2F07C`):
aircraft, land vehicles, naval vehicles, infantry and buildings. Only vehicles split
by `Naval=`. The existing House AI production owner saves and hashes those counters.

Mobile exits release at their native class admission prefix, before later placement
can fail; buildings release after successful Unlimbo (`0xC33940`, `0xC2F184`,
`0xC2F1A3`). Abandonment releases the held object's House before refund (`0xC2EFB4`).
Failed starts and PointerExpired retain their reservation. Releases run independently
of the switch and clamp signed negative counts to zero, matching the original hooks.

## Extra sides without Ares

`[Sides]` already registers a fourth and later Side; a Country's `Side=` selects it. While
NPatch plays and Ares is off, VERA reads the same Ares per-Side section for every Side from
index 3 on. The section name is the `[Sides]` key (`[Fourth]`, `[Fifth]`, ...), and the
fields are Ares' own names:

```ini
[Sides]
...
Fourth=x
Fifth=y

[Fourth]
Crew=PLA
Engineer=PLAENG
Technician=PLATECH
DefaultDisguise=PLA
SurvivorDivisor=100
AI.BaseDefenses=FACAN,FASAM
AI.BaseDefenseCounts=25,22,6
ParaDrop.Types=PLA
ParaDrop.Num=8
EVA.Tag=...
Sidebar.MixFileIndex=4
CampaignScore.Background=...
CampaignScore.Name=...
CampaignScore.Transmission=...
CampaignScore.Score=...
MultiplayerScore.Background=...
MultiplayerScore.Name=...
MultiplayerScore.Sidebar=...
MultiplayerScore.Palette=...
ToolTipColor=...
MessageTextColor=...

[Fifth]
Crew=...
Sidebar.MixFileIndex=5
```

These are not NPatch aliases: a game with Ares reads them the same way, and a game with
neither extension reads none and keeps the stock paths. `Sidebar.MixFileIndex=4` loads
`sidec04.mix`, `5` loads `sidec05.mix`, and so on; a Side without it uses its initialized
value. There are no NPatch `Fourth*`, `FourthLoad`, `[Maximums] _StillUseYuriUI`, EVAMD
`Fourth=`, S04/MP04 or `sidec04` defaults. When a key is unset, the Ares initialized value
remains (the Yuri row for sides 3 and later). Set the Ares key on that Side when a
non-stock file or color is wanted.

`NPatch=yes`, the launch setting **On**, or one of NPatch's own keys enables the extra-Side
reader. The Ares SideExt keys alone do not turn NPatch on, so an Ares mod is not mistaken
for NPatch.

NPatch supplies the options Ares does not:

```ini
[General]
; side-indexed lists for the third and later Sides (sides 0/1 keep stock gates)
SideGateOne=,,YAGATE,FGATE,XGATE
SideGateTwo=,,YAGATE,FGATE,XGATE
OverlayWalls=2,26,243,250,6
PlayableCountries=9
```

`OverlayWalls` assigns each wall overlay to the Side at the same index. List decimal
indices from 0 to 65534, the overlay ids a working game can register. `65535` is the
no-overlay sentinel and rejects the list like any invalid entry. An empty or invalid entry rejects the whole override and keeps
the previous mapping. Sides beyond the end of a valid list use the stock GAWALL,
NAWALL, Yuri-wall and fourth-wall fallbacks. The same list also
answers ordinary wall queries and spark collision. `SideGateOne/Two` are side-indexed gate
lists: an empty comma slot keeps the index, so `SideGateOne=,,YAGATE,FGATE,XGATE` puts
`YAGATE` on side 2, `FGATE` on side 3 and `XGATE` on side 4. A gate stands on its own
house's wall when the overlay is that Side's `OverlayWalls` entry, and a damaged wall of the
matching overlay may be rebuilt. `PlayableCountries` is the highest Country index a Random
draw may reach; absent keeps the stock `9`. It caps the stock draw and, while NPatch plays,
the Ares weighted draw too. These keys are NPatch-only, so their presence turns NPatch on;
the extra-Side Ares keys above do not.

Without Ares, an AIMD `AITriggerTypes` side token uses the same Ares mapping: token `N`
admits only side index `N-1`, so the fourth token admits side 3; stock still treats tokens
outside 1-3 as unrestricted. A save keeps each House's Side index, and loading a
fourth-or-later Side save into rules with fewer allocated Sides is refused before Houses
restore, instead of indexing past the rebuilt registry.


## Bug-fix chains (NPExt changelog)

NPatch also carries the NPExt (NPatch Extended) bug-fix corrections this
implementation adopted: each chain fixes a defect the original game carries,
so with NPatch data on they are deliberate, documented deviations from native
behavior, not parity fixes. The inventory and its policy live in
[#3024](https://github.com/YuriPlanet/vera20k/issues/3024). Retail data turns
none of them on. [Fix Original Gameplay Bugs](original-bug-fixes.md) plays
many of them without NPatch, among them item 29: a `Crashable=` transport
such as the Night Hawk destroyed on the ground lets its passengers out
instead of killing them
([#2958](https://github.com/YuriPlanet/vera20k/issues/2958)). The box also
plays VERA's narrower form of
[#2949](https://github.com/YuriPlanet/vera20k/issues/2949), which alternates
only a two-sided vehicle's single shots, and one VERA correction NPatch does
not carry: a war factory captured while letting a unit out still lets it out
([#3593](https://github.com/YuriPlanet/vera20k/issues/3593)). Until the box
existed these three ran in every build.
Each implemented fix records its issue, the NPExt changelog item it adopts,
and the native site the defect lives at, next to the Rust that changes it.
The chains are split by behavior:

<a id="rules-and-repeated-ini-reads"></a>
<a id="superweapon-and-ai-strategy"></a>

- [NPatch rules and AI fixes](npatch-fixes-rules-ai.md) — rules reads, superweapons and AI strategy.

<a id="combat-target-order-fire-and-damage-eligibility"></a>
<a id="weapon-wave-and-projectile-source-path-and-range"></a>

- [NPatch combat and weapon fixes](npatch-fixes-combat.md) — target, order, fire and damage eligibility; weapons, waves and projectiles.

<a id="building-placement-construction-economy-and-sensors"></a>

- [NPatch building and economy fixes](npatch-fixes-buildings.md) — placement, construction, economy and sensors.

<a id="movement-crash-ejection-garrison-and-lifecycle"></a>
<a id="capture-mind-control-lift-and-retaliation"></a>

- [NPatch movement and control fixes](npatch-fixes-movement-control.md) — movement, crash, ejection and garrison; capture and mind control.

<a id="ui-presentation-audio-and-scenario-lifetime"></a>

- [NPatch UI and scenario fixes](npatch-fixes-ui.md) — UI, presentation, audio and scenario lifetime.
