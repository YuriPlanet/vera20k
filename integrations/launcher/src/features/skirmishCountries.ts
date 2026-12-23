import type { ProbeCountry } from '../backend/tauriBridge';

// Only the saved Skirmish roster uses these choices. The launch request
// receives a concrete country for either one. Ordinary Random stays -1.
const RANDOM_SIDES = [
  { value: -2, side: 0, label: 'RandomAllies' },
  { value: -3, side: 1, label: 'RandomSoviets' },
] as const;

/** Use Side= from the active rules, including overrides and reordered lists. */
export function skirmishSidePools(countries?: readonly ProbeCountry[] | null) {
  return RANDOM_SIDES.map((choice) => ({
    ...choice,
    indices: (countries ?? [])
      .filter(({ selectable, side, index }) =>
        selectable && side === choice.side && Number.isInteger(index) && index >= 0
      )
      .map((country) => country.index),
  }));
}

/** Resolve only the launch copy. A saved choice can lose its entire pool
 * after a rules change, in which case the player must choose again. */
export function countryForSkirmishLaunch(
  choice: number,
  pools: ReturnType<typeof skirmishSidePools>,
  draw: () => number = Math.random
): number | null {
  const pool = pools.find((p) => p.value === choice);
  if (!pool) return choice;
  if (pool.indices.length === 0) return null;
  return pool.indices[Math.floor(draw() * pool.indices.length)];
}
