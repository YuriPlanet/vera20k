import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import type { HdMapPreview, LocalMapEntry, ProbeResult } from '../backend/tauriBridge';
import { installCustomSelects } from '../features/customSelect';
import { STOCK_ROOM_MODES } from '../state/catalog';
import { roomStartOwners } from '../features/teamTools';
import { setActiveRoomGameMode } from '../ui/rosterAndLobbyFormat';
import {
  buildLaunchAiControllerFields,
  detectRoomEdition,
  extractAiSeatMetadataBySlot,
  extractPreservedHostRules,
  getAvailableOnlineModesForEdition,
  isSafeBareLogicalMapName,
  normalizeUpgradeCrateLimit,
  resolveOnlineGameModeForEdition,
  seatCreditsFor,
} from '../features/onlineCompat';
import {
  assertNoDuplicateIds, flushAsync, mocks, mountFreshDom, resetLauncherState, sampleProbe,
  type LauncherTestApp,
} from './helpers/launcherHarness';

vi.mock('../backend/tauriBridge', async () => (await import('./helpers/launcherHarness')).mocks);
vi.mock('../earth/spinningEarth', async () => {
  const { mockEarthCtrl } = await import('./helpers/launcherHarness');
  return { initSpinningEarth: vi.fn(() => mockEarthCtrl) };
});

let app: LauncherTestApp;

beforeAll(async () => {
  (window as unknown as { __VERA_DISABLE_AUTOBOOT__?: boolean }).__VERA_DISABLE_AUTOBOOT__ = true;
  mountFreshDom();
  const mod = await import('../main');
  app = mod.__test;
});

beforeEach(() => {
  resetLauncherState(app);
});

afterEach(() => {
  app.stopTelemetryPoll();
});

describe('Rejoining after a restart', () => {
  const matchId = '44444444-5555-6666-7777-888888888888';
  const button = () => document.querySelector<HTMLButtonElement>('#lobby-resume-match-btn');

  beforeEach(() => {
    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.detectInstall.mockResolvedValue({
      veraBin: '/game/vera20k', ra2Dir: '/game/ra2', ra2Valid: true, platform: 'macos',
      isAppBundle: false, veraDataDir: '/game',
    });
    mocks.fetchRejoinOffer.mockResolvedValue({ matchId, mapName: 'Ice Lake', expiresEpochMs: Date.now() + 300000 });
  });

  it('opens Online before signing in and retries a temporary failure without creating another player', async () => {
    mocks.rejoinSavedMatch.mockRejectedValueOnce(new Error('Network unavailable'));
    await app.boot();
    expect(app.state.subTab).toBe('lobbies');
    expect(document.getElementById('vera-online-login-screen')).not.toBeNull();
    expect(button()?.textContent).toContain('Reconnect to Match');
    button()!.click();
    expect(button()?.disabled).toBe(true);
    await flushAsync();
    expect(button()?.disabled).toBe(false);
    button()!.click();
    await flushAsync();
    expect(mocks.rejoinSavedMatch).toHaveBeenCalledTimes(2);
    expect(mocks.rejoinSavedMatch).toHaveBeenCalledWith('/game/vera20k', '/game/ra2', matchId);
    expect(mocks.signInLobby).not.toHaveBeenCalled();
    expect(mocks.resumeOnlineMatch).not.toHaveBeenCalled();
    expect(app.state.online.room.activeMatchId).toBe(matchId);
    expect(button()).toBeNull();
  });

  it('finds a crash after the launcher was restarted with the game still running', async () => {
    mocks.fetchRejoinOffer.mockResolvedValueOnce(null);
    await app.boot();
    expect(button()).toBeNull();
    app.setTopSection('multiplayer', 'lobbies');
    await flushAsync();
    expect(button()).not.toBeNull();
  });

  it('returns a recovered Quick Match to the public lobby', async () => {
    await app.boot();
    button()!.click();
    await flushAsync();
    app.state.online.connected = true;
    app.handleEngineExit({
      mode: 'online', result: 'won', exitCode: 10, pid: 8888, label: 'Ice Lake',
      durationSeconds: 90, frames: 700, reason: null, failure: null, rulesParts: null,
      watch: false, logTail: null, runDir: '/tmp/run',
    });
    await flushAsync();
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('join', { channel: 'Lob_41_2', key: '' });
  });

  it('uses the saved custom game settings when the returning host has lost a player', async () => {
    mocks.rejoinSavedMatch.mockResolvedValueOnce({
      pid: 8888, backToRoom: true, mapPath: '/maps/ice.map', officialRuleset: null,
      hostOptions: {
        map_metadata: { display_name: 'Ice Lake' },
        launch: {
          mode: { id: 1 }, selected_map_file: 'ice.map', options: { starting_credits: 25000 },
          humans: [{ name: 'Red' }, { name: 'Blue' }],
          opponents: [{ difficulty: 'Easy', country: 1, color_index: 3 }],
        },
      },
    });
    await app.boot();
    button()!.click();
    await flushAsync();
    app.state.online.connected = true;
    app.state.online.nickname = 'Red';
    app.applyLobbyEvents({ cursor: 7, events: [{
      sequence: 7, kind: 'room_reopened',
      payload: { channel: { name: 'Ice', kind: 41, max_users: 4 }, members: [{ name: 'Red', flags: 1 }] },
    }] });
    expect(app.state.activeRoom.options.credits).toBe(25000);
    expect(app.state.online.room.localMapPath).toBe('/maps/ice.map');
    expect(app.state.activeRoom.seats.filter((s) => s.isAi)).toHaveLength(1);
    expect(app.state.activeRoom.seats.some((s) => s.name === 'Blue')).toBe(false);
    await flushAsync();
  });

  it('hides the offer if the server no longer holds the place', async () => {
    await app.boot();
    mocks.rejoinSavedMatch.mockRejectedValueOnce(new Error('unknown_match'));
    mocks.fetchRejoinOffer.mockResolvedValue(null);
    button()!.click();
    await flushAsync();
    expect(button()).toBeNull();
    expect(mocks.signInLobby).not.toHaveBeenCalled();
  });

  it('dismisses only the displayed match', async () => {
    await app.boot();
    document.getElementById('lobby-dismiss-resume-btn')!.click();
    expect(mocks.forgetRejoin).toHaveBeenCalledWith(matchId);
    expect(button()).toBeNull();
  });

  let sequence = 71;
  const room = (kind: string, name: string, channelKind = 41) =>
    app.applyLobbyEvents({ cursor: ++sequence, events: [{
      sequence, kind,
      payload: { channel: { id: name, name, kind: channelKind, max_users: 4 }, members: [{ name: 'Red', flags: 1 }] },
    }] });
  const play = () => {
    resetLauncherState(app);
    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.fetchRejoinOffer.mockResolvedValue({ matchId, mapName: 'Ice Lake', expiresEpochMs: Date.now() + 300000 });
    mocks.forgetRejoin.mockClear();
    app.state.online.connected = true;
    app.state.online.nickname = 'Red';
    room('joined', 'Ice');
    app.state.online.room.activeMatchId = matchId;
    app.state.online.resumableMatch = {
      matchId, gameStarted: {}, hostOptions: {}, pings: [20, 30], pingsConfirmed: true,
      mapPath: null, mapName: 'Ice Lake', backToRoom: true, tournament: 0,
    };
  };
  const leaveForNow = () =>
    app.handleEngineExit({
      mode: 'online', result: 'quit', exitCode: 0, pid: 8888, label: 'Ice Lake', canReturn: true,
      durationSeconds: 90, frames: 700, reason: null, failure: null, rulesParts: null,
      watch: false, logTail: null, runDir: '/tmp/run',
    });

  it('offers the way back to a player who left for now until the match is over or they play elsewhere', async () => {
    for (const [next, stays] of [
      [() => room('joined', 'Lob_41_2'), true],
      [() => room('joined', 'Ice'), true],
      [() => room('room_reopened', 'Ice'), false],
      [() => room('joined', 'Other'), false],
      [() => room('created', 'Mine'), false],
      [() => {
        app.state.qm.searching = app.state.online.qm.asked = true;
        app.state.online.qm.cancelled = false;
        room('joined', 'Lob_40_0', 0);
      }, false],
    ] as const) {
      play();
      leaveForNow();
      expect(document.getElementById('toast-root')?.textContent).toContain('The computer plays your base');
      expect(app.state.online.resumableMatch).toBeNull();
      expect(await app.refreshRejoinOffer()).toBe(true);
      app.renderAll();
      expect(document.getElementById('room-resume-match-btn')?.textContent).toContain('Reconnect to Match');
      next();
      await flushAsync();
      app.renderAll();
      expect(Boolean(app.state.online.rejoinOffer)).toBe(stays);
      expect(Boolean(document.getElementById('room-resume-match-btn'))).toBe(stays);
      expect(mocks.forgetRejoin).toHaveBeenCalledTimes(stays ? 0 : 1);
    }
  });

  it('offers no way back to a match that ended before the launcher knew of the offer', async () => {
    for (const order of ['before the game closed', 'while the launcher read the offer']) {
      play();
      let found: Promise<boolean>;
      if (order === 'before the game closed') {
        room('room_reopened', 'Ice');
        leaveForNow();
        found = app.refreshRejoinOffer();
      } else {
        leaveForNow();
        found = app.refreshRejoinOffer();
        room('room_reopened', 'Ice');
      }
      expect(await found, order).toBe(false);
      expect(app.state.online.rejoinOffer, order).toBeNull();
      expect(mocks.forgetRejoin, order).toHaveBeenCalledWith(matchId);
    }
    // The next match in the room has a way back of its own.
    app.state.online.room.activeMatchId = 'next';
    mocks.fetchRejoinOffer.mockResolvedValueOnce({ matchId: 'next', mapName: 'Ice Lake', expiresEpochMs: Date.now() + 300000 });
    leaveForNow();
    expect(await app.refreshRejoinOffer()).toBe(true);
  });

  it('does not offer a stale game', async () => {
    mocks.fetchRejoinOffer.mockResolvedValue({ matchId, mapName: 'Ice Lake', expiresEpochMs: Date.now() - 1 });
    await app.boot();
    app.setTopSection('multiplayer', 'lobbies');
    expect(button()).toBeNull();
  });
});

describe('Host room settings', () => {
  const accepted = { launch: { selected_map_file: 'old.map' } };
  const probe = {
    mapFileName: 'duel.map', displayName: 'Duel', maxStartWaypoints: 2, byteLength: 1024,
    sourceSha256: 'a'.repeat(64), effectiveDigest: 'b'.repeat(64), mapDigest: 'test',
    version: '0.5.2', rulesDigest: 'c'.repeat(64), officialRulesVersion: '', officialRulesDigest: '',
  };

  beforeEach(() => {
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.online.connected = true;
    Object.assign(app.state.engine, { veraBin: '/bin/vera20k', ra2Dir: '/game' });
    Object.assign(app.state.online.room, {
      inRoom: true, isHost: true, channelId: 'room-a', hostOptions: accepted, localMapPath: '/maps/duel.map',
      officialMapFileName: null, officialRuleset: null, localMapProbe: probe, localMapProbeModeId: 1,
      startPending: false,
    });
    const r = app.state.activeRoom;
    r.seats = r.seats.slice(0, 3);
    r.seats.forEach((s) => { s.start = 0; });
    r.teamsCount = 0;
  });

  it('holds settings and uploads until the map has been probed', async () => {
    const rm = app.state.online.room;
    app.state.activeRoom.seats.pop();
    rm.localMapProbe = null;
    rm.localMapPath = null;
    await app.publishHostOptions(true);
    expect(mocks.probeRoomMap).not.toHaveBeenCalled();
    rm.localMapPath = '/maps/duel.map';
    mocks.probeRoomMap.mockResolvedValueOnce({ ...probe, byteLength: 0 });
    await app.publishHostOptions(true);
    expect(rm.localMapProbe).toBeNull();
    app.state.engine.veraBin = null;
    await app.publishHostOptions(true);
    expect(mocks.sendLobbyCommand).not.toHaveBeenCalled();
    expect(mocks.uploadRoomMap).not.toHaveBeenCalled();
    expect(rm.hostOptions).toBe(accepted);
    expect(document.getElementById('toast-root')?.textContent).toContain('Choose a valid map');
    app.state.engine.veraBin = '/bin/vera20k';
    mocks.probeRoomMap.mockResolvedValueOnce(probe);
    await app.publishHostOptions();
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('options', expect.anything());
  });

  it('counts AI separately and blocks starting stale settings until the roster fits', async () => {
    const r = app.state.activeRoom;
    r.modeId = 2;
    app.state.online.room.localMapProbeModeId = 2;
    r.seats[2].isAi = true;
    r.seats[0].start = r.seats[2].start = 1;
    await app.publishHostOptions(true);
    await app.startOnlineRoomMatch();
    expect(mocks.sendLobbyCommand).not.toHaveBeenCalled();
    expect(app.state.online.room.hostOptions).toBe(accepted);
    expect(document.getElementById('toast-root')?.textContent).toContain('Need 3 starts (map has 2)');
    expect(mocks.uploadRoomMap).not.toHaveBeenCalled();
    r.seats[1].start = 1;
    await app.publishHostOptions(false);
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('options', expect.anything());
    expect(mocks.uploadRoomMap).toHaveBeenCalledWith('/maps/duel.map');
    await app.publishHostOptions(false);
    expect(mocks.uploadRoomMap).toHaveBeenCalledTimes(1);
  });

  it.each(['room', 'map'])('does not carry a deferred upload into a different %s', async (change) => {
    const rm = app.state.online.room;
    await app.publishHostOptions(true);
    expect(mocks.sendLobbyCommand).not.toHaveBeenCalled();
    app.state.activeRoom.seats.pop();
    if (change === 'room') rm.channelId = 'room-b';
    else {
      rm.localMapPath = '/maps/ice.map';
      rm.localMapProbe = null;
      mocks.probeRoomMap.mockResolvedValueOnce({ ...probe, mapFileName: 'ice.map' });
    }
    await app.publishHostOptions(false);
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('options', expect.anything());
    expect(mocks.uploadRoomMap).not.toHaveBeenCalled();
  });

  it('shows a failed map upload and sends it again on Retry or with the next settings', async () => {
    const rm = app.state.online.room;
    app.state.activeRoom.seats.pop();
    app.openActiveRoom();
    const retry = () => document.getElementById('room-retry-upload-btn');
    mocks.sendLobbyCommand.mockClear();
    mocks.uploadRoomMap.mockClear();
    mocks.uploadRoomMap.mockRejectedValueOnce(new Error('Lobby offline'));
    await app.publishHostOptions(true);
    expect(document.getElementById('toast-root')?.textContent).toContain('Map upload failed: Error: Lobby offline');
    expect(rm.mapUploading).toBe(false);
    expect(retry()).not.toBeNull();

    mocks.uploadRoomMap.mockRejectedValueOnce(new Error('Still offline'));
    retry()!.click();
    await flushAsync();
    expect(mocks.uploadRoomMap).toHaveBeenCalledTimes(2);
    expect(retry()).not.toBeNull();

    // Settings the lobby accepts carry the missing map along, without being asked to.
    await app.publishHostOptions(false);
    expect(mocks.uploadRoomMap).toHaveBeenCalledTimes(3);
    expect(retry()).toBeNull();
    await app.publishHostOptions(false);
    expect(mocks.uploadRoomMap).toHaveBeenCalledTimes(3);
  });

  it('says nothing about an upload that another map replaced', async () => {
    const rm = app.state.online.room;
    app.state.activeRoom.seats.pop();
    document.getElementById('toast-root')?.replaceChildren();
    mocks.uploadRoomMap.mockImplementationOnce(async () => {
      rm.localMapPath = '/maps/ice.map';
      throw new Error('The selected map changed. (map_changed)');
    });
    await app.publishHostOptions(true);
    expect(document.getElementById('toast-root')?.textContent ?? '').not.toContain('Map upload failed');
    expect(rm.mapUploadFailed).toBeNull();
  });

  describe('starting', () => {
    const matchId = '99999999-2222-3333-4444-555555555555';
    let sequence = 70_000;
    const sentOptions = () => (mocks.sendLobbyCommand.mock.calls as unknown as [string, any][])
      .filter(([operation]) => operation === 'options')
      .map(([, payload]) => payload.options);
    /** Holds back the reply to the next command until it is called with that reply. */
    const slowReply = () => {
      let arrive!: (reply: any) => void;
      mocks.sendLobbyCommand.mockReturnValueOnce(new Promise((resolve) => { arrive = resolve; }));
      return arrive;
    };
    const event = (kind: string, payload: Record<string, unknown>) =>
      app.applyLobbyEvents({ cursor: ++sequence, events: [{ sequence, kind, payload }] });
    const toasts = () => document.getElementById('toast-root')?.textContent ?? '';
    /** The room's settings as the lobby announces them. */
    const settings = (revision: number) => ({
      revision,
      options: {
        launch: {
          selected_map_file: 'duel.map',
          mode: { id: app.state.activeRoom.modeId },
          humans: [{ name: 'Halvor', slot: { color_index: 0 } }, { name: 'Tanya', slot: { color_index: 1 } }],
        },
        map_metadata: { source_sha256: probe.sourceSha256, effective_digest: probe.effectiveDigest },
      },
    });
    const tanyaIsReady = (revision: number) => {
      event('map_status', { from: 'Tanya', status: 1, revision });
      event('ready', { from: 'Tanya', ready: true, revision });
    };
    const refusal = 'The room changed. Accept the settings again. (stale_revision)';

    beforeEach(() => {
      const r = app.state.activeRoom;
      r.seats = r.seats.slice(0, 2);
      Object.assign(r.seats[0], { name: 'Halvor', isHost: true, isMe: true, country: 'America', colorRandom: false });
      Object.assign(r.seats[1], { name: 'Tanya', isHost: false, isMe: false, isAi: false, country: 'Russia', colorRandom: false });
      r.spectators = [];
      app.state.online.nickname = 'Halvor';
      app.state.online.resumableMatch = null;
      app.state.engine.running = null;
      Object.assign(app.state.online.room, {
        hostName: 'Halvor', channelName: 'Test room', activeMatchId: null, isQuickMatch: false, tournament: null,
        members: [
          { name: 'Halvor', flags: 1, player_id: 'Halvor' },
          { name: 'Tanya', flags: 0, player_id: 'Tanya' },
        ],
        autoReady: true, localSync: null, mapStatusMap: { Halvor: 1, Tanya: 1 }, readyMap: { Halvor: true },
      });
      app.state.online.room.compatibility.clear();
      document.getElementById('toast-root')?.replaceChildren();
      mocks.sendLobbyCommand.mockClear();
      mocks.launchOnlineMatch.mockClear();
    });

    afterEach(() => {
      app.state.online.room.activeMatchId = null;
      app.state.online.room.isQuickMatch = false;
      app.state.online.resumableMatch = null;
      app.state.engine.running = null;
      app.closeModal();
    });

    it.each([null, 'syncing'] as const)('reports the new rules even when room options do not change (previous sync %s)', async (sync) => {
      const rm = app.state.online.room;
      event('options', settings(7));
      await vi.waitFor(() => expect(rm.readyMap.Halvor).toBe(true));
      tanyaIsReady(7);
      rm.localSync = sync;
      mocks.sendLobbyCommand.mockClear();
      const digest = 'd'.repeat(64);
      mocks.probeRoomMap.mockResolvedValueOnce({ ...probe, rulesDigest: digest });
      app.state.localMods = { modsDir: '/mods', available: true, mods: [{
        folder: 'Winter', title: 'Winter', version: '1', description: '', path: '/mods/Winter', requiresAres: false,
      }] };
      app.openActiveRoom();
      const picker = document.querySelector<HTMLSelectElement>('#play-mod')!;
      picker.value = 'Winter';
      picker.dispatchEvent(new Event('change', { bubbles: true }));
      await vi.waitFor(() => expect(mocks.sendLobbyCommand).toHaveBeenCalledWith(
        'map_status', expect.objectContaining({ revision: 7, rules_digest: digest })
      ));
      expect(mocks.sendLobbyCommand).toHaveBeenCalledWith(
        'ready', expect.objectContaining({ revision: 7, rules_digest: digest, ready: true })
      );
      expect(rm.localSync).toBeNull();
      expect(rm.readyMap).toMatchObject({ Halvor: true, Tanya: true });
    });

    it('waits for every launcher to report ready, and asks for a report it missed', async () => {
      app.state.online.room.revision = 7;
      await app.startOnlineRoomMatch();
      expect(toasts()).toContain('Wait for all players to ready up');
      mocks.sendLobbyCommand.mockImplementationOnce(async () => {
        tanyaIsReady(7);
        return { events: [] };
      });
      await app.startOnlineRoomMatch();
      expect(mocks.sendLobbyCommand.mock.calls).toEqual([['ping', {}], ['ping', {}]]);
      await app.startOnlineRoomMatch();
      expect(mocks.sendLobbyCommand).toHaveBeenLastCalledWith('start', expect.anything());
    });

    it('leaves an announced mismatch to the lobby, which never says when it is fixed', async () => {
      const rm = app.state.online.room;
      rm.readyMap.Tanya = true;
      rm.compatibility.set('Tanya', 'rulesMismatch');
      await app.startOnlineRoomMatch();
      expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('start', expect.anything());
    });

    it('catches up with a room that changed unheard, and starts on the next click', async () => {
      const rm = app.state.online.room;
      rm.revision = 7;
      rm.readyMap.Tanya = true;
      // The native half reads the missed news before it passes a refusal on.
      mocks.sendLobbyCommand.mockImplementationOnce(async () => {
        event('options', settings(8));
        throw refusal;
      });
      await app.startOnlineRoomMatch();
      expect(mocks.sendLobbyCommand).toHaveBeenNthCalledWith(1, 'start', expect.objectContaining({ revision: 7 }));
      expect(toasts()).toBe('The room just changed. Click Start again once everyone is ready.');
      await vi.waitFor(() => expect(rm.readyMap.Halvor).toBe(true));
      tanyaIsReady(8);
      await app.startOnlineRoomMatch();
      expect(mocks.sendLobbyCommand).toHaveBeenLastCalledWith('start', expect.objectContaining({ revision: 8 }));
    });

    it('starts a Quick Match by itself once it has caught up', async () => {
      const rm = app.state.online.room;
      Object.assign(rm, { isQuickMatch: true, revision: 7, readyMap: { Halvor: true, Tanya: true } });
      const starts = () => mocks.sendLobbyCommand.mock.calls.filter(([operation]) => operation === 'start');
      mocks.sendLobbyCommand.mockImplementation(async (operation) => {
        if (operation !== 'start') return { events: [] };
        if (starts().length === 1) {
          event('options', settings(8));
          await vi.waitFor(() => expect(rm.readyMap.Halvor).toBe(true));
          tanyaIsReady(8);
        }
        throw refusal;
      });
      tanyaIsReady(7);
      await vi.waitFor(() => expect(toasts()).toBe(refusal));
      // The second refusal brought nothing new, so there is no third start.
      expect(starts().map(([, start]) => (start as { revision: number }).revision)).toEqual([7, 8]);
    });

    it.each([
      ['room_reopened', false],
      ['room_reopened', true],
      ['member_left', false],
    ])('reports on the settings that come with %s, which the lobby does not send again (Start clicked at once: %s)', async (kind, early) => {
      const rm = app.state.online.room;
      const members = rm.members;
      rm.members = [...members, { name: 'Kai', flags: 0, player_id: 'Kai' }];
      sequence += 2;
      app.applyLobbyEvents({
        cursor: sequence,
        events: [
          { sequence: sequence - 1, kind, payload: { name: 'Kai', channel: { name: 'Test room', kind: 41, max_users: 4 }, members } },
          { sequence, kind: 'options', payload: settings(9) },
        ],
      });
      if (early) await app.startOnlineRoomMatch();
      await vi.waitFor(() => expect(rm.readyMap.Halvor).toBe(true));
      const sent = mocks.sendLobbyCommand.mock.calls.map(([operation]) => operation).filter((name) => name !== 'ladder');
      expect(sent).toEqual([...(early ? ['options', 'options'] : ['options']), 'map_status', 'ready']);
      expect(mocks.sendLobbyCommand).toHaveBeenLastCalledWith('ready', expect.objectContaining({ ready: true, revision: 9 }));
      tanyaIsReady(9);
      await app.startOnlineRoomMatch();
      expect(mocks.sendLobbyCommand).toHaveBeenLastCalledWith('start', expect.objectContaining({ revision: 9 }));
    });

    it('keeps the newest settings when older ones arrive after them, also those of the last room', async () => {
      const rm = app.state.online.room;
      const late = (number: number, revision: number) =>
        app.applyLobbyEvents({ cursor: sequence, events: [{ sequence: number, kind: 'options', payload: settings(revision) }] });
      const overtaken = ++sequence;
      event('options', settings(9));
      late(overtaken, 8);
      await vi.waitFor(() => expect(rm.readyMap.Halvor).toBe(true));
      expect(rm.revision).toBe(9);
      expect(mocks.sendLobbyCommand).not.toHaveBeenCalledWith(expect.anything(), expect.objectContaining({ revision: 8 }));
      // The room changes once more, and the player leaves it without having heard.
      const unheard = ++sequence;
      event('created', { channel: { name: 'Next room', kind: 41, max_users: 4 }, members: rm.members });
      late(unheard, 10);
      expect(rm.revision).toBe(0);
      mocks.sendLobbyCommand.mockClear();
      await app.publishHostOptions(false);
      await flushAsync();
      expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('options', expect.anything());
      expect(mocks.sendLobbyCommand).not.toHaveBeenCalledWith('map_status', expect.anything());
      event('options', settings(1));
      expect(rm.revision).toBe(1);
      await vi.waitFor(() => expect(rm.readyMap.Halvor).toBe(true));
    });

    it.each([true, false])('opens the room the player is in when they choose to spectate it (host: %s)', async (isHost) => {
      Object.assign(app.state.online.room, { inRoom: true, isHost, channelId: 'test-room' });
      app.state.online.liveChannels = [{ id: 'test-room', name: 'Test room', kind: 41, users: 2, max_users: 4 }] as any;
      app.state.subTab = 'lobbies';
      mocks.joinLobbyRoom.mockClear();
      app.joinAsSpectator('test-room');
      await flushAsync();
      expect(app.state.subTab).toBe('room');
      expect(mocks.joinLobbyRoom).not.toHaveBeenCalled();
      const choices = mocks.sendLobbyCommand.mock.calls.filter(([operation]) => operation === 'choices').map(([, choice]) => choice);
      expect(choices).toEqual(isHost ? [] : [expect.objectContaining({ observer: true })]);
      app.state.online.liveChannels = [];
    });

    it('sends settings that never reached the lobby before a start', async () => {
      app.state.online.room.readyMap.Tanya = true;
      let accept!: (reply: { events: never[] }) => void;
      mocks.sendLobbyCommand.mockReturnValueOnce(new Promise((resolve) => { accept = resolve; }));
      const older = app.publishHostOptions(false);
      await flushAsync();
      mocks.sendLobbyCommand.mockRejectedValueOnce('Lobby offline');
      const newer = app.publishHostOptions(false);
      accept({ events: [] });
      await older;
      await newer;
      mocks.sendLobbyCommand.mockClear();
      document.getElementById('toast-root')?.replaceChildren();
      await app.startOnlineRoomMatch();
      expect(mocks.sendLobbyCommand.mock.calls.map(([operation]) => operation)).toEqual(['options']);
      expect(toasts()).toBe('The room just changed. Click Start again once everyone is ready.');
      await app.startOnlineRoomMatch();
      expect(mocks.sendLobbyCommand).toHaveBeenLastCalledWith('start', expect.anything());
    });

    it('sends settings one after another', async () => {
      const rm = app.state.online.room;
      const sent = () => sentOptions().map(({ launch }) => launch.options.unit_count);
      const publish = async (unitCount: number) => {
        app.state.activeRoom.options.unitCount = unitCount;
        const published = app.publishHostOptions(false);
        await flushAsync();
        return { published };
      };
      const publishSlowly = async (unitCount: number) => {
        const arrive = slowReply();
        return { ...(await publish(unitCount)), arrive: (reply: unknown = { events: [] }) => arrive(reply) };
      };

      const first = await publishSlowly(1);
      const second = await publishSlowly(2);
      const third = await publish(3);
      expect(sent()).toEqual([1]);
      first.arrive();
      await first.published;
      await flushAsync();
      expect(sent()).toEqual([1, 2]);
      second.arrive();
      await third.published;
      expect(sent()).toEqual([1, 2, 3]);
      expect(rm.unpublished).toBeNull();

      // A lost request holds up the next settings for a few seconds at most.
      const lost = await publishSlowly(4);
      vi.useFakeTimers({ toFake: ['setTimeout'] });
      app.state.activeRoom.options.unitCount = 5;
      const fifth = app.publishHostOptions(false);
      await vi.advanceTimersByTimeAsync(2900);
      expect(sent()).toEqual([1, 2, 3, 4]);
      await vi.advanceTimersByTimeAsync(200);
      vi.useRealTimers();
      await fifth;
      expect(sent()).toEqual([1, 2, 3, 4, 5]);
      // By now the host need not hear that it failed.
      lost.arrive(Promise.reject('Lobby offline'));
      await lost.published;
      expect(toasts()).toBe('');

      // Once another player hosts, what waited stays here.
      const last = await publishSlowly(6);
      const waiting = await publish(7);
      rm.isHost = false;
      last.arrive();
      await waiting.published;
      expect(sent()).toEqual([1, 2, 3, 4, 5, 6]);
      expect(rm.unpublished).not.toBeNull();
    });

    it('keeps what the host has changed since when older settings come back', async () => {
      const { options } = app.state.activeRoom;
      let revision = app.state.online.room.revision;
      const comesBack = (settings: unknown) => ({
        cursor: ++sequence,
        events: [{ sequence, kind: 'options', payload: { revision: ++revision, options: settings } }],
      });
      const change = async (setting: Partial<typeof options>) => {
        Object.assign(options, setting);
        void app.publishHostOptions(false);
        await flushAsync();
      };
      const first = slowReply();
      await change({ unitCount: 3 });
      await change({ techLevel: 4 });
      first(comesBack(sentOptions()[0]));
      await flushAsync();
      const last = slowReply();
      await change({ credits: 5000 });
      expect(sentOptions().map(({ launch }) => launch.options)).toMatchObject([
        { unit_count: 3 },
        { unit_count: 3, tech_level: 4 },
        { unit_count: 3, tech_level: 4, starting_credits: 5000 },
      ]);
      // With nothing left to send, the page takes over what the lobby has.
      app.applyLobbyEvents(comesBack(sentOptions()[0]));
      expect(options.techLevel).toBe(sentOptions()[0].launch.options.tech_level);
      last({ events: [] });
    });

    it.each([
      'the reply to older settings arrives during its check',
      'a report on older settings is under way',
      'someone has just joined, so the room is told nothing',
    ])('keeps the map the host picks when %s', async (moment) => {
      const rm = app.state.online.room;
      const ice = { ...probe, mapFileName: 'ice.map', sourceSha256: 'd'.repeat(64) };
      let checked!: (map: typeof ice) => void;
      let found = (_map: { path: string }) => {};
      mocks.downloadRoomMap.mockImplementation(() => new Promise((resolve) => { found = resolve; }));
      const reply = moment.startsWith('the reply') ? slowReply() : null;
      if (reply) void app.publishHostOptions(false);
      else {
        rm.localMapProbe = null;
        event('options', settings(8));
      }
      await flushAsync();

      rm.localMapPath = '/maps/ice.map';
      rm.localMapProbe = null;
      mocks.probeRoomMap.mockReturnValueOnce(new Promise((resolve) => { checked = resolve; }));
      const picked = app.publishHostOptions(true);
      reply?.({ cursor: ++sequence, events: [{ sequence, kind: 'options', payload: settings(8) }] });
      await flushAsync();
      if (!moment.startsWith('someone')) found({ path: '/maps/duel.map' });
      await flushAsync();
      checked(ice);
      await picked;
      found({ path: '/maps/duel.map' });
      await flushAsync();
      expect(sentOptions().at(-1).launch.selected_map_file).toBe('ice.map');
      expect(mocks.uploadRoomMap).toHaveBeenLastCalledWith('/maps/ice.map');
      expect(rm.localMapPath).toBe('/maps/ice.map');
      expect(rm.localMapProbe).toBe(ice);
      mocks.downloadRoomMap.mockReset();
    });

    it('reports on the map of the room when the host picks it again during a report', async () => {
      app.state.online.room.localMapProbe = null;
      mocks.downloadRoomMap.mockReturnValueOnce(new Promise(() => {}));
      event('options', settings(8));
      await flushAsync();
      mocks.probeRoomMap.mockResolvedValueOnce(probe);
      await app.publishHostOptions(true);
      await flushAsync();
      expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('map_status', expect.objectContaining({ revision: 8, status: 1 }));
    });

    it('answers a choice that was taken back with settings the lobby sends out', async () => {
      const rm = app.state.online.room;
      const seeds = () => sentOptions().map(({ seed }) => seed);
      await app.publishHostOptions(false);
      expect(seeds()).toEqual([rm.seed]);
      const seed = rm.seed;
      const choice = (start_position: unknown) => ({
        sequence: ++sequence, kind: 'choices',
        payload: { from: 'Tanya', row: 1, observer: false, slot: { start_position } },
      });
      const takeBack = async () => {
        app.applyLobbyEvents({ cursor: sequence + 2, events: [choice({ Position: 2 }), choice('Auto')] });
        await flushAsync();
      };
      await takeBack();
      expect(seeds()).toEqual([seed, rm.seed]);
      expect(rm.seed).not.toBe(seed);
      // Both players of a Quick Match draw from the seed of their pairing.
      const paired = rm.seed;
      rm.isQuickMatch = true;
      await takeBack();
      expect(seeds()).toEqual([seed, paired, paired]);
    });

    it('says that the sign-in is lost, and nothing of another start', async () => {
      app.state.online.room.readyMap.Tanya = true;
      mocks.sendLobbyCommand.mockImplementationOnce(async () => {
        // The native half signs out, and then says why.
        for (const error of [null, 'Session cursor expired']) {
          app.applyLobbyStatus({
            connected: false, streamMode: 'offline', lobbyUrl: 'https://lobby.vera20k.org', playerId: null, nickname: null,
            account: false, features: [], motd: null, error,
          });
        }
        throw refusal;
      });
      await app.startOnlineRoomMatch();
      expect(toasts()).toBe('You were signed out. Sign in again to play online.');
    });

    it('lets a host start alone against the computer, but waits for a spectator', async () => {
      const rm = app.state.online.room;
      const r = app.state.activeRoom;
      Object.assign(r.seats[1], { name: 'Brutal AI', isAi: true });
      rm.members = rm.members.slice(0, 1);
      rm.mapStatusMap = { Halvor: 1 };
      await app.startOnlineRoomMatch();
      expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('start', expect.anything());

      rm.startPending = false;
      mocks.sendLobbyCommand.mockClear();
      rm.members = [...rm.members, { name: 'Kai', flags: 0, player_id: 'Kai' }];
      await app.startOnlineRoomMatch();
      expect(mocks.sendLobbyCommand).not.toHaveBeenCalledWith('start', expect.anything());
      r.spectators = [{ ...r.seats[0], id: 'kai', name: 'Kai', isHost: false, isMe: false } as never];
      rm.mapStatusMap.Kai = 1;
      await app.startOnlineRoomMatch();
      expect(mocks.sendLobbyCommand).not.toHaveBeenCalledWith('start', expect.anything());
      rm.readyMap.Kai = true;
      await app.startOnlineRoomMatch();
      expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('start', expect.anything());
    });

    describe('when the game closes early', () => {
      const exit = (over: Record<string, unknown> = {}) =>
        app.handleEngineExit({
          pid: 7778, mode: 'online', label: 'Online', exitCode: 1, result: 'failed', reason: null, failure: null,
          rulesParts: null, durationSeconds: 3, frames: 0, watch: false, logTail: null, runDir: '/tmp/run', ...over,
        });
      const running = (secondsAgo: number) => {
        app.state.engine.running = {
          pid: 7778, mode: 'online', label: 'Online', runDir: '/tmp/run', startedEpochMs: Date.now() - secondsAgo * 1000,
        } as never;
      };
      const start = async () => {
        event('game_started', { match_id: matchId, users: [{ name: 'Halvor' }, { name: 'Tanya' }] });
        await flushAsync();
        running(3);
      };

      it('gives the start back if the match had not begun', async () => {
        await start();
        exit();
        await flushAsync();
        expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('finish', { match_id: matchId, back_to_room: true });
        expect(app.state.online.resumableMatch).toBeNull();
        expect(toasts()).not.toContain('Reconnect to Match');
      });

      it.each([
        ['the lobby confirmed play', async () => {
          event('timing_confirmed', { match_id: matchId, pings: [20, 30] });
        }, {}],
        ['the game kept a record of play', async () => {
          mocks.fetchRejoinOffer.mockResolvedValueOnce({ matchId, mapName: 'Ice', expiresEpochMs: Date.now() + 60_000 });
        }, {}],
        ['that record could not be read', async () => {
          mocks.fetchRejoinOffer.mockRejectedValueOnce(new Error('locked'));
        }, {}],
        ['frames were played', async () => {}, { frames: 900 }],
        // A crash leaves no report, so its frames and play time read as zero.
        ['it crashed long after the start', async () => running(1200), { durationSeconds: 0 }],
        ['its start time is unknown', async () => { app.state.engine.running = null; }, {}],
        ['the lobby confirms play while the record is read', async () => {
          mocks.fetchRejoinOffer.mockImplementationOnce(async () => {
            event('timing_confirmed', { match_id: matchId, pings: [20, 30] });
            return null;
          });
        }, {}],
        ['the player had already come back once', async () => {
          app.state.engine.running = null;
          await app.triggerResumeOnlineMatch();
          running(3);
        }, {}],
      ])('keeps the place in the match if %s', async (_why, arrange, over) => {
        await start();
        await arrange();
        exit(over);
        await flushAsync();
        expect(mocks.sendLobbyCommand).not.toHaveBeenCalledWith('finish', expect.anything());
        expect(app.state.online.resumableMatch?.matchId).toBe(matchId);
        expect(toasts()).toContain('Reconnect to Match');
      });
    });

    it.each([
      ['another player cancelled first', 'No matching active game. (unknown_match)', false],
      ['the lobby could not be reached', 'Lobby command failed: offline', true],
    ])('does not strand a Quick Match player when %s', async (_why, error, waits) => {
      const rm = app.state.online.room;
      rm.isQuickMatch = true;
      mocks.launchOnlineMatch.mockRejectedValueOnce(new Error('Game file is missing'));
      mocks.sendLobbyCommand.mockRejectedValueOnce(new Error(error));
      event('game_started', { match_id: matchId, users: [{ name: 'Halvor' }, { name: 'Tanya' }] });
      await flushAsync();
      expect(rm.inRoom).toBe(waits);
      if (waits) event('start_rejected', { message: 'A player did not connect.' });
      await flushAsync();
      expect(rm.inRoom).toBe(false);
      expect(rm.activeMatchId).toBeNull();
      expect(app.state.online.resumableMatch).toBeNull();
      expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('join', { channel: 'Lob_41_2', key: '' });
    });

    it.each([
      ['the other player cancelled while this game was loading', async () => {
        event('start_rejected', { message: 'A player cancelled the game start.' });
      }, 'failed'],
      ['this game lost a match it had a record of', async () => {
        mocks.fetchRejoinOffer.mockResolvedValueOnce({ matchId, mapName: 'Ice', expiresEpochMs: Date.now() + 60_000 });
      }, 'disconnected'],
    ])('leaves the Quick Match room when %s', async (_why, arrange, result) => {
      const rm = app.state.online.room;
      rm.isQuickMatch = true;
      event('game_started', { match_id: matchId, users: [{ name: 'Halvor' }, { name: 'Tanya' }] });
      await flushAsync();
      app.state.engine.running = { pid: 7778, mode: 'online', label: 'Online', startedEpochMs: Date.now() - 5000 } as never;
      await arrange();
      expect(rm.inRoom).toBe(true);
      app.handleEngineExit({
        pid: 7778, mode: 'online', label: 'Online', exitCode: 1, result, reason: null, failure: null,
        rulesParts: null, durationSeconds: 0, frames: 0, watch: false, logTail: null, runDir: '/tmp/run',
      });
      await flushAsync();
      expect(rm.inRoom).toBe(false);
      expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('join', { channel: 'Lob_41_2', key: '' });
      expect(mocks.sendLobbyCommand).not.toHaveBeenCalledWith('finish', expect.anything());
    });

    describe('when a Quick Match is cancelled just after this game closed', () => {
      const joins = () => mocks.sendLobbyCommand.mock.calls.filter(([op]) => op === 'join');
      const cancel = () => event('start_rejected', { message: 'A player cancelled the game start.' });
      const close = async (result: string, secondsAgo: number) => {
        app.state.online.room.isQuickMatch = true;
        event('game_started', { match_id: matchId, users: [{ name: 'Halvor' }, { name: 'Tanya' }] });
        await flushAsync();
        mocks.sendLobbyCommand.mockClear();
        app.state.engine.running = {
          pid: 7778, mode: 'online', label: 'Online', startedEpochMs: Date.now() - secondsAgo * 1000,
        } as never;
        app.handleEngineExit({
          pid: 7778, mode: 'online', label: 'Online', exitCode: result === 'quit' ? 0 : 1, result, reason: null, failure: null,
          rulesParts: null, durationSeconds: 0, frames: 0, watch: false, logTail: null, runDir: '/tmp/run',
        });
      };
      const expectLobby = () => {
        expect(app.state.online.room.inRoom).toBe(false);
        expect(app.state.online.room.activeMatchId).toBeNull();
        expect(app.state.online.resumableMatch).toBeNull();
      };

      it('returns to the lobby after a long wait', async () => {
        await close('failed', 75);
        await flushAsync();
        expect(app.state.online.room.inRoom).toBe(true);
        cancel();
        await flushAsync();
        expectLobby();
        expect(joins()).toEqual([['join', { channel: 'Lob_41_2', key: '' }]]);
      });

      it('returns once while the game record is still being read', async () => {
        mocks.fetchRejoinOffer.mockImplementationOnce(async () => {
          cancel();
          return null;
        });
        await close('failed', 5);
        await flushAsync();
        expectLobby();
        expect(joins()).toHaveLength(1);
        expect(mocks.sendLobbyCommand).not.toHaveBeenCalledWith('finish', expect.anything());
      });

      it('returns once while the start is being given back', async () => {
        mocks.sendLobbyCommand.mockImplementation(async (op: string) => {
          if (op === 'finish') cancel();
          return { events: [] };
        });
        await close('failed', 5);
        await flushAsync();
        expectLobby();
        expect(joins()).toHaveLength(1);
      });

      it('tries again when the lobby refused to let the player leave during the start', async () => {
        refuseFirstLeave();
        await close('disconnected', 75);
        await flushAsync();
        expect(app.state.online.resumableMatch?.matchId).toBe(matchId);
        cancel();
        await flushAsync();
        expectLobby();
        expect(joins()).toHaveLength(2);
      });

      const refuseFirstLeave = (meanwhile = () => {}, reason = 'HTTP 409 match_active') =>
        mocks.sendLobbyCommand.mockImplementation(async (op: string) => {
          if (op === 'join' && joins().length === 1) {
            meanwhile();
            throw new Error(reason);
          }
          return { events: [] };
        });

      it.each([
        ['this game dropped out', 'disconnected', undefined],
        ['this player quit', 'quit', undefined],
        ['the connection failed', 'disconnected', 'Lobby command failed: timed out'],
      ])('asks again when the start ends before the lobby answers and %s', async (_why, result, reason) => {
        refuseFirstLeave(cancel, reason);
        await close(result, 75);
        await flushAsync();
        expectLobby();
        expect(joins()).toHaveLength(2);
      });

      it.each([
        ['has joined another room', () => app.applyLobbyEvents({
          events: [
            { kind: 'start_rejected', payload: { message: 'A player cancelled the game start.' } },
            { kind: 'joined', payload: {
              channel: { id: 'next', name: 'Next room', kind: 41, game_flags: 0 },
              members: [{ player_id: 'p1', name: 'Tanya', flags: 1 }, { player_id: 'p2', name: 'Halvor', flags: 0 }],
            } },
          ],
        } as never)],
        ['is searching again', () => {
          app.state.qm.searching = true;
          cancel();
        }],
      ])('leaves the player alone who %s', async (_why, moveOn) => {
        refuseFirstLeave();
        await close('disconnected', 75);
        await flushAsync();
        expect(joins()).toHaveLength(1);
        moveOn();
        await flushAsync();
        expect(joins()).toHaveLength(1);
        expect(app.state.online.resumableMatch).toBeNull();
        app.state.qm.searching = false;
      });

      it('keeps the players of an ordinary room together', async () => {
        await close('failed', 75);
        app.state.online.room.isQuickMatch = false;
        app.state.online.resumableMatch!.backToRoom = true;
        cancel();
        await flushAsync();
        expect(app.state.online.room.inRoom).toBe(true);
        expect(joins()).toHaveLength(0);
      });
    });

    it('leaves a Quick Match whose cancellation arrived although the reply was lost', async () => {
      const rm = app.state.online.room;
      rm.isQuickMatch = true;
      mocks.launchOnlineMatch.mockRejectedValueOnce(new Error('Game file is missing'));
      mocks.sendLobbyCommand.mockImplementationOnce(async () => {
        event('start_rejected', { message: 'A player cancelled the game start.' });
        throw new Error('Lobby command failed: reply lost');
      });
      event('game_started', { match_id: matchId, users: [{ name: 'Halvor' }, { name: 'Tanya' }] });
      await flushAsync();
      expect(rm.inRoom).toBe(false);
      expect(rm.activeMatchId).toBeNull();
    });

    it('does not let a late failure end the next match', async () => {
      const rm = app.state.online.room;
      const next = '88888888-2222-3333-4444-555555555555';
      const users = [{ name: 'Halvor' }, { name: 'Tanya' }];
      rm.isQuickMatch = true;
      mocks.launchOnlineMatch.mockRejectedValueOnce(new Error('Game file is missing'));
      mocks.sendLobbyCommand.mockImplementationOnce(async () => {
        event('game_started', { match_id: next, users });
        throw new Error('Lobby command failed: offline');
      });
      event('game_started', { match_id: matchId, users });
      await flushAsync();
      expect(rm.inRoom).toBe(true);
      expect(rm.activeMatchId).toBe(next);
      expect(app.state.online.resumableMatch?.matchId).toBe(next);
      event('start_rejected', { message: 'A player did not connect.' });
      expect(rm.inRoom).toBe(true);
      expect(rm.activeMatchId).toBe(next);
    });

    it('lets a guest press Ready after a mismatch, whose end the lobby never announces', async () => {
      const rm = app.state.online.room;
      Object.assign(rm, {
        isHost: false, hostName: 'Tanya', autoReady: false, readyMap: {}, readyTogglePending: false,
        pendingReadyPayload: { revision: rm.revision },
      });
      app.state.activeRoom.seats[0].isHost = false;
      app.state.activeRoom.seats[1].isHost = true;
      rm.compatibility.set('Halvor', 'rulesMismatch');
      app.openActiveRoom();
      const ready = document.getElementById('room-guest-ready-btn') as HTMLButtonElement;
      expect(ready.disabled).toBe(false);
      ready.click();
      await flushAsync();
      expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('ready', expect.objectContaining({ ready: true }));
      expect(document.getElementById('room-guest-ready-btn')!.textContent).toContain('CANCEL');
    });

    it('gives the start back when this player\'s game cannot open', async () => {
      const rm = app.state.online.room;
      mocks.launchOnlineMatch.mockRejectedValueOnce(new Error('Game file is missing'));
      event('game_started', { match_id: matchId, users: [{ name: 'Halvor' }, { name: 'Tanya' }] });
      await flushAsync();
      expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('finish', { match_id: matchId, back_to_room: true });
      expect(toasts()).toContain('Game file is missing');
      expect(rm.activeMatchId).toBeNull();
      expect(app.state.online.resumableMatch).toBeNull();
      expect(rm.inRoom).toBe(true);
    });

    it('gives the start back when no game is set up', async () => {
      app.state.engine.veraBin = null;
      event('game_started', { match_id: matchId, users: [{ name: 'Halvor' }, { name: 'Tanya' }] });
      await flushAsync();
      expect(mocks.launchOnlineMatch).not.toHaveBeenCalled();
      expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('finish', { match_id: matchId, back_to_room: true });
      expect(app.state.online.room.activeMatchId).toBeNull();
    });

    it('never ends a match whose own game is already open', async () => {
      const users = [{ name: 'Halvor' }, { name: 'Tanya' }];
      event('game_started', { match_id: matchId, users });
      await flushAsync();
      app.state.engine.running = { pid: 7778, mode: 'online', label: 'Online' } as never;
      mocks.launchOnlineMatch.mockRejectedValueOnce(new Error('VERA20k is already running'));
      event('game_started', { match_id: matchId, users });
      await flushAsync();
      expect(mocks.launchOnlineMatch).toHaveBeenCalledTimes(2);
      expect(mocks.sendLobbyCommand).not.toHaveBeenCalledWith('finish', expect.anything());
      expect(app.state.online.room.activeMatchId).toBe(matchId);
    });

    it('leaves a Quick Match pairing whose game cannot open', async () => {
      const rm = app.state.online.room;
      rm.isQuickMatch = true;
      mocks.launchOnlineMatch.mockRejectedValueOnce(new Error('Game file is missing'));
      event('game_started', { match_id: matchId, users: [{ name: 'Halvor' }, { name: 'Tanya' }] });
      await flushAsync();
      expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('finish', { match_id: matchId, back_to_room: false });
      expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('join', { channel: 'Lob_41_2', key: '' });
      expect(rm.inRoom).toBe(false);
    });

    it('forgets a match the lobby took back and lets the host start again', async () => {
      const rm = app.state.online.room;
      app.openActiveRoom();
      event('game_started', { match_id: matchId, users: [{ name: 'Halvor' }, { name: 'Tanya' }] });
      await flushAsync();
      expect(app.state.online.resumableMatch).not.toBeNull();
      event('start_rejected', { message: 'A player cancelled the game start.' });
      await flushAsync();
      expect(toasts()).toContain('A player cancelled the game start.');
      expect(rm.activeMatchId).toBeNull();
      expect(app.state.online.resumableMatch).toBeNull();
      expect(document.getElementById('room-resume-match-btn')).toBeNull();
      rm.mapStatusMap = { Halvor: 1, Tanya: 1 };
      rm.readyMap = { Halvor: true, Tanya: true };
      mocks.sendLobbyCommand.mockClear();
      await app.startOnlineRoomMatch();
      expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('start', expect.anything());
    });
  });

  it('shows only the mod factions and never publishes an unavailable stock country as a concrete index', () => {
    app.state.user.activeMod = 'Winter';
    app.state.engine.liveProbeJson = { ...sampleProbe(), countries: [
      { index: 0, name: 'Neutral', label: 'Neutral', side: null, selectable: false },
      { index: 1, name: 'Ice', label: 'Ice & Snow', side: 1, selectable: true },
    ] };
    const room = app.state.activeRoom;
    room.seats[0].country = 'Russia';
    room.seats[1].country = 'Ice & Snow';
    app.openActiveRoom();
    const picker = document.querySelector<HTMLSelectElement>('[data-seat-country]')!;
    expect(Array.from(picker.options, option => option.value)).toEqual(['Random', 'Ice & Snow']);
    const opts = app.buildHostOptionsPayload();
    expect(opts.launch).toMatchObject({ humans: expect.arrayContaining([
      expect.objectContaining({ slot: expect.objectContaining({ country_random: true }) }),
      expect.objectContaining({ slot: expect.objectContaining({ country: 1, country_random: false }) }),
    ]) });
  });

  it('checks the selected custom room mod and ignores a late stock map result', async () => {
    const rm = app.state.online.room;
    app.state.activeRoom.seats.pop();
    rm.localMapProbe = null;
    let finish!: (value: unknown) => void;
    mocks.probeRoomMap.mockReturnValueOnce(new Promise((resolve) => { finish = resolve; }));
    const oldMap = app.ensureHostMapProbed();
    const modded = { ...probe, rulesDigest: 'd'.repeat(64) };
    mocks.probeRoomMap.mockResolvedValueOnce(modded);
    app.state.localMods = { modsDir: '/mods', available: true, mods: [{
      folder: 'Ice', title: 'Ice World', version: '1', description: '', path: '/mods/Ice', requiresAres: false,
    }] };
    app.openActiveRoom();
    const picker = document.querySelector<HTMLSelectElement>('#play-mod')!;
    picker.value = 'Ice';
    picker.dispatchEvent(new Event('change', { bubbles: true }));
    await flushAsync();
    expect(mocks.probeRoomMap).toHaveBeenLastCalledWith('/bin/vera20k', '/game', 'Ice', '/maps/duel.map', 1);
    finish(probe);
    expect(await oldMap).toBeNull();
    expect(rm.localMapProbe).toBe(modded);
    rm.isQuickMatch = true;
    app.renderAll();
    expect(document.getElementById('play-mod')).toBeNull();
  });

  it('ignores an older map probe that finishes after the newer selection was uploaded', async () => {
    const rm = app.state.online.room;
    app.state.activeRoom.seats.pop();
    rm.localMapProbe = null;
    let finish!: (value: unknown) => void;
    mocks.probeRoomMap.mockReturnValueOnce(new Promise((resolve) => { finish = resolve; }));
    const older = app.publishHostOptions(true);
    rm.localMapPath = '/maps/ice.map';
    const ice = { ...probe, mapFileName: 'ice.map', sourceSha256: 'd'.repeat(64) };
    mocks.probeRoomMap.mockResolvedValueOnce(ice);
    await app.publishHostOptions(true);
    finish(probe);
    await older;
    expect(rm.localMapPath).toBe('/maps/ice.map');
    expect(rm.localMapProbe).toBe(ice);
    expect(mocks.sendLobbyCommand).toHaveBeenCalledTimes(1);
    expect(mocks.uploadRoomMap).toHaveBeenCalledTimes(1);
    expect(mocks.uploadRoomMap).toHaveBeenCalledWith('/maps/ice.map');
  });

  it('does not publish a map that finished probing after host handover', async () => {
    const rm = app.state.online.room;
    app.state.activeRoom.seats.pop();
    rm.localMapProbe = null;
    mocks.probeRoomMap.mockResolvedValueOnce(probe);
    const publish = app.publishHostOptions(true);
    rm.isHost = false;
    await publish;
    expect(rm.localMapProbe).toBeNull();
    expect(mocks.sendLobbyCommand).not.toHaveBeenCalled();
    expect(mocks.uploadRoomMap).not.toHaveBeenCalled();
  });

  it('counts teams and unteamed armies, reserving rows but no starts for spectators', async () => {
    const r = app.state.activeRoom;
    r.maxUsers = 30;
    r.teamsCount = 2;
    r.seats[1].team = 1;
    r.seats[2].team = -1;
    await app.publishHostOptions();
    expect(mocks.sendLobbyCommand).not.toHaveBeenCalled();
    r.seats[2].team = 0;
    r.spectators = Array.from({ length: 28 }, (_, i) => ({ id: 's' + i, name: 'Spec' + i, os: 0, isMe: false }));
    await app.publishHostOptions();
    expect(mocks.sendLobbyCommand).not.toHaveBeenCalled();
    r.spectators.pop();
    await app.publishHostOptions();
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('options', expect.anything());
  });
});

describe('Room readiness', () => {
  const sha = 'a'.repeat(64);
  const probe = { version: '0.5.0', sourceSha256: sha, effectiveDigest: 'b'.repeat(64), rulesDigest: 'd'.repeat(64) };
  const options = {
    launch: { selected_map_file: 'test.map', mode: { id: 1 }, humans: [], opponents: [], options: {} },
    map_metadata: { source_sha256: sha, effective_digest: probe.effectiveDigest },
  };
  const event = (kind: string, payload: Record<string, unknown>) =>
    app.applyLobbyEvents({ cursor: 0, events: [{ kind, payload }] });
  const label = (name: string) => document.querySelector<HTMLElement>(`[data-room-status-for="${name}"]`)!.textContent;
  const notice = (key: string, name: string) => ({
    from: { name: 'VERA20k', player_id: '00000000-0000-0000-0000-000000000000' },
    text: 'Localized by the lobby', phrases: [{ key, values: { name } }],
  });

  beforeEach(() => {
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.online.connected = true;
    app.state.online.nickname = 'Kironix';
    const r = app.state.activeRoom;
    r.seats = r.seats.slice(0, 3);
    for (const seat of r.seats) seat.isMe = seat.name === 'Kironix';
    const members = [...r.seats, ...r.spectators].map(({ name }) => ({ name, flags: 0, player_id: name }));
    Object.assign(app.state.online.room, {
      inRoom: true, isHost: false, hostName: 'Halvor', revision: 3, members, hostOptions: options,
      localMapProbe: null, officialRuleset: null,
    });
    Object.assign(app.state.engine, { veraBin: '/bin/vera20k', ra2Dir: '/game', liveProbeJson: sampleProbe() });
    app.openActiveRoom();
  });

  it('shows server-reported differences even for ready players, including spectators, and clears stale notices', () => {
    const rm = app.state.online.room;
    for (const { name } of rm.members) event('ready', { from: name, ready: true, revision: 3 });
    expect(document.querySelector('[data-room-verified-count]')!.textContent).toBe('0/4 Ready');
    for (const { name } of rm.members) event('map_status', { from: name, status: 1, revision: 3 });
    expect(document.querySelector('[data-room-verified-count]')!.textContent).toBe('4/4 Ready');
    const rules = notice('RulesDifferFromHost', 'Kironix');
    event('chat', { ...rules, from: { name: 'VERA20k', player_id: 'player' } });
    event('chat', { ...rules, visit: true });
    event('chat', { ...rules, private: true });
    expect(label('Kironix')).toBe('');
    event('chat', rules);
    expect(label('Kironix')).toBe('Game data differs');
    expect(document.querySelector('[data-room-guest-status]')!.textContent).toBe('Game data differs');
    event('chat', notice('HostRulesMismatch', 'Halvor'));
    expect(label('Halvor')).toBe('Game data differs');
    expect(label('Kironix')).toBe('');
    event('chat', notice('BuildMismatch', 'Observer_Kai'));
    expect(label('Observer_Kai')).toBe('Game version differs');
    expect(document.querySelector('[data-room-verified-count]')!.textContent).toBe('2/4 Ready');
    app.renderAll();
    expect(label('Halvor')).toBe('Game data differs');
    event('member_left', { name: 'Observer_Kai' });
    expect(rm.compatibility.has('Observer_Kai')).toBe(false);
    event('host_changed', { member: { name: 'NordicTank' } });
    expect(rm.compatibility.size).toBe(0);
    expect(label('Halvor')).toBe('Syncing');
  });

  it('announces an actual download, then checks the map and records local readiness without a server echo', async () => {
    let finish!: () => void;
    let transfer!: () => void;
    mocks.downloadRoomMap.mockImplementationOnce(async (_bin, _sha, _file, onTransfer) => {
      transfer = onTransfer;
      await new Promise<void>(resolve => { finish = resolve; });
      return { path: '/maps/test.map' };
    });
    mocks.probeRoomMap.mockResolvedValueOnce(probe);
    const sync = app.syncGuestMapAndReady(3, options);
    expect(label('Kironix')).toBe('Syncing');
    expect(mocks.sendLobbyCommand).not.toHaveBeenCalledWith('map_status', expect.anything());
    transfer();
    expect(label('Kironix')).toBe('Downloading map');
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('map_status', expect.objectContaining({ status: 2, revision: 3 }));
    expect(mocks.sendLobbyCommand).not.toHaveBeenCalledWith('ready', expect.anything());
    finish();
    await sync;
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('map_status', expect.objectContaining({ status: 1, revision: 3 }));
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('ready', expect.objectContaining({ ready: true, revision: 3 }));
    transfer();
    expect(label('Kironix')).toBe('');
    expect(document.querySelector('[data-room-guest-status]')?.textContent).toContain('WAITING FOR HOST');
  });

  it('does not report a local cache hit as a download or let old downloads overwrite a new revision', async () => {
    let finish!: () => void;
    mocks.downloadRoomMap.mockImplementationOnce(async (_bin, _sha, _file, onTransfer) => {
      onTransfer();
      await new Promise<void>(resolve => { finish = resolve; });
      return { path: '/maps/old.map' };
    });
    const old = app.syncGuestMapAndReady(3, options);
    expect(label('Kironix')).toBe('Downloading map');
    mocks.downloadRoomMap.mockResolvedValueOnce({ path: '/maps/new.map' });
    mocks.probeRoomMap.mockResolvedValueOnce(probe);
    event('options', { revision: 4, options });
    await flushAsync();
    finish();
    await old;
    expect(app.state.online.room.localMapPath).toBe('/maps/new.map');
    expect(label('Kironix')).toBe('');
    expect(mocks.sendLobbyCommand).not.toHaveBeenCalledWith('map_status', expect.objectContaining({ status: 2, revision: 4 }));
    expect(mocks.sendLobbyCommand).not.toHaveBeenCalledWith('ready', expect.objectContaining({ revision: 3 }));
  });

  it('distinguishes an unreadable local map from a missing file and retries the failed check', async () => {
    mocks.downloadRoomMap.mockResolvedValueOnce({ path: '/maps/test.map' }).mockResolvedValueOnce({ path: '/maps/test.map' });
    mocks.probeRoomMap.mockRejectedValueOnce(new Error('Probe failed')).mockResolvedValueOnce(probe);
    await app.syncGuestMapAndReady(3, options);
    expect(label('Kironix')).toBe('Game check failed');
    expect(document.getElementById('room-dl-map-btn')).toBeNull();
    expect(mocks.sendLobbyCommand).not.toHaveBeenCalledWith('ready', expect.anything());
    document.getElementById('room-probe-retry-btn')!.click();
    await vi.waitFor(() => expect(label('Kironix')).toBe(''));
    expect(document.getElementById('room-probe-retry-btn')).toBeNull();
  });

  it('never shows the local player as ready when map contents differ or the acknowledgement fails', async () => {
    mocks.downloadRoomMap.mockResolvedValueOnce({ path: '/maps/test.map' });
    mocks.probeRoomMap.mockResolvedValueOnce(probe);
    await app.syncGuestMapAndReady(3, { ...options, map_metadata: { source_sha256: sha, effective_digest: 'c'.repeat(64) } });
    expect(label('Kironix')).toBe('Map differs');
    expect(mocks.sendLobbyCommand).not.toHaveBeenCalledWith('ready', expect.anything());
    mocks.sendLobbyCommand.mockRejectedValueOnce('Disconnected');
    await app.syncGuestMapAndReady(3, options);
    expect(label('Kironix')).toBe('Sync failed');
    expect(document.getElementById('room-probe-retry-btn')).not.toBeNull();
  });

  it('keeps a reported conflict across a speed change even if map checks and ready reports succeed', async () => {
    const rm = app.state.online.room;
    const revised = {
      ...options,
      launch: { ...options.launch, humans: rm.members.map(m => ({ name: m.name })), options: { game_speed: 3 } },
    };
    event('chat', notice('RulesMismatch', 'NordicTank'));
    mocks.downloadRoomMap.mockResolvedValueOnce({ path: '/maps/test.map' });
    mocks.probeRoomMap.mockResolvedValueOnce(probe);
    event('options', { revision: 4, options: revised });
    await vi.waitFor(() => expect(rm.localSync).toBeNull());
    for (const { name } of rm.members) {
      event('map_status', { from: name, status: 1, revision: 4 });
      event('ready', { from: name, ready: true, revision: 4 });
    }
    expect(label('NordicTank')).toBe('Game data differs');
    expect(document.querySelector('[data-room-verified-count]')?.textContent).toBe('3/4 Ready');
    event('member_left', { name: 'NordicTank' });
    expect(rm.compatibility.size).toBe(0);
  });

  it('retries the official map probe when archive verification and the fallback lookup both fail', async () => {
    const rm = app.state.online.room;
    const official = {
      launch: { ...options.launch, selected_map_file: 'HECK.MAP' },
      map_metadata: { ...options.map_metadata, official: true },
    };
    rm.hostOptions = official;
    rm.officialRuleset = { version: 'yr-1.001-v1', source_sha256: 'b'.repeat(64) };
    mocks.probeRoomMap.mockRejectedValueOnce(new Error('Offline')).mockResolvedValueOnce({
      ...probe, officialRulesVersion: 'yr-1.001-v1', officialRulesDigest: 'b'.repeat(64),
    });
    mocks.downloadRoomMap.mockRejectedValueOnce(new Error('Retail map'));
    await app.syncGuestMapAndReady(3, official);
    expect(label('Kironix')).toBe('Game check failed');
    document.getElementById('room-probe-retry-btn')!.click();
    await vi.waitFor(() => expect(label('Kironix')).toBe(''));
    expect(mocks.probeRoomMap).toHaveBeenCalledTimes(2);
    expect(rm.officialMapFileName).toBe('HECK.MAP');
  });

  it('lets the host resend a failed acknowledgment without changing room settings', async () => {
    const rm = app.state.online.room;
    rm.isHost = true;
    app.state.online.nickname = rm.hostName;
    for (const seat of app.state.activeRoom.seats) seat.isMe = seat.isHost;
    mocks.downloadRoomMap.mockResolvedValueOnce({ path: '/maps/test.map' });
    mocks.probeRoomMap.mockResolvedValueOnce(probe);
    mocks.sendLobbyCommand.mockRejectedValueOnce(new Error('Disconnected'));
    await app.syncGuestMapAndReady(3, options);
    expect(label('Halvor')).toBe('Sync failed');
    expect(document.getElementById('room-change-map')).not.toBeNull();
    document.getElementById('room-probe-retry-btn')!.click();
    await vi.waitFor(() => expect(rm.readyMap.Halvor).toBe(true));
    expect(document.getElementById('room-start-btn')).not.toBeNull();
    expect(mocks.sendLobbyCommand).not.toHaveBeenCalledWith('options', expect.anything());
  });

  it('starts Quick Match once when the local host confirms last, respecting known conflicts', async () => {
    const rm = app.state.online.room;
    const roster = app.state.activeRoom;
    rm.isHost = rm.isQuickMatch = true;
    rm.startPending = false;
    app.state.online.nickname = rm.hostName;
    roster.seats = roster.seats.slice(0, 2);
    roster.spectators = [];
    for (const seat of roster.seats) seat.isMe = seat.isHost;
    rm.members = rm.members.slice(0, 2);
    mocks.downloadRoomMap.mockResolvedValueOnce({ path: '/maps/test.map' });
    mocks.probeRoomMap.mockResolvedValueOnce({ ...probe, byteLength: 1024, maxStartWaypoints: 2 });
    event('map_status', { from: 'Kironix', status: 1, revision: 3 });
    event('ready', { from: 'Kironix', ready: true, revision: 3 });
    event('chat', notice('BuildMismatch', 'Kironix'));
    await app.syncGuestMapAndReady(3, options);
    expect(mocks.sendLobbyCommand).not.toHaveBeenCalledWith('start', expect.anything());
    rm.compatibility.clear();
    rm.readyMap.Halvor = false;
    await app.syncGuestMapAndReady(3, options);
    await vi.waitFor(() => expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('start', expect.objectContaining({ revision: 3 })));
    event('ready', { from: 'Kironix', ready: true, revision: 3 });
    expect((mocks.sendLobbyCommand.mock.calls as unknown[][]).filter(([op]) => op === 'start')).toHaveLength(1);
    rm.startPending = false;
  });

  it('coalesces paired map events but retries a pending upload after availability', async () => {
    const rm = app.state.online.room;
    const publish = (revision: number) => app.applyLobbyEvents({ cursor: 0, events: [
      { kind: 'options', payload: { revision, options } },
      { kind: 'map_available', payload: { resource: 'map', digest: sha } },
    ] });
    mocks.downloadRoomMap.mockRejectedValueOnce(new Error('map_pending')).mockResolvedValueOnce({ path: '/maps/test.map' });
    mocks.probeRoomMap.mockResolvedValueOnce(probe);
    publish(4);
    await vi.waitFor(() => expect(rm.readyMap.Kironix).toBe(true));
    expect(mocks.downloadRoomMap).toHaveBeenCalledTimes(2);
    rm.localMapProbe = null;
    mocks.downloadRoomMap.mockResolvedValueOnce({ path: '/maps/test.map' });
    mocks.probeRoomMap.mockResolvedValueOnce(probe);
    publish(5);
    await vi.waitFor(() => expect(rm.readyMap.Kironix).toBe(true));
    expect(mocks.downloadRoomMap).toHaveBeenCalledTimes(3);
  });

  it('falls back to the final acknowledgement on a lobby that rejects transfer reports', async () => {
    mocks.downloadRoomMap.mockImplementationOnce(async (_bin, _sha, _file, onTransfer) => {
      onTransfer();
      return { path: '/maps/test.map' };
    });
    mocks.sendLobbyCommand.mockRejectedValueOnce('Unsupported transfer status');
    mocks.probeRoomMap.mockResolvedValueOnce(probe);
    await app.syncGuestMapAndReady(3, options);
    expect(label('Kironix')).toBe('');
    expect(mocks.sendLobbyCommand).toHaveBeenLastCalledWith('ready', expect.objectContaining({ ready: true }));
  });
});

describe('Room chat notices', () => {
  const service = { name: 'VERA20k', player_id: '00000000-0000-0000-0000-000000000000' };
  const event = (kind: string, payload: Record<string, unknown>) =>
    app.applyLobbyEvents({ cursor: 0, events: [{ kind, payload }] });
  const enter = (name = 'Snow') => event('joined', {
    channel: { name, kind: 41, max_users: 4, game_flags: 0 },
    members: ['Host', 'Guest', 'Observer'].map((name, i) => ({ name, player_id: name, flags: i === 0 ? 1 : 0 })),
  });
  const messages = () => app.state.online.room.roomChatLines;
  const map = (from: string, status: number) => event('map_status', { from, status, revision: 3 });
  const ready = (from: string) => event('ready', { from, ready: true, revision: 3 });

  beforeEach(() => {
    vi.useFakeTimers();
    mocks.isTauriRuntime.mockReturnValue(true);
    Object.assign(app.state.online, { connected: true, nickname: 'Guest' });
    enter();
    Object.assign(app.state.online.room, {
      revision: 3, hostOptions: { map_metadata: { display_name: 'Heck Freezes Over' } },
    });
    const r = app.state.activeRoom;
    r.seats.pop();
    r.spectators = [{ name: 'Observer', id: 'spec', isMe: false, os: 12 }];
    app.openActiveRoom();
    app.toggleChatDrawer(true);
    for (const name of ['Host', 'Guest', 'Observer']) map(name, 1);
  });

  afterEach(() => {
    vi.clearAllTimers();
    vi.useRealTimers();
  });

  it('skips short transfers, groups long downloads and announces a stable ready roster once', () => {
    map('Guest', 2);
    vi.advanceTimersByTime(600);
    map('Guest', 1);
    vi.advanceTimersByTime(3000);
    expect(messages()).toHaveLength(0);
    map('Guest', 2);
    map('Observer', 2);
    map('Guest', 2);
    vi.advanceTimersByTime(3000);
    expect(messages()).toHaveLength(1);
    expect(messages()[0].text).toContain('Guest, Observer');
    expect(messages()[0].text).toContain('Heck Freezes Over');
    event('chat', { from: { name: 'Host' }, text: 'GL HF!' });
    const playerLine = document.querySelector('[data-chat-group-sender=host]');
    expect(playerLine).not.toBeNull();
    map('Guest', 1);
    ready('Guest');
    vi.advanceTimersByTime(3000);
    expect(messages().map(line => line.text)).toEqual(['GL HF!', 'Observer is downloading Heck Freezes Over.']);
    map('Observer', 1);
    ready('Observer');
    vi.advanceTimersByTime(1000);
    ready('Guest');
    vi.advanceTimersByTime(1000);
    expect(messages().map(line => line.text)).toEqual(['GL HF!', 'Everyone is ready.']);
    expect(document.querySelector('[data-chat-group-sender=host]')).toBe(playerLine);
    expect(document.querySelector('[data-chat-notice=transfer]')).toBeNull();
    expect(document.querySelector('[data-chat-notice=ready]')?.textContent).toContain('Everyone is ready.');
    expect(mocks.sendLobbyChat).not.toHaveBeenCalled();
  });

  it('retires current notices when a download fails, a player leaves or readiness is lost', () => {
    map('Guest', 2);
    vi.advanceTimersByTime(2700);
    expect(messages()[0]?.notice).toBe('transfer');
    map('Guest', 0);
    expect(messages()).toHaveLength(0);
    map('Guest', 1);
    ready('Guest');
    ready('Observer');
    vi.advanceTimersByTime(1000);
    expect(messages()[0]?.notice).toBe('ready');
    event('ready', { from: 'Observer', ready: false, revision: 3 });
    expect(messages()).toHaveLength(0);
    map('Observer', 2);
    vi.advanceTimersByTime(2700);
    expect(messages()[0]?.notice).toBe('transfer');
    event('member_left', { name: 'Observer' });
    expect(messages()).toHaveLength(0);
  });

  it('removes a host build warning only after the last incompatible guest leaves', () => {
    for (const name of ['One', 'Two']) {
      event('member_joined', { member: { name, player_id: name, flags: 0 } });
      event('chat', { from: service, text: 'Host build', phrases: [{ key: 'HostReleaseMismatch', values: { name: 'Host' } }] });
    }
    expect(messages()).toHaveLength(1);
    event('member_left', { name: 'One' });
    expect(app.state.online.room.compatibility.has('Host')).toBe(true);
    event('member_left', { name: 'Two' });
    expect(app.state.online.room.compatibility.has('Host')).toBe(false);
    expect(messages()).toHaveLength(0);
  });

  it('keeps verified gameplay differences in the roster without repeating file guesses in chat', () => {
    const room = app.state.online.room;
    room.officialRuleset = { version: 'yr-1.001-v1', source_sha256: 'b'.repeat(64) };
    const rules = {
      from: service, text: 'Guest has a different <rules.ini> file.',
      phrases: [{ key: 'RulesDifferFromHost', values: { name: 'Guest' } }, { key: 'OnlyHas' }],
    };
    event('chat', { from: service, text: 'Odds', phrases: [{ key: 'Odds' }, { key: 'Ranked' }] });
    event('chat', { from: { name: 'Host' }, text: 'Are we good?' });
    const playerLine = document.querySelector('[data-chat-group-sender=host]');
    expect(playerLine).not.toBeNull();
    ready('Guest');
    ready('Observer');
    event('chat', rules);
    event('chat', rules);
    vi.advanceTimersByTime(2000);
    expect(messages().map(line => line.text)).toEqual(['Are we good?']);
    expect(document.querySelector('[data-chat-group-sender=host]')).toBe(playerLine);
    const status = document.querySelector<HTMLElement>('[data-room-status-for=Guest]')!;
    expect(status.textContent).toBe('Game data differs');
    expect(status.title).toContain('start');
    expect(status.title).not.toContain('rules.ini');
    expect(document.querySelector('[data-room-verified-count]')?.textContent).toBe('2/3 Ready');
    app.state.chatChannel = 'lobby';
    app.state.chatUnread.room = false;
    event('chat', { ...rules, phrases: [{ key: 'RulesMismatch', values: { name: 'Observer' } }] });
    expect(app.state.chatUnread.room).toBe(false);
    expect(messages()).toHaveLength(1);
    event('chat', { ...rules, from: { name: 'VERA20k', player_id: 'player' } });
    expect(messages().at(-1)?.system).toBeFalsy();
    expect(messages().at(-1)?.text).toBe(rules.text);
    event('chat', { ...rules, visit: true });
    expect(app.state.online.chatLines.at(-1)?.text).toBe(rules.text);
  });

  it('moves a corrected mismatch to the host without an extra notification or a false ready message', () => {
    const report = (key: string, name: string) => ({
      from: service, text: name + ' has different rules.', phrases: [{ key, values: { name } }],
    });
    ready('Guest');
    ready('Observer');
    vi.advanceTimersByTime(1000);
    expect(messages().at(-1)?.notice).toBe('ready');
    const guest = report('RulesMismatch', 'Guest');
    event('chat', guest);
    event('chat', { from: { name: 'Observer' }, text: 'Which file?' });
    event('chat', { ...guest, private: true });
    event('chat', report('HostRulesMismatch', 'Host'));
    vi.advanceTimersByTime(1000);
    expect(messages().map(line => line.text)).toEqual(['Which file?', '[PM] Guest has different rules.']);
    expect(document.querySelector('[data-room-status-for=Host]')?.textContent).toBe('Game data differs');
    expect(document.querySelector<HTMLElement>('[data-room-status-for=Guest]')?.title).toBe('');
    expect(document.querySelector('[data-chat-notice=ready]')).toBeNull();
    expect(document.querySelector('[data-chat-notice=warning]')).toBeNull();
  });

  it('keeps one actionable version warning with expandable details, and retires it on departure', () => {
    const version = {
      from: service, text: 'Observer has <older version>.',
      phrases: [{ key: 'VersionMismatch', values: { name: 'Observer' } }],
    };
    event('chat', version);
    event('chat', version);
    expect(messages()).toHaveLength(1);
    expect(messages()[0].text).toContain('Observer has a different game version');
    const detail = document.querySelector<HTMLDetailsElement>('[data-chat-notice=warning] details')!;
    expect(detail.open).toBe(false);
    expect(detail.querySelector('p')?.textContent).toBe(version.text);
    expect(detail.querySelector('p')?.children.length).toBe(0);
    event('member_left', { name: 'Observer' });
    expect(messages()).toHaveLength(0);
    expect(document.querySelector('[data-chat-notice=warning]')).toBeNull();
  });

  it('preserves the unranked reason once and leaves replies to team commands intact', () => {
    const rankedLabel = () => document.querySelector('[data-room-odds-reason]')?.textContent;
    event('chat', { from: service, text: 'Unranked by host.', phrases: [
      { key: 'Unranked', values: { reason: { key: 'UnrankedByHost' } } },
    ] });
    expect(messages()).toHaveLength(0);
    expect(rankedLabel()).toBe('Unranked');
    const unranked = { key: 'Unranked', values: { reason: { key: 'UnrankedUnevenTeams' } } };
    for (const odds of ['65%', '70%']) {
      event('chat', { from: service, text: odds + ' Uneven teams.', phrases: [
        { key: 'Odds', values: { odds } }, unranked, { key: 'BalanceHint' },
      ] });
    }
    expect(messages()).toHaveLength(1);
    expect(messages()[0].details).toContain('Uneven teams.');
    event('chat', { from: service, text: 'Teams balanced.', phrases: [{ key: 'EvenTeamsAre' }, { key: 'Odds' }] });
    expect(messages().at(-1)?.text).toBe('Teams balanced.');
    event('chat', { from: service, text: 'Ranked', phrases: [{ key: 'Ranked' }] });
    expect(messages().map(line => line.text)).toEqual(['Teams balanced.']);
    expect(rankedLabel()).toBe('Ranked');
  });

  it('clears stale ladder verdicts for cooperative play and a single remaining side', async () => {
    const publish = async (revision: number, mode: string, team: number) => {
      const humans = ['Host', 'Guest'].map((name, i) => ({ name, slot: { team: { Team: i * team } } }));
      event('options', { revision, options: { launch: {
        humans, mode: { class: mode, allies_allowed: true }, options: { teams: 2 },
      } } });
      await vi.advanceTimersByTimeAsync(1);
    };
    await publish(4, 'Battle', 1);
    event('chat', { from: service, text: 'Ranked', phrases: [{ key: 'Ranked' }] });
    await publish(5, 'Battle', 1);
    expect(app.state.online.room.rankedByLobby).toBe(true);
    await publish(6, 'Cooperative', 1);
    expect(app.state.online.room.rankedByLobby).toBeNull();
    expect(document.querySelector('[data-room-odds-reason]')?.textContent).not.toContain('Ranked');
    await publish(7, 'Battle', 1);
    event('chat', { from: service, text: 'Unranked game', phrases: [{ key: 'Unranked' }] });
    expect(messages()).toHaveLength(1);
    await publish(8, 'Battle', 0);
    expect(app.state.online.room.rankedByLobby).toBeNull();
    expect(messages()).toHaveLength(0);
  });

  it('keeps a speed change only after confirmation and drops pending messages on a room switch', async () => {
    const settings = (revision: number, speed: number) => event('options', {
      revision, options: { launch: { options: { game_speed: speed } } },
    });
    settings(4, 3);
    await vi.advanceTimersByTimeAsync(1000);
    expect(messages()).toHaveLength(0);
    settings(5, 1);
    settings(6, 0);
    await vi.advanceTimersByTimeAsync(1000);
    expect(messages().map(line => line.text)).toEqual(['Host set game speed to 60 FPS.']);
    settings(7, 0);
    await vi.advanceTimersByTimeAsync(1000);
    expect(messages()).toHaveLength(1);
    settings(8, 3);
    event('map_status', { from: 'Observer', status: 2, revision: 8 });
    enter('Another room');
    await vi.advanceTimersByTimeAsync(5000);
    expect(messages()).toHaveLength(0);
  });
});

describe('Online Room Studio & protocol parity', () => {
  it('keeps both controllers but builds one House per explicit start across modes', () => {
    app.openActiveRoom();
    const room = app.state.activeRoom;
    const host = room.seats.find((seat) => seat.isMe)!;
    const guest = { ...host, name: 'Guest', id: 'guest', isMe: false, isHost: false, colorIdx: 1 };
    room.spectators = [];
    room.maxUsers = 30;
    for (const mode of STOCK_ROOM_MODES) {
      room.modeId = mode.id;
      room.seats = [{ ...host, start: 1, colorIdx: 4 }, { ...guest, start: 1 }];
      const payload = () => app.buildHostOptionsPayload().launch as {
        humans: { slot: { start_position: unknown } }[];
        pre_fill_house_roster: { human_nodes: { source_order: number; priority: number }[]; ai_slots: unknown[] };
      };
      const shared = payload();
      expect(roomStartOwners(room.seats, mode)).toHaveLength(mode.class === 'Cooperative' ? 2 : 1);
      expect(roomStartOwners([...room.seats, { ...guest, isAi: true, start: 1 }], mode))
        .toHaveLength(mode.class === 'Cooperative' ? 3 : 2);
      expect(shared.pre_fill_house_roster.ai_slots).toHaveLength(8);
      expect(shared.humans.map((seat) => seat.slot.start_position)).toEqual([{ Position: 0 }, { Position: 0 }]);
      expect(shared.pre_fill_house_roster.human_nodes, mode.name).toEqual([
        { source_order: 0, priority: 4, observer: false },
      ]);
      room.seats.forEach((seat) => { seat.start = 0; });
      expect(roomStartOwners(room.seats, mode)).toHaveLength(2);
      expect(payload().pre_fill_house_roster.human_nodes.map((node) => node.source_order)).toEqual([1, 0]);
    }
  });

  it('supports Online Room Bulk Seat Actions (Fill AI, Close/Open seats, Remove AI) and Quick Team Presets', () => {
    app.openActiveRoom();
    assertNoDuplicateIds('room-studio-team-tools');

    // Start Match, Change Map, and Leave Lobby live in the bottom action bar outside the glass panels
    const roomFooter = document.getElementById('room-footer-actions')!;
    expect(roomFooter).not.toBeNull();
    expect(roomFooter.closest('.floating-glass')).toBeNull();
    expect(roomFooter.contains(document.getElementById('room-start-btn'))).toBe(true);
    expect(roomFooter.contains(document.getElementById('room-change-map'))).toBe(true);
    expect(roomFooter.contains(document.getElementById('room-leave-btn'))).toBe(true);

    const initialHumans = app.state.activeRoom.seats.filter((s) => !s.isAi).length;
    expect(app.state.activeRoom.maxUsers).toBeGreaterThan(initialHumans);

    // Close All Open Seats
    const roomSeatMenu = document.querySelector<HTMLSelectElement>('#room-seat-menu')!;
    // Both lists show their full names, as VERA's own rooms do
    expect(roomSeatMenu.options[0].textContent).toBe('Bulk Seat Actions');
    expect(document.querySelector<HTMLSelectElement>('#room-team-menu')!.options[0].textContent).toBe('Quick Team Setup');
    // and the bar wraps onto a second row rather than hide them past its right edge
    const roomBar = document.getElementById('room-team-bar')!;
    expect(roomBar.contains(roomSeatMenu)).toBe(true);
    expect(roomBar.classList.contains('flex-wrap')).toBe(true);
    expect(roomBar.classList.contains('overflow-x-auto')).toBe(false);
    // Each list is as wide as its name, not its longest action, so the bar keeps its size as seats change
    for (const [id, name] of [['room-team-menu', 'Quick Team Setup'], ['room-seat-menu', 'Bulk Seat Actions']]) {
      const sizer = document.getElementById(id)!.parentElement!;
      expect(sizer.classList.contains('name-sized-select')).toBe(true);
      expect(sizer.querySelector('.name-sized-select-name')!.textContent).toBe(name);
    }
    roomSeatMenu.value = 'close-all';
    roomSeatMenu.dispatchEvent(new Event('change'));
    expect(app.state.activeRoom.closedSeats).toBe(app.state.activeRoom.maxUsers - initialHumans);

    // Open Closed Seats
    const roomSeatMenu2 = document.querySelector<HTMLSelectElement>('#room-seat-menu')!;
    roomSeatMenu2.value = 'open-closed';
    roomSeatMenu2.dispatchEvent(new Event('change'));
    expect(app.state.activeRoom.closedSeats).toBe(0);

    // Fill open seats with Brutal AI
    const roomSeatMenu3 = document.querySelector<HTMLSelectElement>('#room-seat-menu')!;
    roomSeatMenu3.value = 'fill-hard';
    roomSeatMenu3.dispatchEvent(new Event('change'));
    expect(app.state.activeRoom.seats.length).toBe(app.state.activeRoom.maxUsers);
    expect(app.state.activeRoom.seats.filter((s) => s.isAi).every((s) => s.aiDifficulty === 0)).toBe(true);
    const first = document.querySelector<HTMLSelectElement>('[data-room-ai-diff]')!;
    expect(first.querySelector('option[value="3"]')?.textContent).toBe('VERA AI');
    first.value = '3';
    first.dispatchEvent(new Event('change'));
    expect(app.state.activeRoom.seats.find((s) => s.isAi)?.aiDifficulty).toBe(3);

    // Quick Team Preset: Players vs AI
    const roomTeamMenu = document.querySelector<HTMLSelectElement>('#room-team-menu')!;
    expect(roomTeamMenu.querySelector('option[value="west-east"], option[value="north-south"]')).toBeNull();
    roomTeamMenu.value = 'players-vs-ai';
    roomTeamMenu.dispatchEvent(new Event('change'));
    expect(app.state.activeRoom.seats.filter((s) => !s.isAi).every((s) => s.team === 0)).toBe(true);
    expect(app.state.activeRoom.seats.filter((s) => s.isAi).every((s) => s.team === 1)).toBe(true);

    // Remove All AI
    const roomSeatMenu4 = document.querySelector<HTMLSelectElement>('#room-seat-menu')!;
    roomSeatMenu4.value = 'remove-ai';
    roomSeatMenu4.dispatchEvent(new Event('change'));
    expect(app.state.activeRoom.seats.filter((s) => s.isAi).length).toBe(0);
    expect(app.state.activeRoom.seats.length).toBe(initialHumans);
  });

  it('guards critic edge cases: lightbox extra colors, live options round-trip, FFA->teams sync, KEPT_SEATS=2, guest perms, and unteamed color dedup', () => {
    // 1. openMapLightbox must not crash when a seat uses an extra VERA color (colorIdx >= 8)
    app.state.engine.liveProbeJson = {
      ...sampleProbe(),
      colors: [
        { index: 0, name: 'Gold' },
        { index: 1, name: 'DarkRed' },
        { index: 2, name: 'DarkBlue' },
        { index: 3, name: 'DarkGreen' },
        { index: 4, name: 'Orange' },
        { index: 5, name: 'DarkSky' },
        { index: 6, name: 'Purple' },
        { index: 7, name: 'Magenta' },
        { index: 9, name: 'VeraBurgundy' },
        { index: 15, name: 'VeraAzure' },
      ],
    };
    app.state.activeRoom.seats[0].colorIdx = 15;
    app.state.activeRoom.seats[0].start = 1;
    expect(() => app.openMapLightbox('heck', true)).not.toThrow();
    expect(document.querySelector('#modal-root [data-lb-spawn="1"]')).not.toBeNull();
    app.closeModal();

    // 2. Live HostOptions round-trip preserves extra colors (>= 8), AI difficulties, and closedSeats
    app.state.activeRoom.seats.push({
      id: 'ai-test',
      name: 'VERA AI (#1)',
      isHost: false,
      isMe: false,
      isAi: true,
      os: 26,
      badge: 'AI',
      team: 1,
      country: 'Random',
      colorIdx: 9,
      start: 4,
      ready: true,
      aiDifficulty: 0,
    });
    app.state.activeRoom.maxUsers = 10;
    app.state.activeRoom.closedSeats = 2; // 7 seated + 2 closed -> 1 open
    const payload = app.buildHostOptionsPayload();
    // Hydrate into a fresh room state
    app.state.activeRoom.closedSeats = 0;
    app.hydrateActiveRoomFromHostOptions(2, payload);
    expect(app.state.activeRoom.seats.find((s) => s.name === 'Halvor')?.colorIdx).toBe(15);
    const hydratedAi = app.state.activeRoom.seats.find((s) => s.isAi);
    expect(hydratedAi?.colorIdx).toBe(9);
    expect(hydratedAi?.aiDifficulty).toBe(0);
    expect(app.state.activeRoom.closedSeats).toBe(2);

    // 3. Switching Free-for-All -> Teams via #room-teams-sel resets r.mode from FFA back to Battle
    app.openActiveRoom();
    const teamMenu = document.querySelector<HTMLSelectElement>('#room-team-menu')!;
    teamMenu.value = 'free-for-all';
    teamMenu.dispatchEvent(new Event('change'));
    expect(app.state.activeRoom.mode).toBe('FFA');
    expect(app.state.activeRoom.teamsCount).toBe(0);
    const teamsSel = document.querySelector<HTMLSelectElement>('#room-teams-sel')!;
    teamsSel.value = '2';
    teamsSel.dispatchEvent(new Event('change'));
    expect(app.state.activeRoom.mode).toBe('Battle');
    expect(app.state.activeRoom.teamsCount).toBe(2);
    const afterTeamsPayload = app.buildHostOptionsPayload() as {
      launch: { mode: { class: string; id: number } };
    };
    expect(afterTeamsPayload.launch.mode.class).toBe('Battle');
    expect(afterTeamsPayload.launch.mode.id).toBe(1);

    // 4. Close All Open Seats keeps KEPT_SEATS = 2 unclosed even with only 1 seated player
    app.state.activeRoom.seats = [app.state.activeRoom.seats[0]];
    app.state.activeRoom.maxUsers = 4;
    app.state.activeRoom.closedSeats = 0;
    app.openActiveRoom();
    const closeMenu = document.querySelector<HTMLSelectElement>('#room-seat-menu')!;
    closeMenu.value = 'close-all';
    closeMenu.dispatchEvent(new Event('change'));
    expect(app.state.activeRoom.closedSeats).toBe(2); // 1 seated + 1 open = 2 unclosed kept

    // 5. Live non-host guest hides host-only team/seat menus and duplicate shortcut buttons are absent
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.online.connected = true;
    app.state.online.room.inRoom = true;
    app.state.online.room.isHost = false;
    app.openActiveRoom();
    expect(document.querySelector('#room-balance-btn')).toBeNull();
    expect(document.querySelector('#room-starts-btn')).toBeNull();
    expect(document.querySelector('#room-colors-btn')).toBeNull();
    expect(document.querySelector('#room-team-menu')).toBeNull();
    expect(document.querySelector('#room-seat-menu')).toBeNull();
    mocks.isTauriRuntime.mockReturnValue(false);
    app.state.online.connected = false;
    app.state.online.room.inRoom = false;

    // 6. Skirmish Team Colors with multiple unteamed seats produces zero duplicate colors
    app.state.skirmish.seats = [
      { id: 'h', name: 'Halvor', isAi: false, sideIndex: 0, colorIndex: 0, team: 0, start: 0, aiDifficulty: 1 },
      { id: 'a1', name: 'VERA AI #1', isAi: true, sideIndex: -1, colorIndex: 1, team: 1, start: 0, aiDifficulty: 1 },
      { id: 'a2', name: 'VERA AI #2', isAi: true, sideIndex: -1, colorIndex: 3, team: -1, start: 0, aiDifficulty: 1 },
      { id: 'a3', name: 'VERA AI #3', isAi: true, sideIndex: -1, colorIndex: 1, team: -1, start: 0, aiDifficulty: 1 },
    ];
    app.setTopSection('skirmish', 'skirmish');
    const skTeamSel = document.querySelector<HTMLSelectElement>('#sk-team-menu')!;
    skTeamSel.value = 'colors';
    skTeamSel.dispatchEvent(new Event('change'));
    expect(new Set(app.state.skirmish.seats.map((s) => s.colorIndex)).size).toBe(4);

    // 7. Skirmish switching to FFA mode (GameMode=2) via in-box More Options clears seat teams to -1
    document.getElementById('sk-more-options-btn')!.click();
    const modeSel = document.querySelector<HTMLSelectElement>('.recessed-panel #sk-mode-sel')!;
    modeSel.value = '2';
    modeSel.dispatchEvent(new Event('change'));
    expect(app.state.skirmish.seats.every((s) => s.team === -1)).toBe(true);
    document.getElementById('sk-more-options-back')!.click();
  });

  it('omits Open Slot placeholder rows and supports whole-row pointer drag-and-drop team moves in Online Room and Skirmish', () => {
    const pointerDrag = (row: HTMLElement, targetZone: HTMLElement) => {
      targetZone.getBoundingClientRect = () =>
        ({ left: 100, top: 300, right: 600, bottom: 420, width: 500, height: 120, x: 100, y: 300, toJSON: () => ({}) }) as DOMRect;
      row.getBoundingClientRect = () =>
        ({ left: 100, top: 100, right: 600, bottom: 132, width: 500, height: 32, x: 100, y: 100, toJSON: () => ({}) }) as DOMRect;
      row.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0, pointerId: 1, clientX: 220, clientY: 116 }));
      window.dispatchEvent(new PointerEvent('pointermove', { bubbles: true, pointerId: 1, clientX: 240, clientY: 340 }));
      expect(document.querySelector('.roster-drag-ghost')).not.toBeNull();
      expect(targetZone.classList.contains('drag-over')).toBe(true);
      window.dispatchEvent(new PointerEvent('pointerup', { bubbles: true, pointerId: 1, clientX: 240, clientY: 340 }));
      expect(document.querySelector('.roster-drag-ghost')).toBeNull();
    };

    // 1. Online Room: no "Open Slot" text, host can drag another player row to Team 2
    app.openActiveRoom();
    expect(document.getElementById('main-stage')!.textContent).not.toContain('Open Slot');

    const kironix = app.state.activeRoom.seats.find((s) => s.name === 'Kironix')!;
    expect(kironix.team).toBe(0);
    const dragRow = document.querySelector<HTMLElement>(`[data-room-drag-seat="${kironix.id}"]`)!;
    const team2Drop = document.querySelector<HTMLElement>('[data-room-team-drop="1"]')!;
    expect(dragRow).not.toBeNull();
    expect(team2Drop).not.toBeNull();

    pointerDrag(dragRow, team2Drop);
    expect(kironix.team).toBe(1);

    // Non-host live guest: can drag own seat, cannot drag other seats
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.online.connected = true;
    app.state.online.room.inRoom = true;
    app.state.online.room.isHost = false;
    app.openActiveRoom();
    expect(document.querySelector(`[data-room-drag-seat="${kironix.id}"]`)).toBeNull();
    const me = app.state.activeRoom.seats.find((s) => s.isMe)!;
    const myRow = document.querySelector<HTMLElement>(`[data-room-drag-seat="${me.id}"]`)!;
    expect(myRow).not.toBeNull();
    pointerDrag(myRow, document.querySelector<HTMLElement>('[data-room-team-drop="1"]')!);
    expect(me.team).toBe(1);
    mocks.isTauriRuntime.mockReturnValue(false);
    app.state.online.connected = false;
    app.state.online.room.inRoom = false;

    // 2. Skirmish: no "Open Slot" text, can drag AI row onto empty Team C
    app.state.skirmish.gameMode = 1;
    app.state.skirmish.teamsCount = 4;
    app.setTopSection('skirmish', 'skirmish');
    expect(document.getElementById('main-stage')!.textContent).not.toContain('Open Slot');

    const aiSeat = app.state.skirmish.seats.find((s) => s.isAi)!;
    const aiRow = document.querySelector<HTMLElement>(`[data-sk-drag-seat="${aiSeat.id}"]`)!;
    const teamCDrop = document.querySelector<HTMLElement>('[data-sk-team-drop="2"]')!;
    expect(aiRow).not.toBeNull();
    expect(teamCDrop).not.toBeNull();
    pointerDrag(aiRow, teamCDrop);
    expect(aiSeat.team).toBe(2);
  });

  it('renders real local HD map previews in Active Room, Lightbox, and Change Map pickers with a priority serial queue', async () => {
    const customMapA: LocalMapEntry = {
      name: 'Heck Freezes Over HD',
      filename: '4_Heck_Freezes_Over.map',
      path: '/maps/4_Heck_Freezes_Over.map',
      theater: 'Snow',
      maxPlayers: 4,
      sizeBytes: 180000,
      modifiedEpochMs: 1700000000000,
      source: 'vera-maps',
    };
    const customMapB: LocalMapEntry = {
      name: 'Arctic Circle 16',
      filename: 'Arctic_Circle_16.yrm',
      path: '/maps/Arctic_Circle_16.yrm',
      theater: 'Snow',
      maxPlayers: 16,
      sizeBytes: 240000,
      modifiedEpochMs: 1700000000000,
      source: 'vera-maps',
    };
    const hdA: HdMapPreview = {
      sha256: 'a'.repeat(64),
      dataUrl: 'data:image/png;base64,AAA=',
      markers: [
        { n: 1, x: 18, y: 24 },
        { n: 2, x: 82, y: 76 },
      ],
      cached: true,
    };
    const hdB: HdMapPreview = {
      sha256: 'b'.repeat(64),
      dataUrl: 'data:image/png;base64,BBB=',
      markers: [
        { n: 1, x: 25, y: 25 },
        { n: 2, x: 75, y: 75 },
      ],
      cached: false,
    };

    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.isSimulatedLobby.mockReturnValue(true);
    app.state.engine.veraBin = '/bin/vera20k';
    app.state.engine.ra2Dir = '/ra2';
    app.state.localMaps = [customMapA, customMapB];
    app.state.hdPreviews = {};
    app.state.hdPreviewFailed.clear();
    app.state.hdPreviewLoading.clear();

    // Controlled deferred renders to test serial priority queue
    const resolvers: Record<string, (val: HdMapPreview) => void> = {};
    mocks.renderMapPreview.mockImplementation(
      (_bin?: string, _ra2?: string, mapPath?: string) =>
        new Promise<HdMapPreview>((resolve) => {
          if (mapPath) resolvers[mapPath] = resolve;
        })
    );

    // 1. Active Room with localMapPath renders loading state then upgrades live to real HD preview & markers
    app.state.online.room.localMapPath = customMapB.path;
    app.openActiveRoom();
    expect(mocks.renderMapPreview).toHaveBeenCalledTimes(1);
    expect(mocks.renderMapPreview).toHaveBeenCalledWith('/bin/vera20k', '/ra2', customMapB.path, 1600, 1200);
    expect(document.getElementById('main-stage')!.textContent).toContain('Arctic Circle 16');

    // Queue another map while B is in flight -> must NOT fire concurrently (serial queue)
    app.ensureHdPreview(customMapA.path, true);
    expect(mocks.renderMapPreview).toHaveBeenCalledTimes(1);

    // Resolve B -> Active Room upgrades to hdB, and A starts next
    resolvers[customMapB.path](hdB);
    await flushAsync();
    await flushAsync();
    expect(document.querySelector<HTMLImageElement>('#main-stage .map-art-frame img')!.src).toBe(hdB.dataUrl);
    expect(document.querySelectorAll('#main-stage [data-pick-start]').length).toBe(2);
    expect(mocks.renderMapPreview).toHaveBeenCalledTimes(2);
    expect(mocks.renderMapPreview).toHaveBeenLastCalledWith('/bin/vera20k', '/ra2', customMapA.path, 1600, 1200);

    // Lightbox for Active Room uses localMapPath's HD preview too
    app.openMapLightbox('heck', true);
    expect(document.querySelector<HTMLImageElement>('#modal-root img')!.src).toBe(hdB.dataUrl);
    app.closeModal();

    // 2. Room Change Map picker opens 2-pane modal with live HD preview side pane
    app.openMapPickerModal();
    expect(document.querySelector('#modal-root #mp-preview-pane')).not.toBeNull();
    expect(document.querySelector<HTMLImageElement>('#modal-root #mp-preview-pane img')!.src).toBe(hdB.dataUrl);
    app.closeModal();

    // Finish A cleanly so queue drains before test exits
    resolvers[customMapA.path](hdA);
    await flushAsync();
    mocks.isSimulatedLobby.mockReturnValue(false);
    mocks.isTauriRuntime.mockReturnValue(false);
    app.state.online.room.localMapPath = null;
  });

  it('provides full VERA Online room parity: Create Room defaults, 15 teams, shared #1+ starts, Bans/HostRules wire round-trip, Host actions, Queue, and Skirmish persistence', async () => {
    // 1. Create Room modal defaults match VERA Online (Max 30, spectators always on with no Watching/Allow Spectators toggles, 8 hostable modes excl. Cooperative)
    app.openCreateRoomModal();
    assertNoDuplicateIds('create-room-modal-parity');
    expect((document.getElementById('cr-max') as HTMLSelectElement).value).toBe('30');
    expect((document.getElementById('cr-max') as HTMLSelectElement).options.length).toBe(29); // 2..30
    expect(document.getElementById('cr-watch')).toBeNull();
    expect(document.getElementById('cr-allow-spec')).toBeNull();
    expect((document.getElementById('cr-mode') as HTMLSelectElement).options.length).toBe(8);
    expect(Array.from((document.getElementById('cr-mode') as HTMLSelectElement).options).some((o) => o.value === '3')).toBe(false);
    app.closeModal();

    // 2. Active Room: over-capacity team seating on 4P map + shared #1+ human starts + 15 teams
    app.openActiveRoom();
    app.state.activeRoom.mapId = 'countryswing'; // 4P map
    app.state.activeRoom.maxUsers = 10;
    app.state.activeRoom.teamsCount = 2;
    app.renderAll();
    const roomSeatMenu = document.querySelector<HTMLSelectElement>('#room-seat-menu')!;
    roomSeatMenu.value = 'fill-normal';
    roomSeatMenu.dispatchEvent(new Event('change'));
    expect(app.state.activeRoom.seats.length).toBe(10);
    expect(document.getElementById('main-stage')!.textContent).toContain('Shared bases');

    // Team Starts uses computeSharedTeamStarts on 10 seats / 4 waypoints via Quick Team Setup
    expect(document.getElementById('room-balance-btn')).toBeNull();
    expect(document.getElementById('room-starts-btn')).toBeNull();
    expect(document.getElementById('room-colors-btn')).toBeNull();
    const roomTeamMenu = document.querySelector<HTMLSelectElement>('#room-team-menu')!;
    roomTeamMenu.value = 'starts';
    roomTeamMenu.dispatchEvent(new Event('change'));
    expect(app.state.activeRoom.seats.every((s) => s.start >= 1 && s.start <= 4)).toBe(true);

    // Manual #1+ shared human co-control
    const human0 = app.state.activeRoom.seats[0];
    const human1 = app.state.activeRoom.seats[1];
    human0.start = 1;
    human1.start = 2;
    app.renderAll();
    document.querySelector<HTMLButtonElement>('[data-pick-start="2"]')!.click();
    expect(human0.start).toBe(2);
    expect(human1.start).toBe(2);
    expect(document.querySelector<HTMLButtonElement>('[data-pick-start="2"]')!.textContent?.trim()).toBe('2+');

    // 15 teams selectable
    const teamsSel = document.getElementById('room-teams-sel') as HTMLSelectElement;
    expect(Array.from(teamsSel.options).some((o) => o.value === '15')).toBe(true);

    // 3. Inline panel hides Match Options header & niche toggles; Bans, Host Rules & Additional Rules live in More Options modal
    expect(document.getElementById('room-tab-options')).toBeNull();
    expect(document.getElementById('room-tab-rules')).toBeNull();
    expect(document.getElementById('room-mode-sel')).toBeNull();
    expect(document.getElementById('room-tech-sel')).toBeNull();
    for (const removedOpt of [
      'bases',
      'extraUpgradeCrates',
      'fogOfWar',
      'multiEngineer',
      'harvesterTruce',
      'noHarvesterAutoAttack',
      'bridgesDestroyable',
      'allyChangeAllowed',
    ]) {
      expect(document.querySelector(`[data-opt-toggle="${removedOpt}"]`)).toBeNull();
    }

    // Open More Options covering the entire right glass panel (including the map, zero modal popup)
    app.state.activeRoom.options.terrainDeformation = false;
    app.state.activeRoom.options.noHarvesterAutoAttack = false;
    app.state.activeRoom.watching = 'live';
    app.renderAll();
    // Stock defaults show zero non-default rule pills until a non-default rule is enabled
    expect(document.querySelectorAll('[data-room-open-more]').length).toBe(0);

    const moreOptsBtn = document.getElementById('room-more-options-btn')!;
    expect(moreOptsBtn.closest('#room-footer-actions')).toBeNull();
    expect(moreOptsBtn.closest('.rule-strip')?.closest('.floating-glass')).not.toBeNull();
    expect(moreOptsBtn.closest('[data-scroll-key="room-options-scroll"]')).toBeNull();
    // Other clients may supply a custom tech level. Keep it through unrelated edits.
    app.state.activeRoom.options.techLevel = 7;
    moreOptsBtn.click();
    assertNoDuplicateIds('room-more-options-inline');
    expect(document.getElementById('room-tech-sel')).toBeNull();
    expect(document.getElementById('modal-root')!.classList.contains('hidden')).toBe(true);
    expect(document.querySelector('.map-art-frame')).toBeNull();
    expect(app.state.activeRoom.seats.some((s) => s.country === 'France')).toBe(true);
    document.querySelector<HTMLElement>('.recessed-panel [data-ban-toggle="france"]')!.click();
    expect(app.state.activeRoom.options.bans.france).toBe(true);
    expect(app.state.activeRoom.seats.some((s) => s.country === 'France')).toBe(false);
    const franceOpt = document.querySelector<HTMLOptionElement>('[data-seat-country] option[value="France"]')!;
    expect(franceOpt.disabled).toBe(true);

    // Unholy Alliance (id 4, requires_bases) locks Bases ON and suppresses toggling it off
    const uaModeSel = document.querySelector<HTMLSelectElement>('.recessed-panel #room-mode-sel')!;
    uaModeSel.value = '4';
    uaModeSel.dispatchEvent(new Event('change'));
    expect(document.querySelector('.recessed-panel [data-opt-toggle="bases"]')).toBeNull();
    // Restore Battle (id 1) before continuing
    const restoreModeSel = document.querySelector<HTMLSelectElement>('.recessed-panel #room-mode-sel')!;
    restoreModeSel.value = '1';
    restoreModeSel.dispatchEvent(new Event('change'));

    // Set Superweapon Limit = 4, No Spy, Fog of War = true inside full-panel More Options (no Watching or Allow Spectators toggles)
    document.querySelector<HTMLElement>('.recessed-panel [data-ban-toggle="spy"]')!.click();
    const swSel = document.querySelector<HTMLSelectElement>('.recessed-panel #room-sw-limit-sel')!;
    swSel.value = '4';
    swSel.dispatchEvent(new Event('change'));
    expect(document.querySelector('.recessed-panel #room-watching-sel')).toBeNull();
    expect(document.querySelector('.recessed-panel [data-room-allow-spec]')).toBeNull();
    document.querySelector<HTMLElement>('.recessed-panel [data-opt-toggle="fogOfWar"]')!.click();
    document.getElementById('room-more-options-back')!.click();
    expect(document.getElementById('room-mode-sel')).toBeNull();
    expect(document.querySelector('.map-art-frame')).not.toBeNull();
    // The compact summary is a single keyboard stop, with every rule available by name.
    const summary = document.getElementById('room-more-options-btn')!;
    expect(document.querySelectorAll('.rule-strip button')).toHaveLength(1);
    expect(summary.title).toContain('TL 7');
    expect(summary.getAttribute('aria-label')).toContain(summary.title);
    expect(summary.querySelector('.rule-count')).not.toBeNull();
    summary.querySelector<HTMLElement>('[data-room-open-more]')!.click();
    expect(document.getElementById('room-mode-sel')).not.toBeNull();
    document.getElementById('room-more-options-back')!.click();

    // Picking an AI's color from a human seat that was Random (with stale matching colorIdx) reassigns the AI to a distinct free color
    if (!app.state.activeRoom.seats.some((s) => s.isAi)) {
      document.querySelector<HTMLButtonElement>('[data-add-ai="0"]')!.click();
    }
    const aiSeat = app.state.activeRoom.seats.find((s) => s.isAi)!;
    const hostSeat = app.state.activeRoom.seats[0];
    hostSeat.colorRandom = true;
    hostSeat.colorIdx = aiSeat.colorIdx;
    const targetAiColor = aiSeat.colorIdx;
    app.renderAll();
    document.querySelector<HTMLButtonElement>(`[data-seat-color="${hostSeat.id}"]`)!.click();
    document.querySelector<HTMLButtonElement>(`#vera-color-menu [data-color-pick="${targetAiColor}"]`)!.click();
    expect(hostSeat.colorRandom).toBe(false);
    expect(hostSeat.colorIdx).toBe(targetAiColor);
    expect(aiSeat.colorIdx).not.toBe(targetAiColor);

    const unitsSel = document.getElementById('room-units-sel') as HTMLSelectElement;
    unitsSel.value = '5';
    unitsSel.dispatchEvent(new Event('change'));
    document.querySelector<HTMLElement>('[data-opt-toggle="crates"]')!.click();

    const payload = app.buildHostOptionsPayload();
    const launchOpts = (payload.launch as Record<string, unknown>).options as Record<string, unknown>;
    expect(launchOpts.unit_count).toBe(5);
    expect(launchOpts.crates).toBe(true);
    expect(launchOpts.tech_level).toBe(7);
    expect(launchOpts.fog_of_war).toBe(true);
    expect(launchOpts.bans).toEqual({ yuri: false, france: true, spy: true, stolen_tech: false });
    expect((launchOpts.host_rules as Record<string, unknown>).superweapon_limit).toBe(4);
    expect(payload.watching).toBe('live'); // spectators are always enabled on non-passworded rooms

    // Reset and hydrate back
    app.state.activeRoom.options.bans = { yuri: false, france: false, spy: false, stolenTech: false };
    app.state.activeRoom.options.superweaponLimit = 0;
    app.state.activeRoom.options.crates = false;
    app.state.activeRoom.options.fogOfWar = false;
    app.hydrateActiveRoomFromHostOptions(99, payload);
    expect(app.state.activeRoom.options.bans.france).toBe(true);
    expect(app.state.activeRoom.options.bans.spy).toBe(true);
    expect(app.state.activeRoom.options.superweaponLimit).toBe(4);
    expect(app.state.activeRoom.options.crates).toBe(true);
    expect(app.state.activeRoom.options.fogOfWar).toBe(true);
    expect(app.state.activeRoom.options.unitCount).toBe(5);
    expect(app.state.activeRoom.options.techLevel).toBe(7);
    expect(app.state.activeRoom.allowSpectators).toBe(true);
    expect(app.state.activeRoom.watching).toBe('live');

    // 4. Host seat actions (Move to Spectators, Kick & Ban 5m keep_out: true) & FIFO Join Queue auto-promotion
    app.state.activeRoom.maxUsers = app.state.activeRoom.seats.length;
    app.state.activeRoom.queue = [{ id: 'q-QueuedAce', name: 'QueuedAce', os: 25, isMe: false }];
    app.renderAll();
    const guestSeat = app.state.activeRoom.seats.find((s) => !s.isMe && !s.isAi)!;
    const hostActSel = document.querySelector<HTMLSelectElement>(`[data-room-host-action="${guestSeat.id}"]`)!;
    expect(hostActSel).not.toBeNull();
    hostActSel.value = 'spec';
    hostActSel.dispatchEvent(new Event('change'));
    // Guest moved to spectators, and QueuedAce auto-promoted from FIFO queue into the freed seat!
    expect(app.state.activeRoom.spectators.some((sp) => sp.name === guestSeat.name)).toBe(true);
    expect(app.state.activeRoom.seats.some((s) => s.name === 'QueuedAce')).toBe(true);
    expect(app.state.activeRoom.queue.length).toBe(0);

    // Live Kick & Ban 5m sends keep_out: true
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.online.connected = true;
    app.state.online.room.inRoom = true;
    app.state.online.room.isHost = true;
    app.renderAll();
    const kickTarget = app.state.activeRoom.seats.find((s) => !s.isMe && !s.isAi)!;
    const kickSel = document.querySelector<HTMLSelectElement>(`[data-room-host-action="${kickTarget.id}"]`)!;
    kickSel.value = 'ban';
    kickSel.dispatchEvent(new Event('change'));
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('kick', {
      name: kickTarget.name,
      keep_out: true,
    });
    app.state.online.room.inRoom = false;
    app.state.online.connected = false;

    // 5. Skirmish Setup persistence: 90 FPS (8), $100,000 credits, and seats round-trip through saveConfig / boot
    app.state.skirmish.gameSpeed = 8;
    app.state.skirmish.credits = 100000;
    app.state.skirmish.mapPath = '/maps/saved_arena.map';
    await app.persistConfig();
    expect(mocks.saveConfig).toHaveBeenCalledWith(
      expect.objectContaining({
        skirmishSetup: expect.objectContaining({
          mapPath: '/maps/saved_arena.map',
          gameSpeed: 8,
          credits: 100000,
        }),
      })
    );
  });

  it('wires Room Studio mode/SW-limit/AI-diff/keep_out/30-colors, Account rename/delete, Locate, and Match Resume', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.online.connected = true;
    app.state.online.nickname = 'Halvor';
    app.state.engine.veraBin = '/Applications/VERA20k.app/Contents/MacOS/VERA20K';
    app.state.engine.ra2Dir = '/Games/RA2YR';
    app.state.online.room.inRoom = true;
    app.state.online.room.isHost = true;
    app.state.online.room.channelName = 'Pro Room';
    app.state.online.room.hostName = 'Halvor';
    app.state.activeRoom.joined = true;
    app.openActiveRoom();
    assertNoDuplicateIds('room studio protocol v4');

    // AI opponent emits Protocol v4 `Normal` (never `Medium`) & extended color 15 doesn't crash openMapLightbox
    app.state.activeRoom.seats.push({
      id: 'ai-test-1',
      name: 'VERA AI (#1)',
      isHost: false,
      isMe: false,
      isAi: true,
      os: 20,
      badge: 'AI',
      team: 1,
      country: 'Random',
      colorIdx: 15,
      start: 2,
      ready: true,
    });
    app.openActiveRoom();
    const aiPayload = app.buildHostOptionsPayload() as {
      launch: { opponents: Array<{ difficulty: string }> };
    };
    expect(aiPayload.launch.opponents[0]?.difficulty).toBe('Normal');
    expect(() => app.openMapLightbox('heck', true)).not.toThrow();
    app.closeModal();

    // Change mode to Megawealth (5) and SW limit to 4 via in-box More Options
    document.getElementById('room-more-options-btn')!.click();
    const modeSel = document.querySelector<HTMLSelectElement>('.recessed-panel #room-mode-sel')!;
    modeSel.value = '5';
    modeSel.dispatchEvent(new Event('change'));
    const swSel = document.querySelector<HTMLSelectElement>('.recessed-panel #room-sw-limit-sel')!;
    swSel.value = '4';
    swSel.dispatchEvent(new Event('change'));
    document.getElementById('room-more-options-back')!.click();
    await flushAsync();

    const payload = app.buildHostOptionsPayload() as {
      launch: { mode: { id: number; override_file: string }; options: { host_rules?: { superweapon_limit?: number } } };
    };
    expect(payload.launch.mode.id).toBe(5);
    expect(payload.launch.mode.override_file).toBe('MPMWMD.ini');
    expect(payload.launch.options.host_rules?.superweapon_limit).toBe(4);
    // The room announces the map's `[Digest]` entry, which an in-game guest compares with its copy
    const probeBefore = app.state.online.room.localMapProbe;
    const hostProbe = {
      version: '0.4.7:abc',
      rulesDigest: 'a'.repeat(64),
      sourceSha256: 'b'.repeat(64),
      effectiveDigest: 'e'.repeat(64),
      mapDigest: 'yDjtobloP1upAYgA7EqWXX1yiVE=',
      byteLength: 10,
      maxStartWaypoints: 2,
      displayName: 'Dustbowl',
      mapFileName: 'dustbowl.map',
      officialRulesVersion: '',
      officialRulesDigest: '',
    };
    app.state.online.room.localMapProbe = hostProbe;
    const builtMetadata = () =>
      (
        app.buildHostOptionsPayload() as {
          map_metadata: { digest: string; source_sha256: string; player_capacity: number };
        }
      ).map_metadata;
    const metadata = builtMetadata();
    expect(metadata.digest).toBe('yDjtobloP1upAYgA7EqWXX1yiVE=');
    expect(metadata.source_sha256).toBe('b'.repeat(64));
    // ...and its start count, which the guest also compares, capped at a room's 30 players
    expect(metadata.player_capacity).toBe(2);
    hostProbe.maxStartWaypoints = 1;
    expect(builtMetadata().player_capacity).toBe(1);
    hostProbe.maxStartWaypoints = 40;
    expect(builtMetadata().player_capacity).toBe(30);
    app.state.online.room.localMapProbe = probeBefore;

    // Create Room modal FFA sets modeId = 2 so HostOptions publishes FreeForAll (not Battle)
    app.openCreateRoomModal();
    (document.getElementById('cr-mode') as HTMLSelectElement).value = '2';
    document.getElementById('cr-form')!.dispatchEvent(new Event('submit', { cancelable: true }));
    await flushAsync();
    expect(app.state.activeRoom.modeId).toBe(2);
    expect(
      (app.buildHostOptionsPayload() as { launch: { mode: { id: number } } }).launch.mode.id
    ).toBe(2);

    // Spectator queue on full room: guest `choices { observer: false }` queues without overflowing maxUsers,
    // and seated player moving to spectator promotes queued spectator
    app.state.activeRoom.modeId = 1;
    app.state.activeRoom.maxUsers = 2;
    app.state.activeRoom.seats = [
      { id: 'human-Halvor', name: 'Halvor', isHost: true, isMe: true, isAi: false, os: 24, badge: 'Colonel', team: 0, country: 'America', colorIdx: 0, start: 0, ready: true },
      { id: 'human-P2', name: 'P2', isHost: false, isMe: false, isAi: false, os: 22, badge: 'Major', team: 1, country: 'Korea', colorIdx: 1, start: 0, ready: true },
    ];
    app.state.activeRoom.spectators = [{ id: 'spec-Waiter', name: 'Waiter', os: 20, isMe: false }];
    app.state.activeRoom.spectatorQueue = [];
    app.applyLobbyEvents({
      events: [{ sequence: 850, kind: 'choices', payload: { from: 'Waiter', observer: false, slot: {} } }],
      cursor: 850,
    });
    expect(app.state.activeRoom.seats.length).toBe(2);
    expect(app.state.activeRoom.spectatorQueue).toEqual(['Waiter']);
    app.applyLobbyEvents({
      events: [{ sequence: 851, kind: 'choices', payload: { from: 'P2', observer: true, slot: {} } }],
      cursor: 851,
    });
    expect(app.state.activeRoom.seats.some((s) => s.name === 'Waiter')).toBe(true);
    expect(app.state.activeRoom.spectatorQueue).toEqual([]);
    app.openActiveRoom();

    // Kick + 5m keep_out action via host seat menu on another human seat
    const hostActSel = document.querySelector<HTMLSelectElement>('[data-room-host-action]')!;
    expect(hostActSel).not.toBeNull();
    hostActSel.value = 'ban';
    hostActSel.dispatchEvent(new Event('change'));
    await flushAsync();
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('kick', expect.objectContaining({ keep_out: true }));

    // Account modal: Rename + Delete forms
    app.openOnlineAuthModal('manage', 'Halvor');
    assertNoDuplicateIds('auth manage tab');
    (document.querySelector('#modal-root #rn-user') as HTMLInputElement).value = 'Halvor';
    (document.querySelector('#modal-root #rn-new-user') as HTMLInputElement).value = 'NewCommander';
    (document.querySelector('#modal-root #rn-pass') as HTMLInputElement).value = 'secret123';
    document.querySelector<HTMLFormElement>('#modal-root #auth-rename-form')!.dispatchEvent(new Event('submit', { cancelable: true }));
    await flushAsync();
    expect(mocks.renameLobbyAccount).toHaveBeenCalledWith(
      app.state.online.lobbyUrl,
      'Halvor',
      'secret123',
      'NewCommander'
    );

    app.openOnlineAuthModal('manage', 'NewCommander');
    (document.querySelector('#modal-root #del-id') as HTMLInputElement).value = 'cmd@example.com';
    (document.querySelector('#modal-root #del-pass') as HTMLInputElement).value = 'secret123';
    document.querySelector<HTMLFormElement>('#modal-root #auth-delete-form')!.dispatchEvent(new Event('submit', { cancelable: true }));
    // Irreversible deletion requires explicit confirmation modal before calling deleteLobbyAccount
    expect(mocks.deleteLobbyAccount).not.toHaveBeenCalled();
    document.querySelector<HTMLButtonElement>('#modal-root #cm-confirm')!.click();
    await flushAsync();
    expect(mocks.deleteLobbyAccount).toHaveBeenCalledWith(
      app.state.online.lobbyUrl,
      'cmd@example.com',
      'secret123'
    );
    app.closeModal();

    // Player Card Locate button (re-establish signed-in session after account rename/delete checks)
    app.state.online.connected = true;
    app.openPlayerCard('Kironix');
    const locBtn = document.querySelector<HTMLButtonElement>('#modal-root #pc-locate')!;
    expect(locBtn).not.toBeNull();
    locBtn.click();
    await flushAsync();
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('locate', { name: 'Kironix' });

    // Resumable match preserved after abnormal exit + Reconnect button invokes resumeOnlineMatch with timing_confirmed pings
    app.state.online.room.activeMatchId = '11111111-2222-3333-4444-555555555555';
    app.state.online.resumableMatch = {
      matchId: '11111111-2222-3333-4444-555555555555',
      gameStarted: { match_id: '11111111-2222-3333-4444-555555555555', users: [{ name: 'Halvor' }, { name: 'Kironix' }] },
      hostOptions: { map_metadata: { display_name: 'Heck Freezes Over' } },
      pings: [0, 0],
      pingsConfirmed: false,
      mapPath: '/maps/heck.map',
      mapName: 'Heck Freezes Over',
    };
    app.applyLobbyEvents({
      events: [
        {
          sequence: 901,
          kind: 'timing_confirmed',
          payload: { match_id: '11111111-2222-3333-4444-555555555555', pings: [24, 38] },
        },
      ],
      cursor: 901,
    });
    expect(app.state.online.resumableMatch.pings).toEqual([24, 38]);
    expect(app.state.online.resumableMatch.pingsConfirmed).toBe(true);

    app.handleEngineExit({
      pid: 7777,
      mode: 'online',
      label: 'Online: Heck Freezes Over',
      exitCode: 13,
      result: 'disconnected',
      reason: 'network timeout',
      failure: null,
      rulesParts: null,
      durationSeconds: 45,
      frames: 1000,
      watch: false,
      logTail: null,
      runDir: '/tmp/run',
    });
    app.closeModal();
    expect(app.state.online.resumableMatch).not.toBeNull();

    // Open Lobbies shows Reconnect banner + maintenance/upgrade alerts cleanly
    app.state.online.maintenanceMessage = 'Planned 5m restart';
    app.setTopSection('multiplayer', 'lobbies');
    const resumeBtn = document.getElementById('lobby-resume-match-btn') as HTMLButtonElement;
    expect(resumeBtn).not.toBeNull();
    resumeBtn.click();
    await flushAsync();
    expect(mocks.resumeOnlineMatch).toHaveBeenCalledWith(
      '/Applications/VERA20k.app/Contents/MacOS/VERA20K',
      '/Games/RA2YR',
      null,
      '11111111-2222-3333-4444-555555555555',
      expect.any(Object),
      expect.any(Object),
      [24, 38],
      '/maps/heck.map',
      true,
      0
    );

    // Custom room game_started passes backToRoom=true and stays in room after clean finish (for room_reopened);
    // Quick Match game_started passes backToRoom=false and returns to Lob_41_2 after clean finish.
    mocks.launchOnlineMatch.mockClear();
    mocks.sendLobbyCommand.mockClear();
    app.state.online.room.inRoom = true;
    app.state.online.room.channelName = 'Custom Rematch Room';
    app.state.online.room.isQuickMatch = false;
    app.state.online.room.localMapPath = '/maps/heck.map';
    app.state.online.room.hostOptions = { map_metadata: { display_name: 'Heck Freezes Over' } };
    app.applyLobbyEvents({
      cursor: 910,
      events: [
        {
          sequence: 910,
          kind: 'game_started',
          payload: {
            match_id: '22222222-2222-3333-4444-555555555555',
            users: [{ name: 'Halvor' }, { name: 'Kironix' }],
          },
        },
      ],
    });
    await flushAsync();
    expect(mocks.launchOnlineMatch).toHaveBeenLastCalledWith(
      '/Applications/VERA20k.app/Contents/MacOS/VERA20K',
      '/Games/RA2YR',
      null,
      expect.objectContaining({ match_id: '22222222-2222-3333-4444-555555555555' }),
      expect.any(Object),
      '/maps/heck.map',
      true,
      undefined
    );
    expect(app.state.online.resumableMatch?.backToRoom).toBe(true);
    expect(app.state.online.resumableMatch?.tournament).toBe(0);
    app.handleEngineExit({
      pid: 7778,
      mode: 'online',
      label: 'Online: Heck Freezes Over',
      exitCode: 10,
      result: 'won',
      reason: null,
      failure: null,
      rulesParts: null,
      durationSeconds: 120,
      frames: 3600,
      watch: false,
      logTail: null,
      runDir: '/tmp/run',
    });
    expect(app.state.online.room.inRoom).toBe(true);
    expect(mocks.sendLobbyCommand).not.toHaveBeenCalledWith('join', { channel: 'Lob_41_2', key: '' });

    app.state.online.room.isQuickMatch = true;
    app.state.online.room.tournament = 1;
    app.applyLobbyEvents({
      cursor: 911,
      events: [
        {
          sequence: 911,
          kind: 'game_started',
          payload: {
            match_id: '33333333-2222-3333-4444-555555555555',
            users: [{ name: 'Halvor' }, { name: 'Kironix' }],
          },
        },
      ],
    });
    await flushAsync();
    expect(mocks.launchOnlineMatch).toHaveBeenLastCalledWith(
      '/Applications/VERA20k.app/Contents/MacOS/VERA20K',
      '/Games/RA2YR',
      null,
      expect.objectContaining({ match_id: '33333333-2222-3333-4444-555555555555' }),
      expect.any(Object),
      '/maps/heck.map',
      false,
      1
    );
    expect(app.state.online.resumableMatch?.backToRoom).toBe(false);
    expect(app.state.online.resumableMatch?.tournament).toBe(1);
    app.handleEngineExit({
      pid: 7779,
      mode: 'online',
      label: 'Online: Heck Freezes Over',
      exitCode: 10,
      result: 'won',
      reason: null,
      failure: null,
      rulesParts: null,
      durationSeconds: 120,
      frames: 3600,
      watch: false,
      logTail: null,
      runDir: '/tmp/run',
    });
    await flushAsync();
    expect(app.state.online.room.inRoom).toBe(false);
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('join', { channel: 'Lob_41_2', key: '' });

    // Quick Match `disconnected` (exit 13) exits the dead QM room back to Lob_41_2;
    // when `join Lob_41_2` succeeds (proving `session.match_id` is cleared), stale resumableMatch is cleared.
    mocks.sendLobbyCommand.mockClear();
    app.state.online.room.inRoom = true;
    app.state.online.room.isQuickMatch = true;
    app.state.online.room.activeMatchId = '44444444-2222-3333-4444-555555555555';
    app.state.online.resumableMatch = {
      matchId: '44444444-2222-3333-4444-555555555555',
      gameStarted: { match_id: '44444444-2222-3333-4444-555555555555', users: [] },
      hostOptions: { map_metadata: { display_name: 'Heck' } },
      pings: [20, 20],
      pingsConfirmed: true,
      mapPath: '/maps/heck.map',
      mapName: 'Heck',
      backToRoom: false,
    };
    app.handleEngineExit({
      pid: 7780,
      mode: 'online',
      label: 'Online: Heck',
      exitCode: 13,
      result: 'disconnected',
      reason: 'peer timeout',
      failure: null,
      rulesParts: null,
      durationSeconds: 30,
      frames: 600,
      watch: false,
      logTail: null,
      runDir: '/tmp/run',
    });
    app.closeModal();
    await flushAsync();
    expect(app.state.online.room.inRoom).toBe(false);
    expect(app.state.online.resumableMatch).toBeNull();
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('join', { channel: 'Lob_41_2', key: '' });

    // Conversely, if `join Lob_41_2` fails with `409 match_active` after QM quit,
    // resumableMatch is restored so the Reconnect banner stays actionable.
    mocks.sendLobbyCommand.mockRejectedValueOnce(new Error('HTTP 409 match_active'));
    app.state.online.room.inRoom = true;
    app.state.online.room.isQuickMatch = true;
    app.state.online.room.activeMatchId = '44444444-2222-3333-4444-555555555556';
    app.state.online.resumableMatch = {
      matchId: '44444444-2222-3333-4444-555555555556',
      gameStarted: { match_id: '44444444-2222-3333-4444-555555555556', users: [] },
      hostOptions: { map_metadata: { display_name: 'Heck' } },
      pings: [20, 20],
      pingsConfirmed: true,
      mapPath: '/maps/heck.map',
      mapName: 'Heck',
      backToRoom: false,
    };
    app.handleEngineExit({
      pid: 7783,
      mode: 'online',
      label: 'Online: Heck',
      exitCode: 0,
      result: 'quit',
      reason: null,
      failure: null,
      rulesParts: null,
      durationSeconds: 10,
      frames: 150,
      watch: false,
      logTail: null,
      runDir: '/tmp/run',
    });
    await flushAsync();
    expect(app.state.online.resumableMatch?.matchId).toBe('44444444-2222-3333-4444-555555555556');

    // Crashed/stopped watch exit (`mode: 'watch', watch: false`) must NOT clear activeMatchId or resumableMatch.
    app.state.online.room.activeMatchId = '55555555-2222-3333-4444-555555555555';
    app.handleEngineExit({
      pid: 7781,
      mode: 'watch',
      label: 'Watch: Live',
      exitCode: 1,
      result: 'failed',
      reason: 'stopped',
      failure: null,
      rulesParts: null,
      durationSeconds: 5,
      frames: 0,
      watch: false,
      logTail: null,
      runDir: '/tmp/run',
    });
    app.closeModal();
    expect(app.state.online.room.activeMatchId).toBe('55555555-2222-3333-4444-555555555555');
    expect(app.state.online.resumableMatch).not.toBeNull();

    // Even when room_reopened arrives BEFORE engine-exited (clearing activeMatchId),
    // online player exit still invalidates cached profile and refreshes lobby snapshot.
    app.state.user.isGuest = false;
    app.state.online.myProfileLoadedFor = 'Halvor';
    app.state.online.room.visitingLobby = true;
    app.applyLobbyEvents({
      cursor: 912,
      events: [
        {
          sequence: 912,
          kind: 'room_reopened',
          payload: {
            channel: { id: 'room-r', name: 'Custom Rematch Room', kind: 41, max_users: 4 },
            members: [{ player_id: 'p1', name: 'Halvor', flags: 1 }],
          },
        },
      ],
    });
    expect(app.state.online.room.activeMatchId).toBeNull();
    expect(app.state.online.room.visitingLobby).toBe(false);
    mocks.refreshLobbySnapshot.mockClear();
    app.handleEngineExit({
      pid: 7782,
      mode: 'online',
      label: 'Online: Heck',
      exitCode: 10,
      result: 'won',
      reason: null,
      failure: null,
      rulesParts: null,
      durationSeconds: 90,
      frames: 2700,
      watch: false,
      logTail: null,
      runDir: '/tmp/run',
    });
    await flushAsync();
    expect(app.state.online.myProfileLoadedFor).toBeNull();
    expect(mocks.refreshLobbySnapshot).toHaveBeenCalled();

    // Sign-out clears stale resumableMatch cleanly
    await app.performSignOut();
    expect(app.state.online.resumableMatch).toBeNull();
  });

  it('enforces critic review invariants: queue/mode sync, 30-color fallback, AI mode gating, resume guard, customSelect no-op, XSS escaping, and native team hydration', async () => {
    installCustomSelects();
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.engine.liveProbeJson = null; // Verify unprobed 30-color fallback & mode guards
    app.state.engine.veraBin = '/bin/vera20k';
    app.state.engine.ra2Dir = '/ra2';
    app.state.online.connected = true;
    app.state.online.nickname = 'Halvor';
    app.state.online.room.inRoom = true;
    app.state.online.room.isHost = true;
    app.state.online.room.channelName = 'CriticRoom';
    app.state.online.room.hostName = 'Halvor';
    app.state.online.room.localMapPath = '/maps/heck.map';
    app.state.online.room.localMapProbe = null;
    app.state.online.room.localMapProbeModeId = null;
    app.state.activeRoom.joined = true;
    app.state.activeRoom.optionsTab = 'options';
    app.state.activeRoom.gameModeId = 1;
    app.state.activeRoom.modeId = 1;
    app.state.activeRoom.mode = 'Battle';
    app.state.activeRoom.teamsCount = 2;
    app.state.activeRoom.maxUsers = 4;

    // 1. Extended 30-color swatch without liveProbeJson (colorIdx 15 = Bronze #BEB60B, never wraps to mod 8) + colorRandom `?` badge
    app.state.activeRoom.seats = [
      {
        id: 'human-Halvor',
        name: 'Halvor',
        isHost: true,
        isMe: true,
        isAi: false,
        os: 24.8,
        badge: 'Colonel',
        team: 0,
        country: 'America',
        colorIdx: 15,
        colorRandom: false,
        start: 0,
        ready: true,
      },
      {
        id: 'bad" onclick="alert(1)',
        name: 'Kironix',
        isHost: false,
        isMe: false,
        isAi: false,
        os: 38.2,
        badge: 'General',
        team: 1,
        country: 'Korea',
        colorIdx: 22,
        colorRandom: true,
        start: 0,
        ready: true,
      },
    ];
    app.openActiveRoom();
    const halvorColorBtn = document.querySelector<HTMLButtonElement>('[data-seat-color="human-Halvor"]')!;
    const halvorSwatch = halvorColorBtn.querySelector<HTMLElement>('.color-list-swatch')!;
    expect(halvorSwatch.style.background.toLowerCase()).toMatch(/rgb\(190,\s*182,\s*11\)|#beb60b/);
    // Clicking the color picker button opens a selectable color list with Random + classic + extended colors
    halvorColorBtn.click();
    const roomColorMenu = document.getElementById('vera-color-menu')!;
    expect(roomColorMenu.classList.contains('hidden')).toBe(false);
    expect(roomColorMenu.querySelector('[data-color-pick="random"]')).not.toBeNull();
    roomColorMenu.querySelector<HTMLButtonElement>('[data-color-pick="6"]')!.click();
    expect(app.state.activeRoom.seats[0].colorIdx).toBe(6);
    expect(app.state.activeRoom.seats[0].colorRandom).toBe(false);
    // Picking Random sets colorRandom = true
    document.querySelector<HTMLButtonElement>('[data-seat-color="human-Halvor"]')!.click();
    document.querySelector<HTMLButtonElement>('#vera-color-menu [data-color-pick="random"]')!.click();
    expect(app.state.activeRoom.seats[0].colorRandom).toBe(true);
    app.state.activeRoom.seats[0].colorIdx = 15;
    app.state.activeRoom.seats[0].colorRandom = false;
    app.renderAll();
    // Escaped seat.id attribute does NOT inject an onclick handler
    const injectedBtn = document.querySelector<HTMLButtonElement>('[onclick*="alert"]');
    expect(injectedBtn).toBeNull();
    const randomSwatch = document.querySelector<HTMLElement>('.color-list-swatch.is-random')!;
    expect(randomSwatch).not.toBeNull();
    expect(randomSwatch.textContent?.trim()).toBe('?');

    // Skirmish preview also escapes crafted seat.id
    app.state.skirmish.seats.push({
      id: 'sk" onmouseover="bad()',
      name: 'VERA AI #99',
      isAi: true,
      sideIndex: -1,
      colorIndex: 15,
      team: 1,
      start: 0,
      aiDifficulty: 1,
    });
    app.setTopSection('skirmish', 'skirmish');
    expect(document.querySelector('[onmouseover*="bad"]')).toBeNull();
    app.state.skirmish.seats = app.state.skirmish.seats.filter((s) => !s.id.includes('onmouseover'));

    // 2. Non-AI mode (Megawealth id 5) strips AI seats on switch and hides + AI buttons; Cooperative excluded from #room-mode-sel
    app.openActiveRoom();
    document.querySelector<HTMLButtonElement>('[data-add-ai="0"]')!.click();
    expect(app.state.activeRoom.seats.some((s) => s.isAi)).toBe(true);
    document.getElementById('room-more-options-btn')!.click();
    const modeSel = document.querySelector<HTMLSelectElement>('.recessed-panel #room-mode-sel')!;
    expect(Array.from(modeSel.options).some((o) => o.value === '3')).toBe(false);
    modeSel.value = '5';
    modeSel.dispatchEvent(new Event('change'));
    document.getElementById('room-more-options-back')!.click();
    expect(app.state.activeRoom.seats.some((s) => s.isAi)).toBe(false);
    expect(document.querySelector('[data-add-ai]')).toBeNull();

    // 3. Mode switch via #room-teams-sel syncs BOTH modeId & gameModeId and re-probes on same map path
    mocks.probeRoomMap.mockClear();
    mocks.probeRoomMap.mockResolvedValue({
      mapFileName: 'heck.map',
      displayName: 'Heck',
      sourceSha256: 'a'.repeat(64),
      effectiveDigest: 'b'.repeat(64),
      byteLength: 1024,
      maxStartWaypoints: 8,
      version: '0.1.0',
      rulesDigest: 'c'.repeat(64),
    });
    await app.ensureHostMapProbed();
    expect(mocks.probeRoomMap).toHaveBeenCalledTimes(1);
    expect(mocks.probeRoomMap).toHaveBeenLastCalledWith('/bin/vera20k', '/ra2', null, '/maps/heck.map', 5);
    const teamsSel = document.getElementById('room-teams-sel') as HTMLSelectElement;
    teamsSel.value = '0'; // FFA -> invalidates cached mode-5 probe and auto-re-probes with mode 2
    teamsSel.dispatchEvent(new Event('change'));
    await flushAsync();
    expect(app.state.activeRoom.gameModeId).toBe(2);
    expect(app.state.activeRoom.modeId).toBe(2);
    expect(mocks.probeRoomMap).toHaveBeenCalledTimes(2);
    expect(mocks.probeRoomMap).toHaveBeenLastCalledWith('/bin/vera20k', '/ra2', null, '/maps/heck.map', 2);
    // Subsequent probe with same map + same mode hits cache
    await app.ensureHostMapProbed();
    expect(mocks.probeRoomMap).toHaveBeenCalledTimes(2);

    // Quick Match setup resets BOTH modeId and gameModeId to Battle (1) and clears stale queue
    app.state.online.room.isQuickMatch = true;
    app.state.online.qm.paired = {
      seed: 99,
      host: { name: 'Halvor', country: 0, color: 2 },
      guest: { name: 'Kironix', country: 1, color: 3 },
    };
    app.state.activeRoom.queue = [{ id: 'q-Old', name: 'Old', os: 20, isMe: false }];
    app.applyResolvedQuickMatchSetup();
    expect(app.state.activeRoom.gameModeId).toBe(1);
    expect(app.state.activeRoom.modeId).toBe(1);
    expect(app.state.activeRoom.queue).toEqual([]);
    expect(app.state.activeRoom.spectatorQueue).toEqual([]);
    app.state.online.room.isQuickMatch = false;

    // 4. Queue invariants: live guest join/leave queue sends observer: false then observer: true with empty slot on join;
    //    host filters opts.queue strictly to current spectators
    app.state.activeRoom.maxUsers = 2;
    app.state.activeRoom.seats = [
      { id: 'human-Host', name: 'Host', isHost: true, isMe: false, isAi: false, os: 25, badge: 'Major', team: 0, country: 'America', colorIdx: 2, start: 0, ready: true },
      { id: 'human-P2', name: 'P2', isHost: false, isMe: false, isAi: false, os: 22, badge: 'Major', team: 1, country: 'Korea', colorIdx: 1, start: 0, ready: true },
    ];
    app.state.activeRoom.spectators = [{ id: 'me-s', name: 'Halvor', os: 24.8, isMe: true }];
    app.state.activeRoom.queue = [];
    app.state.activeRoom.spectatorQueue = [];
    app.state.online.room.isHost = false;
    app.state.online.room.readyMap.Halvor = true;
    mocks.sendLobbyCommand.mockClear();
    app.toggleRoomJoinQueue(); // Join queue -> observer: false with full validSlot
    expect(mocks.sendLobbyCommand).toHaveBeenLastCalledWith('choices', {
      row: 0,
      slot: {
        color_index: 0,
        color_random: true,
        country: 0,
        country_random: true,
        start_position: 'Auto',
        team: 'None',
      },
      observer: false,
    });
    expect(app.state.activeRoom.spectatorQueue).toEqual(['Halvor']);
    await flushAsync();
    expect(app.state.online.room.readyMap.Halvor).toBe(false);
    app.toggleRoomJoinQueue(); // Leave queue -> observer: true
    expect(mocks.sendLobbyCommand).toHaveBeenLastCalledWith('choices', expect.objectContaining({ observer: true }));
    expect(app.state.activeRoom.spectatorQueue).toEqual([]);

    // Host receiving spectator seat claim with valid random slot keeps a free non-colliding color
    // even when Host already holds color_index 0.
    app.state.online.room.isHost = true;
    app.state.activeRoom.maxUsers = 4;
    app.state.activeRoom.seats[0].colorIdx = 0;
    app.applyLobbyEvents({
      cursor: 9200,
      events: [
        {
          sequence: 9200,
          kind: 'choices',
          payload: {
            from: 'Halvor',
            observer: false,
            slot: {
              color_index: 0,
              color_random: true,
              country: 0,
              country_random: true,
              start_position: 'Auto',
              team: 'None',
            },
          },
        },
      ],
    });
    const seatedHalvor = app.state.activeRoom.seats.find((s) => s.name === 'Halvor')!;
    expect(seatedHalvor).toBeDefined();
    expect(seatedHalvor.colorIdx).not.toBe(0);
    expect(seatedHalvor.colorIdx).not.toBe(1);
    expect(seatedHalvor.colorRandom).toBe(false);
    expect(seatedHalvor.country).toBe('Random');

    // Already-seated guest explicitly toggling color_random=true preserves colorRandom=true;
    // native engine spectator (color_index=8, color_random=false) claiming a seat keeps a free color.
    app.applyLobbyEvents({
      cursor: 92001,
      events: [
        {
          sequence: 92001,
          kind: 'choices',
          payload: {
            from: 'Halvor',
            observer: false,
            slot: {
              color_index: seatedHalvor.colorIdx,
              color_random: true,
              country: 0,
              country_random: false,
              start_position: 'Auto',
              team: 'None',
            },
          },
        },
        {
          sequence: 92002,
          kind: 'choices',
          payload: {
            from: 'NativeSpec',
            observer: false,
            slot: {
              color_index: 8,
              color_random: false,
              country: 2,
              country_random: false,
              start_position: 'Auto',
              team: 'None',
            },
          },
        },
      ],
    });
    expect(app.state.activeRoom.seats.find((s) => s.name === 'Halvor')!.colorRandom).toBe(true);
    const nativeSeated = app.state.activeRoom.seats.find((s) => s.name === 'NativeSpec')!;
    expect(nativeSeated).toBeDefined();
    expect(nativeSeated.colorIdx).not.toBe(0);
    expect(nativeSeated.colorIdx).not.toBe(1);
    expect(nativeSeated.colorIdx).not.toBe(seatedHalvor.colorIdx);
    expect(nativeSeated.colorRandom).toBe(false);

    // buildHostOptionsPayload omits any stale non-observer name from opts.queue
    app.state.activeRoom.spectatorQueue = ['Halvor', 'GhostObserver'];
    app.state.activeRoom.spectators = [{ id: 'spec-RealObs', name: 'RealObs', os: 19, isMe: false }];
    app.state.activeRoom.queue = [{ id: 'q-RealObs', name: 'RealObs', os: 19, isMe: false }];
    const queuePayload = app.buildHostOptionsPayload() as { launch: { options: { queue?: string[] } } };
    expect(queuePayload.launch.options.queue).toEqual(['RealObs']);

    // 5. room_reopened preserves AI seats & colorRandom, and clears stale queue
    app.state.activeRoom.seats = [
      { id: 'human-Halvor', name: 'Halvor', isHost: true, isMe: true, isAi: false, os: 25, badge: 'Major', team: 0, country: 'Korea', colorIdx: 5, colorRandom: true, start: 1, ready: true },
      { id: 'ai-1', name: 'VERA AI (#1)', isHost: false, isMe: false, isAi: true, os: 20, badge: 'AI', team: 1, country: 'Iraq', colorIdx: 1, start: 2, ready: true, aiDifficulty: 0 },
    ];
    app.applyLobbyEvents({
      cursor: 9201,
      events: [
        {
          sequence: 9201,
          kind: 'room_reopened',
          payload: {
            channel: { id: 'room-re', name: 'CriticRoom', kind: 41, max_users: 4 },
            members: [{ player_id: 'p1', name: 'Halvor', flags: 1 }],
          },
        },
      ],
    });
    expect(app.state.activeRoom.seats.some((s) => s.isAi && s.aiDifficulty === 0)).toBe(true);
    expect(app.state.activeRoom.seats.find((s) => s.name === 'Halvor')?.colorRandom).toBe(true);
    expect(app.state.activeRoom.queue).toEqual([]);
    expect(app.state.activeRoom.spectatorQueue).toEqual([]);

    // 6. #room-resume-match-btn hidden while engine is running; relay_renewed refreshes resumableMatch.gameStarted.relay
    app.state.online.room.activeMatchId = 'match-resume-1';
    app.state.online.resumableMatch = {
      matchId: 'match-resume-1',
      gameStarted: { match_id: 'match-resume-1', relay: { url: 'wss://old' } },
      hostOptions: {},
      pings: [20, 25],
      pingsConfirmed: true,
      mapPath: '/maps/heck.map',
      mapName: 'Heck',
    };
    app.applyLobbyEvents({
      cursor: 9202,
      events: [{ sequence: 9202, kind: 'relay_renewed', payload: { match_id: 'match-resume-1', relay: { url: 'wss://new' } } }],
    });
    expect((app.state.online.resumableMatch.gameStarted.relay as { url: string }).url).toBe('wss://new');
    app.state.engine.running = { pid: 123, mode: 'online', label: 'Match', runDir: '/tmp/run', startedEpochMs: Date.now() };
    app.openActiveRoom();
    expect(document.getElementById('room-resume-match-btn')).toBeNull();
    app.state.engine.running = null;
    app.renderAll();
    expect(document.getElementById('room-resume-match-btn')).not.toBeNull();

    // 7. Live /page to missing user with populated roster warns instead of sending; same-language translation skipped
    app.state.online.room.members = [{ player_id: 'p1', name: 'Halvor', flags: 1 }];
    app.state.online.members = [{ player_id: 'p1', name: 'Halvor', flags: 1 }];
    mocks.sendLobbyChat.mockClear();
    const chatInput = document.getElementById('bottom-chat-input') as HTMLInputElement;
    const chatForm = document.getElementById('bottom-chat-form') as HTMLFormElement;
    chatInput.value = '/page OfflineGhost hello?';
    chatForm.dispatchEvent(new Event('submit', { cancelable: true }));
    expect(mocks.sendLobbyChat).not.toHaveBeenCalled();

    app.state.translateLang = 'en';
    mocks.translateLobbyText.mockResolvedValueOnce({ text: 'Hello world!', source: 'en' });
    app.applyLobbyEvents({
      cursor: 9203,
      events: [{ sequence: 9203, kind: 'chat', payload: { from: { name: 'Kironix' }, text: 'Hello world' } }],
    });
    await flushAsync();
    const lastRoomMsg = app.state.online.room.roomChatLines[app.state.online.room.roomChatLines.length - 1];
    expect(lastRoomMsg?.translated).toBeUndefined();

    // 8. customSelect no-op click on already-selected option does NOT fire change, and disabled action placeholders are hidden
    const teamMenu = document.getElementById('room-team-menu') as HTMLSelectElement;
    teamMenu.dispatchEvent(new MouseEvent('mousedown', { button: 0, bubbles: true, cancelable: true }));
    const menuItems = Array.from(document.querySelectorAll<HTMLButtonElement>('#vera-select-menu [data-select-opt-idx]')).map(
      (b) => b.textContent?.trim()
    );
    expect(menuItems.length).toBeGreaterThan(0);
    expect(menuItems).not.toContain('Quick Team Setup');
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));

    const creditsSel = document.getElementById('room-credits-sel') as HTMLSelectElement;
    let creditsChanges = 0;
    creditsSel.addEventListener('change', () => {
      creditsChanges += 1;
    });
    creditsSel.dispatchEvent(new MouseEvent('mousedown', { button: 0, bubbles: true, cancelable: true }));
    const selectedMenuBtn = document.querySelector<HTMLButtonElement>('#vera-select-menu .vera-select-item.is-selected')!;
    expect(selectedMenuBtn).not.toBeNull();
    selectedMenuBtn.click();
    expect(creditsChanges).toBe(0);

    // 9. Non-host guest in Online Map Gallery does NOT get a [data-room-local-map] Room button
    app.state.online.room.isHost = false;
    app.state.localMaps = [
      { path: '/maps/duel.map', filename: 'duel.map', name: 'Red Alert Duel', maxPlayers: 2, theater: 'TEMPERATE', sizeBytes: 12000, source: 'Maps', modifiedEpochMs: 1700000000000 },
    ];
    app.state.online.catalog = {
      revision: 1,
      total: 1,
      maps: [{ sha256: '1111222233334444', name: 'Red Alert Duel', fileName: 'duel.map', byteLength: 12000, players: 2, categories: ['duels'], installed: true }],
    };
    app.state.mapLibView = 'online';
    app.setTopSection('library', 'maps');
    expect(document.querySelector('[data-room-local-map]')).toBeNull();

    // 10. Native VERA20k Battle room with omitted opts.teams preserves teams when slot.team is assigned
    app.hydrateActiveRoomFromHostOptions(50, {
      launch: {
        mode: { id: 1, class: 'Battle' },
        options: { game_speed: 0 },
        humans: [
          { name: 'Halvor', role: { Player: { group: 0 } }, slot: { color_index: 2, country: 0, team: { Team: 0 } } },
          { name: 'Kironix', role: { Player: { group: 0 } }, slot: { color_index: 1, country: 1, team: { Team: 1 } } },
        ],
        opponents: [],
      },
      map_metadata: { display_name: 'Heck Freezes Over' },
    });
    expect(app.state.activeRoom.teamsCount).toBe(2);

    // Clean up live state
    app.state.online.connected = false;
    app.state.online.room.inRoom = false;
    app.state.online.room.activeMatchId = null;
    app.state.online.resumableMatch = null;
    app.state.online.catalog = null;
    mocks.isTauriRuntime.mockReturnValue(false);
  });

  it('reports the official rules a pinned room plays in map_status, ready and start, and stays unready when the game cannot play the room', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    const rm = app.state.online.room;
    app.state.online.connected = true;
    app.state.online.nickname = 'Halvor';
    app.state.engine.veraBin = '/Applications/VERA20k.app/Contents/MacOS/VERA20K';
    app.state.engine.ra2Dir = '/Games/RA2YR';
    rm.inRoom = true;
    rm.isHost = false;
    rm.revision = 0;
    const sha = 'b'.repeat(64);
    const mapProbe = {
      version: '0.4.7:abc',
      rulesDigest: 'a'.repeat(64),
      sourceSha256: sha,
      effectiveDigest: 'e'.repeat(64),
      mapDigest: 'heck-digest',
      byteLength: 10,
      maxStartWaypoints: 4,
      displayName: 'Heck Freezes Over',
      mapFileName: 'heck.map',
      officialRulesVersion: '',
      officialRulesDigest: '',
    };
    rm.localMapPath = '/maps/heck.map';
    rm.localMapProbe = mapProbe;
    rm.localMapProbeModeId = 1;
    const ruleset = { version: '2026.12.1', source_sha256: 'd'.repeat(64), byte_length: 5, files: [] };
    const launch = { mode: { id: 1 }, selected_map_file: 'heck.map', humans: [], opponents: [], options: {} };
    const options = { launch, map_metadata: { display_name: 'Heck Freezes Over', source_sha256: sha } };
    const agreed = {
      rules_digest: 'c'.repeat(64),
      official_rules_version: '2026.12.1',
      official_rules_digest: 'd'.repeat(64),
    };
    const roomProbe = {
      ...mapProbe,
      rulesDigest: agreed.rules_digest,
      officialRulesVersion: agreed.official_rules_version,
      officialRulesDigest: agreed.official_rules_digest,
    };

    // A guest probes the room the lobby sent and reports what its game will play.
    mocks.probeRoomMap.mockResolvedValueOnce(roomProbe);
    mocks.sendLobbyCommand.mockClear();
    app.applyLobbyEvents({
      cursor: 7,
      events: [{ sequence: 7, kind: 'options', payload: { revision: 3, options, official_ruleset: ruleset } }],
    });
    await vi.waitFor(() => expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('ready', expect.anything()));
    expect(mocks.probeRoomMap).toHaveBeenLastCalledWith(
      '/Applications/VERA20k.app/Contents/MacOS/VERA20K',
      '/Games/RA2YR',
      null,
      '/maps/heck.map',
      1,
      { official_ruleset: ruleset, options }
    );
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith(
      'map_status',
      expect.objectContaining({ status: 1, revision: 3, ...agreed })
    );
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith(
      'ready',
      expect.objectContaining({ ready: true, revision: 3, ...agreed })
    );

    // A game that cannot play the room leaves its player unready.
    const tooOld = 'This VERA20k build cannot play VERA 20000 Online rooms: update the game.';
    mocks.probeRoomMap.mockRejectedValueOnce(new Error(tooOld));
    mocks.sendLobbyCommand.mockClear();
    const richer = { ...options, launch: { ...launch, options: { starting_credits: 5000 } } };
    app.applyLobbyEvents({
      cursor: 8,
      events: [{ sequence: 8, kind: 'options', payload: { revision: 4, options: richer, official_ruleset: ruleset } }],
    });
    await vi.waitFor(() =>
      expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('map_status', expect.objectContaining({ revision: 4 }))
    );
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith(
      'map_status',
      expect.not.objectContaining({ official_rules_version: expect.anything() })
    );
    expect(mocks.sendLobbyCommand).not.toHaveBeenCalledWith('ready', expect.anything());

    // The failure holds for the room as it is, and the player's footer says so and offers to try
    // again, which probes anew and readies the player once the game can play the room.
    const probesAfterFailure = mocks.probeRoomMap.mock.calls.length;
    app.openActiveRoom();
    const retry = document.getElementById('room-probe-retry-btn') as HTMLButtonElement;
    expect(retry.title).toContain(tooOld);
    expect(mocks.probeRoomMap.mock.calls.length).toBe(probesAfterFailure);
    mocks.probeRoomMap.mockResolvedValueOnce(roomProbe);
    mocks.sendLobbyCommand.mockClear();
    retry.click();
    await vi.waitFor(() =>
      expect(mocks.sendLobbyCommand).toHaveBeenCalledWith(
        'ready',
        expect.objectContaining({ ready: true, revision: 4, ...agreed })
      )
    );
    expect(mocks.probeRoomMap.mock.calls.length).toBe(probesAfterFailure + 1);
    expect(document.getElementById('room-probe-retry-btn')).toBeNull();

    // The host starts with the same report, for the room as the lobby last sent it.
    rm.isHost = true;
    rm.isQuickMatch = false;
    rm.revision = 5;
    rm.hostOptions = options;
    rm.officialRuleset = ruleset;
    app.state.activeRoom.seats = [
      { id: 'h', name: 'Halvor', isHost: true, isMe: true, isAi: false, os: 20, badge: '', team: -1, country: 'America', colorIdx: 0, start: 1, ready: true },
      { id: 'g', name: 'Tanya', isHost: false, isMe: false, isAi: false, os: 20, badge: '', team: -1, country: 'Russia', colorIdx: 1, start: 2, ready: true },
    ];
    app.state.activeRoom.spectators = [];
    rm.members = [
      { name: 'Halvor', flags: 1, player_id: 'Halvor' },
      { name: 'Tanya', flags: 0, player_id: 'Tanya' },
    ];
    rm.mapStatusMap = { Halvor: 1, Tanya: 1 };
    rm.readyMap = { Halvor: true, Tanya: true };
    // A failed probe stops the start, and Start tries the probe again.
    mocks.probeRoomMap.mockRejectedValueOnce(new Error('Official ruleset download failed.'));
    mocks.sendLobbyCommand.mockClear();
    await app.startOnlineRoomMatch();
    expect(mocks.sendLobbyCommand).not.toHaveBeenCalledWith('start', expect.anything());
    mocks.probeRoomMap.mockResolvedValueOnce(roomProbe);
    await app.startOnlineRoomMatch();
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith(
      'start',
      expect.objectContaining({ revision: 5, version: '0.4.7:abc', ...agreed, effective_map_digest: 'e'.repeat(64) })
    );
    // A probe that worked holds while the room does.
    const probes = mocks.probeRoomMap.mock.calls.length;
    rm.startPending = false;
    await app.startOnlineRoomMatch();
    expect(mocks.probeRoomMap.mock.calls.length).toBe(probes);

    // Options the lobby refuses leave the room's accepted ones for the host's game to play.
    mocks.sendLobbyCommand.mockRejectedValueOnce(new Error('Invalid game settings. (invalid_options)'));
    await app.publishHostOptions();
    expect(rm.hostOptions).toBe(options);

    rm.localMapPath = null;
    rm.localMapProbe = null;
    rm.localMapProbeModeId = null;
    rm.hostOptions = null;
    rm.officialRuleset = null;
    rm.roomProbe = null;
    rm.startPending = false;
    app.state.activeRoom.seats = [];
  });

  it('resolveRoomRandomPicksBeforeStart excludes banned countries and re-rolls banned seats before start', () => {
    const prevSeats = app.state.activeRoom.seats;
    const prevBans = { ...app.state.activeRoom.options.bans };
    const prevInRoom = app.state.online.room.inRoom;
    const prevEdition = app.state.online.room.roomEdition;
    try {
      app.state.online.room.inRoom = true;
      app.state.online.room.roomEdition = 'yr';
      app.state.activeRoom.options.bans = { yuri: true, france: true, spy: false, stolenTech: false };

      for (let trial = 0; trial < 30; trial++) {
        app.state.activeRoom.seats = [
          { id: 'h1', name: 'Host', isHost: true, isMe: true, isAi: false, os: 20, badge: '', team: 0, country: 'Random', colorIdx: 0, start: 0, ready: true },
          { id: 'h2', name: 'Guest1', isHost: false, isMe: false, isAi: false, os: 20, badge: '', team: 1, country: 'Yuri', colorIdx: 1, start: 0, ready: true },
          { id: 'h3', name: 'Guest2', isHost: false, isMe: false, isAi: false, os: 20, badge: '', team: 1, country: 'France', colorIdx: 2, start: 0, ready: true },
          { id: 'h4', name: 'Guest3', isHost: false, isMe: false, isAi: false, os: 20, badge: '', team: 0, country: 'America', colorIdx: 3, start: 0, ready: true },
        ];
        expect(app.resolveRoomRandomPicksBeforeStart()).toBe(true);
        for (const s of app.state.activeRoom.seats) {
          expect(s.country).not.toBe('Random');
          expect(s.country).not.toBe('Yuri');
          expect(s.country).not.toBe('France');
        }
        expect(app.state.activeRoom.seats[3].country).toBe('America');
        const payload = app.buildHostOptionsPayload() as {
          launch: { humans: { slot: { country_random: boolean } }[] };
        };
        expect(payload.launch.humans.every((h) => h.slot.country_random === false)).toBe(true);
      }
    } finally {
      app.state.activeRoom.seats = prevSeats;
      app.state.activeRoom.options.bans = prevBans;
      app.state.online.room.inRoom = prevInRoom;
      app.state.online.room.roomEdition = prevEdition;
    }
  });

  it('syncGuestMapAndReady probes official retail MIX maps directly and preserves official flag on handover', async () => {
    const prevTauri = mocks.isTauriRuntime();
    const prevBin = app.state.engine.veraBin;
    const prevRa2 = app.state.engine.ra2Dir;
    const prevConn = app.state.online.connected;
    const prevRoom = { ...app.state.online.room };
    try {
      mocks.isTauriRuntime.mockReturnValue(true);
      mocks.downloadRoomMap.mockClear();
      mocks.probeRoomMap.mockClear();
      mocks.sendLobbyCommand.mockClear();
      app.state.engine.veraBin = '/bin/vera20k';
      app.state.engine.ra2Dir = '/game/ra2';
      app.state.online.connected = true;
      app.state.online.room.inRoom = true;
      app.state.online.room.isHost = false;
      app.state.online.room.localMapPath = null;
      app.state.online.room.officialMapFileName = null;
      app.state.online.room.localMapProbe = null;
      app.state.online.room.roomProbe = null;

      const sha = 'a'.repeat(64);
      const eff = 'b'.repeat(64);
      const rulesDigest = 'c'.repeat(64);
      const pinDigest = 'd'.repeat(64);
      app.state.online.room.officialRuleset = {
        version: 'yr-1.001-v1',
        source_sha256: pinDigest,
        byte_length: 100,
        files: [{ name: 'rulesmd.ini', byte_length: 10, source_sha256: pinDigest }, null, null, null, null],
      };
      mocks.probeRoomMap.mockResolvedValueOnce({
        version: '0.4.8:abc',
        rulesDigest,
        sourceSha256: sha,
        effectiveDigest: eff,
        mapDigest: '',
        byteLength: 123456,
        maxStartWaypoints: 8,
        displayName: 'HECK.MAP',
        mapFileName: 'HECK.MAP',
        officialRulesVersion: 'yr-1.001-v1',
        officialRulesDigest: pinDigest,
      });

      const hostOptions = {
        launch: {
          mode: { id: 1, class: 'Battle', override_file: 'MPBattleMD.ini', allies_allowed: true, must_ally: false },
          selected_map_file: 'HECK.MAP',
          humans: [],
          opponents: [],
          options: { game_speed: 0 },
        },
        map_metadata: {
          display_name: 'Heck Freezes Over',
          player_capacity: 8,
          official: true,
          byte_length: 123456,
          digest: 'orig-mix-digest-123',
          source_sha256: sha,
          effective_digest: eff,
        },
      };

      await app.syncGuestMapAndReady(7, hostOptions);

      expect(mocks.downloadRoomMap).not.toHaveBeenCalled();
      expect(mocks.probeRoomMap).toHaveBeenCalledWith(
        '/bin/vera20k',
        '/game/ra2',
        app.state.user.activeMod,
        'HECK.MAP',
        1,
        { official_ruleset: app.state.online.room.officialRuleset, options: hostOptions }
      );
      expect(app.state.online.room.localMapPath).toBeNull();
      expect(app.state.online.room.officialMapFileName).toBe('HECK.MAP');
      expect(mocks.sendLobbyCommand).toHaveBeenCalledWith(
        'map_status',
        expect.objectContaining({
          status: 1,
          revision: 7,
          map_digest: sha,
          effective_map_digest: eff,
          official_rules_version: 'yr-1.001-v1',
          official_rules_digest: pinDigest,
        })
      );
      expect(mocks.sendLobbyCommand).toHaveBeenCalledWith(
        'ready',
        expect.objectContaining({
          ready: true,
          revision: 7,
          rules_digest: rulesDigest,
          official_rules_version: 'yr-1.001-v1',
          official_rules_digest: pinDigest,
        })
      );

      // On host handover, buildHostOptionsPayload preserves official: true, digest, display_name, and HECK.MAP.
      app.state.online.room.hostOptions = hostOptions;
      app.state.online.room.isHost = true;
      const republished = app.buildHostOptionsPayload() as {
        launch: { selected_map_file: string };
        map_metadata: { official: boolean; digest: string; display_name: string };
      };
      expect(republished.launch.selected_map_file).toBe('HECK.MAP');
      expect(republished.map_metadata.official).toBe(true);
      expect(republished.map_metadata.digest).toBe('orig-mix-digest-123');
      expect(republished.map_metadata.display_name).toBe('Heck Freezes Over');
    } finally {
      app.state.engine.veraBin = prevBin;
      app.state.engine.ra2Dir = prevRa2;
      app.state.online.connected = prevConn;
      Object.assign(app.state.online.room, prevRoom);
      mocks.isTauriRuntime.mockReturnValue(prevTauri);
    }
  });

  it('preserves Classic RA2 room edition, mode override file, and Yuri exclusion across hydration and handover', () => {
    expect(
      detectRoomEdition({ version: 'ra2-1.006-v1', files: [{ name: 'rules.ini' }] }, null)
    ).toBe('ra2');
    expect(
      detectRoomEdition({ version: 'yr-1.001-v1', files: [{ name: 'rulesmd.ini' }] }, null)
    ).toBe('yr');
    expect(detectRoomEdition(null, { override_file: 'MPBattle.ini' })).toBe('ra2');
    expect(resolveOnlineGameModeForEdition(1, null, 'ra2').override_file).toBe('MPBattle.ini');
    expect(resolveOnlineGameModeForEdition(2, null, 'ra2').allies_allowed).toBe(true);

    const prevRoom = { ...app.state.online.room };
    const prevSeats = app.state.activeRoom.seats;
    const prevModeId = app.state.activeRoom.modeId;
    const prevGameModeId = app.state.activeRoom.gameModeId;
    try {
      app.state.online.room.inRoom = true;
      app.state.online.room.officialRuleset = {
        version: 'ra2-1.006-v1',
        files: [{ name: 'rules.ini' }],
      };
      app.hydrateActiveRoomFromHostOptions(3, {
        launch: {
          mode: { id: 1, class: 'Battle', override_file: 'MPBattle.ini', allies_allowed: true, must_ally: false },
          selected_map_file: 'TN02T2.MAP',
          humans: [
            { name: 'Host', role: { Player: { group: 0 } }, slot: { country: 0, country_random: false, color_index: 0, color_random: false, start_position: 'Auto', team: 'None' } },
            { name: 'Guest', role: { Player: { group: 0 } }, slot: { country: 9, country_random: false, color_index: 1, color_random: false, start_position: 'Auto', team: 'None' } },
          ],
          opponents: [],
          options: { game_speed: 0, starting_credits: 10000 },
        },
        map_metadata: { display_name: 'Tour of Egypt', official: true },
      });
      expect(app.state.online.room.roomEdition).toBe('ra2');
      // Re-rolls Yuri (index 9) out of Classic RA2 seats
      expect(app.resolveRoomRandomPicksBeforeStart()).toBe(true);
      expect(app.state.activeRoom.seats[1].country).not.toBe('Yuri');
      const payload = app.buildHostOptionsPayload() as {
        launch: { mode: { override_file: string } };
      };
      expect(payload.launch.mode.override_file).toBe('MPBattle.ini');
    } finally {
      Object.assign(app.state.online.room, prevRoom);
      app.state.activeRoom.seats = prevSeats;
      app.state.activeRoom.modeId = prevModeId;
      app.state.activeRoom.gameModeId = prevGameModeId;
    }
  });

  it('serializes, hydrates, and clears upgrade_crate_limit and extra_upgrade_crates cleanly', () => {
    expect(normalizeUpgradeCrateLimit(0)).toBe(0);
    expect(normalizeUpgradeCrateLimit(1)).toBe(0);
    expect(normalizeUpgradeCrateLimit(2)).toBe(2);
    expect(normalizeUpgradeCrateLimit(1024)).toBe(1024);
    expect(normalizeUpgradeCrateLimit(1025)).toBe(0);
    expect(normalizeUpgradeCrateLimit('16')).toBe(16);

    const prevLimit = app.state.activeRoom.options.upgradeCrateLimit;
    const prevExtra = app.state.activeRoom.options.extraUpgradeCrates;
    const prevQm = app.state.online.room.isQuickMatch;
    try {
      app.state.online.room.isQuickMatch = false;
      app.state.activeRoom.options.upgradeCrateLimit = 0;
      app.state.activeRoom.options.extraUpgradeCrates = false;
      let opts = (
        app.buildHostOptionsPayload() as { launch: { options: Record<string, unknown> } }
      ).launch.options;
      expect('upgrade_crate_limit' in opts).toBe(false);
      expect('extra_upgrade_crates' in opts).toBe(false);

      app.state.activeRoom.options.upgradeCrateLimit = 16;
      app.state.activeRoom.options.extraUpgradeCrates = true;
      opts = (
        app.buildHostOptionsPayload() as { launch: { options: Record<string, unknown> } }
      ).launch.options;
      expect(opts.upgrade_crate_limit).toBe(16);
      expect(opts.extra_upgrade_crates).toBe(true);

      // Quick Match omits both VERA crate switches
      app.state.online.room.isQuickMatch = true;
      opts = (
        app.buildHostOptionsPayload() as { launch: { options: Record<string, unknown> } }
      ).launch.options;
      expect('upgrade_crate_limit' in opts).toBe(false);
      expect('extra_upgrade_crates' in opts).toBe(false);

      // Hydrating from incoming room options restores both values
      app.state.online.room.isQuickMatch = false;
      app.hydrateActiveRoomFromHostOptions(9, {
        launch: {
          mode: { id: 1, class: 'Battle', override_file: 'MPBattleMD.ini' },
          humans: [],
          opponents: [],
          options: { game_speed: 0, upgrade_crate_limit: 64, extra_upgrade_crates: true },
        },
        map_metadata: { display_name: 'Heck' },
      });
      expect(app.state.activeRoom.options.upgradeCrateLimit).toBe(64);
      expect(app.state.activeRoom.options.extraUpgradeCrates).toBe(true);
    } finally {
      app.state.activeRoom.options.upgradeCrateLimit = prevLimit;
      app.state.activeRoom.options.extraUpgradeCrates = prevExtra;
      app.state.online.room.isQuickMatch = prevQm;
    }
  });

  it('offers Computer Takeover where the lobby takes it, for one room at a time', async () => {
    const { features, room } = app.state.online;
    const { options } = app.state.activeRoom;
    const hostRules = app.state.hostRules;
    const wasQuickMatch = room.isQuickMatch;
    const toggle = () => document.querySelector<HTMLElement>('[data-opt-toggle="computerTakeover"]');
    const sent = () =>
      (app.buildHostOptionsPayload() as { launch: { options: Record<string, unknown> } }).launch.options;
    try {
      room.isQuickMatch = false;
      app.state.online.features = [];
      app.openActiveRoom();
      app.renderAll();
      document.getElementById('room-more-options-btn')!.click();
      expect(toggle()).toBeNull();

      app.state.online.features = ['computer_takeover'];
      app.renderAll();
      expect(options.computerTakeover).toBe(false);
      expect('computer_takeover' in sent()).toBe(false);
      toggle()!.click();
      expect(options.computerTakeover).toBe(true);
      expect(sent().computer_takeover).toBe(true);
      // It makes the room unranked, so the next room starts without it.
      expect(app.state.hostRules.computerTakeover).toBe(false);

      room.isQuickMatch = true;
      expect('computer_takeover' in sent()).toBe(false);
      room.isQuickMatch = false;

      // Whoever takes over as host keeps what the room had.
      for (const on of [false, true]) {
        app.hydrateActiveRoomFromHostOptions(9, {
          launch: {
            mode: { id: 1, class: 'Battle', override_file: 'MPBattleMD.ini' },
            humans: [],
            opponents: [],
            options: { game_speed: 0, ...(on ? { computer_takeover: true } : {}) },
          },
          map_metadata: { display_name: 'Heck' },
        });
        expect(app.state.activeRoom.options.computerTakeover).toBe(on);
      }
    } finally {
      app.state.online.features = features;
      app.state.hostRules = hostRules;
      app.state.activeRoom.options.computerTakeover = false;
      room.isQuickMatch = wasQuickMatch;
      document.getElementById('room-more-options-back')?.click();
    }
  });

  it('rejects untrusted remote official map paths, handles official->custom same-SHA switches, and syncs handover before async probe', async () => {
    expect(isSafeBareLogicalMapName('XMP03T4.MAP')).toBe(true);
    expect(isSafeBareLogicalMapName('BayOPigs.mmx')).toBe(true);
    for (const bad of [
      '',
      ' ',
      '../secret.map',
      '/etc/passwd',
      '\\\\attacker\\share\\evil.map',
      'C:evil.map',
      'spawnmap.ini',
      'SPAWNMAP.INI',
      'CON',
      'NUL.map',
      'COM1',
      'LPT9.map',
      'bad\x00.map',
    ]) {
      expect(isSafeBareLogicalMapName(bad)).toBe(false);
    }

    const prevTauri = mocks.isTauriRuntime();
    const prevBin = app.state.engine.veraBin;
    const prevRa2 = app.state.engine.ra2Dir;
    const prevConn = app.state.online.connected;
    const prevRoom = { ...app.state.online.room };
    try {
      mocks.isTauriRuntime.mockReturnValue(true);
      app.state.engine.veraBin = '/bin/vera20k';
      app.state.engine.ra2Dir = '/game/ra2';
      app.state.online.connected = true;
      app.state.online.room.inRoom = true;
      app.state.online.room.isHost = false;
      app.state.online.room.localMapPath = null;
      app.state.online.room.officialMapFileName = null;
      app.state.online.room.localMapProbe = null;
      app.state.online.room.roomProbe = null;

      const sha = 'a'.repeat(64);
      const eff = 'b'.repeat(64);
      const rulesDigest = 'c'.repeat(64);
      const pinDigest = 'd'.repeat(64);
      app.state.online.room.officialRuleset = {
        version: 'yr-1.001-v1',
        source_sha256: pinDigest,
        byte_length: 100,
        files: [{ name: 'rulesmd.ini', byte_length: 10, source_sha256: pinDigest }, null, null, null, null],
      };

      // 1. Untrusted remote UNC/path in selected_map_file or display_name must never be passed to probeRoomMap
      mocks.probeRoomMap.mockClear();
      mocks.downloadRoomMap.mockClear();
      mocks.downloadRoomMap.mockRejectedValueOnce(new Error('not found'));
      const evilOpts = {
        launch: {
          mode: { id: 1, class: 'Battle', override_file: 'MPBattleMD.ini' },
          selected_map_file: '\\\\attacker\\share\\evil.map',
          humans: [],
          opponents: [],
          options: { game_speed: 0 },
        },
        map_metadata: {
          display_name: '/etc/passwd',
          official: true,
          source_sha256: sha,
          effective_digest: eff,
        },
      };
      app.hydrateActiveRoomFromHostOptions(1, evilOpts);
      expect(app.state.online.room.officialMapFileName).toBeNull();
      await app.syncGuestMapAndReady(1, evilOpts);
      expect(mocks.probeRoomMap).not.toHaveBeenCalled();
      expect(mocks.downloadRoomMap).toHaveBeenCalledWith('/bin/vera20k', sha, 'custom.map', expect.any(Function));
      mocks.downloadRoomMap.mockClear();

      // 2. Synchronous hydration sets officialMapFileName before async syncGuestMapAndReady finishes (handover-safe)
      const officialOpts = {
        launch: {
          mode: { id: 1, class: 'Battle', override_file: 'MPBattleMD.ini' },
          selected_map_file: 'XMP03T4.MAP',
          humans: [],
          opponents: [],
          options: { game_speed: 0 },
        },
        map_metadata: {
          display_name: 'Official MIX',
          official: true,
          digest: 'mix-digest-42',
          source_sha256: sha,
          effective_digest: eff,
        },
      };
      app.hydrateActiveRoomFromHostOptions(2, officialOpts);
      expect(app.state.online.room.officialMapFileName).toBe('XMP03T4.MAP');
      expect(app.state.online.room.localMapPath).toBeNull();

      // Simulate completed official probe, then switching to official: false with the SAME SHA-256
      app.state.online.room.localMapProbe = {
        version: '0.4.8:abc',
        rulesDigest,
        sourceSha256: sha,
        effectiveDigest: eff,
        mapDigest: '',
        byteLength: 1000,
        maxStartWaypoints: 4,
        displayName: 'XMP03T4.MAP',
        mapFileName: 'XMP03T4.MAP',
        officialRulesVersion: 'yr-1.001-v1',
        officialRulesDigest: pinDigest,
      };
      app.state.online.room.localMapProbeModeId = 1;

      const customSameShaOpts = {
        ...officialOpts,
        map_metadata: { ...officialOpts.map_metadata, official: false },
      };
      mocks.downloadRoomMap.mockResolvedValueOnce({ path: '/cache/same-sha.map', sha256: sha });
      mocks.probeRoomMap.mockResolvedValue({
        version: '0.4.8:abc',
        rulesDigest,
        sourceSha256: sha,
        effectiveDigest: eff,
        mapDigest: 'custom-digest',
        byteLength: 1000,
        maxStartWaypoints: 4,
        displayName: 'same-sha.map',
        mapFileName: 'same-sha.map',
        officialRulesVersion: 'yr-1.001-v1',
        officialRulesDigest: pinDigest,
      });
      mocks.sendLobbyCommand.mockClear();

      app.hydrateActiveRoomFromHostOptions(3, customSameShaOpts);
      expect(app.state.online.room.officialMapFileName).toBeNull();
      await app.syncGuestMapAndReady(3, customSameShaOpts);
      expect(mocks.downloadRoomMap).toHaveBeenCalledTimes(1);
      expect(app.state.online.room.localMapPath).toBe('/cache/same-sha.map');
      expect(mocks.sendLobbyCommand).toHaveBeenCalledWith(
        'ready',
        expect.objectContaining({ ready: true, revision: 3, official_rules_version: 'yr-1.001-v1' })
      );
    } finally {
      mocks.probeRoomMap.mockReset();
      mocks.downloadRoomMap.mockReset();
      app.state.engine.veraBin = prevBin;
      app.state.engine.ra2Dir = prevRa2;
      app.state.online.connected = prevConn;
      Object.assign(app.state.online.room, prevRoom);
      mocks.isTauriRuntime.mockReturnValue(prevTauri);
    }
  });

  it('ensureHostMapProbed passes room pin for RA2 edition and publishHostOptions aborts on probe failure', async () => {
    const prevTauri = mocks.isTauriRuntime();
    const prevBin = app.state.engine.veraBin;
    const prevRa2 = app.state.engine.ra2Dir;
    const prevConn = app.state.online.connected;
    const prevRoom = { ...app.state.online.room };
    try {
      mocks.isTauriRuntime.mockReturnValue(true);
      app.state.engine.veraBin = '/bin/vera20k';
      app.state.engine.ra2Dir = '/game/ra2';
      app.state.online.connected = true;
      app.state.online.room.inRoom = true;
      app.state.online.room.isHost = true;
      app.state.online.room.roomEdition = 'ra2';
      app.state.online.room.localMapPath = null;
      app.state.online.room.officialMapFileName = 'BayOPigs.mmx';
      app.state.online.room.localMapProbe = null;
      app.state.online.room.localMapProbeModeId = null;
      const pin = {
        version: 'ra2-1.006-v1',
        source_sha256: 'd'.repeat(64),
        byte_length: 100,
        files: [{ name: 'rules.ini', byte_length: 10, source_sha256: 'd'.repeat(64) }, null, null, null, null],
      };
      const prevOpts = {
        launch: { mode: { id: 1, class: 'Battle', override_file: 'MPBattle.ini' }, selected_map_file: 'BayOPigs.mmx' },
        map_metadata: { official: true, display_name: 'Bay of Pigs', digest: 'orig-dig' },
      };
      app.state.online.room.officialRuleset = pin;
      app.state.online.room.hostOptions = prevOpts;

      // Probe failure must stop publishHostOptions instead of sending source_sha256: 0000...
      mocks.probeRoomMap.mockRejectedValueOnce(new Error('probe failed'));
      mocks.sendLobbyCommand.mockClear();
      await app.publishHostOptions(false);
      expect(mocks.probeRoomMap).toHaveBeenCalledWith(
        '/bin/vera20k',
        '/game/ra2',
        app.state.user.activeMod,
        'BayOPigs.mmx',
        expect.any(Number),
        { official_ruleset: pin, options: prevOpts }
      );
      expect(mocks.sendLobbyCommand).not.toHaveBeenCalledWith('options', expect.anything());
    } finally {
      mocks.probeRoomMap.mockReset();
      app.state.engine.veraBin = prevBin;
      app.state.engine.ra2Dir = prevRa2;
      app.state.online.connected = prevConn;
      Object.assign(app.state.online.room, prevRoom);
      mocks.isTauriRuntime.mockReturnValue(prevTauri);
    }
  });

  it('filters Classic RA2 modes (no Team Game id 9), honors RA2 FFA allies_allowed, and clears residual bans in Quick Match', () => {
    const ra2Modes = getAvailableOnlineModesForEdition(null, 'ra2');
    expect(ra2Modes.some((m) => m.id === 9)).toBe(false);
    expect(ra2Modes.some((m) => m.id === 3)).toBe(false);
    expect(ra2Modes.find((m) => m.id === 2)?.allies_allowed).toBe(true);

    const prevRoom = { ...app.state.online.room };
    const prevOptions = structuredClone(app.state.activeRoom.options);
    const prevSeats = app.state.activeRoom.seats;
    const prevModeId = app.state.activeRoom.modeId;
    const prevGameModeId = app.state.activeRoom.gameModeId;
    const prevTeamsCount = app.state.activeRoom.teamsCount;
    const prevPaired = app.state.online.qm.paired;
    try {
      // Classic RA2 Free For All preserves allies_allowed switches and explicit teams
      app.state.online.room.inRoom = true;
      app.state.online.room.isQuickMatch = false;
      app.state.online.room.officialRuleset = { version: 'ra2-1.006-v1', files: [{ name: 'rules.ini' }] };
      app.hydrateActiveRoomFromHostOptions(4, {
        launch: {
          mode: { id: 2, class: 'FreeForAll', override_file: 'MPFreeForAll.ini', allies_allowed: true, must_ally: false },
          selected_map_file: 'BayOPigs.mmx',
          humans: [
            { name: 'Host', role: { Player: { group: 0 } }, slot: { country: 0, country_random: false, color_index: 0, color_random: false, start_position: 'Auto', team: { Team: 0 } } },
            { name: 'Guest', role: { Player: { group: 0 } }, slot: { country: 1, country_random: false, color_index: 1, color_random: false, start_position: 'Auto', team: { Team: 1 } } },
          ],
          opponents: [],
          options: { game_speed: 0, ally_change_allowed: true, build_off_ally: true },
        },
        map_metadata: { display_name: 'Bay of Pigs', official: true },
      });
      expect(app.state.activeRoom.teamsCount).toBe(2);
      const ra2FfaPayload = app.buildHostOptionsPayload() as {
        launch: {
          mode: { override_file: string; allies_allowed: boolean };
          options: { ally_change_allowed: boolean; build_off_ally: boolean };
        };
      };
      expect(ra2FfaPayload.launch.mode.override_file).toBe('MPFreeForAll.ini');
      expect(ra2FfaPayload.launch.mode.allies_allowed).toBe(true);
      expect(ra2FfaPayload.launch.options.ally_change_allowed).toBe(true);
      expect(ra2FfaPayload.launch.options.build_off_ally).toBe(true);

      // Quick Match clears residual custom-room bans/crates/edition and never sets country_random: true on Yuri/France
      app.state.activeRoom.options.bans = { yuri: true, france: true, spy: true, stolenTech: true };
      app.state.activeRoom.options.upgradeCrateLimit = 16;
      app.state.activeRoom.options.extraUpgradeCrates = true;
      app.state.online.room.isHost = true;
      app.state.online.room.isQuickMatch = true;
      app.state.online.qm.paired = {
        seed: 99,
        host: { name: 'Host', country: 9, color: 0 },
        guest: { name: 'Guest', country: 2, color: 1 },
      };
      app.applyResolvedQuickMatchSetup();
      expect(app.state.activeRoom.options.bans).toEqual({
        yuri: false,
        france: false,
        spy: false,
        stolenTech: false,
      });
      expect(app.state.activeRoom.options.upgradeCrateLimit).toBe(0);
      expect(app.state.activeRoom.options.extraUpgradeCrates).toBe(false);
      expect(app.state.online.room.roomEdition).toBe('yr');
      expect(app.state.online.room.officialMapFileName).toBeNull();
      const qmPayload = app.buildHostOptionsPayload() as {
        watching?: string;
        launch: { humans: { slot: { country: number; country_random: boolean } }[] };
      };
      expect(qmPayload.watching).toBe('live');
      expect(qmPayload.launch.humans[0].slot.country).toBe(9);
      expect(qmPayload.launch.humans[0].slot.country_random).toBe(false);
      expect(qmPayload.launch.humans[1].slot.country).toBe(2);
      expect(qmPayload.launch.humans[1].slot.country_random).toBe(false);
    } finally {
      Object.assign(app.state.online.room, prevRoom);
      app.state.activeRoom.options = prevOptions;
      app.state.activeRoom.seats = prevSeats;
      app.state.activeRoom.modeId = prevModeId;
      app.state.activeRoom.gameModeId = prevGameModeId;
      app.state.activeRoom.teamsCount = prevTeamsCount;
      app.state.online.qm.paired = prevPaired;
    }
  });

  it('lists all active games with version and non-watchable guards, skips other-version auto-join, and handles watch_kicked events', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.online.connected = true;
    app.state.online.initialSnapshotPending = false;
    app.state.online.room.inRoom = false;
    app.state.topSection = 'multiplayer';
    app.state.subTab = 'lobbies';
    app.state.queuedRunningIds.clear();

    const joinSpy = mocks.joinLobbyRoom;
    joinSpy.mockClear();

    // Queue a room id that collides with an other_version open channel: snapshot must NOT auto-join it.
    app.state.queuedRunningIds.add('chan-other-ver');
    app.applyLobbySnapshot({
      channels: [
        {
          id: 'chan-other-ver',
          name: 'OtherBuild Room',
          kind: 41,
          users: 2,
          max_users: 4,
          tournament: 0,
          flags: 0,
          game_flags: 0,
          ping: 25,
          ex_info: '',
          other_version: true,
          version: '0.9.9',
        },
        {
          id: 'chan-other-ver-nov',
          name: 'UnknownBuild Room',
          kind: 41,
          users: 1,
          max_users: 2,
          tournament: 0,
          flags: 0,
          game_flags: 0,
          ping: 30,
          ex_info: '',
          other_version: true,
        },
      ],
      matches: [
        {
          match_id: 'watch-live-1',
          name: 'Live Watchable Game',
          room_id: 'room-live-1',
          map: 'Heck Freezes Over',
          mode: 'Battle',
          players: 2,
          names: ['HostA', 'GuestB'],
          watchers: 1,
          max_watchers: 10,
          delay_seconds: 0,
        },
      ],
      running: [
        {
          match_id: 'run-qm-null',
          name: 'Quick Match Game',
          room_id: null,
          map: 'Tour of Egypt',
          mode: 'Battle',
          players: 2,
          names: ['P1', 'P2'],
        },
        {
          match_id: 'run-qm-empty',
          name: 'Empty RoomId Game',
          room_id: '',
          map: 'Tour of Egypt',
          mode: 'Battle',
          players: 2,
          names: ['P3', 'P4'],
        },
        {
          match_id: 'run-passworded',
          name: 'Locked Private Match',
          room_id: 'room-locked-1',
          map: 'Country Swing',
          mode: 'Battle',
          players: 4,
          names: ['L1', 'L2', 'L3', 'L4'],
          keyed: true,
        },
      ],
      stats: null,
    });
    expect(joinSpy).not.toHaveBeenCalled();
    expect(app.state.queuedRunningIds.has('chan-other-ver')).toBe(true);
    app.state.queuedRunningIds.clear();

    // 1. Other-version open room: dimmed, version badge shown, Spectate hidden, CTA warns instead of joining.
    app.state.selectedRoomId = 'chan-other-ver';
    app.renderAll();
    const otherRow = document.querySelector<HTMLElement>('[data-lobby-row="chan-other-ver"]')!;
    expect(otherRow.classList.contains('opacity-75')).toBe(true);
    expect(otherRow.textContent).toContain('v0.9.9');
    expect(document.getElementById('cta-spectate-lobby')).toBeNull();
    expect(document.getElementById('cta-primary-lobby')?.textContent?.trim()).toBe('Other Version');
    document.getElementById('cta-primary-lobby')!.click();
    expect(joinSpy).not.toHaveBeenCalled();

    // Fallback badge when version string is omitted.
    const noVerRow = document.querySelector<HTMLElement>('[data-lobby-row="chan-other-ver-nov"]')!;
    expect(noVerRow.textContent).toContain('Other version');

    // 2. Non-reopenable running matches (room_id: null and room_id: "") show In Progress and do not queue.
    for (const id of ['run-qm-null', 'run-qm-empty']) {
      app.state.selectedRoomId = id;
      app.renderAll();
      expect(document.getElementById('cta-primary-lobby')?.textContent?.trim()).toBe('In Progress');
      document.getElementById('cta-primary-lobby')!.click();
      expect(app.state.queuedRunningIds.size).toBe(0);
    }

    // 3. Passworded running match stays non-watchable (`running`), dimmed, with lock icon and non-watch CTA.
    app.state.selectedRoomId = 'run-passworded';
    app.renderAll();
    const lockedRow = document.querySelector<HTMLElement>('[data-lobby-row="run-passworded"]')!;
    expect(lockedRow.classList.contains('opacity-75')).toBe(true);
    expect(lockedRow.querySelector('svg rect[x="3"][y="11"]')).not.toBeNull();
    expect(document.getElementById('cta-primary-lobby')?.textContent?.trim()).not.toBe('Watch Stream');

    // 4. watch_kicked event removes the match from liveMatches immediately and displays a warning toast.
    expect(app.state.online.liveMatches.some((m) => m.match_id === 'watch-live-1')).toBe(true);
    app.applyLobbyEvents({
      cursor: 10,
      events: [{ kind: 'watch_kicked', payload: { match_id: 'watch-live-1', by: 'HostA', banned: true } }],
    });
    expect(app.state.online.liveMatches.some((m) => m.match_id === 'watch-live-1')).toBe(false);
    expect(document.getElementById('toast-root')?.textContent).toContain("Banned from watching HostA's games");

    app.applyLobbyEvents({
      cursor: 11,
      events: [{ kind: 'watch_kicked', payload: { match_id: 'watch-live-2', by: 'HostA', banned: false } }],
    });
    expect(document.getElementById('toast-root')?.textContent).toContain('Removed from watching by HostA');
  });

  it('restores allowSpectators and spectator toggle when switching away from Cooperative mode', () => {
    app.openActiveRoom();
    app.state.online.room.isHost = true;
    setActiveRoomGameMode(3);
    expect(app.state.activeRoom.allowSpectators).toBe(false);
    app.renderAll();
    expect((document.getElementById('room-spec-toggle') as HTMLButtonElement | null)?.disabled).toBe(true);

    setActiveRoomGameMode(1);
    expect(app.state.activeRoom.allowSpectators).toBe(true);
    app.renderAll();
    const specToggle = document.getElementById('room-spec-toggle') as HTMLButtonElement | null;
    expect(specToggle).not.toBeNull();
    expect(specToggle?.disabled).toBe(false);
  });

  it('prompts for room password when watching a passworded live match and forwards it to watchLiveMatch', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.watchLiveMatch.mockResolvedValueOnce({ pid: 4242, logPath: '/tmp/watch.log', mode: 'watch' });
    app.state.online.connected = true;
    app.state.engine.veraBin = '/bin/vera20k';
    app.state.engine.ra2Dir = '/games/ra2';
    app.state.online.liveMatches = [
      {
        match_id: 'watch-locked-1',
        name: 'Private Showmatch',
        room_id: 'room-priv-1',
        map: 'Heck Freezes Over',
        mode: 'Battle',
        players: 2,
        names: [],
        watchers: 1,
        max_watchers: 10,
        delay_seconds: 0,
        keyed: true,
      },
    ];
    app.state.online.liveRunning = [];
    app.state.selectedRoomId = 'watch-locked-1';
    app.renderAll();

    const row = document.querySelector<HTMLElement>('[data-lobby-row="watch-locked-1"]')!;
    expect(row).not.toBeNull();
    expect(row.querySelector('svg rect[x="3"][y="11"]')).not.toBeNull();
    document.getElementById('cta-primary-lobby')!.click();

    const passInput = document.getElementById('wm-pass') as HTMLInputElement | null;
    expect(passInput).not.toBeNull();
    passInput!.value = 'topsecret';
    document.getElementById('wm-form')!.dispatchEvent(new Event('submit', { cancelable: true }));
    await flushAsync();

    expect(mocks.watchLiveMatch).toHaveBeenCalledWith(
      '/bin/vera20k',
      '/games/ra2',
      'watch-locked-1',
      null,
      'topsecret'
    );
  });

  it('shows a notice instead of falling back to another match or crashing when a watch target disappears', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.watchLiveMatch.mockClear();
    app.state.online.connected = true;
    app.state.online.liveChannels = [];
    app.state.online.liveRunning = [];
    app.state.online.liveMatches = [
      {
        match_id: 'watch-stale',
        name: 'Stale Showmatch',
        room_id: 'room-stale',
        map: 'Heck Freezes Over',
        mode: 'Battle',
        players: 2,
        names: ['P1', 'P2'],
        watchers: 0,
        max_watchers: 10,
        delay_seconds: 0,
      },
      {
        match_id: 'watch-other',
        name: 'Different Live Match',
        room_id: 'room-other',
        map: 'Country Swing',
        mode: 'Battle',
        players: 2,
        names: ['P3', 'P4'],
        watchers: 1,
        max_watchers: 10,
        delay_seconds: 0,
        keyed: true,
      },
    ];
    app.state.topSection = 'multiplayer';
    app.state.subTab = 'watch';
    app.renderAll();

    // Remove the clicked match while another watchable match remains: must NOT fall back to watch-other.
    const staleBtn = document.querySelector<HTMLButtonElement>('[data-watch-id="watch-stale"]')!;
    expect(staleBtn).not.toBeNull();
    app.state.online.liveMatches = app.state.online.liveMatches.filter((m) => m.match_id !== 'watch-stale');
    staleBtn.click();
    await flushAsync();

    expect(document.getElementById('wm-form')).toBeNull();
    expect(document.getElementById('toast-root')?.textContent).toContain(
      'This match is no longer available to watch.'
    );
    expect(mocks.watchLiveMatch).not.toHaveBeenCalled();

    // Remove ALL watchable matches (and clear demo rooms): must NOT throw reading `w.locked`.
    const prevRooms = app.state.rooms;
    app.state.online.liveMatches = [];
    app.state.rooms = [];
    try {
      expect(() => staleBtn.click()).not.toThrow();
      await flushAsync();
      expect(document.getElementById('wm-form')).toBeNull();
      expect(mocks.watchLiveMatch).not.toHaveBeenCalled();
    } finally {
      app.state.rooms = prevRooms;
    }
  });

  it('respects auto_ready: false for guests and toggles ready manually via #room-guest-ready-btn', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    const sha = 'a'.repeat(64);
    const probe = { version: '0.5.0', sourceSha256: sha, effectiveDigest: 'b'.repeat(64), rulesDigest: 'd'.repeat(64) };
    app.state.online.connected = true;
    app.state.online.nickname = 'Kironix';
    app.state.online.features = ['auto_ready_option'];
    const r = app.state.activeRoom;
    r.seats = r.seats.slice(0, 2);
    for (const seat of r.seats) seat.isMe = seat.name === 'Kironix';
    r.spectators = [];
    const members = r.seats.map(({ name }) => ({ name, flags: 0, player_id: name }));
    Object.assign(app.state.online.room, {
      inRoom: true, isHost: false, hostName: 'Halvor', revision: 4, members,
      localMapProbe: null, officialRuleset: null, autoReady: true,
    });
    Object.assign(app.state.engine, { veraBin: '/bin/vera20k', ra2Dir: '/game', liveProbeJson: sampleProbe() });
    app.openActiveRoom();

    const manualOpts = {
      auto_ready: false,
      launch: {
        selected_map_file: 'test.map',
        mode: { id: 1 },
        humans: [
          { name: 'Halvor', role: { Player: { group: 0 } }, slot: { country: 0, color_index: 0, start_position: 'Auto', team: 'None' } },
          { name: 'Kironix', role: { Player: { group: 0 } }, slot: { country: 1, color_index: 1, start_position: 'Auto', team: 'None' } },
        ],
        opponents: [],
        options: {},
      },
      map_metadata: { source_sha256: sha, effective_digest: probe.effectiveDigest },
    };

    mocks.downloadRoomMap.mockResolvedValueOnce({ path: '/maps/test.map' });
    mocks.probeRoomMap.mockResolvedValueOnce(probe);
    app.applyLobbyEvents({ cursor: 0, events: [{ kind: 'options', payload: { revision: 5, options: manualOpts } }] });
    await vi.waitFor(() => expect(app.state.online.room.mapStatusMap.Kironix).toBe(1));

    // Must NOT auto-send ready: true when host disabled Auto-Ready.
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('map_status', expect.objectContaining({ status: 1, revision: 5 }));
    expect(mocks.sendLobbyCommand).not.toHaveBeenCalledWith('ready', expect.anything());
    expect(app.state.online.room.readyMap.Kironix).toBe(false);
    expect(document.querySelector<HTMLElement>('[data-room-status-for="Kironix"]')?.textContent).toBe('Not ready');

    const readyBtn = document.getElementById('room-guest-ready-btn') as HTMLButtonElement | null;
    expect(readyBtn).not.toBeNull();
    expect(readyBtn!.disabled).toBe(false);
    expect(readyBtn!.textContent).toBe('READY');

    // Manual click sends ready: true.
    readyBtn!.click();
    await vi.waitFor(() => expect(app.state.online.room.readyMap.Kironix).toBe(true));
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('ready', expect.objectContaining({
      ready: true,
      revision: 5,
      map_digest: sha,
      effective_map_digest: probe.effectiveDigest,
    }));
    expect(document.querySelector<HTMLElement>('[data-room-status-for="Kironix"]')?.textContent).toBe('');
    expect(readyBtn!.textContent).toContain('READY');

    // Second click cancels ready (sends ready: false).
    readyBtn!.click();
    await vi.waitFor(() => expect(app.state.online.room.readyMap.Kironix).toBe(false));
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('ready', expect.objectContaining({ ready: false, revision: 5 }));
    expect(document.querySelector<HTMLElement>('[data-room-status-for="Kironix"]')?.textContent).toBe('Not ready');

    // Final start options without auto_ready resume automatic ready.
    const startOpts = { ...manualOpts };
    delete (startOpts as Record<string, unknown>).auto_ready;
    app.applyLobbyEvents({ cursor: 0, events: [{ kind: 'options', payload: { revision: 6, options: startOpts } }] });
    await vi.waitFor(() => expect(app.state.online.room.readyMap.Kironix).toBe(true));
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('ready', expect.objectContaining({ ready: true, revision: 6 }));
    expect(document.getElementById('room-guest-ready-btn')).toBeNull();
  });

  it('blocks premature start in auto_ready: false rooms, keeps autoReady across start resolve echo, and restores auto_ready: false on start_rejected', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    const sha = 'b'.repeat(64);
    const probe = {
      version: '0.5.0',
      rulesDigest: 'a'.repeat(64),
      sourceSha256: sha,
      effectiveDigest: 'c'.repeat(64),
      mapDigest: 'd'.repeat(32),
      byteLength: 1024,
      displayName: 'Manual Ready Start Map',
      maxStartWaypoints: 2,
    };
    app.state.online.connected = true;
    app.state.online.nickname = 'Halvor';
    app.state.online.features = ['auto_ready_option'];
    const r = app.state.activeRoom;
    r.seats = r.seats.slice(0, 2);
    r.seats[0].name = 'Halvor';
    r.seats[0].isHost = true;
    r.seats[0].isMe = true;
    r.seats[0].country = 'Random';
    r.seats[0].colorRandom = true;
    r.seats[1].name = 'Kironix';
    r.seats[1].isHost = false;
    r.seats[1].isMe = false;
    r.seats[1].country = 'Random';
    r.seats[1].colorRandom = true;
    r.spectators = [];
    const members = [
      { name: 'Halvor', flags: 1, player_id: 'Halvor' },
      { name: 'Kironix', flags: 0, player_id: 'Kironix' },
    ];
    Object.assign(app.state.online.room, {
      inRoom: true,
      isHost: true,
      hostName: 'Halvor',
      revision: 3,
      members,
      localMapPath: '/maps/manual.map',
      localMapProbe: probe,
      localMapProbeModeId: 1,
      officialRuleset: null,
      autoReady: false,
      startSuppressedAutoReady: false,
      mapStatusMap: { Halvor: 1, Kironix: 1 },
      readyMap: { Halvor: true, Kironix: false },
    });
    Object.assign(app.state.engine, { veraBin: '/bin/vera20k', ra2Dir: '/game', liveProbeJson: sampleProbe() });
    app.openActiveRoom();
    mocks.sendLobbyCommand.mockClear();

    // Guest has NOT clicked Ready yet: Start must block BEFORE resolving random picks
    // so it never sends an auto-ready options revision.
    await app.startOnlineRoomMatch();
    expect(mocks.sendLobbyCommand.mock.calls).toEqual([['ping', {}]]);
    expect(r.seats[0].country).toBe('Random');
    expect(r.seats[1].country).toBe('Random');

    // Guest clicks Ready: Start resolves random picks and sends options omitting auto_ready.
    app.state.online.room.readyMap.Kironix = true;
    await app.startOnlineRoomMatch();
    const calls1 = mocks.sendLobbyCommand.mock.calls as unknown as [string, Record<string, unknown>][];
    const resolvedCall = calls1.find(([cmd]) => cmd === 'options');
    expect(resolvedCall).toBeDefined();
    const resolvedOptions = resolvedCall![1].options as Record<string, unknown>;
    expect('auto_ready' in resolvedOptions).toBe(false);
    expect(app.state.online.room.startSuppressedAutoReady).toBe(true);

    // When the lobby echoes the host's start-resolve options (without auto_ready),
    // the host must keep rm.autoReady = false instead of clobbering it to true.
    app.applyLobbyEvents({
      cursor: 0,
      events: [{ kind: 'options', payload: { revision: 4, options: resolvedOptions } }],
    });
    await vi.waitFor(() => expect(app.state.online.room.mapStatusMap.Halvor).toBe(1));
    expect(app.state.online.room.autoReady).toBe(false);
    expect(app.state.online.room.startSuppressedAutoReady).toBe(true);

    // Guest auto-readies on the resolved revision, then start gets start_rejected:
    // host must automatically re-publish options with auto_ready: false.
    app.state.online.room.mapStatusMap.Kironix = 1;
    app.state.online.room.readyMap.Kironix = true;
    mocks.sendLobbyCommand.mockClear();
    mocks.sendLobbyCommand.mockResolvedValueOnce({
      events: [{ kind: 'start_rejected', payload: { message: 'Players changed.' } }] as never[],
    });

    await app.startOnlineRoomMatch();
    await vi.waitFor(() => {
      const calls2 = mocks.sendLobbyCommand.mock.calls as unknown as [string, Record<string, unknown>][];
      expect(calls2.some(([cmd]) => cmd === 'options')).toBe(true);
    });
    const calls2 = mocks.sendLobbyCommand.mock.calls as unknown as [string, Record<string, unknown>][];
    const restoreCall = calls2.find(([cmd]) => cmd === 'options');
    expect((restoreCall![1].options as Record<string, unknown>).auto_ready).toBe(false);
    expect(app.state.online.room.startSuppressedAutoReady).toBe(false);
    expect(app.state.online.room.autoReady).toBe(false);
  });

  it('disables #room-guest-ready-btn after a guest changes choices until the host publishes a new revision', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    const sha = '1'.repeat(64);
    const probe = {
      version: '0.5.0',
      rulesDigest: '2'.repeat(64),
      sourceSha256: sha,
      effectiveDigest: '3'.repeat(64),
      mapDigest: '4'.repeat(32),
      byteLength: 2048,
      displayName: 'Choice Invalidation Map',
    };
    mocks.downloadRoomMap.mockResolvedValueOnce({ path: '/maps/choice.map' });
    mocks.probeRoomMap.mockResolvedValueOnce(probe);
    app.state.online.connected = true;
    app.state.online.nickname = 'Kironix';
    const r = app.state.activeRoom;
    r.seats = r.seats.slice(0, 2);
    for (const seat of r.seats) seat.isMe = seat.name === 'Kironix';
    r.spectators = [];
    const members = r.seats.map(({ name }) => ({ name, flags: 0, player_id: name }));
    Object.assign(app.state.online.room, {
      inRoom: true,
      isHost: false,
      hostName: 'Halvor',
      revision: 1,
      members,
      officialRuleset: null,
      autoReady: true,
    });
    Object.assign(app.state.engine, { veraBin: '/bin/vera20k', ra2Dir: '/game', liveProbeJson: sampleProbe() });
    app.openActiveRoom();

    const incomingOptions = {
      auto_ready: false,
      launch: {
        selected_map_file: 'choice.map',
        mode: { id: 1 },
        humans: [
          { name: 'Halvor', role: { Player: { group: 0 } }, slot: { country: 0, color_index: 0, start_position: 'Auto', team: 'None' } },
          { name: 'Kironix', role: { Player: { group: 0 } }, slot: { country: 1, color_index: 1, start_position: 'Auto', team: 'None' } },
        ],
        opponents: [],
        options: {},
      },
      map_metadata: { source_sha256: sha, effective_digest: probe.effectiveDigest },
    };
    app.applyLobbyEvents({ cursor: 0, events: [{ kind: 'options', payload: { revision: 2, options: incomingOptions } }] });
    await vi.waitFor(() => {
      const btn = document.querySelector<HTMLButtonElement>('#room-guest-ready-btn');
      expect(btn && !btn.disabled).toBe(true);
    });
    mocks.sendLobbyCommand.mockClear();

    // Guest changes their country choice: pendingReadyPayload must be cleared and
    // #room-guest-ready-btn must disable so no stale-revision ready can be sent.
    const mySeatId = r.seats.find((s) => s.isMe)!.id;
    const countrySelect = document.querySelector<HTMLSelectElement>(`[data-seat-country="${mySeatId}"]`)!;
    expect(countrySelect).not.toBeNull();
    countrySelect.value = 'Iraq';
    countrySelect.dispatchEvent(new Event('change', { bubbles: true }));
    await vi.waitFor(() =>
      expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('choices', expect.anything())
    );
    expect(app.state.online.room.pendingReadyPayload).toBeNull();
    const readyBtn = document.querySelector<HTMLButtonElement>('#room-guest-ready-btn')!;
    expect(readyBtn.disabled).toBe(true);
    mocks.sendLobbyCommand.mockClear();
    readyBtn.click();
    await Promise.resolve();
    expect(mocks.sendLobbyCommand).not.toHaveBeenCalledWith('ready', expect.anything());
  });

  it('styles notReady in amber and scopes readiness colors away from #room-guest-ready-btn', async () => {
    const fs = await import('node:fs');
    const path = await import('node:path');
    const css = fs.readFileSync(
      path.resolve(__dirname, '../features/socialDock.css'),
      'utf8'
    );
    expect(css).not.toMatch(/^\s*\[data-readiness\]\s*\{/m);
    expect(css).toMatch(/\[data-readiness=notReady\][^{]*\{\s*color:#ffd483;/);
    expect(css).toMatch(/:is\(\[data-room-status-for\],\[data-room-seat-ready\],\[data-room-guest-status\]\)\[data-readiness\]:not\(\[data-readiness=ready\]\)\s*\{\s*color:#ffaba6;/);
  });

  it('rejects ambiguous or invalid native seat credits', () => {
    const human = { row: 4, player: 'Player', credits: 100 };
    expect(seatCreditsFor([human], 4, 'player')).toBeUndefined();
    expect(seatCreditsFor([human], 4)).toBeUndefined();
    expect(seatCreditsFor([human, human], 4, 'Player')).toBeUndefined();
    expect(seatCreditsFor([{ ...human, row: 120 }], 120, 'Player')).toBeUndefined();
    const name = '界'.repeat(22);
    expect(seatCreditsFor([{ ...human, player: name }], 4, name)).toBeUndefined();
    for (const credits of [-1, 1_000_001, 1.5, '12', NaN]) {
      expect(seatCreditsFor([null, { ...human, credits }], 4, 'Player')).toBeUndefined();
    }
  });

  it('only republishes /hc for the same House owners in ordinary rooms', () => {
    const room = app.state.activeRoom;
    const human = (name: string, raw_slot_index: number) => ({
      name, raw_slot_index, role: { Player: { group: 0 } }, slot: { start_position: { Position: 1 } },
    });
    const launch = {
      mode: { id: 1 },
      humans: [human('First', 3), human('Shared', 4), { ...human('Watcher', 5), role: 'Observer' }],
      opponents: [{ raw_slot_index: 7 }],
      options: { seat_credits: [
        { row: 3, player: 'First', credits: 8000 },
        { row: 4, player: 'Shared', credits: 7000 },
        { row: 5, player: 'Watcher', credits: 6000 },
        { row: 7, player: 'Gone', credits: 5000 },
      ] },
    };
    app.hydrateActiveRoomFromHostOptions(1, { launch });
    const credits = () => (app.buildHostOptionsPayload().launch as { options: Record<string, unknown> }).options.seat_credits;
    expect(credits()).toEqual([{ row: 0, player: 'First', credits: 8000 }]);
    room.options.credits = 25000;
    expect(credits()).toEqual([{ row: 0, player: 'First', credits: 8000 }]);
    app.state.online.room.isQuickMatch = true;
    expect(credits()).toBeUndefined();
    app.state.online.room.isQuickMatch = false;
    room.seats[0].name = 'Replacement';
    expect(credits()).toBeUndefined();
    app.hydrateActiveRoomFromHostOptions(2, { launch: { ...launch, mode: { id: 3 } } });
    expect(credits()).toBeUndefined();
    app.hydrateActiveRoomFromHostOptions(3, { launch });
    expect(credits()).toBeDefined();
    app.hydrateActiveRoomFromHostOptions(4, { launch: { ...launch, options: {} } });
    expect(credits()).toBeUndefined();
    app.hydrateActiveRoomFromHostOptions(5, { launch });
    app.hydrateActiveRoomFromHostOptions(6, { launch: { ...launch, humans: [], opponents: [] } });
    expect(credits()).toBeUndefined();
  });

  it('keeps the lowest native row as the shared-start owner when host handover compacts rows', () => {
    const human = (name: string, raw_slot_index: number) => ({
      name, raw_slot_index, role: { Player: { group: 0 } },
      slot: { start_position: raw_slot_index === 0 ? 'Auto' : { Position: 1 }, color_index: raw_slot_index },
    });
    app.state.online.nickname = 'EarlierGuest';
    Object.assign(app.state.online.room, { isHost: false, hostName: 'OldHost', inRoom: true });
    app.hydrateActiveRoomFromHostOptions(1, {
      launch: {
        mode: { id: 1 },
        humans: [human('OldHost', 0), human('EarlierGuest', 4), human('LaterGuest', 1)],
        opponents: [{ raw_slot_index: 2 }],
        options: { seat_credits: [{ row: 1, player: 'LaterGuest', credits: 8000 }, { row: 2, credits: 6000 }] },
      },
    });
    app.applyLobbyEvents({
      cursor: 1, events: [{ kind: 'host_changed', payload: { member: { name: 'EarlierGuest' } } }],
    });
    const launch = app.buildHostOptionsPayload().launch as {
      humans: { name: string; raw_slot_index: number }[];
      options: { seat_credits: unknown };
      pre_fill_house_roster: { human_nodes: unknown };
    };
    expect(launch.options.seat_credits).toEqual([
      { row: 0, player: 'LaterGuest', credits: 8000 }, { row: 2, credits: 6000 },
    ]);
    expect(launch.humans.map((s) => [s.name, s.raw_slot_index])).toEqual([['EarlierGuest', 1], ['LaterGuest', 0]]);
    expect(launch.pre_fill_house_roster.human_nodes).toEqual([{ source_order: 0, priority: 1, observer: false }]);
    expect(roomStartOwners(app.state.activeRoom.seats, STOCK_ROOM_MODES[0])[0].name).toBe('LaterGuest');
  });

  it('preserves seat credits, host rules and AI/bot seats across handover, start, rematch and reset', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.online.connected = true;
    app.state.online.features = ['auto_ready_option'];
    app.state.online.nickname = 'LauncherGuest';
    app.state.user.name = 'LauncherGuest';
    const mapSha = 'c'.repeat(64);
    const botSha = 'a'.repeat(64);
    Object.assign(app.state.engine, {
      veraBin: '/bin/vera20k',
      ra2Dir: '/games/ra2',
      liveProbeJson: sampleProbe(),
    });
    const cachedProbe = {
      mapFileName: 'HECK.MAP',
      displayName: 'Heck Freezes Over',
      maxStartWaypoints: 8,
      byteLength: 4096,
      mapDigest: 'digest-heck',
      sourceSha256: mapSha,
      effectiveDigest: mapSha,
      version: '0.5.0:abc',
      rulesDigest: 'r'.repeat(64),
      officialRulesVersion: '0.5.0',
      officialRulesDigest: 'o'.repeat(64),
    };
    mocks.probeRoomMap.mockResolvedValue(cachedProbe);

    // 1. Join an in-game host's room and receive its full host_options (including observer_row: null).
    app.applyLobbyEvents({
      cursor: 7001,
      events: [
        {
          sequence: 7001,
          kind: 'joined',
          payload: {
            channel: { id: 'c-handover', name: "OldHost's_game", kind: 41, max_users: 8, tournament: 0, game_flags: 0 },
            members: [
              { player_id: 'p-old', name: 'OldHost', flags: 1 },
              { player_id: 'p-me', name: 'LauncherGuest', flags: 0 },
            ],
          },
        },
      ],
    });
    const inGameHostOptions: Record<string, unknown> = {
      auto_ready: false,
      cooperative_difficulty: 2,
      seed: 778899,
      observer_row: null,
      watching: 'live',
      vacancies: [
        'closed', 'closed', 'closed', 'closed', 'closed',
        'open', 'open', 'open',
        ...Array(22).fill('closed'),
      ],
      map_metadata: {
        official: true,
        display_name: 'Heck Freezes Over',
        digest: 'digest-heck',
        source_sha256: mapSha,
        effective_digest: mapSha,
        byte_length: 4096,
        player_capacity: 8,
      },
      launch: {
        mode: { id: 1, class: 'Battle', override_file: 'MPBattleMD.ini' },
        selected_map_file: 'HECK.MAP',
        local_player_index: 0,
        ai_player_count: 3,
        humans: [
          {
            name: 'OldHost',
            raw_slot_index: 0,
            role: { Player: { group: 0 } },
            slot: { color_index: 0, color_random: false, country: 0, country_random: false, start_position: 'Auto', team: { Team: 0 } },
          },
          {
            name: 'LauncherGuest',
            raw_slot_index: 1,
            role: { Player: { group: 0 } },
            slot: { color_index: 1, color_random: false, country: 1, country_random: false, start_position: 'Auto', team: { Team: 0 } },
          },
        ],
        opponents: [
          { raw_slot_index: 2, difficulty: 'Vera', country: 2, country_random: false, color_index: 2, color_random: false, start_position: 'Auto', team: { Team: 1 } },
          { raw_slot_index: 3, difficulty: 'Hard', country: 3, country_random: false, color_index: 3, color_random: false, start_position: 'Auto', team: { Team: 1 } },
          { raw_slot_index: 5, difficulty: 'Normal', country: 4, country_random: false, color_index: 4, color_random: false, start_position: 'Auto', team: { Team: 1 } },
        ],
        bot_seats: [
          { raw_slot_index: 2, file: 'alpha.wasm', sha256: botSha },
          // Conflicting bot on a mod_ai seat must be ignored to keep SkirmishLaunchSession valid.
          { raw_slot_index: 5, file: 'conflict.wasm', sha256: 'b'.repeat(64) },
        ],
        original_ai_slots: [3],
        previous_vera_slots: [3],
        mod_ai_slots: [5],
        options: {
          starting_credits: 10000,
          seat_credits: [
            { row: 0, player: 'OldHost', credits: 11000 },
            { row: 1, player: 'LauncherGuest', credits: 9000 },
            { row: 2, credits: 0 },
            { row: 5, credits: 1_000_000 },
          ],
          unit_count: 10,
          tech_level: 10,
          game_speed: 6,
          default_ai_difficulty: 0,
          short_game: true,
          bases: true,
          bridges_destroyable: true,
          super_weapons: false,
          build_off_ally: true,
          crates: false,
          mcv_redeploy: true,
          fog_of_war: false,
          shroud: false,
          tiberium_grows: false,
          multi_engineer: false,
          harvester_truce: false,
          ally_change_allowed: true,
          teams: 2,
          host_rules: {
            terrain_deformation: true,
            superweapon_limit: 5,
            building_production_queue: true,
            unit_rebalance: true,
            fix_original_bugs: true,
            retail_pathfinding: true,
            automation_allowed: true,
            wasm_budget: 250000,
            personal_rules: 'cmV0aXJlZA==',
          },
        },
      },
    };
    app.applyLobbyEvents({
      cursor: 7002,
      events: [{ sequence: 7002, kind: 'options', payload: { revision: 4, options: inGameHostOptions } }],
    });
    await flushAsync();
    mocks.sendLobbyCommand.mockClear();

    // 2. Split-batch handover: `host_changed` arrives alone first, then `member_left` arrives in
    // the next poll. OldHost must be removed immediately so the first publish never hits 409,
    // and the trailing `member_left` must not trigger a redundant second publish.
    app.applyLobbyEvents({
      cursor: 7003,
      events: [
        {
          sequence: 7003,
          kind: 'host_changed',
          payload: { member: { name: 'LauncherGuest' }, channel: { name: "LauncherGuest's_game" } },
        },
      ],
    });
    await flushAsync();

    const optionPayloads = (): Record<string, unknown>[] =>
      (mocks.sendLobbyCommand.mock.calls as unknown[][])
        .filter((call) => call[0] === 'options')
        .map((call) => (call[1] as { options: Record<string, unknown> }).options);

    const optionCallsAfterHandover = optionPayloads();
    expect(optionCallsAfterHandover).toHaveLength(1);
    const published1 = optionCallsAfterHandover[0];
    expect(published1.auto_ready).toBe(false);
    expect(published1.cooperative_difficulty).toBe(2);
    expect(published1.seed).toBe(778899);
    expect(published1.observer_row).toBeNull();
    expect((published1.vacancies as string[])[29]).toBe('closed');
    const launch1 = published1.launch as Record<string, unknown>;
    expect((launch1.humans as { name: string }[]).map((h) => h.name)).toEqual(['LauncherGuest']);
    expect((launch1.opponents as { raw_slot_index: number }[]).map((o) => o.raw_slot_index)).toEqual([1, 2, 3]);
    expect(launch1.bot_seats).toEqual([{ raw_slot_index: 1, file: 'alpha.wasm', sha256: botSha }]);
    expect(launch1.original_ai_slots).toEqual([2]);
    expect(launch1.previous_vera_slots).toEqual([2]);
    expect(launch1.mod_ai_slots).toEqual([3]);
    const opts1 = launch1.options as Record<string, unknown>;
    expect(opts1.shroud).toBe(false);
    expect(opts1.seat_credits).toEqual([
      { row: 0, player: 'LauncherGuest', credits: 9000 },
      { row: 1, credits: 0 },
      { row: 3, credits: 1_000_000 },
    ]);
    expect(opts1.tiberium_grows).toBe(false);
    expect(opts1.default_ai_difficulty).toBe(0);
    expect(opts1.host_rules).toEqual({
      terrain_deformation: true,
      superweapon_limit: 5,
      building_production_queue: true,
      unit_rebalance: true,
      fix_original_bugs: true,
      retail_pathfinding: true,
      automation_allowed: true,
      wasm_budget: 250000,
    });

    // Trailing `member_left` for OldHost in a separate poll must be a no-op publish-wise.
    mocks.sendLobbyCommand.mockClear();
    app.applyLobbyEvents({
      cursor: 7004,
      events: [{ sequence: 7004, kind: 'member_left', payload: { name: 'OldHost' } }],
    });
    await flushAsync();
    expect(optionPayloads()).toHaveLength(0);

    // 3. Another human joins -> AI seats shift to 2..4 and bot/controller metadata shifts in lockstep.
    mocks.sendLobbyCommand.mockClear();
    app.applyLobbyEvents({
      cursor: 7005,
      events: [
        {
          sequence: 7005,
          kind: 'member_joined',
          payload: { member: { player_id: 'p-new', name: 'NewGuest', flags: 0 } },
        },
      ],
    });
    await flushAsync();
    const published2 = optionPayloads()[0];
    const launch2 = published2.launch as Record<string, unknown>;
    expect((launch2.opponents as { raw_slot_index: number }[]).map((o) => o.raw_slot_index)).toEqual([2, 3, 4]);
    expect(launch2.bot_seats).toEqual([{ raw_slot_index: 2, file: 'alpha.wasm', sha256: botSha }]);
    expect(launch2.original_ai_slots).toEqual([3]);
    expect(launch2.previous_vera_slots).toEqual([3]);
    expect(launch2.mod_ai_slots).toEqual([4]);
    expect(published2.auto_ready).toBe(false);
    expect((launch2.options as Record<string, unknown>).seat_credits).toEqual([
      { row: 0, player: 'LauncherGuest', credits: 9000 },
      { row: 2, credits: 0 },
      { row: 4, credits: 1_000_000 },
    ]);

    // 3b. Once all players are ready, Start with Random picks omits `auto_ready` so guests
    // auto-accept the resolved revision (#6372); server echo keeps `rm.autoReady === false`;
    // `start_rejected` restores it.
    const guestSeat = app.state.activeRoom.seats.find((s) => s.name === 'NewGuest')!;
    guestSeat.country = 'Random';
    app.state.online.room.mapStatusMap.LauncherGuest = 1;
    app.state.online.room.readyMap.LauncherGuest = true;
    app.state.online.room.mapStatusMap.NewGuest = 1;
    app.state.online.room.readyMap.NewGuest = true;
    app.renderAll();
    mocks.sendLobbyCommand.mockClear();
    await app.startOnlineRoomMatch();
    await flushAsync();
    const publishedStartResolve = optionPayloads()[0];
    expect(publishedStartResolve.auto_ready).toBeUndefined();
    expect(app.state.online.room.autoReady).toBe(false);
    expect(app.state.online.room.startSuppressedAutoReady).toBe(true);
    // Server echoes the resolved revision without `auto_ready`: must not clear `rm.autoReady`.
    app.applyLobbyEvents({
      cursor: 70051,
      events: [{ sequence: 70051, kind: 'options', payload: { revision: 8, options: publishedStartResolve } }],
    });
    await flushAsync();
    expect(app.state.online.room.autoReady).toBe(false);
    // If start is rejected, the host re-publishes `auto_ready: false`.
    mocks.sendLobbyCommand.mockClear();
    app.applyLobbyEvents({
      cursor: 70052,
      events: [{ sequence: 70052, kind: 'start_rejected', payload: { message: 'Not ready' } }],
    });
    await flushAsync();
    expect(optionPayloads()[0].auto_ready).toBe(false);
    expect(app.state.online.room.startSuppressedAutoReady).toBe(false);

    // 4. Explicitly changing AI #0's difficulty clears its preserved bot assignment while keeping others.
    app.renderAll();
    const firstAiSeat = app.state.activeRoom.seats.find((s) => s.isAi)!;
    const diffSel = document.querySelector<HTMLSelectElement>(`select[data-room-ai-diff="${firstAiSeat.id}"]`)!;
    expect(diffSel).not.toBeNull();
    mocks.sendLobbyCommand.mockClear();
    diffSel.value = '0';
    diffSel.dispatchEvent(new Event('change', { bubbles: true }));
    await flushAsync();
    const published3 = optionPayloads()[0];
    const launch3 = published3.launch as Record<string, unknown>;
    expect(launch3.bot_seats).toBeUndefined();
    expect(launch3.original_ai_slots).toEqual([3]);
    expect(launch3.mod_ai_slots).toEqual([4]);

    // 5. Turning off a launcher-managed rule keeps unmodeled host_rules intact; without
    // `auto_ready_option` lobby feature, `auto_ready` is omitted.
    app.state.activeRoom.options.terrainDeformation = false;
    app.state.online.features = [];
    const builtWithoutFeature = app.buildHostOptionsPayload() as {
      auto_ready?: boolean;
      launch: { options: { host_rules: Record<string, unknown> } };
    };
    expect(builtWithoutFeature.auto_ready).toBeUndefined();
    expect(builtWithoutFeature.launch.options.host_rules).toEqual({
      superweapon_limit: 5,
      building_production_queue: true,
      unit_rebalance: true,
      fix_original_bugs: true,
      retail_pathfinding: true,
      automation_allowed: true,
      wasm_budget: 250000,
    });
    app.state.online.features = ['auto_ready_option'];

    // 6. Combined `[room_reopened, options]` batch where NewGuest did NOT return must NOT
    // resurrect NewGuest from the trailing pre-match `options` event, and must re-index AI slots.
    mocks.sendLobbyCommand.mockClear();
    app.applyLobbyEvents({
      cursor: 7006,
      events: [
        {
          sequence: 7006,
          kind: 'room_reopened',
          payload: {
            channel: { id: 'c-handover', name: "LauncherGuest's_game", kind: 41, max_users: 8, tournament: 0, game_flags: 0 },
            members: [{ player_id: 'p-me', name: 'LauncherGuest', flags: 1 }],
          },
        },
        {
          sequence: 70061,
          kind: 'options',
          payload: { revision: 9, options: published3 },
        },
      ],
    });
    await flushAsync();
    expect(optionPayloads()).toHaveLength(1);
    const publishedReopen = optionPayloads()[0];
    expect(publishedReopen.auto_ready).toBe(false);
    const reopenLaunch = publishedReopen.launch as Record<string, unknown>;
    expect((reopenLaunch.humans as { name: string }[]).map((h) => h.name)).toEqual(['LauncherGuest']);
    expect(reopenLaunch.original_ai_slots).toEqual([2]);
    expect(reopenLaunch.mod_ai_slots).toEqual([3]);
    expect((reopenLaunch.options as Record<string, unknown>).seat_credits).toEqual(opts1.seat_credits);
    expect((reopenLaunch.options as Record<string, unknown>).host_rules).toMatchObject({
      unit_rebalance: true,
      automation_allowed: true,
      wasm_budget: 250000,
    });

    // 6b. Clicking Reset Rules clears preserved unmodeled rules and auto_ready so a host can escape.
    app.renderAll();
    mocks.sendLobbyCommand.mockClear();
    document.getElementById('room-more-options-btn')!.click();
    document.getElementById('room-reset-rules')!.click();
    await flushAsync();
    const publishedReset = optionPayloads()[0];
    expect(publishedReset.auto_ready).toBeUndefined();
    expect(publishedReset.observer_row).toBe(29);
    expect(((publishedReset.launch as Record<string, unknown>).options as Record<string, unknown>).seat_credits).toBeUndefined();
    expect(((publishedReset.launch as Record<string, unknown>).options as Record<string, unknown>).host_rules).toEqual({
      terrain_deformation: true,
    });
    expect(((publishedReset.launch as Record<string, unknown>).options as Record<string, unknown>).shroud).toBe(true);

    // 7. Quick Match and brand-new rooms never inherit prior room's host_rules, auto_ready, seed, or AI metadata.
    app.state.online.room.isQuickMatch = true;
    const qmBuilt = app.buildHostOptionsPayload() as {
      auto_ready?: boolean;
      launch: {
        opponents: unknown[];
        original_ai_slots?: number[];
        mod_ai_slots?: number[];
        options: { host_rules?: Record<string, unknown> };
      };
    };
    expect(qmBuilt.auto_ready).toBeUndefined();
    expect(qmBuilt.launch.opponents).toEqual([]);
    expect(qmBuilt.launch.original_ai_slots).toBeUndefined();
    expect(qmBuilt.launch.mod_ai_slots).toBeUndefined();
    expect(qmBuilt.launch.options.host_rules).toBeUndefined();

    app.state.online.room.isQuickMatch = false;
    app.state.online.room.localMapPath = '/maps/heck.map';
    mocks.sendLobbyCommand.mockClear();
    app.applyLobbyEvents({
      cursor: 7007,
      events: [
        {
          sequence: 7007,
          kind: 'created',
          payload: {
            channel: { id: 'c-fresh', name: 'Fresh Room', kind: 41, max_users: 4, tournament: 0, game_flags: 0 },
            members: [{ player_id: 'p-me', name: 'LauncherGuest', flags: 1 }],
          },
        },
      ],
    });
    await flushAsync();
    const publishedFresh = optionPayloads()[0];
    expect(publishedFresh.auto_ready).toBeUndefined();
    expect(publishedFresh.seed).toBe(4242);
    const freshLaunch = publishedFresh.launch as Record<string, unknown>;
    expect(freshLaunch.bot_seats).toBeUndefined();
    expect(freshLaunch.original_ai_slots).toBeUndefined();
    expect(freshLaunch.mod_ai_slots).toBeUndefined();
    const freshHostRules = (
      (freshLaunch.options as Record<string, unknown>).host_rules || {}
    ) as Record<string, unknown>;
    expect(freshHostRules.unit_rebalance).toBeUndefined();
    expect(freshHostRules.fix_original_bugs).toBeUndefined();
    expect(freshHostRules.retail_pathfinding).toBeUndefined();
    expect(freshHostRules.automation_allowed).toBeUndefined();
    expect(freshHostRules.wasm_budget).toBeUndefined();

    // 8. `seed: 0` is valid on the wire and preserved verbatim.
    app.hydrateActiveRoomFromHostOptions(1, {
      ...inGameHostOptions,
      seed: 0,
    });
    expect((app.buildHostOptionsPayload() as { seed: number }).seed).toBe(0);
  });

  it('validates preserved host_rules and AI/bot seat metadata helpers strictly', () => {
    expect(
      extractPreservedHostRules({
        terrain_deformation: true,
        superweapon_limit: 4,
        building_production_queue: true,
        unit_rebalance: true,
        fix_original_bugs: false,
        retail_pathfinding: true,
        automation_allowed: true,
        wasm_budget: 123456,
        personal_rules: 'c2hvdWxkLW5vdC1jb3B5',
        unknown_field: true,
      })
    ).toEqual({
      unit_rebalance: true,
      retail_pathfinding: true,
      automation_allowed: true,
      wasm_budget: 123456,
    });
    expect(extractPreservedHostRules({ wasm_budget: 0, unit_rebalance: false })).toEqual({});
    expect(extractPreservedHostRules({ dropship_loadout: true })).toEqual({ dropship_loadout: true });
    expect(extractPreservedHostRules({ wasm_budget: -1 })).toEqual({});

    const validSha = 'f'.repeat(64);
    const extracted = extractAiSeatMetadataBySlot({
      mod_ai_slots: [2],
      legacy_commander_slots: [4],
      bot_seats: [
        { raw_slot_index: 2, file: 'blocked-by-mod-ai.wasm', sha256: validSha },
        { raw_slot_index: 3, file: '../escape.wasm', sha256: validSha },
        { raw_slot_index: 3, file: 'bad-digest.wasm', sha256: 'F'.repeat(64) },
        { raw_slot_index: 3, file: 'good_bot-1.wasm', sha256: validSha },
      ],
    });
    expect(extracted.get(2)).toEqual({ modAi: true });
    expect(extracted.get(3)).toEqual({ botSeat: { file: 'good_bot-1.wasm', sha256: validSha } });
    expect(extracted.get(4)).toEqual({ legacyCommander: true });

    expect(
      buildLaunchAiControllerFields(
        [
          { aiMetadata: extracted.get(3) },
          { aiMetadata: undefined },
          { aiMetadata: extracted.get(2) },
          { aiMetadata: extracted.get(4) },
        ],
        1
      )
    ).toEqual({
      mod_ai_slots: [3],
      legacy_commander_slots: [4],
      bot_seats: [{ raw_slot_index: 1, file: 'good_bot-1.wasm', sha256: validSha }],
    });
  });
});
