# Game capability coverage

This table complements the functional requirements in [spec.md](spec.md). It
carries the B/P/S/U/A/K/N/C/H IDs from the pre-cleanup spec so that macro
architecture does not replace the capabilities players actually need.

**Every entry is a requirement and an observation point, not a passed list.**
Whether a native mechanism exists, whether the bot actively uses it, and
whether the real result is verified are three separate questions. Old IDs are
for historical traceability only and are not mixed with the new S/C/E/H IDs.

| Capability family / new requirement | Migrated old IDs | Real in-game result to observe |
|---|---|---|
| Build and economy S02/S03 | B2-B7, B9, P2 | legal build site, ore refinery, power, tech, base layout and real lanes; expansion and capacity increases yield real gains; key tech is not crowded out by meaningless rebuilding |
| Production recovery and use S02/S03/C04 | B6, B8, B10, B11, H7, H10, H18 | repair, rebuild and sell facilities that truly cannot be held; main factory selection, legal repair/recycle/clone services; no blocked production queue or unauthorized repair |
| Rules-based composition S04/C02 | P1, S1-S2, H16 | main force, screens, fire and AA formed from enemy capability, real income and actual terrain; actually delivered and organized into attacks, not just ordered |
| Cross-faction development S02/C03/E05 | B1, A6 | legal capture of enemy production/tech facilities with native ownership change; unlock matching production if rules allow; no hard requirement to produce other-faction units |
| Target selection and fire E01/E02 | U5-U7, H5, H8, H9, H11, H13 | weapon/target matching, firing continuity, combined force and overkill; avoid meaningless shots at tanks/buildings/aircraft, immune or allied targets; mind-controlled ex-allied units judged by native relations and rescue opportunity |
| Mobility and danger E03/E06 | U1-U4, U12, H1-H4, H14 | real native routes, avoidable threats, legal disengagement, infection/parasite isolation; fewer deadlocks, repeated danger entries and ineffective commands |
| Key objectives and army E04/S03/C02 | U8-U10, U13, H12 | protection, screens, firing positions and valuable support; high-value units join reasonably, not idle entirely for protection |
| Sacrifice and composite abilities E01/E05/C03 | U11, K1-K2, A7 | legal self-destruct/composite payload/engineer IFV/special weapons; record real exchange or service value; allow worthwhile sacrifice, discourage pointless deaths |
| Recon and regional strategy S01/S05 | A1-A2, N2, N4 | explore with available intelligence, pick up items/tech facilities by value; do not treat unknown enemy data as known; do not abandon solely by fixed base distance |
| Special transport, spy and capture C03/E05 | A3-A6, N1/N3 | safe, effective walk/water/air/IFV options; capture after unload, real infiltration effects; worthwhile garrison, clearing and facility protection |
| Economy/building special services S02/E05 | A8-A9, H17 | ore miners, slave miners, special power and support services act by real mechanics; protect key economic capability |
| Support and superweapons S05/C03/E05 | C1-C2 | genuinely available retail and engine-supported extension abilities; legal targets, real beneficiary members, actual native effects and handoff |
| Task continuity C01/C05/E06 | H15 | clear release/resume on end, block, death, takeover and ownership change; normal alerting is not a false idle fault |
| Human-machine cooperation H01-H07 | historical sections 5.5 and 7 | domain switches, group scope, manual commands, production conflicts, offline boundary, player takeover and explicit resume; native command entry is never bypassed |

## How older goals are handled

- The historical G1-G4 Death 1v1/3/5/7 brutal challenges remain informative but
  are not the project's only acceptance condition. Original numbers live in the
  pre-migration backup.
- Historical fixed distances, build times, zero-death, queue-occupancy and
  usage-count thresholds were early hypotheses. "Use each ability at least
  once", "hero never dies" and "all campaigns mass at 15 cells from base" are
  not unconditional pass criteria.
- When a specific capability is required, build a legal, observable test
  situation with a reasonable chance to use it. Record unavailable, unneeded,
  unsupported, untested and failed cases separately.
- Capture, build, infiltration, repair and attack are judged by native
  ownership, delivery, effect or progress; a proposal in the log is not a pass.

Whether a capability is truly available is judged from current source, native
receipts and observable results; functional boundaries are in [spec.md](spec.md).
