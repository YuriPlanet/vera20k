import { gameText } from '../features/gameOptionsText';
import { campaignDifficulty } from '../state/matchDefaults';
import { esc, state, tr } from '../state/store';
import { speedCodeToLabel } from './rosterAndLobbyFormat';

export const speedCodes = [8, 0, 1, 2, 3, 4, 5, 6];

function choices(values: number[], label: (code: number) => string, selected: number) {
  return values.map(code =>
    `<option value="${code}" ${selected === code ? 'selected' : ''}>${esc(label(code))}</option>`
  ).join('');
}

export function offlineSpeedLabel(code: number): string {
  if (code === 0) return gameText(state.lang, 'Unlimited');
  if (code === 8) return '90 FPS';
  return speedCodeToLabel(code);
}

export function offlineSpeedChoices(speed: number | null): string {
  return choices([0, 8, 1, 2, 3, 4, 5, 6], offlineSpeedLabel, speed ?? 0);
}

export function difficultyChoices(): string {
  const eu = tr().engineUi;
  const labels = [eu.diffEasy, eu.diffNormal, gameText(state.lang, 'Hard')];
  return choices([0, 1, 2], code => labels[code], campaignDifficulty());
}
