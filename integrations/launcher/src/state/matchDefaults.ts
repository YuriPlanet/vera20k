import { gameOptions, type GameOptions, type MatchDefaults, type OptionsTarget } from '../backend/gameOptions';
import { isTauriRuntime } from '../backend/tauriBridge';
import { state } from './store';

// Older options-v1 engines exposed only the slider. Offline uses the last
// two stops for 90 and Unlimited, in that order. Network speed 0 means 60.
const offlineCodes = [6, 5, 4, 3, 2, 1, 8, 0] as const;
export function isSpeed(value: unknown): value is number {
  return typeof value === 'number' && offlineCodes.some(code => code === value);
}

function decode(snapshot: GameOptions): MatchDefaults | null {
  if (!snapshot.installed) return null;
  let speed = snapshot.matchDefaults?.gameSpeed;
  let difficulty = snapshot.matchDefaults?.difficulty;
  if (!snapshot.matchDefaults) {
    const position = snapshot.rows.find(r => r.id === 'GameSpeed')?.value;
    const level = snapshot.rows.find(r => r.id === 'Difficulty')?.value;
    if (typeof position === 'number') speed = offlineCodes[position];
    if (typeof level === 'number') difficulty = level;
  }
  if (!isSpeed(speed) || (difficulty !== 0 && difficulty !== 1 && difficulty !== 2)) return null;
  const offlineCheats = snapshot.matchDefaults?.offlineCheats;
  const originalAi = snapshot.matchDefaults?.originalAi ?? snapshot.rows.find(r => r.id === 'OriginalAi')?.value;
  return {
    gameSpeed: speed, difficulty,
    ...(typeof offlineCheats === 'boolean' && { offlineCheats }),
    ...(typeof originalAi === 'boolean' && { originalAi }),
  };
}

function selected(): OptionsTarget | null {
  const { veraBin, ra2Dir } = state.engine;
  return veraBin && ra2Dir ? { veraBin, ra2Dir, modFolder: state.user.activeMod, lang: state.lang } : null;
}

function identity(target: OptionsTarget | null): string {
  return target ? JSON.stringify([target.veraBin, target.ra2Dir, target.modFolder]) : '';
}

let pending: { target: string; done: Promise<void> } | null = null;

export function currentDefaults(): MatchDefaults | null {
  const saved = state.engine.matchDefaults;
  return saved && saved.target === identity(selected()) ? saved : null;
}

export function forgetMatchDefaults() {
  pending = null;
  state.engine.matchDefaults = null;
}

export function acceptMatchDefaults(target: OptionsTarget, snapshot: GameOptions) {
  const key = identity(target);
  if (key !== identity(selected())) return;
  // A full read or a committed edit takes precedence over an older startup read.
  pending = null;
  const defaults = decode(snapshot);
  state.engine.matchDefaults = defaults ? { ...defaults, target: key, revision: snapshot.revision } : null;
  // Import once. Later profile reads and changes made in other modes
  // must never replace a player's existing setup.
  if (!defaults) return;
  state.skirmish.gameSpeed ??= defaults.gameSpeed;
  state.campaign.gameSpeed ??= defaults.gameSpeed;
  state.campaign.difficulty ??= defaults.difficulty;
  if (defaults.offlineCheats !== undefined) {
    state.campaign.cheats ??= defaults.offlineCheats;
    state.skirmish.cheats ??= defaults.offlineCheats;
  }
}

// Original AI only affects skirmishes. Keep its single owner in the game
// profile, including when a player starts through the game's own menu.
export async function writeOriginalAi(value: boolean): Promise<boolean> {
  const target = selected();
  const previous = state.engine.matchDefaults;
  if (!target || !previous || currentDefaults()?.originalAi === undefined) return false;
  const result = await gameOptions(target, {
    revision: previous.revision, changes: { OriginalAi: value },
  });
  if (identity(target) !== identity(selected())) return false;
  acceptMatchDefaults(target, result);
  return result.rulesChanged;
}

async function readProfile(target: OptionsTarget): Promise<GameOptions> {
  try {
    return await gameOptions(target, { defaultsOnly: true });
  } catch (error) {
    // The first engine with Game Options rejected unknown request fields.
    if (!String(error).includes('Invalid options request')) throw error;
    return gameOptions(target);
  }
}

/** Share pending reads between setup and launch. Never apply a late response to another install. */
export function loadMatchDefaults(refresh = false): Promise<void> {
  const target = selected();
  if (!target || !isTauriRuntime()) {
    forgetMatchDefaults();
    return Promise.resolve();
  }
  const key = identity(target);
  if (pending?.target === key) return pending.done;
  // Keep the last confirmed settings visible during a refresh. Launchers
  // starting a game during that refresh must wait for the newer values.
  if (currentDefaults()) {
    if (!refresh) return Promise.resolve();
  } else {
    forgetMatchDefaults();
  }
  const done = readProfile(target).then(snapshot => {
    if (pending?.done === done) acceptMatchDefaults(target, snapshot);
  }).catch(() => {
    // Older engines still support ordinary launches with the legacy setup.
  }).finally(() => {
    if (pending?.done === done) pending = null;
  });
  pending = { target: key, done };
  return done;
}

export function skirmishSpeed(): number {
  return state.skirmish.gameSpeed ?? 0;
}

export function campaignDifficulty(): number {
  return state.campaign.difficulty ?? 1;
}

export function campaignSpeed(): number {
  return state.campaign.gameSpeed ?? 0;
}

export function offlineCheats(mode: 'campaign' | 'skirmish'): boolean | undefined {
  return currentDefaults()?.offlineCheats === undefined ? undefined : state[mode].cheats ?? false;
}
