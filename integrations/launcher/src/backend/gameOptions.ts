import { invoke } from '@tauri-apps/api/core';
import type { UiLang } from '../i18n/translations';

export type GameValue = number | string | boolean | null;

export interface OptionChoice {
  value: string;
  label: string;
}

export interface GameRow {
  id: string;
  label: string;
  help?: string;
  page: string;
  value: GameValue;
  kind: 'toggle' | 'range' | 'select' | 'live';
  choices?: OptionChoice[];
  missingSelection?: boolean;
  min?: number;
  max?: number;
  step?: number;
  names?: string[];
  unit?: string;
  disabled?: boolean;
}

export interface GameBinding {
  command: string;
  group: string;
  label: string;
  help: string;
  key: number;
  name: string;
  defaultKey: number;
  defaultName: string;
}

export interface MatchDefaults {
  offlineCheats?: boolean;
  /** Stored launch code, not the position on the offline slider. */
  gameSpeed: number;
  difficulty: number;
}

export interface GameOptions {
  version: 1;
  revision: string;
  installed: boolean;
  rulesChanged: boolean;
  matchDefaults?: MatchDefaults;
  rows: GameRow[];
  keyboard: GameBinding[] | null;
  screens: {
    id: string | null;
    fullscreen: boolean;
    width: number;
    height: number;
    zooms: (OptionChoice & { original: string; sidebar: string[] })[];
  }[];
}

export interface OptionsTarget {
  veraBin: string;
  ra2Dir: string;
  modFolder: string | null;
  lang: UiLang;
}

export interface OptionsRequest {
  defaultsOnly?: boolean;
  keyboard?: boolean;
  revision?: string;
  changes?: Record<string, GameValue>;
  resetKeys?: boolean;
  bindings?: { command: string; key: number }[];
}

export async function gameOptions(target: OptionsTarget, request: OptionsRequest = {}): Promise<GameOptions> {
  const snapshot = await invoke<GameOptions>('vera_game_options', {
    ...target,
    request: { version: 1, ...request },
  });
  if (snapshot.version !== 1 || !snapshot.revision || !Array.isArray(snapshot.rows) ||
      !Array.isArray(snapshot.screens) || !snapshot.rows.every(row =>
        typeof row.id === 'string' && typeof row.label === 'string' &&
        ['toggle', 'range', 'select', 'live'].includes(row.kind))) {
    throw new Error('Unsupported game options format');
  }
  return snapshot;
}
