import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { gameOptions, type GameOptions } from '../backend/gameOptions';
import {
  acceptMatchDefaults, currentDefaults, forgetMatchDefaults, loadMatchDefaults, skirmishSpeed,
} from '../state/matchDefaults';
import { hydratePreferences, playPreferences, roomPreferences } from '../state/playPreferences';
import { buildSavedSkirmishSetup, hydrateSkirmishSetup } from '../state/persistence';
import { speedCodeToLabel, speedLabelToCode } from '../ui/rosterAndLobbyFormat';
import {
  flushAsync, mocks, mountFreshDom, resetLauncherState, sampleProbe, type LauncherTestApp,
} from './helpers/launcherHarness';

vi.mock('../backend/tauriBridge', async () => (await import('./helpers/launcherHarness')).mocks);
vi.mock('../backend/gameOptions', () => ({ gameOptions: vi.fn() }));
vi.mock('../earth/spinningEarth', async () => {
  const { mockEarthCtrl } = await import('./helpers/launcherHarness');
  return { initSpinningEarth: vi.fn(() => mockEarthCtrl) };
});

const target = { veraBin: '/bin/vera20k', ra2Dir: '/game', modFolder: null, lang: 'en' as const };
function profile(gameSpeed: number, difficulty: number): GameOptions {
  return {
    version: 1, revision: 'one', installed: true, rulesChanged: false,
    matchDefaults: { gameSpeed, difficulty, offlineCheats: false }, rows: [], keyboard: null, screens: [],
  };
}

let app: LauncherTestApp;
beforeAll(async () => {
  Object.assign(window, { __VERA_DISABLE_AUTOBOOT__: true });
  mountFreshDom();
  app = (await import('../main')).__test;
});
beforeEach(() => {
  resetLauncherState(app);
  forgetMatchDefaults();
  hydratePreferences();
  mocks.isTauriRuntime.mockReturnValue(true);
  mocks.launchCampaign.mockResolvedValue({ pid: 42 });
  mocks.launchSkirmish.mockResolvedValue({ pid: 43 });
  vi.mocked(gameOptions).mockReset().mockResolvedValue(profile(8, 2));
  Object.assign(app.state.engine, { veraBin: target.veraBin, ra2Dir: target.ra2Dir, liveProbeJson: sampleProbe() });
  app.state.skirmish.mapPath = '/maps/fury.map';
});
afterEach(() => app.stopTelemetryPoll());

const select = (id: string) => document.getElementById(id) as HTMLSelectElement;
function choose(id: string, value: string) {
  const el = select(id);
  el.value = value;
  el.dispatchEvent(new Event('change', { bubbles: true }));
}

async function launchMission() {
  document.getElementById('launch-camp-mission-btn')!.click();
  await flushAsync();
}

describe('Independent mode preferences', () => {
  it('keeps existing skirmish speed, uses the profile once and remembers each mode through restart', async () => {
    hydrateSkirmishSetup({ ...buildSavedSkirmishSetup(), gameSpeed: 6 });
    expect(app.state.skirmish.gameSpeed).toBe(6);
    await loadMatchDefaults();
    expect(skirmishSpeed()).toBe(6);
    app.setTopSection('skirmish', 'skirmish');
    expect(app.state.skirmish.gameSpeed).toBe(6);
    // happy-dom indexes numeric option names as collection keys, so inspect
    // the emitted selection for the nonsequential speed codes.
    expect(select('sk-speed').querySelector('option[selected]')?.getAttribute('value')).toBe('6');
    choose('sk-speed', '1');
    const savedSkirmish = buildSavedSkirmishSetup();
    expect(savedSkirmish.gameSpeed).toBe(1);
    mocks.launchSkirmish.mockRejectedValueOnce('busy');
    await app.triggerRealSkirmishLaunch();
    expect(skirmishSpeed()).toBe(1);
    await app.triggerRealSkirmishLaunch();
    expect(mocks.launchSkirmish).toHaveBeenLastCalledWith(expect.objectContaining({ gameSpeed: 1, offlineCheats: false }));
    expect(app.state.engine.lastLaunchMeta?.gameSpeed).toBe(1);
    app.setTopSection('campaign', 'campaign');
    expect(select('camp-speed').querySelector('option[selected]')?.getAttribute('value')).toBe('8');
    expect(select('camp-difficulty').querySelector('option[selected]')?.getAttribute('value')).toBe('2');
    choose('camp-speed', '0');
    choose('camp-difficulty', '0');
    document.getElementById('camp-cheats')!.click();
    const saved = playPreferences();
    expect(saved).toMatchObject({ campaignSpeed: 0, campaignDifficulty: 0, campaignCheats: true, skirmishCheats: false });
    expect(mocks.saveConfig).toHaveBeenCalledWith(expect.objectContaining({ playPreferences: saved }));
    await launchMission();
    expect(mocks.launchCampaign).toHaveBeenLastCalledWith(expect.objectContaining({ difficulty: 0, gameSpeed: 0, offlineCheats: true }));
    resetLauncherState(app);
    hydratePreferences(JSON.parse(JSON.stringify(saved)));
    hydrateSkirmishSetup(savedSkirmish);
    acceptMatchDefaults(target, profile(3, 1));
    expect(app.state.campaign).toMatchObject({ gameSpeed: 0, difficulty: 0, cheats: true });
    expect(app.state.skirmish).toMatchObject({ gameSpeed: 1, cheats: false });
  });

  it('records the actual choices, rematches with them and leaves the next mission setup alone', async () => {
    await loadMatchDefaults();
    app.setTopSection('campaign', 'campaign');
    choose('camp-speed', '0');
    choose('camp-difficulty', '0');
    await launchMission();
    expect(app.state.engine.lastLaunchMeta).toMatchObject({ campaignDifficulty: 0, gameSpeed: 0 });
    vi.mocked(gameOptions).mockResolvedValue(profile(3, 1));
    app.handleEngineExit({
      pid: 42, mode: 'campaign', label: 'Mission', runDir: '/tmp/run', exitCode: 0,
      result: 'quit', reason: '', failure: null, rulesParts: null,
      durationSeconds: 30, frames: 600, watch: false, logTail: null,
    });
    await flushAsync();
    expect(select('camp-speed').value).toBe('0');
    expect(select('camp-difficulty').value).toBe('0');
    document.getElementById('camp-reset')!.click();
    document.getElementById('pm-rematch')!.click();
    await flushAsync();
    expect(mocks.launchCampaign).toHaveBeenCalledTimes(2);
    expect(mocks.launchCampaign).toHaveBeenLastCalledWith(expect.objectContaining({ difficulty: 0, gameSpeed: 0 }));
    await launchMission();
    expect(mocks.launchCampaign).toHaveBeenLastCalledWith(expect.objectContaining({ difficulty: 1, gameSpeed: 3 }));
  });

  it('finds controls across pages, keeps edits on search and protects a dirty draft on a mode shortcut', async () => {
    const initial = profile(8, 2);
    initial.rows = [
      { id: 'GameSpeed', label: 'Speed', kind: 'range', page: 'Gameplay', min: 0, max: 7, step: 1, value: 6 },
      { id: 'Score', label: 'Score', kind: 'range', page: 'Audio', min: 0, max: 100, step: 1, value: 80 },
    ];
    vi.mocked(gameOptions).mockResolvedValueOnce(initial).mockResolvedValueOnce({
      ...profile(0, 2), revision: 'two', rows: [{ ...initial.rows[0], value: 7 }, initial.rows[1]],
    });
    app.setTopSection('campaign', 'campaign');
    app.openAccountModal('game');
    await flushAsync();
    const search = document.querySelector<HTMLInputElement>('.go-find')!;
    search.value = 'speed';
    search.dispatchEvent(new Event('input'));
    const speed = document.getElementById('go-GameSpeed') as HTMLInputElement;
    expect(speed.parentElement?.parentElement?.textContent).toContain('In-game menu');
    speed.value = '7';
    speed.dispatchEvent(new Event('input'));
    search.value = 'music';
    search.dispatchEvent(new Event('input'));
    expect(document.getElementById('go-Score')).not.toBeNull();
    search.value = '';
    search.dispatchEvent(new Event('input'));
    const link = () => document.querySelectorAll<HTMLButtonElement>('.go-play-links button')[1];
    link().click();
    expect(app.state.subTab).toBe('campaign');
    document.querySelector<HTMLButtonElement>('.go-apply')!.click();
    await flushAsync();
    expect(currentDefaults()?.gameSpeed).toBe(0);
    expect(app.state.campaign.gameSpeed).toBe(8);
    link().click();
    expect(app.state.subTab).toBe('skirmish');
    expect(skirmishSpeed()).toBe(8);
  });

  it('shows practical first-run actions and opens play modes without losing the setup', () => {
    app.state.engine.veraBin = null;
    app.state.engine.ra2Valid = false;
    app.setTopSection('home');
    expect(document.querySelector('#pf-download-vera-btn')).not.toBeNull();
    expect(document.querySelector('#pf-pick-ra2-btn')).not.toBeNull();
    expect(document.querySelector('#preflight-setup-banner')?.textContent).toContain('ra2md.mix');
    document.querySelector<HTMLButtonElement>('[data-go="skirmish"]')!.click();
    expect(app.state.subTab).toBe('skirmish');
    expect(playPreferences().lastPage).toBe('skirmish');
    expect(document.querySelector('#pf-pick-ra2-btn')).not.toBeNull();
  });

  it('applies, saves and restores rule presets without changing the map, roster or campaign', async () => {
    await loadMatchDefaults();
    app.setTopSection('skirmish');
    const sk = app.state.skirmish;
    const map = sk.mapPath;
    const roster = sk.seats;
    const open = () => document.getElementById('sk-presets')!.click();
    open();
    document.querySelector<HTMLButtonElement>('[data-choose="1"]')!.click();
    await flushAsync();
    expect(sk).toMatchObject({ credits: 30000, unitCount: 15, superweapons: true });
    open();
    const input = document.getElementById('preset-name') as HTMLInputElement;
    input.value = 'Weekend <b> match';
    input.form!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    expect(app.state.skirmishPresets[0].name).toBe(input.value);
    expect(document.querySelector('[data-choose="3"] b')).toBeNull();
    document.querySelector<HTMLButtonElement>('[data-defaults]')!.click();
    await flushAsync();
    expect(sk).toMatchObject({ credits: 10000, gameSpeed: 3, superweapons: false });
    open();
    document.querySelector<HTMLButtonElement>('[data-choose="3"]')!.click();
    await flushAsync();
    expect(sk.credits).toBe(30000);
    expect(sk.mapPath).toBe(map);
    expect(sk.seats).toEqual(roster);
    expect(app.state.campaign).toMatchObject({ gameSpeed: 8, difficulty: 2 });
  });

  it('shares a pending read and ignores replies superseded by Apply or an installation change', async () => {
    let finish!: (value: GameOptions) => void;
    vi.mocked(gameOptions).mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
    const first = loadMatchDefaults();
    expect(loadMatchDefaults()).toBe(first);
    acceptMatchDefaults(target, profile(0, 0));
    finish(profile(1, 1));
    await first;
    expect(currentDefaults()).toMatchObject({ gameSpeed: 0, difficulty: 0 });
    app.state.engine.ra2Dir = '/other';
    expect(currentDefaults()).toBeNull();
    acceptMatchDefaults(target, profile(1, 2));
    expect(currentDefaults()).toBeNull();
  });

  it('refreshes capabilities without changing saved speeds', async () => {
    await loadMatchDefaults();
    vi.mocked(gameOptions).mockResolvedValue(profile(2, 1));
    await loadMatchDefaults(true);
    expect(currentDefaults()?.gameSpeed).toBe(2);
    expect(skirmishSpeed()).toBe(8);
    vi.mocked(gameOptions).mockRejectedValueOnce('Cannot read game options');
    await loadMatchDefaults(true);
    expect(skirmishSpeed()).toBe(8);
  });

  it('supports the first options API and preserves setup for engines without Game Options', async () => {
    hydrateSkirmishSetup({ ...buildSavedSkirmishSetup(), gameSpeed: 5 });
    vi.mocked(gameOptions).mockRejectedValueOnce('Error: Invalid options request').mockResolvedValueOnce({
      ...profile(0, 0), matchDefaults: undefined, rows: [
        { id: 'GameSpeed', label: 'Speed', page: 'Gameplay', kind: 'range', value: 6 },
        { id: 'Difficulty', label: 'Difficulty', page: 'Gameplay', kind: 'range', value: 0 },
      ],
    });
    await loadMatchDefaults();
    expect(currentDefaults()).toMatchObject({ gameSpeed: 8, difficulty: 0 });
    forgetMatchDefaults();
    vi.mocked(gameOptions).mockRejectedValueOnce('OPTIONS_UNSUPPORTED');
    await app.triggerRealSkirmishLaunch();
    expect(mocks.launchSkirmish).toHaveBeenCalledWith(expect.objectContaining({ gameSpeed: 5 }));
  });

  it('seeds only a new custom room, preserves a host edit on reopen and never publishes as a guest', async () => {
    await loadMatchDefaults();
    app.state.online.nickname = 'Local';
    app.state.online.connected = true;
    mocks.probeRoomMap.mockResolvedValue({
      mapFileName: 'heck.map', displayName: 'Heck', sourceSha256: 'a'.repeat(64),
      effectiveDigest: 'b'.repeat(64), byteLength: 1024, maxStartWaypoints: 8,
      version: '0.5.0', rulesDigest: 'c'.repeat(64),
    });
    const enter = (sequence: number, kind: string, host: string, flags = 0) => {
      app.applyLobbyEvents({
        cursor: sequence, events: [{ sequence, kind, payload: {
          channel: { id: 'room1', name: 'Test', kind: 41, max_users: 4, game_flags: flags },
          members: [{ player_id: 'p1', name: host, flags: 1 }],
        } }],
      });
    };
    app.state.hostRules = roomPreferences({ speed: '90 FPS (VERA)' });
    enter(6101, 'created', 'Local');
    await flushAsync();
    expect(app.state.activeRoom.options.speed).toBe('90 FPS (VERA)');
    expect(app.state.online.room.hostOptions).toMatchObject({ launch: { options: { game_speed: 8 } } });
    choose('room-speed-sel', '12 FPS');
    await flushAsync();
    expect(app.state.activeRoom.options.speed).toBe('12 FPS');
    acceptMatchDefaults(target, profile(0, 0));
    enter(6102, 'room_reopened', 'Local');
    await flushAsync();
    expect(app.state.activeRoom.options.speed).toBe('12 FPS');
    expect(app.state.online.room.hostOptions).toMatchObject({ launch: { options: { game_speed: 5 } } });
    const hostOptions = app.state.online.room.hostOptions;
    mocks.sendLobbyCommand.mockClear();
    enter(6103, 'joined', 'Host');
    app.state.activeRoom.options.speed = '20 FPS';
    app.applyLobbyEvents({
      cursor: 6104, events: [{ sequence: 6104, kind: 'options', payload: { revision: 1, options: hostOptions } }],
    });
    await flushAsync();
    expect(app.state.activeRoom.options.speed).toBe('12 FPS');
    expect(select('room-speed-sel').disabled).toBe(true);
    expect(mocks.sendLobbyCommand).not.toHaveBeenCalledWith('options', expect.anything());
    expect(app.state.hostRules.speed).toBe('12 FPS');
    enter(6105, 'created', 'Local');
    expect(app.state.activeRoom.options.speed).toBe('12 FPS');
    app.state.activeRoom.options.speed = '60 FPS (Fast)';
    acceptMatchDefaults(target, profile(6, 2));
    enter(6106, 'created', 'Local', 0x1800);
    expect(app.state.activeRoom.options.speed).toBe('60 FPS (Fast)');
    expect(app.state.hostRules.speed).toBe('12 FPS');
  });

  it('round-trips every host speed including the slowest two', () => {
    for (const speed of [0, 1, 2, 3, 4, 5, 6, 8]) {
      expect(speedLabelToCode(speedCodeToLabel(speed))).toBe(speed);
    }
  });
});
