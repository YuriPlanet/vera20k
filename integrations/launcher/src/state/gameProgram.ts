import { queryVeraVersion, type DetectedInstall } from '../backend/tauriBridge';
import { normalizePathForCompare } from '../ui/dom';
import { forgetMatchDefaults } from './matchDefaults';
import { state, type LauncherEngineState } from './store';

// Keep rejected paths out of veraBin. Background work (including map previews
// and game options) can start as soon as a program becomes available.
let selection = 0;

export function programSelection() {
  return selection;
}

export function windowsProgram(path: string): boolean {
  return navigator.platform.startsWith('Win') || /^(?:[a-z]:[\\/]|\\\\)|\.exe$/i.test(path);
}

export function hasGameFilename(path: string): boolean {
  return !windowsProgram(path) || /[\\/]vera20k\.exe$/i.test(path);
}

type GameProgram = Pick<LauncherEngineState, 'veraBin' | 'versionStr'> & { rejectedVeraBin?: string | null };

export function gameProgramStatus({ veraBin, versionStr, rejectedVeraBin }: GameProgram) {
  if (rejectedVeraBin) return 'invalid';
  if (!veraBin) return 'missing';
  if (!hasGameFilename(veraBin) || (windowsProgram(veraBin) && !versionStr)) return 'invalid';
  return 'ready';
}

// A superseded check returns undefined so its caller leaves the newer choice alone.
export async function selectGameProgram(path: string | null, current = () => true): Promise<boolean | undefined> {
  const request = ++selection;
  const engine = state.engine;
  let version: string | null = null;
  if (path && windowsProgram(path) && hasGameFilename(path)) {
    // The native version query checks the game's build identity without
    // needing a working retail folder, mod or multiplayer connection.
    const report = await queryVeraVersion(path).catch(() => null);
    version = report?.version?.trim() || null;
  }
  if (request !== selection || !current()) return;
  const rejected = gameProgramStatus({ veraBin: path, versionStr: version }) === 'invalid';
  const accepted = rejected ? null : path;
  if (accepted !== engine.veraBin || rejected || (version && engine.versionStr !== version)) {
    engine.liveProbeJson = null;
    engine.modError = undefined;
    state.localMods = null;
    engine.versionStr = version;
    engine.isAppBundle = false;
    forgetMatchDefaults();
    state.hdPreviewFailed.clear();
  }
  engine.restoringVeraBin = null;
  engine.veraBin = accepted;
  engine.rejectedVeraBin = rejected ? path : null;
  if (rejected) engine.preflightBannerDismissed = false;
  return !rejected;
}

// Discovery may suggest a different installation. Only display the file
// checks for the folder the player actually selected.
export function applyManualInstallDetection(det: DetectedInstall | null): void {
  if (!det) return;
  const engine = state.engine;
  engine.isAppBundle = Boolean(engine.veraBin && det.isAppBundle);
  engine.veraDataDir = det.veraDataDir;
  const sameFolder = Boolean(engine.ra2Dir && det.ra2Dir) &&
    normalizePathForCompare(det.ra2Dir) === normalizePathForCompare(engine.ra2Dir);
  engine.ra2Valid = sameFolder && det.ra2Valid;
  engine.retailArchives = sameFolder ? det.retailArchives ?? [] : [];
}
