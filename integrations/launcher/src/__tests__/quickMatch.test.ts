import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import type { HdMapPreview, LocalMapEntry, ProbeResult } from '../backend/tauriBridge';
import { LOBBY_COLORS, OBSERVER_COLOR_INDEX, buildVeraChangesJson, classifyLobbyError, getAvailableOnlineModes, hasNewReleasePhrase, parseLobbyChatCommand, pickQuickMatchMapIndex, quickMatchSeatDraw, resolveOnlineGameMode, resolvePageRecipient, resolveQuickMatchPicks } from '../features/onlineCompat';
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

describe('Quick Match, Open Lobbies, Watch Live & Online Auth', () => {
  it('enforces clean-ui chrome invariants, Protocol v4 online indicators, and visit_lobby dispatch', async () => {
    // 1. Unified 5-tab top nav & custom -> multiplayer normalization
    app.setTopSection('custom', 'lobbies');
    expect(app.state.topSection).toBe('multiplayer');
    const topTabIds = [...document.querySelectorAll<HTMLButtonElement>('#primary-nav [data-top]')].map(
      (b) => b.dataset.top
    );
    expect(topTabIds).toEqual(['campaign', 'skirmish', 'multiplayer', 'library', 'replays']);
    expect(document.getElementById('cmd-palette-btn')).toBeNull();

    // 2. Sub-bar visible on multi-tab sections, auto-hidden on single-view sections
    const subBar = document.getElementById('sub-bar')!;
    expect(subBar.classList.contains('hidden')).toBe(false);
    app.setTopSection('library', 'mods');
    expect(subBar.classList.contains('hidden')).toBe(false);
    for (const single of ['skirmish', 'campaign', 'replays']) {
      app.setTopSection(single);
      expect(subBar.classList.contains('hidden'), `#sub-bar should hide on ${single}`).toBe(true);
    }

    // Multiplayer top tab and Active Room sub-tab never render a live-dot
    app.state.activeRoom.joined = true;
    app.setTopSection('multiplayer', 'room');
    const roomSubTab = document.querySelector<HTMLButtonElement>('#sub-nav [data-sub="room"]')!;
    expect(roomSubTab).not.toBeNull();
    expect(roomSubTab.querySelector('.live-dot, span')).toBeNull();
    app.setTopSection('campaign');
    const mpTopTab = document.querySelector<HTMLButtonElement>('#primary-nav [data-top="multiplayer"]')!;
    expect(mpTopTab).not.toBeNull();
    expect(mpTopTab.querySelector('.live-dot, span')).toBeNull();

    // Live Tauri never shows a phantom demo Active Room tab, HUD pill, or entry point until connected and seated in a room
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.online.connected = false;
    app.state.online.room.inRoom = false;
    app.state.activeRoom.joined = true;
    app.state.chatChannel = 'lobby';
    await app.boot();
    app.stopTelemetryPoll();
    expect(app.state.activeRoom.joined).toBe(false);
    app.setTopSection('multiplayer', 'lobbies');
    expect(document.querySelector('#sub-nav [data-sub="room"]')).toBeNull();
    expect(document.getElementById('live-activity-hud')!.classList.contains('hidden')).toBe(true);
    // Guarded room entry points do not jump to room or flip chatChannel when not seated
    app.openActiveRoom();
    expect(app.state.subTab).toBe('lobbies');
    expect(app.state.chatChannel).toBe('lobby');
    app.openCommandPalette();
    expect(document.getElementById('modal-root')!.textContent || '').not.toContain('Active Room Studio');
    app.closeModal();
    app.state.mapLibView = 'featured';
    app.setTopSection('library', 'maps');
    expect(document.querySelector('[data-use-map]')).toBeNull();

    // When connected & seated in a live room, Active Room tab renders without a green dot; disconnect/sign-out clears it
    app.state.online.connected = true;
    app.state.online.room.inRoom = true;
    app.state.online.room.isHost = true;
    app.setTopSection('multiplayer', 'room');
    const liveRoomSubTab = document.querySelector<HTMLButtonElement>('#sub-nav [data-sub="room"]')!;
    expect(liveRoomSubTab).not.toBeNull();
    expect(liveRoomSubTab.querySelector('.live-dot, span')).toBeNull();
    app.setTopSection('campaign');
    expect(document.getElementById('live-activity-hud')!.classList.contains('hidden')).toBe(true);
    // Disconnect clears live room state, hides HUD pill, and returns from room view to lobbies
    app.setTopSection('multiplayer', 'room');
    app.applyLobbyStatus({
      connected: false,
      streamMode: 'offline',
      lobbyUrl: 'https://lobby.vera20k.org',
      playerId: null,
      nickname: null,
      account: false,
      features: [],
      motd: null,
      error: null,
    });
    expect(app.state.online.room.inRoom).toBe(false);
    expect(app.state.activeRoom.joined).toBe(false);
    expect(app.state.subTab).toBe('lobbies');
    expect(document.querySelector('#sub-nav [data-sub="room"]')).toBeNull();
    expect(document.getElementById('live-activity-hud')!.classList.contains('hidden')).toBe(true);
    // Sign-out also clears live room state and returns from room view to lobbies
    app.state.online.connected = true;
    app.state.online.room.inRoom = true;
    app.setTopSection('multiplayer', 'room');
    await app.performSignOut();
    expect(app.state.online.room.inRoom).toBe(false);
    expect(app.state.activeRoom.joined).toBe(false);
    expect(app.state.subTab).toBe('lobbies');
    expect(document.querySelector('#sub-nav [data-sub="room"]')).toBeNull();
    app.state.online.room.isHost = false;
    mocks.isTauriRuntime.mockReturnValue(false);

    // 3. Active mod button carries important green tint over unlayered .btn-steel
    app.setTopSection('library', 'mods');
    const activeStockBtn = document.querySelector<HTMLButtonElement>('[data-select-mod=""]');
    expect(activeStockBtn).not.toBeNull();
    expect(activeStockBtn!.className).toContain('!text-[#5ef0a2]');
    expect(activeStockBtn!.className).toContain('!border-[#35e285]/50');

    // 4. Online dot, players drawer count (without noisy corner badge), and Tauri Sign-In button toggle cleanly
    expect(document.getElementById('top-online-dot')).not.toBeNull();
    expect(document.getElementById('players-count-badge')).toBeNull();
    const authBtn = document.getElementById('top-auth-btn')!;
    expect(authBtn.classList.contains('hidden')).toBe(true); // non-Tauri preview

    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.online.connected = false;
    app.renderAll();
    expect(authBtn.classList.contains('hidden')).toBe(false);

    app.state.online.connected = true;
    app.state.online.members = [{ name: 'Halvor' }, { name: 'Kironix' }] as typeof app.state.online.members;
    app.renderAll();
    expect(authBtn.classList.contains('hidden')).toBe(true);
    expect(document.getElementById('players-drawer-title')!.textContent).toContain('(2)');

    // 5. Navigating from a live seated room to Open Lobbies dispatches visit_lobby via both setSubTab & setTopSection
    app.state.online.room.inRoom = true;
    app.state.online.room.visitingLobby = false;
    app.state.online.features = ['visit_lobby'];
    mocks.sendLobbyCommand.mockClear();
    app.openActiveRoom();
    expect(app.state.topSection).toBe('multiplayer');
    expect(app.state.subTab).toBe('room');
    expect(mocks.sendLobbyCommand).not.toHaveBeenCalled();
    app.setSubTab('lobbies');
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('visit_lobby', {});

    mocks.sendLobbyCommand.mockClear();
    app.openActiveRoom();
    expect(app.state.subTab).toBe('room');
    expect(mocks.sendLobbyCommand).not.toHaveBeenCalled();
    app.setTopSection('multiplayer', 'lobbies');
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('visit_lobby', {});

    // Returning to the room while actively visiting dispatches end_visit and clears visitingLobby
    mocks.sendLobbyCommand.mockClear();
    app.state.online.room.visitingLobby = true;
    app.openActiveRoom();
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('end_visit', {});
    expect(app.state.online.room.visitingLobby).toBe(false);

    // Switching back via setSubTab('room') and via setChatChannel('lobby') -> setChatChannel('room')
    // dispatches visit_lobby / end_visit cleanly, and a late joined{visit:true} after returning
    // immediately triggers end_visit without stranding visitingLobby=true.
    mocks.sendLobbyCommand.mockClear();
    app.state.online.room.visitingLobby = true;
    app.setSubTab('lobbies');
    app.setSubTab('room');
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('end_visit', {});
    expect(app.state.online.room.visitingLobby).toBe(false);

    mocks.sendLobbyCommand.mockClear();
    document.getElementById('ctab-lobby')!.click();
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('visit_lobby', {});
    app.state.online.room.visitingLobby = true;
    document.getElementById('ctab-room')!.click();
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('end_visit', {});
    expect(app.state.online.room.visitingLobby).toBe(false);

    // Late joined { visit: true } arriving after user is already back on room tab + room chat
    mocks.sendLobbyCommand.mockClear();
    app.applyLobbyEvents({
      cursor: 880,
      events: [
        {
          sequence: 880,
          kind: 'joined',
          payload: {
            visit: true,
            channel: { name: 'Lob_41_2', kind: 0 },
            members: [],
          },
        },
      ],
    });
    expect(app.state.online.room.visitingLobby).toBe(false);
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('end_visit', {});
  });

  it('supports VERA Online Protocol v4 helpers: 30 colors, game modes, Vera-Changes, Quick Match RNG, chat commands, and 426/503 classification', () => {
    expect(LOBBY_COLORS.length).toBe(30);
    expect(LOBBY_COLORS.some((c) => c.index === OBSERVER_COLOR_INDEX)).toBe(false);

    // Full stock mode catalog from probe (Cooperative & unmapped custom modes excluded from online hosting; Duel allows allies)
    const probe = sampleProbe();
    probe.game_modes = [
      { id: 1, rules_digest: '1'.repeat(64) },
      { id: 3, rules_digest: '3'.repeat(64) },
      { id: 5, rules_digest: '5'.repeat(64) },
      { id: 6, rules_digest: '6'.repeat(64) },
      { id: 42, rules_digest: '4'.repeat(64) },
    ];
    const modes = getAvailableOnlineModes(probe);
    expect(modes.map((m) => m.id)).toEqual([1, 5, 6]);
    expect(resolveOnlineGameMode(5, probe).override_file).toBe('MPMWMD.ini');
    expect(resolveOnlineGameMode(6, probe).allies_allowed).toBe(true);

    // Vera-Changes JSON matches Protocol v4 shape + enforces 64 UTF-8 bytes & strips bidi/format/empty
    probe.rules_parts!.settings = {
      mod: { title: '\u202E' + '中'.repeat(30), version: '3.3.6' },
      phobos: true,
      kratos: true,
      ares: 'on',
      ini_roots_stock: false,
    };
    probe.rules_parts!.files.push(
      {
        id: 'rules',
        name: 'rulesmd.ini',
        source: 'loose',
        digest: '9999999999999999',
        changed: true,
      },
      {
        id: 'art',
        name: '\u202E\u0007',
        source: 'loose',
        digest: '8888888888888888',
        changed: true,
      }
    );
    const changesStr = buildVeraChangesJson(probe, 'Mental Omega');
    expect(changesStr).not.toBeNull();
    const parsedChanges = JSON.parse(changesStr!);
    expect(new TextEncoder().encode(parsedChanges.mod).length).toBeLessThanOrEqual(64);
    expect(parsedChanges.mod.includes('\u202E')).toBe(false);
    expect(parsedChanges).toEqual(
      expect.objectContaining({
        ini_roots: true,
        ares: 'on',
        kratos: true,
        phobos: true,
        files: ['rulesmd.ini'],
        count: 1,
      })
    );

    // Case-insensitive /page recipient resolution & visit routing
    expect(
      resolvePageRecipient(
        'kironix',
        true,
        true,
        [{ name: 'Halvor' }],
        [{ name: 'Kironix' }]
      )
    ).toEqual({ canonicalName: 'Kironix', visit: true });
    expect(
      resolvePageRecipient(
        'HALVOR',
        true,
        true,
        [{ name: 'Halvor' }],
        [{ name: 'Kironix' }]
      )
    ).toEqual({ canonicalName: 'Halvor', visit: false });
    expect(resolvePageRecipient('Missing', true, false, [{ name: 'Halvor' }], [{ name: 'Kironix' }])).toBeNull();

    // Quick Match deterministic draw & guest color collision resolution
    expect(quickMatchSeatDraw(4242, 0)).toBe(quickMatchSeatDraw(4242, 0));
    expect(pickQuickMatchMapIndex(10, 4)).toBe(2);
    const resolved = resolveQuickMatchPicks(
      1337,
      { name: 'HostA', country: 0, color: 2 },
      { name: 'GuestB', country: -2, color: 2 }, // collides with host color 2 -> must draw free color != 2
      [0, 1, 2, 3, 4, 5, 6, 7, 8, 9]
    );
    expect(resolved.host).toEqual({ name: 'HostA', country: 0, color: 2 });
    expect(resolved.guest.color).not.toBe(2);
    expect(resolved.guest.color).toBeGreaterThanOrEqual(0);
    expect(resolved.guest.color).toBeLessThan(8);

    // Slash commands & 426/503 detection
    expect(parseLobbyChatCommand('/page Kironix gl hf!', null)).toEqual({
      kind: 'page',
      to: 'Kironix',
      text: 'gl hf!',
    });
    expect(parseLobbyChatCommand('/r thanks!', 'Kironix')).toEqual({
      kind: 'reply',
      to: 'Kironix',
      text: 'thanks!',
    });
    expect(parseLobbyChatCommand('/locate ChronoFox', null)).toEqual({
      kind: 'locate',
      name: 'ChronoFox',
    });
    expect(parseLobbyChatCommand('/me salutes', null)).toEqual({
      kind: 'action',
      text: 'salutes',
    });
    expect(classifyLobbyError('Update to 0.5.0 (upgrade_required)')).toBe('upgrade_required');
    expect(classifyLobbyError('Back in 10 min (maintenance)')).toBe('maintenance');
    expect(hasNewReleasePhrase([{ key: 'NewRelease', values: { version: '0.5.0' } }])).toBe(true);
  });

  it('resolves real map previews in Open Lobbies & Watch Live, polishes Replays with thumbnails/Play Map, and awards Campaign medals on wins', async () => {
    const shaCustom = 'f'.repeat(64);
    const shaBay = 'd'.repeat(64);
    const webPreviewUrl = `https://lobby.vera20k.org/v1/library/previews/${shaCustom}.png`;
    const bayWebPreviewUrl = `https://lobby.vera20k.org/v1/library/previews/${shaBay}.png`;
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.engine.veraBin = '/usr/local/bin/vera20k';
    app.state.engine.ra2Dir = '/Games/RA2';
    app.state.online.connected = true;
    app.state.online.nickname = 'Halvor';
    app.state.online.catalog = {
      revision: 300,
      total: 2,
      maps: [
        {
          sha256: shaCustom,
          name: 'Canyon Crossfire',
          fileName: 'canyon_crossfire.map',
          players: 6,
          byteLength: 72000,
          categories: ['large'],
          installed: false,
          previewUrl: webPreviewUrl,
        },
        {
          sha256: shaBay,
          name: 'Bay of Pigs',
          fileName: 'bay_of_pigs.yrm',
          players: 4,
          byteLength: 64000,
          categories: ['small'],
          installed: true,
          previewUrl: bayWebPreviewUrl,
        },
      ],
    };
    app.state.localMaps = [
      {
        path: '/Maps/heck_freezes_over.yrm',
        filename: 'heck_freezes_over.yrm',
        name: 'Heck Freezes Over',
        maxPlayers: 8,
        theater: 'Snow',
        sizeBytes: 112000,
        source: 'vera-maps',
        modifiedEpochMs: 1700000000000,
      },
      {
        path: '/Maps/egypt.yrm',
        filename: 'egypt.yrm',
        name: 'Tour of Egypt',
        maxPlayers: 4,
        theater: 'Desert',
        sizeBytes: 98000,
        source: 'vera-maps',
        modifiedEpochMs: 1700000000000,
      },
      {
        path: '/Maps/bay_of_pigs.yrm',
        filename: 'bay_of_pigs.yrm',
        name: 'Bay of Pigs',
        maxPlayers: 4,
        theater: 'Urban',
        sizeBytes: 64000,
        source: 'vera-maps',
        modifiedEpochMs: 1700000000000,
      },
    ];
    app.state.hdPreviews['/Maps/heck_freezes_over.yrm'] = {
      sha256: 'c'.repeat(64),
      dataUrl: 'data:image/png;base64,HECKHD',
      markers: [{ n: 1, x: 10, y: 10 }],
      cached: true,
    };
    app.state.hdPreviews['/Maps/egypt.yrm'] = {
      sha256: 'e'.repeat(64),
      dataUrl: 'data:image/png;base64,EGYPTHD',
      markers: [{ n: 1, x: 25, y: 25 }],
      cached: true,
    };

    // 1. Open Lobbies: online-only map shows real web preview, truthful metadata (no fabricated Snow/Westwood), omits SHA, opens online lightbox
    app.applyLobbySnapshot({
      channels: [
        {
          id: 'ch-canyon',
          kind: 41,
          max_users: 6,
          users: 3,
          tournament: 0,
          flags: 0,
          game_flags: 0,
          ping: 24,
          name: 'Canyon 3v3',
          ex_info: '',
          room_summary: { map: 'Canyon Crossfire', teams: [2, 1], forming: false },
        },
        {
          id: 'ch-custom-unknown',
          kind: 41,
          max_users: 4,
          users: 2,
          tournament: 0,
          flags: 0,
          game_flags: 0,
          ping: 30,
          name: 'Private Map Room',
          ex_info: '',
          room_summary: { map: 'My Unlisted Custom Arena', teams: [1, 1], forming: false },
        },
        {
          id: 'ch-installed-online',
          kind: 41,
          max_users: 4,
          users: 2,
          tournament: 0,
          flags: 0,
          game_flags: 0,
          ping: 18,
          name: 'Bay 2v2',
          ex_info: '',
          room_summary: { map: 'Bay of Pigs', teams: [1, 1], forming: false },
        },
      ],
      matches: [
        {
          match_id: 'm-canyon',
          name: 'Live Canyon',
          room_id: 'ch-canyon',
          map: 'Canyon Crossfire',
          mode: 'Battle',
          players: 4,
          observers: 0,
          computers: 0,
          since: Math.floor(Date.now() / 1000) - 60,
          names: ['Halvor', 'Kironix'],
          watchers: 2,
          max_watchers: 16,
          delay_seconds: 0,
        },
        {
          match_id: 'm-unlisted',
          name: 'Live Unlisted',
          room_id: 'ch-custom-unknown',
          map: 'My Unlisted Custom Arena',
          mode: 'Battle',
          players: 2,
          observers: 0,
          computers: 0,
          since: Math.floor(Date.now() / 1000) - 30,
          names: ['Alpha', 'Beta'],
          watchers: 0,
          max_watchers: 16,
          delay_seconds: 0,
        },
      ],
      running: [],
      stats: null,
    });
    app.state.selectedRoomId = 'ch-canyon';
    app.setTopSection('multiplayer', 'lobbies');

    const lobbyStage = document.getElementById('main-stage')!;
    const lobbyImgs = Array.from(lobbyStage.querySelectorAll<HTMLImageElement>('img')).map((img) =>
      img.getAttribute('src')
    );
    expect(lobbyImgs.filter((s) => s === webPreviewUrl).length).toBeGreaterThanOrEqual(2);
    expect(document.getElementById('ins-dl-online-map-btn')).not.toBeNull();
    expect(lobbyStage.textContent).toContain('Online Library');
    expect(lobbyStage.textContent).not.toContain('Snow · Online Library');
    expect(lobbyStage.textContent).not.toContain('Westwood');
    // Web preview suppresses stock spawn toggle
    expect(document.getElementById('toggle-spawns-btn')).toBeNull();
    // Expand opens online lightbox with web image
    document.getElementById('expand-map-btn')!.click();
    expect(document.getElementById('online-lb-img')?.getAttribute('src')).toBe(webPreviewUrl);
    document.getElementById('online-lb-close')?.click();
    // Rules tab omits raw SHA clutter
    document.getElementById('ins-tab-mod')!.click();
    expect(document.getElementById('main-stage')!.textContent).not.toContain('SHA:');

    // Unmatched custom live room does NOT hijack to Heck Freezes Over and hides Expand
    app.state.inspectorTab = 'map';
    app.state.selectedRoomId = 'ch-custom-unknown';
    app.renderAll();
    expect(lobbyStage.textContent).toContain('4 players · Custom Map');
    expect(lobbyStage.textContent).not.toContain('Westwood');
    expect(lobbyStage.querySelector('img[src="data:image/png;base64,HECKHD"]')).toBeNull();
    expect(document.getElementById('expand-map-btn')).toBeNull();
    expect(document.getElementById('toggle-spawns-btn')).toBeNull();

    // Locally installed map ALSO in online catalog (without cached local HD) shows web preview, warms local HD, and Expand opens non-blank lightbox
    mocks.renderMapPreview.mockClear();
    app.state.selectedRoomId = 'ch-installed-online';
    app.renderAll();
    expect(mocks.renderMapPreview).toHaveBeenCalledWith(
      '/usr/local/bin/vera20k',
      '/Games/RA2',
      '/Maps/bay_of_pigs.yrm',
      1600,
      1200
    );
    document.getElementById('expand-map-btn')!.click();
    expect(document.getElementById('online-lb-img')?.getAttribute('src')).toBe(bayWebPreviewUrl);
    document.getElementById('online-lb-close')?.click();
    await flushAsync();

    // When web preview failed for an installed+online map with no local cache yet, Expand falls back to local lightbox and initial render shows loading state
    delete app.state.hdPreviews['/Maps/bay_of_pigs.yrm'];
    app.state.hdPreviewFailed.delete('/Maps/bay_of_pigs.yrm');
    app.state.onlinePreviewFailed.add(shaBay);
    let resolvePendingBay!: (v: unknown) => void;
    mocks.renderMapPreview.mockImplementationOnce(
      () => new Promise((resolve) => { resolvePendingBay = resolve; })
    );
    app.renderAll();
    expect(lobbyStage.textContent).toContain('Rendering HD');
    document.getElementById('expand-map-btn')!.click();
    expect(document.getElementById('local-lb-close')).not.toBeNull();
    expect(document.getElementById('online-lb-close')).toBeNull();
    document.getElementById('local-lb-close')?.click();
    resolvePendingBay({
      sha256: shaBay,
      dataUrl: 'data:image/png;base64,BAYHD',
      markers: [],
      cached: false,
    });
    await flushAsync();

    // 2. Watch Live card renders real web HD preview, never hijacks unlisted maps to Heck HD, and records error fallback safely
    app.setTopSection('multiplayer', 'watch');
    expect(document.querySelector('#main-stage img[src="data:image/png;base64,HECKHD"]')).toBeNull();
    const watchImg = document.querySelector<HTMLImageElement>(`#main-stage img[src="${webPreviewUrl}"]`)!;
    expect(watchImg).not.toBeNull();
    expect(watchImg.getAttribute('referrerpolicy')).toBe('no-referrer');
    watchImg.dispatchEvent(new Event('error'));
    expect(app.state.onlinePreviewFailed.has(shaCustom)).toBe(true);

    // 3. Replays renders matched HD thumbnail, hides replay_tick* auto stems, never hijacks spawnmap.ini to Heck, resets filtered empty state, and opens Skirmish on Play Map
    app.state.localReplays = [
      {
        filename: 'replay_tick737_1796293151.json.gz',
        path: '/replays/replay_tick737_1796293151.json.gz',
        mapName: 'Tour of Egypt',
        tickHz: 15,
        version: 4,
        ticksHint: 9000,
        playable: true,
        compressed: true,
        sizeBytes: 42000,
        modifiedEpochMs: 1700000000000,
      },
      {
        filename: 'Epic_4v4_Comeback.json.gz',
        path: '/replays/Epic_4v4_Comeback.json.gz',
        mapName: 'spawnmap.ini',
        tickHz: 15,
        version: 4,
        ticksHint: 5400,
        playable: true,
        compressed: true,
        sizeBytes: 31000,
        modifiedEpochMs: 1700000001000,
      },
      {
        filename: 'crash_dump.json',
        path: '/replays/crash_dump.json',
        mapName: 'Crash Arena',
        tickHz: 15,
        version: 2,
        ticksHint: 120,
        playable: false,
        compressed: false,
        sizeBytes: 8000,
        modifiedEpochMs: 1690000000000,
      },
    ];
    app.state.replayFilter = { search: '', playableOnly: true, onlyFavorites: false };
    app.setTopSection('replays', 'replays');
    const replayStage = document.getElementById('main-stage')!;
    expect(replayStage.querySelector('img[src="data:image/png;base64,EGYPTHD"]')).not.toBeNull();
    expect(replayStage.querySelector('img[src="data:image/png;base64,HECKHD"]')).toBeNull();
    expect(replayStage.textContent).not.toContain('.json.gz');
    expect(replayStage.textContent).not.toContain('replay_tick737');
    expect(replayStage.textContent).toContain('Epic_4v4_Comeback');
    expect(replayStage.textContent).not.toContain('Crash Arena');
    // Only Tour of Egypt gets Play Map; spawnmap.ini must NOT get a false Heck Play Map button
    expect(replayStage.querySelectorAll('[data-play-replay-map]').length).toBe(1);
    const playMapBtn = replayStage.querySelector<HTMLButtonElement>('[data-play-replay-map="/Maps/egypt.yrm"]')!;
    expect(playMapBtn).not.toBeNull();

    // Filtered empty state + Show All Replays reset CTA
    app.state.replayFilter.search = 'zzzz-no-match';
    app.renderAll();
    const resetFiltersBtn = document.getElementById('rp-reset-filters-btn')!;
    expect(resetFiltersBtn).not.toBeNull();
    resetFiltersBtn.click();
    expect(app.state.replayFilter.search).toBe('');
    expect(app.state.replayFilter.playableOnly).toBe(false);
    expect(document.getElementById('main-stage')!.textContent).toContain('Crash Arena');

    // Play Map navigates to Skirmish on Tour of Egypt
    document.querySelector<HTMLButtonElement>('[data-play-replay-map="/Maps/egypt.yrm"]')!.click();
    expect(app.state.topSection).toBe('skirmish');
    expect(app.state.skirmish.mapPath).toBe('/Maps/egypt.yrm');

    // 4. Campaign renders clean Mission labels, ignores non-campaign/lost exits, saves Brutal medal on campaign win, and supports SOV02SMD & zh-CN
    app.state.campaign.medals = {};
    app.state.campaign.selectedCampaignId = 'ALL1';
    app.state.campaign.selectedScenario = 'ALL01UMD.MAP';
    app.state.engine.lastLaunchMeta = {
      mode: 'campaign',
      campaignScenario: 'ALL01UMD.MAP',
      campaignDifficulty: 2,
      mapName: 'Operation: Time Lapse',
      modFolder: null,
      startedEpochMs: Date.now() - 300_000,
    };
    // Guard: non-campaign exit event must NOT award a campaign medal even if lastLaunchMeta was stale
    app.handleEngineExit({
      pid: 1233,
      mode: 'skirmish',
      label: 'Skirmish',
      exitCode: 10,
      result: 'won',
      reason: null,
      failure: null,
      rulesParts: null,
      durationSeconds: 120,
      frames: 1800,
      watch: false,
      logTail: null,
      runDir: '/tmp/sk',
    });
    expect(app.state.campaign.medals['ALL01UMD.MAP']).toBeUndefined();

    // Real campaign win awards Brutal medal
    app.state.engine.lastLaunchMeta = {
      mode: 'campaign',
      campaignScenario: 'ALL01UMD.MAP',
      campaignDifficulty: 2,
      mapName: 'Operation: Time Lapse',
      modFolder: null,
      startedEpochMs: Date.now() - 300_000,
    };
    app.handleEngineExit({
      pid: 1234,
      mode: 'campaign',
      label: 'Operation: Time Lapse',
      exitCode: 10,
      result: 'won',
      reason: null,
      failure: null,
      rulesParts: null,
      durationSeconds: 300,
      frames: 4500,
      watch: false,
      logTail: null,
      runDir: '/tmp/camp',
    });
    app.setTopSection('campaign', 'campaign');
    const campStage = document.getElementById('main-stage')!;
    expect(campStage.textContent).toContain('1 / 7 Cleared');
    expect(campStage.querySelector('[data-campaign-faction-banner]')!.textContent).toContain('1 / 7 Cleared');
    expect(campStage.textContent).toContain('Brutal');
    expect(campStage.textContent).toContain('San Francisco');
    expect(campStage.textContent).not.toContain('ALL01UMD.MAP');

    // Soviet Mission 2 uses real retail SOV02SMD.MAP (Black Forest / Snow)
    document.querySelector<HTMLButtonElement>('[data-camp-id="SOV1"]')!.click();
    document.querySelector<HTMLButtonElement>('[data-camp-scenario="SOV02SMD.MAP"]')!.click();
    expect(document.getElementById('main-stage')!.textContent).toContain('Black Forest');
    expect(document.getElementById('main-stage')!.textContent).toContain('Snow');

    // zh-CN localized medal label, mission titles, and full briefing consistency
    app.state.lang = 'zh-CN';
    app.state.campaign.selectedCampaignId = 'ALL1';
    app.state.campaign.selectedScenario = 'ALL01UMD.MAP';
    app.renderAll();
    const zhCampText = document.getElementById('main-stage')!.textContent || '';
    expect(zhCampText).toContain('冷酷通关');
    expect(zhCampText).toContain('行动：时间流逝');
    expect(zhCampText).toContain('行动：好莱坞美梦');
    expect(zhCampText).toContain('目标 1：占领发电厂，为时间机器供电');
    expect(zhCampText).not.toContain('Operation: Time Lapse');
    expect(zhCampText).not.toContain('Objective 1:');

    // Switching language in Tauri mode re-probes with `--lang` and ignores stale earlier probe responses
    app.state.engine.veraBin = '/Applications/VERA20k.app/Contents/MacOS/VERA20K';
    app.state.engine.ra2Dir = '/Games/RA2';
    app.state.engine.versionStr = '0.4.7';
    mocks.runVeraProbe.mockReset();
    mocks.runVeraProbe.mockResolvedValue(sampleProbe());
    let resolveFirst: (val: ProbeResult) => void = () => {};
    let resolveSecond: (val: ProbeResult) => void = () => {};
    mocks.runVeraProbe
      .mockReturnValueOnce(new Promise<ProbeResult>((r) => { resolveFirst = r; }))
      .mockReturnValueOnce(new Promise<ProbeResult>((r) => { resolveSecond = r; }));
    try {
      app.setUiLang('en');
      app.setUiLang('zh-CN');
      await flushAsync();
      expect(mocks.runVeraProbe).toHaveBeenNthCalledWith(
        1,
        '/Applications/VERA20k.app/Contents/MacOS/VERA20K',
        '/Games/RA2',
        null,
        null,
        'en'
      );
      expect(mocks.runVeraProbe).toHaveBeenNthCalledWith(
        2,
        '/Applications/VERA20k.app/Contents/MacOS/VERA20K',
        '/Games/RA2',
        null,
        null,
        'zh-CN'
      );
      resolveSecond({
        ...sampleProbe(),
        campaigns: [
          {
            id: 'ALL1',
            scenario: 'ALL01UMD.MAP',
            name: '行动：时间流逝',
            missions: [
              {
                scenario: 'ALL01UMD.MAP',
                name: '行动：时间流逝',
                briefing: '来自引擎探针的中文任务简报',
              },
            ],
          },
        ],
      });
      await flushAsync();
      // Stale first probe resolving later must not overwrite the newer zh-CN probe
      resolveFirst({
        ...sampleProbe(),
        campaigns: [
          {
            id: 'ALL1',
            scenario: 'ALL01UMD.MAP',
            name: 'Operation: Time Lapse',
            missions: [
              {
                scenario: 'ALL01UMD.MAP',
                name: 'Operation: Time Lapse',
                briefing: 'Stale English probe',
              },
            ],
          },
        ],
      });
      await flushAsync();
      expect(document.getElementById('main-stage')!.textContent).toContain('来自引擎探针的中文任务简报');
    } finally {
      resolveFirst(sampleProbe());
      resolveSecond(sampleProbe());
      mocks.runVeraProbe.mockReset();
      mocks.runVeraProbe.mockResolvedValue(sampleProbe());
    }

    // Offline speed zero is Unlimited. The synchronized room setting is 60.
    app.setTopSection('skirmish', 'skirmish');
    expect(document.getElementById('sk-speed')?.textContent).toContain('无限制');

    // Localized `--probe --lang zh-CN` country labels preserve canonical Online Room sync, dropdown match, and bans
    app.state.engine.liveProbeJson = {
      ...sampleProbe(),
      countries: [
        { index: 0, name: 'Americans', label: '美国', side: 0, selectable: true },
        { index: 1, name: 'Alliance', label: '韩国', side: 0, selectable: true },
        { index: 2, name: 'French', label: '法国', side: 0, selectable: true },
        { index: 8, name: 'Russians', label: '俄罗斯', side: 1, selectable: true },
        { index: 9, name: 'YuriCountry', label: '尤里', side: 2, selectable: true },
      ],
    };
    // Switching back to English updates stock country labels immediately without stale Chinese `'美国'`
    app.state.lang = 'en';
    app.renderAll();
    const enSkSelect = document.querySelector<HTMLSelectElement>('[data-sk-country]')!;
    expect(enSkSelect.textContent).toContain('America');
    expect(enSkSelect.textContent).toContain('Russia');
    expect(enSkSelect.textContent).not.toContain('美国');

    // Online Room snapshot & choices with localized `--probe --lang zh-CN` countries resolve canonical `'Russia'`, preserve dropdown value, enforce Yuri ban, and round-trip country index
    app.state.lang = 'zh-CN';
    const prevOnline = {
      connected: app.state.online.connected,
      nickname: app.state.online.nickname,
      inRoom: app.state.online.room.inRoom,
      isHost: app.state.online.room.isHost,
      hostName: app.state.online.room.hostName,
      joined: app.state.activeRoom.joined,
      seats: app.state.activeRoom.seats.map((s) => ({ ...s })),
      bans: { ...app.state.activeRoom.options.bans },
    };
    try {
      app.state.online.connected = true;
      app.state.online.nickname = 'Halvor';
      app.state.online.room.inRoom = true;
      app.state.online.room.isHost = false;
      app.state.online.room.hostName = 'HostCmdr';
      app.state.activeRoom.joined = true;
      app.state.activeRoom.options.bans = { yuri: true, france: false, spy: false, stolenTech: false };
      app.applyLobbyEvents({
        cursor: 91001,
        events: [
          {
            sequence: 91001,
            kind: 'options',
            payload: {
              revision: 1,
              options: {
                launch: {
                  selected_map_file: 'heck.map',
                  options: { bans: { yuri: true, france: false } },
                  humans: [
                    { name: 'HostCmdr', role: 'Player', slot: { country: 2, color_index: 0, country_random: false } },
                    { name: 'Halvor', role: 'Player', slot: { country: 8, color_index: 1, country_random: false } },
                  ],
                  opponents: [],
                },
              },
            },
          },
        ],
      });
      expect(app.state.activeRoom.seats[0].country).toBe('France');
      expect(app.state.activeRoom.seats[1].country).toBe('Russia');
      app.setTopSection('multiplayer', 'room');
      const countrySelects = document.querySelectorAll<HTMLSelectElement>('[data-seat-country]');
      expect(
        Array.from(countrySelects).map((el) => [
          el.dataset.seatCountry,
          el.querySelector<HTMLOptionElement>('option[selected]')?.value,
        ])
      ).toEqual([
        ['human-HostCmdr', 'France'],
        ['human-Halvor', 'Russia'],
      ]);

      // As host, incoming guest `choices` enforces bans against localized `'尤里'` (index 9) and publishes Russia (index 8) without collapsing to 0
      app.state.online.room.isHost = true;
      app.state.online.room.hostName = 'Halvor';
      app.state.activeRoom.options.bans = { yuri: true, france: false, spy: false, stolenTech: false };
      mocks.probeRoomMap.mockResolvedValueOnce({
        version: '0.4.6:abc1234',
        rulesDigest: 'a'.repeat(64),
        sourceSha256: 'b'.repeat(64),
        effectiveDigest: 'b'.repeat(64),
        mapDigest: 'd',
        byteLength: 1024,
        maxStartWaypoints: 8,
        displayName: 'Heck',
        mapFileName: 'heck.map',
        officialRulesVersion: '',
        officialRulesDigest: '',
      });
      mocks.sendLobbyCommand.mockClear();
      app.applyLobbyEvents({
        cursor: 91002,
        events: [
          {
            sequence: 91002,
            kind: 'choices',
            payload: {
              from: 'Tanya',
              slot: { country: 9, color_index: 2, country_random: false },
            },
          },
        ],
      });
      const tanyaSeat = app.state.activeRoom.seats.find((s) => s.name === 'Tanya');
      expect(tanyaSeat?.country).toBe('Random');
      await flushAsync();
      const sendCalls = mocks.sendLobbyCommand.mock.calls as unknown[][];
      const publishedCall = sendCalls.find((c) => c[0] === 'options');
      expect(publishedCall).toBeTruthy();
      const publishedOpts = (publishedCall?.[1] as { options?: { launch?: { humans?: Array<{ name: string; slot?: { country?: number } }> } } })?.options;
      const publishedHumans = publishedOpts?.launch?.humans;
      expect(publishedHumans?.find((h) => h.name === 'Halvor')?.slot?.country).toBe(8);
    } finally {
      app.state.online.connected = prevOnline.connected;
      app.state.online.nickname = prevOnline.nickname;
      app.state.online.room.inRoom = prevOnline.inRoom;
      app.state.online.room.isHost = prevOnline.isHost;
      app.state.online.room.hostName = prevOnline.hostName;
      app.state.activeRoom.joined = prevOnline.joined;
      app.state.activeRoom.seats = prevOnline.seats;
      app.state.activeRoom.options.bans = prevOnline.bans;
    }

    // Custom mod countries reusing stock INI IDs (`French` -> `Pacific Front`, `Arabs` -> `China`) keep mod names & no fake stock flags
    app.state.user.activeMod = 'MentalOmega';
    app.state.engine.liveProbeJson = {
      ...sampleProbe(),
      countries: [
        { index: 2, name: 'French', label: 'Pacific Front', side: 0, selectable: true },
        { index: 6, name: 'Arabs', label: 'China', side: 1, selectable: true },
      ],
    };
    app.setTopSection('skirmish', 'skirmish');
    for (const lang of ['en', 'zh-CN'] as const) {
      app.state.lang = lang;
      app.renderAll();
      const modCountrySel = document.querySelector<HTMLSelectElement>('[data-sk-country]')!;
      const pfOpt = Array.from(modCountrySel.options).find((o) => o.value === '2')!;
      const cnOpt = Array.from(modCountrySel.options).find((o) => o.value === '6')!;
      expect(pfOpt.textContent).toBe('Pacific Front');
      expect(pfOpt.getAttribute('data-flag')).toBeNull();
      expect(cnOpt.textContent).toBe('China');
      expect(cnOpt.getAttribute('data-flag')).toBeNull();
    }
    app.state.user.activeMod = null;
    app.setTopSection('campaign', 'campaign');

    // Flat single-mission mod catalog (Mental Omega style) groups cleanly into faction tabs with search and no fake "Urban Theater"
    app.state.lang = 'en';
    app.state.engine.liveProbeJson = {
      version: '0.4.7',
      rules_digest: 'abc',
      campaigns: [
        ...Array.from({ length: 12 }, (_, i) => ({
          id: `ALL_${i + 1}`,
          scenario: `MO_A${String(i + 1).padStart(2, '0')}.MAP`,
          name: `Allied ${String(i + 1).padStart(2, '0')}: ${i === 7 ? 'WRONG SIDE' : `Op ${i + 1}`}`,
          missions: [
            {
              scenario: `MO_A${String(i + 1).padStart(2, '0')}.MAP`,
              name: `Allied ${String(i + 1).padStart(2, '0')}: ${i === 7 ? 'WRONG SIDE' : `Op ${i + 1}`}`,
              briefing: i === 7 ? 'Destroy all Soviet Topol-M platforms.' : `Briefing ${i + 1}`,
            },
          ],
        })),
        {
          id: 'SOV_1',
          scenario: 'MO_S01.MAP',
          name: 'Soviet 01: Red Tide',
          missions: [{ scenario: 'MO_S01.MAP', name: 'Soviet 01: Red Tide', briefing: 'Soviet mission 1' }],
        },
        {
          id: 'FOE_1',
          scenario: 'MO_F01.MAP',
          name: 'Foehn 01: Awakening',
          missions: [{ scenario: 'MO_F01.MAP', name: 'Foehn 01: Awakening', briefing: 'Foehn mission 1' }],
        },
      ],
    };
    app.state.campaign.selectedCampaignId = 'ALL_8';
    app.state.campaign.selectedScenario = 'MO_A08.MAP';
    app.renderAll();
    const modCampStage = document.getElementById('main-stage')!;
    // 14 flat campaigns collapse into 3 clean faction tabs instead of 14 overflowing header buttons
    expect(modCampStage.querySelectorAll('[data-camp-id]').length).toBe(3);
    expect(modCampStage.querySelectorAll('[data-camp-scenario]').length).toBe(12);
    expect(modCampStage.textContent).toContain('0 / 12 Cleared');
    expect(modCampStage.textContent).toContain('Allied 08: WRONG SIDE');
    expect(modCampStage.textContent).not.toContain('Urban Theater');
    // Search filters the 12 Allied missions cleanly
    const campSearch = document.getElementById('camp-mission-search') as HTMLInputElement;
    expect(campSearch).not.toBeNull();
    campSearch.value = 'WRONG SIDE';
    campSearch.dispatchEvent(new Event('input'));
    expect(document.querySelectorAll('#main-stage [data-camp-scenario]').length).toBe(1);

    // Selecting a grouped tab persists across refreshEngineProbe() (via Mods Re-run Probe button)
    document.querySelector<HTMLButtonElement>('[data-camp-id="group:foehn"]')!.click();
    expect(app.state.campaign.selectedCampaignId).toBe('group:foehn');
    expect(app.state.campaign.selectedScenario).toBe('MO_F01.MAP');
    const probedFlat = app.state.engine.liveProbeJson;
    app.setTopSection('library', 'mods');
    mocks.runVeraProbe.mockResolvedValueOnce(probedFlat);
    document.getElementById('rerun-probe-btn')!.click();
    await flushAsync();
    expect(app.state.campaign.selectedCampaignId).toBe('group:foehn');
    expect(app.state.campaign.selectedScenario).toBe('MO_F01.MAP');

    // Switching mods clears stale campaign search filter
    app.state.campaign.search = 'WRONG SIDE';
    document.querySelector<HTMLButtonElement>('[data-select-mod=""]')!.click();
    await flushAsync();
    expect(app.state.campaign.search).toBe('');

    // Clean up
    app.state.lang = 'en';
    app.state.campaign.search = '';
    app.state.engine.liveProbeJson = null;
    app.state.engine.veraBin = null;
    app.state.engine.ra2Dir = null;
    app.state.online.connected = false;
    app.state.online.catalog = null;
    app.state.onlinePreviewFailed.clear();
    app.state.campaign.medals = {};
    mocks.isTauriRuntime.mockReturnValue(false);
  });

  it('keeps the footer clear for rooms and shows Quick Match queue actions, radar and map pool', async () => {
    const hud = document.getElementById('live-activity-hud')!;
    expect(hud).not.toBeNull();

    // Room navigation lives in Multiplayer, including when everyone is ready.
    app.state.selectedRoomId = app.state.activeRoom.id;
    app.setTopSection('multiplayer', 'lobbies');
    expect(hud.classList.contains('hidden')).toBe(true);
    expect(hud.childElementCount).toBe(0);
    expect(document.getElementById('cta-primary-lobby')?.textContent?.trim().toUpperCase()).toBe('RETURN TO LOBBY');
    document.querySelector<HTMLButtonElement>('#sub-nav [data-sub="room"]')!.click();
    expect(app.state.subTab).toBe('room');

    app.setTopSection('library', 'maps');
    expect(hud.classList.contains('hidden')).toBe(true);
    app.state.activeRoom.seats[1].ready = false;
    app.renderLiveActivityHud();
    expect(hud.childElementCount).toBe(0);

    // 2. Quick Match 1v1 Map-Pool Showcase & Tactical Radar Sweep
    app.state.activeRoom.joined = false;
    app.setTopSection('multiplayer', 'quickmatch');
    const showcase = document.getElementById('qm-pool-showcase')!;
    expect(showcase).not.toBeNull();
    assertNoDuplicateIds('quickmatch-showcase-idle');
    const mapSurface = document.querySelector('#qm-pool-preview-btn img')!.parentElement!;
    expect(mapSurface.querySelectorAll('.spawn-pin')).toHaveLength(2);
    expect(mapSurface.querySelector('#qm-pool-active-name')).toBeNull();
    expect(document.getElementById('qm-pool-active-name')!.textContent).toBe('Official Tournament Map B');

    // Next / Prev / Chip navigation updates showcase in place
    document.getElementById('qm-pool-next')!.click();
    expect(document.getElementById('qm-pool-active-name')!.textContent).toBe('Tour of Egypt');
    document.querySelector<HTMLButtonElement>('[data-qm-pool-idx="2"]')!.click();
    expect(document.getElementById('qm-pool-active-name')!.textContent).toBe('Country Swing');

    const currentMaps = showcase.querySelectorAll<HTMLElement>('[data-qm-pool-idx][aria-pressed=true]');
    expect(currentMaps).toHaveLength(1);
    expect(currentMaps[0].textContent?.trim()).toBe('Country Swing');

    // Inspect button opens full map lightbox without leaving Quick Match
    document.getElementById('qm-pool-inspect')!.click();
    expect(document.getElementById('modal-root')!.classList.contains('hidden')).toBe(false);
    app.closeModal();

    // Start Quick Match -> renders Tactical Orbital Radar Sweep dial and updates elapsed/phase in place
    document.getElementById('qm-start-btn')!.click();
    const radarDial = document.getElementById('qm-radar-dial')!;
    expect(radarDial).not.toBeNull();
    expect(document.getElementById('qm-elapsed-timer')!.textContent).toBe('00:00');
    expect(document.getElementById('qm-window-phase')!.textContent).toContain('60%');

    app.state.qm.elapsed = 68;
    app.patchQuickMatchLiveDom();
    // Same radar DOM node preserved (60 FPS CSS sweep never resets on 1s ticks!)
    expect(document.getElementById('qm-radar-dial')).toBe(radarDial);
    expect(document.getElementById('qm-elapsed-timer')!.textContent).toBe('01:08');
    expect(document.getElementById('qm-window-phase')!.textContent).toContain('Expanded');

    // 3. Browsing away while in Quick Match shows 1v1 Queue HUD pill with in-place timer updates & 1-click Cancel
    app.setTopSection('replays', 'replays');
    expect(hud.classList.contains('hidden')).toBe(false);
    expect(hud.dataset.hudKind).toBe('qm');
    expect(document.getElementById('hud-pill-qm-timer')!.textContent).toBe('01:08');

    const cancelBtnNode = document.getElementById('hud-pill-cancel-qm')!;
    app.state.qm.elapsed = 69;
    app.renderLiveActivityHud();
    // Cancel button DOM node is preserved across 1s ticks so hover/click never drops
    expect(document.getElementById('hud-pill-cancel-qm')).toBe(cancelBtnNode);
    expect(document.getElementById('hud-pill-qm-timer')!.textContent).toBe('01:09');

    // 1-click Cancel from HUD pill stops queue without leaving Replays
    cancelBtnNode.click();
    expect(app.state.qm.searching).toBe(false);
    expect(app.state.subTab).toBe('replays');
    expect(hud.classList.contains('hidden')).toBe(true);

    // 4. Live Tauri mode: does NOT show demo room pill when not in a live room; showcases local 2P maps; cleans up QM on sign-out
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.online.connected = true;
    app.state.online.room.inRoom = false;
    app.state.localMaps = [
      {
        name: 'Alpine Duel 1v1',
        filename: 'alpine_duel.map',
        path: '/maps/alpine_duel.map',
        maxPlayers: 2,
        theater: 'SNOW',
        sizeBytes: 140_000,
        modifiedEpochMs: 1_700_000_000_000,
        source: 'vera-maps',
      },
    ];
    app.setTopSection('replays', 'replays');
    expect(hud.classList.contains('hidden')).toBe(true);

    app.setTopSection('multiplayer', 'quickmatch');
    expect(document.getElementById('qm-pool-active-name')!.textContent).toBe('Alpine Duel 1v1');
    document.getElementById('qm-pool-inspect')!.click();
    expect(document.getElementById('local-lb-close')).not.toBeNull();
    app.closeModal();

    mocks.startQuickMatchQueue.mockResolvedValueOnce({ events: [] });
    document.getElementById('qm-start-btn')!.click();
    app.setTopSection('library', 'maps');
    expect(hud.dataset.hudKind).toBe('qm');

    // Sign-out stops QM timer and hides Live HUD pill cleanly
    await app.performSignOut();
    expect(app.state.qm.searching).toBe(false);
    expect(hud.classList.contains('hidden')).toBe(true);

    // 5. Critic invariants:
    //    a) Desynced server `joined Lob_40_0` (online.qm.inQueue = true, qm.searching initially false)
    //       starts timer, renders Radar on Quick Match, and HUD Cancel calls cancelQuickMatchQueue (NOT startQuickMatchQueue!)
    app.state.online.connected = true;
    app.state.qm.searching = false;
    app.applyLobbyEvents({
      cursor: 501,
      events: [{ sequence: 501, kind: 'joined', payload: { channel: { name: 'Lob_40_0', kind: 40 }, members: [] } }],
    });
    expect(app.state.online.qm.inQueue).toBe(true);
    expect(app.state.qm.searching).toBe(true);
    app.setTopSection('multiplayer', 'quickmatch');
    expect(document.getElementById('qm-radar-dial')).not.toBeNull();

    app.setTopSection('library', 'maps');
    expect(hud.dataset.hudKind).toBe('qm');
    mocks.startQuickMatchQueue.mockClear();
    mocks.cancelQuickMatchQueue.mockClear();
    // Force desync scenario: searching=false while online.qm.inQueue=true
    app.state.qm.searching = false;
    app.renderLiveActivityHud();
    document.getElementById('hud-pill-cancel-qm')!.click();
    expect(mocks.cancelQuickMatchQueue).toHaveBeenCalledTimes(1);
    expect(mocks.startQuickMatchQueue).not.toHaveBeenCalled();
    expect(app.state.online.qm.inQueue).toBe(false);
    expect(hud.classList.contains('hidden')).toBe(true);

    //    b) Protocol-faithful `channel_left` with empty `{}` payload clears QM queue & timer
    await flushAsync();
    app.state.online.qm.cancelled = false; // As a new search does.
    app.applyLobbyEvents({
      cursor: 502,
      events: [{ sequence: 502, kind: 'joined', payload: { channel: { name: 'Lob_40_0', kind: 40 }, members: [] } }],
    });
    expect(hud.dataset.hudKind).toBe('qm');
    app.applyLobbyEvents({
      cursor: 503,
      events: [{ sequence: 503, kind: 'channel_left', payload: {} }],
    });
    expect(app.state.online.qm.inQueue).toBe(false);
    expect(app.state.qm.searching).toBe(false);
    expect(hud.classList.contains('hidden')).toBe(true);

    //    c) Entering a live room while queued clears the timer and the footer
    app.applyLobbyEvents({
      cursor: 504,
      events: [{ sequence: 504, kind: 'joined', payload: { channel: { name: 'Lob_40_0', kind: 40 }, members: [] } }],
    });
    app.applyLobbyEvents({
      cursor: 505,
      events: [
        {
          sequence: 505,
          kind: 'created',
          payload: {
            channel: { id: 'rm-1', name: "Halvor's_game", kind: 41, max_users: 4 },
            members: [{ player_id: 'p1', name: 'Halvor', flags: 1 }],
          },
        },
      ],
    });
    expect(app.state.online.qm.inQueue).toBe(false);
    expect(app.state.qm.searching).toBe(false);
    app.setTopSection('library', 'maps');
    expect(hud.classList.contains('hidden')).toBe(true);
    expect(hud.childElementCount).toBe(0);

    //    d) Orbit View (`togglePlanetView`) uses matching top-bar btn-steel chrome, keeps stable aria-label + aria-pressed, and hides HUD
    const pvBtn = document.getElementById('planet-view-btn')!;
    expect(pvBtn.classList.contains('btn-steel')).toBe(true);
    expect(pvBtn.classList.contains('sc-input')).toBe(false);
    expect(pvBtn.getAttribute('aria-label')).toBe('Orbit View');
    expect(pvBtn.getAttribute('aria-pressed')).toBe('false');
    app.togglePlanetView();
    expect(app.state.planetView).toBe(true);
    expect(pvBtn.getAttribute('aria-label')).toBe('Orbit View');
    expect(pvBtn.title).toBe('Show UI');
    expect(pvBtn.getAttribute('aria-pressed')).toBe('true');
    expect(pvBtn.classList.contains('drawer-toggle-active')).toBe(true);
    expect(hud.classList.contains('hidden')).toBe(true);
    expect(hud.innerHTML).toBe('');
    app.setUiLang('de');
    expect(pvBtn.getAttribute('aria-label')).toBe('Orbit-Ansicht');
    expect(pvBtn.getAttribute('aria-pressed')).toBe('true');
    app.setUiLang('en');
    app.togglePlanetView();
    expect(app.state.planetView).toBe(false);
    expect(pvBtn.getAttribute('aria-label')).toBe('Orbit View');
    expect(pvBtn.title).toBe('Orbit View');
    expect(pvBtn.getAttribute('aria-pressed')).toBe('false');
    expect(pvBtn.classList.contains('drawer-toggle-active')).toBe(false);
    expect(hud.classList.contains('hidden')).toBe(true);
    expect(hud.childElementCount).toBe(0);

    //    e) Featured 1v1 Map Pool Showcase omits 8P team maps (Bay of Pigs / Heck)
    app.state.localMaps = [];
    app.setTopSection('multiplayer', 'quickmatch');
    const poolChipNames = Array.from(document.querySelectorAll<HTMLButtonElement>('[data-qm-pool-idx]')).map(
      (b) => b.textContent
    );
    expect(poolChipNames).toHaveLength(3);
    expect(poolChipNames.join(' ')).not.toContain('Bay of Pigs');

    await app.performSignOut();
    mocks.isTauriRuntime.mockReturnValue(false);
  });

  it('supports email/username forgot & reset password, email-code account deletion, and Settings/Command Palette shortcuts', async () => {
    mocks.forgotLobbyPassword.mockClear();
    mocks.resetLobbyPassword.mockClear();
    mocks.requestDeleteAccountCode.mockClear();
    mocks.deleteLobbyAccount.mockClear();
    mocks.fetchRememberedAccount.mockClear();
    mocks.saveConfig.mockClear();
    mocks.resetLobbyPassword.mockResolvedValue({ name: 'Halvor' });
    mocks.deleteLobbyAccount.mockResolvedValue({ name: 'Halvor' });
    mocks.fetchRememberedAccount.mockResolvedValue(null);

    // 1. Commander Profile (not Settings) exposes direct Manage / Delete Account, inline offline rename, and Sign Out
    mocks.isTauriRuntime.mockReturnValue(true);
    app.openAccountModal('install');
    expect(document.getElementById('acc-manage-account')).toBeNull();
    app.closeModal();

    app.state.online.connected = false;
    app.setTopSection('multiplayer', 'profile');
    const nameInput = document.getElementById('prof-player-name') as HTMLInputElement | null;
    const manageBtnBeforeEdit = document.getElementById('prof-account-btn') as HTMLButtonElement | null;
    expect(nameInput).not.toBeNull();
    expect(manageBtnBeforeEdit).not.toBeNull();
    // Preserves active draft across background renderAll() while focused, and commits on blur without further edits
    nameInput!.focus();
    nameInput!.value = 'YuriDraft';
    nameInput!.dispatchEvent(new Event('input'));
    app.renderAll();
    const nameInputAfterBg = document.getElementById('prof-player-name') as HTMLInputElement;
    expect(nameInputAfterBg.value).toBe('YuriDraft');
    const manageBtnAfterBg = document.getElementById('prof-account-btn') as HTMLButtonElement;
    nameInputAfterBg.dispatchEvent(new Event('blur'));
    expect(app.state.user.name).toBe('YuriDraft');
    expect(document.getElementById('top-player-name')!.textContent).toBe('YuriDraft');
    expect(document.getElementById('prof-account-btn')).toBe(manageBtnAfterBg);
    // Committing via change updates chrome without detaching sibling Profile buttons (no first-click swallow)
    nameInputAfterBg.value = 'YuriPrime';
    nameInputAfterBg.dispatchEvent(new Event('change'));
    expect(app.state.user.name).toBe('YuriPrime');
    expect(app.state.skirmish.seats.find((s) => !s.isAi)?.name).toBe('YuriPrime');
    expect(document.getElementById('top-player-name')!.textContent).toBe('YuriPrime');
    expect(document.getElementById('prof-account-btn')).toBe(manageBtnAfterBg);
    expect(mocks.saveConfig).toHaveBeenCalled();
    // Clearing to whitespace reverts both value and inline width
    nameInputAfterBg.value = '   ';
    nameInputAfterBg.dispatchEvent(new Event('input'));
    nameInputAfterBg.dispatchEvent(new Event('change'));
    expect(nameInputAfterBg.value).toBe('YuriPrime');
    expect(nameInputAfterBg.style.width).toBe('11ch');

    mocks.saveConfig.mockClear();
    let resolveSave!: () => void;
    mocks.saveConfig.mockReturnValueOnce(new Promise<void>((r) => { resolveSave = r; }));
    manageBtnAfterBg.click();
    manageBtnAfterBg.click(); // in-flight guard prevents duplicate save/open
    await Promise.resolve();
    expect(mocks.saveConfig).toHaveBeenCalledTimes(1);
    expect(document.getElementById('auth-delete-form')).toBeNull();
    resolveSave();
    await flushAsync();
    expect(document.getElementById('auth-delete-form')).not.toBeNull();
    app.closeModal();

    // Signed-in Commander Profile exposes Sign Out button with in-flight guard and OS-aligned 6-tier past season badges
    app.state.online.connected = true;
    app.state.online.nickname = 'Halvor';
    app.state.user.isGuest = false;
    app.state.online.myProfile = {
      name: 'Halvor',
      os: 39.5,
      badge: 6,
      season: 2,
      rank: 4,
      ranked: 50,
      wins: 10,
      losses: 2,
      disconnects: 0,
      games: [],
      trend: [],
      seasons: [{ season: 1, rank: 5, total: 80, os: 39.5, badge: 6, wins: 12, losses: 4, disconnects: 0 }],
    };
    app.setTopSection('multiplayer', 'profile');
    expect(document.getElementById('prof-player-name')).toBeNull();
    const pastSeasonChip = Array.from(document.querySelectorAll<HTMLElement>('#main-stage .recessed-panel')).find((el) =>
      el.textContent?.includes('S1')
    );
    expect(pastSeasonChip).toBeDefined();
    expect(pastSeasonChip!.querySelector('[data-rank-badge="7"]')).not.toBeNull();
    mocks.saveConfig.mockClear();
    let resolveSignOutSave!: () => void;
    mocks.saveConfig.mockReturnValueOnce(new Promise<void>((r) => { resolveSignOutSave = r; }));
    const signOutBtn = document.getElementById('prof-signout-btn') as HTMLButtonElement | null;
    expect(signOutBtn?.textContent?.trim()).toBe('Log Out');
    signOutBtn!.click();
    signOutBtn!.click();
    expect(mocks.saveConfig).toHaveBeenCalledTimes(1);
    resolveSignOutSave();
    await flushAsync();
    expect(app.state.online.connected).toBe(false);
    mocks.isTauriRuntime.mockReturnValue(false);

    // 2. Guest session does not pre-fill guest nickname into delete/rename fields and shows Guest notice
    app.state.online.connected = true;
    app.state.online.nickname = 'Guest777';
    app.state.user.isGuest = true;
    app.openOnlineAuthModal('manage');
    expect((document.getElementById('del-id') as HTMLInputElement).value).toBe('');
    expect((document.getElementById('rn-user') as HTMLInputElement).value).toBe('');
    expect(document.getElementById('modal-root')?.textContent).toContain('Guest');

    // 3. Forgot / Reset Password works by email, clears matching live session + refreshes remembered, and pre-fills resolved username into Sign In
    app.state.online.connected = true;
    app.state.online.nickname = 'Halvor';
    app.state.user.isGuest = false;
    app.state.online.chatLines = [{ id: 'c1', channel: 'lobby', from: 'Halvor', text: 'hi', ts: 1, kind: 'chat' } as any];
    app.state.online.remembered = { name: 'Halvor', hasToken: true };
    app.openOnlineAuthModal('forgot');
    const fgInput = document.getElementById('fg-user') as HTMLInputElement;
    fgInput.value = 'halvor@example.com';
    document.getElementById('auth-forgot-form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    await flushAsync();
    expect(mocks.forgotLobbyPassword).toHaveBeenCalledWith(app.state.online.lobbyUrl, 'halvor@example.com');

    (document.getElementById('rs-code') as HTMLInputElement).value = '123456';
    (document.getElementById('rs-pass') as HTMLInputElement).value = 'NewStrongPass99';
    document.getElementById('auth-reset-form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    await flushAsync();
    expect(mocks.resetLobbyPassword).toHaveBeenCalledWith(
      app.state.online.lobbyUrl,
      'halvor@example.com',
      '123456',
      'NewStrongPass99'
    );
    expect(app.state.online.connected).toBe(false);
    expect(app.state.online.chatLines).toEqual([]);
    expect(app.state.online.remembered).toBeNull();
    expect((document.getElementById('auth-user') as HTMLInputElement).value).toBe('Halvor');

    // 4. Busy labels are scoped per action, tabs/modes lock while busy, and closing modal mid-request prevents stale hijack
    app.state.online.connected = true;
    app.state.online.nickname = 'Halvor';
    app.state.user.isGuest = false;
    app.state.online.motd = 'Welcome';
    app.state.online.lastPageSender = 'Kironix';
    app.state.online.liveChannels = [{ name: '#lobby', users: 5, locked: false, topic: '' } as any];
    app.state.online.qm.inQueue = true;
    app.state.online.chatLines = [{ id: 'c2', channel: 'lobby', from: 'Kironix', text: 'gg', ts: 2, kind: 'chat' } as any];
    app.openOnlineAuthModal('manage');

    // Clearing #del-id stays cleared when toggling modes, and whitespace-only #del-id/#del-code rejects before confirm modal
    const delIdInitial = document.getElementById('del-id') as HTMLInputElement;
    expect(delIdInitial.value).toBe('Halvor');
    delIdInitial.value = '   ';
    document.querySelector<HTMLButtonElement>('[data-del-mode="code"]')!.click();
    expect((document.getElementById('del-id') as HTMLInputElement).value).toBe('');
    (document.getElementById('del-id') as HTMLInputElement).value = '   ';
    (document.getElementById('del-code') as HTMLInputElement).value = '   ';
    document.getElementById('auth-delete-form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    expect(document.getElementById('cm-confirm')).toBeNull();
    expect(document.getElementById('modal-root')?.textContent).toContain('Enter your username or registered email first.');

    (document.getElementById('del-id') as HTMLInputElement).value = 'halvor@example.com';
    (document.getElementById('del-code') as HTMLInputElement).value = '   ';
    document.getElementById('auth-delete-form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    expect(document.getElementById('cm-confirm')).toBeNull();
    expect(document.getElementById('modal-root')?.textContent).toContain('Enter the 6-digit deletion code from your email.');

    // Deferred Send Code verifies scoped busy label ('Sending…' only on Send Code, 'Delete' unchanged) + close race safety
    let resolveCode!: (v: unknown) => void;
    mocks.requestDeleteAccountCode.mockReturnValueOnce(new Promise((r) => { resolveCode = r; }));
    document.getElementById('del-send-code-btn')!.click();
    expect(document.getElementById('del-send-code-btn')?.textContent?.trim()).toBe('Sending…');
    expect(document.getElementById('del-submit-btn')?.textContent?.trim()).toBe('Delete');
    expect((document.getElementById('del-submit-btn') as HTMLButtonElement).disabled).toBe(true);
    expect((document.querySelector('[data-auth-tab="signin"]') as HTMLButtonElement).disabled).toBe(true);
    expect((document.querySelector('[data-del-mode="password"]') as HTMLButtonElement).disabled).toBe(true);
    expect((document.getElementById('auth-signout-btn') as HTMLButtonElement).disabled).toBe(true);
    app.closeModal();
    resolveCode({ ok: true });
    await flushAsync();
    expect(document.getElementById('modal-root')?.classList.contains('hidden')).toBe(true);

    // 5. Failed code deletion stays in 'code' mode without leaking email into #rn-user; successful deletion shows 'Deleting…' and clears full online session
    app.openOnlineAuthModal('manage');
    (document.getElementById('del-id') as HTMLInputElement).value = 'halvor@example.com';
    document.querySelector<HTMLButtonElement>('[data-del-mode="code"]')!.click();
    expect((document.getElementById('del-id') as HTMLInputElement).value).toBe('halvor@example.com');
    expect((document.getElementById('rn-user') as HTMLInputElement).value).toBe('Halvor');

    mocks.deleteLobbyAccount.mockRejectedValueOnce(new Error('invalid_code'));
    (document.getElementById('del-code') as HTMLInputElement).value = '000000';
    document.getElementById('auth-delete-form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    document.getElementById('cm-confirm')!.click();
    await flushAsync();
    await flushAsync();
    expect(document.getElementById('del-send-code-btn')).not.toBeNull();
    expect((document.getElementById('del-id') as HTMLInputElement).value).toBe('halvor@example.com');
    expect((document.getElementById('rn-user') as HTMLInputElement).value).toBe('Halvor');
    expect(document.getElementById('modal-root')?.textContent).toContain('invalid_code');

    let resolveDelete!: (v: unknown) => void;
    mocks.deleteLobbyAccount.mockReturnValueOnce(new Promise((r) => { resolveDelete = r; }));
    (document.getElementById('del-code') as HTMLInputElement).value = '654321';
    document.getElementById('auth-delete-form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    const confirmBtn = document.getElementById('cm-confirm') as HTMLButtonElement | null;
    expect(confirmBtn).not.toBeNull();
    confirmBtn!.click();
    expect(document.getElementById('del-submit-btn')?.textContent?.trim()).toBe('Deleting…');
    expect(document.getElementById('del-send-code-btn')?.textContent?.trim()).toBe('Send Code');
    resolveDelete({ name: 'Halvor' });
    await flushAsync();
    await flushAsync();
    expect(mocks.deleteLobbyAccount).toHaveBeenLastCalledWith(
      app.state.online.lobbyUrl,
      'halvor@example.com',
      { code: '654321' }
    );
    expect(app.state.online.connected).toBe(false);
    expect(app.state.online.motd).toBeNull();
    expect(app.state.online.chatLines).toEqual([]);
    expect(app.state.online.lastPageSender).toBeNull();
    expect(app.state.online.liveChannels).toEqual([]);
    expect(app.state.online.qm.inQueue).toBe(false);
    expect(document.getElementById('modal-root')?.textContent).toContain('Account permanently deleted.');

    // 6. Command Palette Manage / Delete Account shortcut opens Account tab directly
    app.closeModal();
    app.openCommandPalette();
    const paletteItem = Array.from(document.querySelectorAll<HTMLButtonElement>('#modal-root button')).find((b) =>
      b.textContent?.includes('Manage / Delete Account')
    );
    expect(paletteItem).toBeDefined();
    paletteItem!.click();
    expect(document.getElementById('auth-delete-form')).not.toBeNull();
    app.closeModal();
  });

  it('renders clean VERA 20000 Online signed-out login screen with Tanya cover art and hides it once signed in', () => {
    const prevTauri = mocks.isTauriRuntime();
    try {
      mocks.isTauriRuntime.mockReturnValue(true);
      app.state.online.connected = false;
      app.state.online.liveChannels = [];
      app.state.online.liveMatches = [];
      app.state.online.liveRunning = [];
      app.state.online.stats = {
        ok: true,
        lobbyUrl: 'https://lobby.vera20k.org',
        protocol: 4,
        workerVersion: 'v4',
        rttMs: 22,
        online: 24,
        inGame: 8,
        openGames: 0,
        games24h: 120,
        gamesTotal: 4200,
      };

      app.setUiLang('en');
      app.setTopSection('multiplayer', 'lobbies');
      const loginScreen = document.getElementById('vera-online-login-screen');
      const loginCoverEn = document.getElementById('online-login-cover-art') as HTMLImageElement | null;
      expect(loginScreen).not.toBeNull();
      expect(loginCoverEn).not.toBeNull();
      expect(loginCoverEn?.getAttribute('src')).toBe('/assets/vera-online-cover-us.webp');
      expect(loginCoverEn?.getAttribute('draggable')).toBe('false');
      expect(loginCoverEn?.getAttribute('alt')).toBe('Special Agent Tanya — VERA 20000 Online cover art');
      const loginLogoEn = document.getElementById('online-login-cover-logo') as HTMLImageElement | null;
      expect(loginLogoEn).not.toBeNull();
      expect(loginLogoEn?.getAttribute('src')).toBe('/assets/vera-online-logo.png');
      expect(loginLogoEn?.getAttribute('draggable')).toBe('false');
      const loginLegalEn = document.getElementById('online-login-cover-legal');
      expect(loginLegalEn?.textContent).toContain('VERA20K © 2026 VERA20K contributors. All Rights Reserved.');
      expect(loginLegalEn?.textContent).toContain('You may share it under the GNU GPL v3. It has no warranty.');
      expect(loginLegalEn?.textContent).toContain('License and source: github.com/YuriPlanet/vera20k');
      expect(loginLegalEn?.classList.contains('vera-online-cover-legal')).toBe(true);
      expect(loginLegalEn?.classList.contains('text-[11px]')).toBe(false);
      const loginCaptionEn = document.getElementById('online-login-cover-caption');
      expect(loginCaptionEn?.textContent?.trim()).toBe(
        'Ranked Ladder · Global Lobbies · Live Relay'
      );
      expect(loginCaptionEn?.classList.contains('vera-online-cover-caption')).toBe(true);
      expect(loginCaptionEn?.classList.contains('text-[11px]')).toBe(false);
      expect(loginScreen?.querySelector('h2')?.textContent?.trim()).toBe('VERA 20000 Online');
      expect(document.getElementById('online-login-cover-status-dot')).toBeNull();
      expect(loginScreen?.textContent).not.toContain('VERA ONLINE');
      expect(document.getElementById('empty-lobby-refresh')).toBeNull();
      expect(document.getElementById('empty-lobby-skirmish')).toBeNull();
      expect(document.getElementById('empty-lobby-direct')).toBeNull();
      expect(document.getElementById('empty-lobby-signin')).not.toBeNull();
      expect(document.getElementById('empty-lobby-guest')).not.toBeNull();

      // Opening the Sign In / password modal keeps the cover art only on the signed-out login prompt (omitted from the password dialog)
      document.getElementById('empty-lobby-signin')!.click();
      expect(document.querySelectorAll('#online-login-cover-art')).toHaveLength(1);
      expect(document.getElementById('auth-cover-art')).toBeNull();
      expect(document.querySelector('#modal-root img[src*="vera-online-cover"]')).toBeNull();
      expect(document.querySelector('#modal-root img[src*="vera-online-logo"]')).toBeNull();
      expect(document.getElementById('auth-pass')).not.toBeNull();
      expect(document.getElementById('modal-root')?.textContent).toContain('VERA 20000 Online');
      app.closeModal();

      // Connecting state (no public stats yet) renders maintenance alert cleanly,
      // while omitting the redundant online/in-game status strip from the signed-out login panel
      app.state.online.stats = null;
      app.state.online.maintenanceMessage = 'Scheduled maintenance window';
      app.renderAll();
      expect(document.getElementById('vera-online-login-screen')?.textContent).not.toContain('Connecting…');
      expect(document.getElementById('main-stage')?.textContent).toContain('Scheduled maintenance window');
      app.state.online.maintenanceMessage = null;

      // Stale snapshot channels and active liveMatches while disconnected must still render clean signed-out login screen
      app.state.online.liveChannels = [{ name: '#stale-room', users: 2, locked: false, topic: '' } as any];
      app.state.online.liveMatches = [{ match_id: 'live-1', name: 'Live Match' } as any];
      app.renderAll();
      expect(document.getElementById('vera-online-login-screen')).not.toBeNull();
      expect(document.getElementById('online-login-cover-art')).not.toBeNull();
      expect(document.getElementById('empty-lobby-watch')).toBeNull();
      expect(document.getElementById('empty-lobby-chat')).toBeNull();
      expect(document.getElementById('empty-lobby-skirmish')).toBeNull();
      expect(document.getElementById('empty-lobby-direct')).toBeNull();
      app.state.online.liveChannels = [];
      app.state.online.liveMatches = [];

      // Localizes cover art flag patch and alt cleanly across de, zh-CN, th, vi while keeping "VERA 20000 Online" heading without "Join"
      // Also exercise the setHtmlPreservingImages recycling path (loaded <img> nodes) across a cover switch:
      // logo stays recycled while the cover <img> swaps cleanly to the new language's src.
      const prevCoverEl = document.getElementById('online-login-cover-art') as HTMLImageElement;
      const prevLogoEl = document.getElementById('online-login-cover-logo') as HTMLImageElement;
      Object.defineProperty(prevCoverEl, 'complete', { value: true, configurable: true });
      Object.defineProperty(prevCoverEl, 'naturalWidth', { value: 1024, configurable: true });
      Object.defineProperty(prevLogoEl, 'complete', { value: true, configurable: true });
      Object.defineProperty(prevLogoEl, 'naturalWidth', { value: 512, configurable: true });
      app.setUiLang('de');
      expect(document.getElementById('online-login-cover-logo')).toBe(prevLogoEl);
      expect(document.getElementById('online-login-cover-art')).not.toBe(prevCoverEl);
      expect(document.getElementById('online-login-cover-art')?.getAttribute('src')).toBe(
        '/assets/vera-online-cover-de.webp'
      );
      expect(document.getElementById('online-login-cover-art')?.getAttribute('alt')).toBe(
        'Spezialagentin Tanya — Titelbild für VERA 20000 Online'
      );
      expect(document.getElementById('online-login-cover-legal')?.textContent).toContain(
        'VERA20K © 2026 die Mitwirkenden an VERA20K. Alle Rechte vorbehalten.'
      );
      expect(document.getElementById('online-login-cover-legal')?.textContent).toContain(
        'Lizenz und Quellcode: github.com/YuriPlanet/vera20k'
      );
      expect(document.querySelector('#vera-online-login-screen h2')?.textContent?.trim()).toBe('VERA 20000 Online');
      app.setUiLang('zh-CN');
      expect(document.getElementById('online-login-cover-art')?.getAttribute('src')).toBe(
        '/assets/vera-online-cover-cn.webp'
      );
      expect(document.getElementById('online-login-cover-art')?.getAttribute('alt')).toBe(
        '谭雅特工 — VERA 20000 Online 封面插画'
      );
      expect(document.getElementById('online-login-cover-legal')?.textContent).toContain(
        'VERA20K © 2026 VERA20K 贡献者。保留所有权利。'
      );
      expect(document.getElementById('online-login-cover-legal')?.textContent).toContain(
        '许可证和源代码：github.com/YuriPlanet/vera20k'
      );
      expect(document.querySelector('#vera-online-login-screen h2')?.textContent?.trim()).toBe('VERA 20000 Online');
      app.setUiLang('th');
      expect(document.getElementById('online-login-cover-art')?.getAttribute('src')).toBe(
        '/assets/vera-online-cover-th.webp'
      );
      expect(document.getElementById('online-login-cover-art')?.getAttribute('alt')).toBe(
        'สายลับพิเศษทันย่า — ภาพปก VERA 20000 Online'
      );
      expect(document.getElementById('online-login-cover-legal')?.textContent).toContain(
        'VERA20K © 2026 ผู้ร่วมพัฒนา VERA20K สงวนลิขสิทธิ์'
      );
      expect(document.getElementById('online-login-cover-legal')?.textContent).toContain(
        'สัญญาอนุญาตและซอร์สโค้ด: github.com/YuriPlanet/vera20k'
      );
      expect(document.querySelector('#vera-online-login-screen h2')?.textContent?.trim()).toBe('VERA 20000 Online');
      app.setUiLang('vi');
      expect(document.getElementById('online-login-cover-art')?.getAttribute('src')).toBe(
        '/assets/vera-online-cover-vn.webp'
      );
      expect(document.getElementById('online-login-cover-art')?.getAttribute('alt')).toBe(
        'Đặc vụ Tanya — Ảnh bìa VERA 20000 Online'
      );
      expect(document.getElementById('online-login-cover-legal')?.textContent).toContain(
        'VERA20K © 2026 Các cộng tác viên VERA20K. Bảo lưu mọi quyền.'
      );
      expect(document.getElementById('online-login-cover-legal')?.textContent).toContain(
        'Giấy phép và mã nguồn: github.com/YuriPlanet/vera20k'
      );
      expect(document.querySelector('#vera-online-login-screen h2')?.textContent?.trim()).toBe('VERA 20000 Online');
      app.setUiLang('en');
      expect(document.getElementById('online-login-cover-art')?.getAttribute('src')).toBe(
        '/assets/vera-online-cover-us.webp'
      );

      // Once signed in with 0 real open lobbies, the signed-out login cover disappears and 1 standing VeraBOT lobby appears
      app.state.online.connected = true;
      app.renderAll();
      expect(document.getElementById('vera-online-login-screen')).toBeNull();
      expect(document.getElementById('online-login-cover-art')).toBeNull();
      expect(document.querySelector('[data-lobby-row="__verabot-open-lobby__"]')).not.toBeNull();
      expect(document.getElementById('cta-primary-lobby')?.textContent?.trim()).toBe('Join & Take Over');
      expect(document.getElementById('cta-create-lobby')).not.toBeNull();
      expect(document.getElementById('cta-spectate-lobby')).toBeNull();
    } finally {
      app.closeModal();
      app.setUiLang('en');
      app.state.online.connected = false;
      app.state.online.stats = null;
      app.state.online.maintenanceMessage = null;
      app.state.online.liveChannels = [];
      app.state.online.liveMatches = [];
      mocks.isTauriRuntime.mockReturnValue(prevTauri);
    }
  });

  it('shows 1 standing VeraBOT open lobby when signed in with no games and lets a player join to take over as Host', async () => {
    const prevTauri = mocks.isTauriRuntime();
    const prevLocalMaps = [...app.state.localMaps];
    try {
      mocks.isTauriRuntime.mockReturnValue(true);
      app.state.online.connected = true;
      app.state.online.nickname = 'Commander';
      app.state.online.room.inRoom = false;
      app.state.online.liveChannels = [];
      app.state.online.liveMatches = [];
      app.state.online.liveRunning = [];
      app.state.localMaps = [
        {
          path: '/Games/RA2/heck.map',
          filename: 'heck.map',
          name: 'Heck Freeze Over',
          maxPlayers: 8,
          theater: 'SNOW',
          sizeBytes: 123456,
          modifiedEpochMs: 1700000000000,
          source: 'retail-loose',
        },
      ];
      app.setUiLang('en');
      app.setTopSection('multiplayer', 'lobbies');

      // 1. Standing VeraBOT lobby renders with BOT badge, Join & Take Over CTA, no Spectate button, and non-clickable VeraBOT roster entry
      const botRow = document.querySelector<HTMLElement>('[data-lobby-row="__verabot-open-lobby__"]');
      expect(botRow).not.toBeNull();
      expect(botRow?.textContent).toContain('VeraBOT');
      expect(botRow?.textContent).toContain('BOT');
      expect(botRow?.textContent).toContain('Heck Freeze Over');
      expect(document.getElementById('cta-primary-lobby')?.textContent?.trim()).toBe('Join & Take Over');
      expect(document.getElementById('cta-spectate-lobby')).toBeNull();
      expect(document.querySelector('[data-lobby-player-card="VeraBOT"]')).toBeNull();

      // Localizes cleanly across all 5 languages
      app.setUiLang('zh-CN');
      expect(document.getElementById('cta-primary-lobby')?.textContent?.trim()).toBe('加入并接管房主');
      app.setUiLang('de');
      expect(document.getElementById('cta-primary-lobby')?.textContent?.trim()).toBe('Beitreten & Host übernehmen');
      app.setUiLang('th');
      expect(document.getElementById('cta-primary-lobby')?.textContent?.trim()).toBe('เข้าร่วมและรับช่วงโฮสต์');
      app.setUiLang('vi');
      expect(document.getElementById('cta-primary-lobby')?.textContent?.trim()).toBe('Vào phòng & Làm chủ');
      app.setUiLang('en');

      // 2. Arriving real room, watchable match, or running match removes the standing bot lobby automatically
      app.state.online.liveChannels = [
        {
          id: 'real-ch-1',
          name: "Alice's_game",
          kind: 41,
          users: 1,
          max_users: 8,
          flags: 0,
          game_flags: 0,
          ex_info: '',
          tournament: 1,
          ping: 24,
          room_summary: { map: 'Bay of Pigs', teams: [1, 0], observers: 0, computers: 0, forming: false },
        },
      ];
      app.renderAll();
      expect(document.querySelector('[data-lobby-row="__verabot-open-lobby__"]')).toBeNull();
      expect(document.querySelector('[data-lobby-row="real-ch-1"]')).not.toBeNull();
      app.state.online.liveChannels = [];

      app.state.online.liveMatches = [
        {
          match_id: 'live-watch-1',
          name: "Bob's_game",
          map: 'Bay of Pigs',
          players: 2,
          names: ['Bob', 'Eve'],
          watchers: 0,
          max_watchers: 20,
        },
      ];
      app.renderAll();
      expect(document.querySelector('[data-lobby-row="__verabot-open-lobby__"]')).toBeNull();
      app.state.online.liveMatches = [];

      app.state.online.liveRunning = [
        {
          match_id: 'live-run-1',
          name: "Carl's_game",
          map: 'Heck Freeze Over',
          players: 2,
          names: ['Carl', 'Dan'],
        },
      ];
      app.renderAll();
      expect(document.querySelector('[data-lobby-row="__verabot-open-lobby__"]')).toBeNull();
      app.state.online.liveRunning = [];
      app.renderAll();
      expect(document.querySelector('[data-lobby-row="__verabot-open-lobby__"]')).not.toBeNull();

      // joinAsSpectator ignores the standing bot lobby
      mocks.joinLobbyRoom.mockClear();
      app.joinAsSpectator('__verabot-open-lobby__');
      expect(mocks.joinLobbyRoom).not.toHaveBeenCalled();

      // 3a. Rejection during takeover rolls back room state, preserves Quick Match queue, and re-enables CTAs
      app.state.online.qm.inQueue = true;
      app.state.online.room.localMapPath = '/prev/saved.map';
      app.state.activeRoom.mapId = 'bay';
      app.state.activeRoom.ranked = false;
      mocks.cancelQuickMatchQueue.mockClear();
      mocks.createLobbyRoom.mockRejectedValueOnce(new Error('Rate limited'));
      document.getElementById('cta-primary-lobby')!.click();
      await flushAsync();
      expect(app.state.online.room.inRoom).toBe(false);
      expect(app.state.online.botTakeoverPending).toBe(false);
      expect(app.state.online.room.localMapPath).toBe('/prev/saved.map');
      expect(app.state.activeRoom.mapId).toBe('bay');
      expect(app.state.activeRoom.ranked).toBe(false);
      expect(app.state.online.qm.inQueue).toBe(true);
      expect(mocks.cancelQuickMatchQueue).not.toHaveBeenCalled();
      expect((document.getElementById('cta-primary-lobby') as HTMLButtonElement).disabled).toBe(false);
      expect((document.getElementById('cta-create-lobby') as HTMLButtonElement).disabled).toBe(false);

      // 3b. Non-created error payload also rolls back cleanly and preserves Quick Match queue
      mocks.createLobbyRoom.mockResolvedValueOnce({
        cursor: 11,
        events: [{ sequence: 11, kind: 'error', payload: { message: 'Room name already in use' } }],
      } as any);
      document.getElementById('cta-primary-lobby')!.click();
      await flushAsync();
      expect(app.state.online.room.inRoom).toBe(false);
      expect(app.state.online.botTakeoverPending).toBe(false);
      expect(app.state.online.room.localMapPath).toBe('/prev/saved.map');
      expect(app.state.activeRoom.mapId).toBe('bay');
      expect(app.state.activeRoom.ranked).toBe(false);
      expect(app.state.online.qm.inQueue).toBe(true);
      expect(mocks.cancelQuickMatchQueue).not.toHaveBeenCalled();

      // 3c. Empty events payload also rolls back cleanly
      mocks.createLobbyRoom.mockResolvedValueOnce({ cursor: 12, events: [] } as any);
      document.getElementById('cta-primary-lobby')!.click();
      await flushAsync();
      expect(app.state.online.room.inRoom).toBe(false);
      expect(app.state.online.room.localMapPath).toBe('/prev/saved.map');
      expect(app.state.online.qm.inQueue).toBe(true);
      app.state.online.qm.inQueue = false;
      app.state.online.room.localMapPath = null;

      // 3d. Disconnect + re-sign-in while takeover is pending invalidates stale settlement and unlocks CTA
      let resolveStaleCreate!: (val: any) => void;
      mocks.createLobbyRoom.mockImplementationOnce(
        () =>
          new Promise((resolve) => {
            resolveStaleCreate = resolve;
          })
      );
      app.state.online.playerId = 'p-alpha';
      app.state.online.nickname = 'Alpha';
      document.getElementById('cta-primary-lobby')!.click();
      expect(app.state.online.botTakeoverPending).toBe(true);
      expect((document.getElementById('cta-create-lobby') as HTMLButtonElement).disabled).toBe(true);
      app.openCreateRoomModal();
      expect(document.getElementById('cr-form')).toBeNull();

      app.applyLobbyStatus({
        connected: false,
        streamMode: 'offline',
        lobbyUrl: 'https://lobby.vera20k.org',
        playerId: null,
        nickname: null,
        account: false,
        features: [],
        motd: null,
        error: null,
      });
      expect(app.state.online.botTakeoverPending).toBe(false);
      expect(app.state.online.room.localMapPath).toBeNull();

      // Re-sign in as Session B and start a fresh takeover before Session A settles
      app.applyLobbyStatus({
        connected: true,
        streamMode: 'ws',
        lobbyUrl: 'https://lobby.vera20k.org',
        playerId: 'p-beta',
        nickname: 'Beta',
        account: false,
        features: [],
        motd: null,
        error: null,
      });
      let resolveSessionB!: (val: any) => void;
      mocks.createLobbyRoom.mockImplementationOnce(
        () =>
          new Promise((resolve) => {
            resolveSessionB = resolve;
          })
      );
      document.getElementById('cta-primary-lobby')!.click();
      expect(app.state.online.botTakeoverPending).toBe(true);

      // Late resolution from Session A must NOT enter Alpha's room or clear Session B's pending flag
      resolveStaleCreate({
        cursor: 20,
        events: [
          {
            sequence: 20,
            kind: 'created',
            payload: {
              channel: { id: 'room-stale-alpha', name: "Alpha's_game", kind: 41, max_users: 30 },
              members: [{ player_id: 'p-alpha', name: 'Alpha', flags: 1 }],
            },
          },
        ],
      });
      await flushAsync();
      expect(app.state.online.botTakeoverPending).toBe(true);
      expect(app.state.online.room.inRoom).toBe(false);

      // Cancel Session B cleanly via empty response before main happy-path check
      resolveSessionB({ cursor: 21, events: [] });
      await flushAsync();
      expect(app.state.online.botTakeoverPending).toBe(false);
      expect(app.state.online.room.inRoom).toBe(false);

      // 4. Stale prior-room RA2 ruleset/edition/hostOptions/roomProbe are cleared on takeover before publishHostOptions
      const prevBin = app.state.engine.veraBin;
      const prevRa2 = app.state.engine.ra2Dir;
      app.state.engine.veraBin = '/bin/vera20k';
      app.state.engine.ra2Dir = '/Games/RA2';
      app.state.online.playerId = 'p-cmd';
      app.state.online.nickname = 'Commander';
      app.state.online.room.roomEdition = 'ra2';
      app.state.online.room.officialRuleset = { version: 'ra2-1.006-v1', files: [{ name: 'rules.ini' }] };
      app.state.online.room.hostOptions = {
        launch: { mode: { id: 1, class: 'Battle', override_file: 'MPBattle.ini' }, selected_map_file: 'BayOPigs.mmx' },
      };
      app.state.online.room.roomProbe = { key: 'stale', result: null, error: 'stale' };
      mocks.probeRoomMap.mockClear();
      mocks.probeRoomMap.mockResolvedValueOnce({
        version: '0.4.8:abc',
        rulesDigest: 'a'.repeat(64),
        sourceSha256: 'b'.repeat(64),
        effectiveDigest: 'c'.repeat(64),
        mapDigest: 'd'.repeat(64),
        byteLength: 1000,
        maxStartWaypoints: 8,
        displayName: 'Heck Freeze Over',
        mapFileName: 'heck.map',
      });

      // Clicking Join & Take Over creates a real live room as Host (and ignores duplicate clicks while pending)
      let resolveCreate!: (val: any) => void;
      mocks.createLobbyRoom.mockImplementationOnce(
        () =>
          new Promise((resolve) => {
            resolveCreate = resolve;
          })
      );
      mocks.createLobbyRoom.mockClear();
      mocks.joinLobbyRoom.mockClear();

      const cta = document.getElementById('cta-primary-lobby') as HTMLButtonElement;
      cta.click();
      expect(app.state.online.botTakeoverPending).toBe(true);
      expect((document.getElementById('cta-primary-lobby') as HTMLButtonElement).disabled).toBe(true);
      expect((document.getElementById('cta-create-lobby') as HTMLButtonElement).disabled).toBe(true);
      // Duplicate trigger while pending must be ignored
      document.querySelector<HTMLElement>('[data-lobby-row="__verabot-open-lobby__"]')!.dispatchEvent(
        new MouseEvent('dblclick', { bubbles: true })
      );
      expect(mocks.createLobbyRoom).toHaveBeenCalledTimes(1);
      expect(mocks.createLobbyRoom).toHaveBeenCalledWith("Commander's_game", 30, '', true, 0);
      expect(mocks.joinLobbyRoom).not.toHaveBeenCalled();

      resolveCreate({
        cursor: 10,
        events: [
          {
            sequence: 10,
            kind: 'created',
            payload: {
              channel: { id: 'room-takeover-1', name: "Commander's_game", kind: 41, max_users: 30 },
              members: [{ player_id: 'p-cmd', name: 'Commander', flags: 1 }],
            },
          },
        ],
      });
      await flushAsync();

      expect(app.state.online.botTakeoverPending).toBe(false);
      expect(app.state.online.room.inRoom).toBe(true);
      expect(app.state.online.room.isHost).toBe(true);
      expect(app.state.online.room.channelName).toBe("Commander's_game");
      expect(app.state.online.room.localMapPath).toBe('/Games/RA2/heck.map');
      expect(app.state.online.room.roomEdition).toBe('yr');
      expect(app.state.online.room.officialRuleset).toBeNull();
      expect(app.state.online.room.roomProbe).toBeNull();
      expect(mocks.probeRoomMap).toHaveBeenCalledWith(
        '/bin/vera20k',
        '/Games/RA2',
        app.state.user.activeMod,
        '/Games/RA2/heck.map',
        1
      );
      expect(app.state.subTab).toBe('room');
      expect(
        app.state.online.room.roomChatLines.some((l) => l.text.includes("You took over VeraBOT's lobby"))
      ).toBe(true);

      // Once in-room, switching back to Open Lobbies does not show the standing bot lobby
      app.setTopSection('multiplayer', 'lobbies');
      expect(document.querySelector('[data-lobby-row="__verabot-open-lobby__"]')).toBeNull();

      // 5. Leaving the room restores the standing bot lobby; empty localMaps falls back cleanly
      mocks.leaveLobbyRoom.mockResolvedValueOnce({ cursor: 30, events: [] } as any);
      app.leaveActiveRoom();
      await flushAsync();
      expect(app.state.online.room.inRoom).toBe(false);
      expect(document.querySelector('[data-lobby-row="__verabot-open-lobby__"]')).not.toBeNull();

      app.state.localMaps = [];
      app.renderAll();
      const fallbackRow = document.querySelector<HTMLElement>('[data-lobby-row="__verabot-open-lobby__"]');
      expect(fallbackRow).not.toBeNull();
      expect(fallbackRow?.textContent).toContain('4v4');
      mocks.createLobbyRoom.mockResolvedValueOnce({
        cursor: 31,
        events: [
          {
            sequence: 31,
            kind: 'created',
            payload: {
              channel: { id: 'room-takeover-2', name: "Commander's_game", kind: 41, max_users: 30 },
              members: [{ player_id: 'p-cmd', name: 'Commander', flags: 1 }],
            },
          },
        ],
      } as any);
      document.getElementById('cta-primary-lobby')!.click();
      await flushAsync();
      expect(app.state.online.room.inRoom).toBe(true);
      expect(app.state.online.room.localMapPath).toBeNull();
      expect(app.state.activeRoom.mapId).toBe('heck');
      app.state.engine.veraBin = prevBin;
      app.state.engine.ra2Dir = prevRa2;

      // 6. Sign-in suppresses the standing bot lobby while initial snapshot is pending, then shows real games or bot lobby
      mocks.signOutLobby.mockResolvedValueOnce(undefined);
      await app.performSignOut();
      let resolveSnap!: (val: any) => void;
      mocks.signInLobby.mockResolvedValueOnce({
        connected: true,
        streamMode: 'ws',
        lobbyUrl: 'https://lobby.vera20k.org',
        playerId: 'p-snap',
        nickname: 'SnapCmd',
        account: false,
        features: [],
        motd: null,
        error: null,
      });
      mocks.refreshLobbySnapshot.mockImplementationOnce(
        () =>
          new Promise((resolve) => {
            resolveSnap = resolve;
          })
      );
      app.setTopSection('multiplayer', 'lobbies');
      await app.performSignIn({ mode: 'guest', nickname: 'SnapCmd' });
      expect(app.state.online.initialSnapshotPending).toBe(true);
      expect(document.querySelector('[data-lobby-row="__verabot-open-lobby__"]')).toBeNull();
      expect(document.getElementById('main-stage')?.textContent).toContain('Loading open lobbies…');
      resolveSnap({ channels: [], matches: [], running: [] });
      await flushAsync();
      expect(app.state.online.initialSnapshotPending).toBe(false);
      expect(document.querySelector('[data-lobby-row="__verabot-open-lobby__"]')).not.toBeNull();
    } finally {
      mocks.probeRoomMap.mockReset();
      app.state.online.connected = false;
      app.state.online.playerId = null;
      app.state.online.nickname = null;
      app.state.online.initialSnapshotPending = false;
      app.state.online.botTakeoverPending = false;
      app.state.online.qm.inQueue = false;
      app.state.online.liveChannels = [];
      app.state.online.liveMatches = [];
      app.state.online.liveRunning = [];
      app.state.online.room.inRoom = false;
      app.state.online.room.isHost = false;
      app.state.online.room.channelId = '';
      app.state.online.room.channelName = '';
      app.state.online.room.localMapPath = null;
      app.state.online.room.officialRuleset = null;
      app.state.online.room.hostOptions = null;
      app.state.online.room.roomProbe = null;
      app.state.online.room.roomEdition = 'yr';
      app.state.activeRoom.joined = false;
      app.state.localMaps = prevLocalMaps;
      app.setUiLang('en');
      mocks.isTauriRuntime.mockReturnValue(prevTauri);
    }
  });

  it('excludes multi-player, single-player, generated, and mislabeled maps from Quick Match pairing and showcase, and clears stale localMapPath', async () => {
    const prevMaps = app.state.localMaps;
    const prevHd = app.state.hdPreviews;
    const prevRoomMap = app.state.online.room.localMapPath;
    const prevProbe = app.state.online.room.localMapProbe;
    const prevProbeMode = app.state.online.room.localMapProbeModeId;
    const prevInRoom = app.state.online.room.inRoom;
    const prevIsHost = app.state.online.room.isHost;
    const prevIsQm = app.state.online.room.isQuickMatch;
    const prevPaired = app.state.online.qm.paired;
    const prevConnected = app.state.online.connected;
    const prevBin = app.state.engine.veraBin;
    const prevRa2 = app.state.engine.ra2Dir;
    const prevSkirmishMap = app.state.skirmish.mapPath;
    const prevCardPreviews = app.state.mapCardPreviews;
    const prevTauri = mocks.isTauriRuntime.getMockImplementation();
    try {
      mocks.isTauriRuntime.mockReturnValue(true);
      app.state.online.connected = true;
      app.state.engine.veraBin = '/usr/local/bin/vera20k';
      app.state.engine.ra2Dir = '/Games/RA2';
      app.state.online.room.inRoom = true;
      app.state.online.room.isHost = true;
      app.state.online.room.isQuickMatch = true;
      app.state.online.room.localMapPath = '/maps/stale-custom.map';
      app.state.skirmish.mapPath = '/maps/shitpostXL.map';
      app.state.online.qm.paired = {
        seed: 0,
        host: { name: 'Halvor', country: 0, color: 2 },
        guest: { name: 'Kironix', country: 1, color: 3 },
      };
      app.state.localMaps = [
        {
          name: '(Kecodon)(Evilneon)(rm0)(MCP) shitpostXL',
          filename: '(Kecodon)(Evilneon)(rm0)(MCP)_shitpostXL.map',
          path: '/maps/shitpostXL.map',
          theater: 'Temperate',
          maxPlayers: 5,
          sizeBytes: 615_000,
          modifiedEpochMs: 1,
          source: 'vera-maps',
          quickMatchEligible: false,
        },
        {
          name: 'ZDepth Occlusion Fixture',
          filename: 'zdepth.map',
          path: '/ra2/zdepth.map',
          theater: 'Temperate',
          maxPlayers: 2,
          sizeBytes: 12_000,
          modifiedEpochMs: 1,
          source: 'retail-loose',
          quickMatchEligible: false,
        },
        {
          name: 'Random 2P',
          filename: 'gen2p.yrm',
          path: '/gen/gen2p.yrm',
          theater: 'Snow',
          maxPlayers: 2,
          sizeBytes: 50_000,
          modifiedEpochMs: 1,
          source: 'generated',
          quickMatchEligible: false,
        },
        {
          name: '[2] Ancient Dune',
          filename: '2_Ancient_Dune.map',
          path: '/maps/2_Ancient_Dune.map',
          theater: 'Desert',
          maxPlayers: 2,
          sizeBytes: 98_000,
          modifiedEpochMs: 1,
          source: 'vera-maps',
          quickMatchEligible: true,
        },
      ];

      app.applyResolvedQuickMatchSetup();
      expect(app.state.online.room.localMapPath).toBe('/maps/2_Ancient_Dune.map');

      // When zero eligible local 2P maps exist, stale rm.localMapPath is cleared cleanly AND
      // publishHostOptions(true) must NOT fall back to skirmish.mapPath, localMaps[0], or non-QM matches.
      app.state.localMaps = [
        ...app.state.localMaps.slice(0, 3),
        {
          name: '[4] Official Tournament Map B',
          filename: '4_Official_Tournament_Map_B.map',
          path: '/maps/4_tournament.map',
          theater: 'Temperate',
          maxPlayers: 4,
          sizeBytes: 120_000,
          modifiedEpochMs: 1,
          source: 'vera-maps',
          quickMatchEligible: false,
        },
      ];
      mocks.probeRoomMap.mockClear();
      app.applyResolvedQuickMatchSetup();
      expect(app.state.online.room.localMapPath).toBeNull();
      await app.publishHostOptions(true);
      expect(app.state.online.room.localMapPath).toBeNull();
      expect(mocks.probeRoomMap).not.toHaveBeenCalled();

      // Showcase live-eviction: when a mislabeled 2P candidate finishes async HD rendering with 5 spawn pins,
      // qmShowcaseHdUnsub refreshes the showcase DOM and drops it from the rendered pool.
      app.state.online.room.inRoom = false;
      app.state.online.room.isQuickMatch = false;
      app.state.hdPreviews = {};
      app.state.mapCardPreviews = {};
      app.state.hdPreviewFailed.clear();
      app.state.qm.poolIndex = 0;
      const mislabeledPath = '/maps/mislabeled_5p_as_2p.map';
      app.state.localMaps = [
        {
          name: '(AAA) Mislabeled 5P',
          filename: 'mislabeled_5p_as_2p.map',
          path: mislabeledPath,
          theater: 'Temperate',
          maxPlayers: 2,
          sizeBytes: 600_000,
          modifiedEpochMs: 1,
          source: 'vera-maps',
          quickMatchEligible: true,
        },
        {
          name: '[2] Ancient Dune',
          filename: '2_Ancient_Dune.map',
          path: '/maps/2_Ancient_Dune.map',
          theater: 'Desert',
          maxPlayers: 2,
          sizeBytes: 98_000,
          modifiedEpochMs: 1,
          source: 'vera-maps',
          quickMatchEligible: true,
        },
      ];
      let resolveMislabeled!: (v: {
        sha256: string;
        dataUrl: string;
        markers: { n: number; x: number; y: number }[];
        cached: boolean;
      }) => void;
      mocks.renderMapPreview.mockImplementation(
        (_bin?: string, _ra2?: string, mapPath?: string) => {
          if (mapPath === mislabeledPath) {
            return new Promise((resolve) => {
              resolveMislabeled = resolve;
            });
          }
          return Promise.resolve({
            sha256: '2'.repeat(64),
            dataUrl: 'data:image/png;base64,DUNE2P',
            markers: [
              { n: 1, x: 20, y: 30 },
              { n: 2, x: 80, y: 70 },
            ],
            cached: true,
          });
        }
      );

      app.setTopSection('multiplayer', 'quickmatch');
      expect(document.getElementById('qm-pool-showcase')?.textContent).toContain('(AAA) Mislabeled 5P');

      resolveMislabeled({
        sha256: '5'.repeat(64),
        dataUrl: 'data:image/png;base64,FIVEP',
        markers: [
          { n: 1, x: 10, y: 30 },
          { n: 2, x: 90, y: 60 },
          { n: 3, x: 12, y: 45 },
          { n: 4, x: 10, y: 70 },
          { n: 5, x: 12, y: 60 },
        ],
        cached: false,
      });
      await flushAsync();

      const updatedShowcaseText = document.getElementById('qm-pool-showcase')?.textContent ?? '';
      expect(updatedShowcaseText).not.toContain('(AAA) Mislabeled 5P');
      expect(updatedShowcaseText).toContain('[2] Ancient Dune');

      // Evicting the last remaining local 2P candidate falls back cleanly to the featured 1v1 pool.
      app.state.localMaps = [
        {
          name: '(BBB) Only Mislabeled',
          filename: 'only_mislabeled.map',
          path: '/maps/only_mislabeled.map',
          theater: 'Temperate',
          maxPlayers: 2,
          sizeBytes: 300_000,
          modifiedEpochMs: 1,
          source: 'vera-maps',
          quickMatchEligible: true,
        },
      ];
      app.state.hdPreviews = {};
      app.state.hdPreviewFailed.clear();
      app.state.qm.poolIndex = 0;
      let resolveOnly!: (v: {
        sha256: string;
        dataUrl: string;
        markers: { n: number; x: number; y: number }[];
        cached: boolean;
      }) => void;
      mocks.renderMapPreview.mockImplementationOnce(
        () => new Promise((resolve) => {
          resolveOnly = resolve;
        })
      );
      app.setTopSection('multiplayer', 'quickmatch');
      expect(document.getElementById('qm-pool-showcase')?.textContent).toContain('(BBB) Only Mislabeled');
      resolveOnly({
        sha256: '6'.repeat(64),
        dataUrl: 'data:image/png;base64,SIXP',
        markers: [
          { n: 1, x: 10, y: 10 },
          { n: 2, x: 20, y: 20 },
          { n: 3, x: 30, y: 30 },
          { n: 4, x: 40, y: 40 },
        ],
        cached: false,
      });
      await flushAsync();
      const fallbackText = document.getElementById('qm-pool-showcase')?.textContent ?? '';
      expect(fallbackText).not.toContain('(BBB) Only Mislabeled');
      expect(fallbackText.length).toBeGreaterThan(0);
    } finally {
      mocks.renderMapPreview.mockReset();
      if (prevTauri) mocks.isTauriRuntime.mockImplementation(prevTauri);
      else mocks.isTauriRuntime.mockReturnValue(false);
      app.state.online.connected = prevConnected;
      app.state.engine.veraBin = prevBin;
      app.state.engine.ra2Dir = prevRa2;
      app.state.skirmish.mapPath = prevSkirmishMap;
      app.state.localMaps = prevMaps;
      app.state.hdPreviews = prevHd;
      app.state.mapCardPreviews = prevCardPreviews;
      app.state.online.room.inRoom = prevInRoom;
      app.state.online.room.localMapPath = prevRoomMap;
      app.state.online.room.localMapProbe = prevProbe;
      app.state.online.room.localMapProbeModeId = prevProbeMode;
      app.state.online.room.isHost = prevIsHost;
      app.state.online.room.isQuickMatch = prevIsQm;
      app.state.online.qm.paired = prevPaired;
    }
  });

  it('picks from engine-probed official retail 2P Quick Match maps and publishes probe.mapDigest for in-game WOL parity', async () => {
    const prevTauri = mocks.isTauriRuntime();
    const prevBin = app.state.engine.veraBin;
    const prevRa2 = app.state.engine.ra2Dir;
    const prevProbe = app.state.engine.liveProbeJson;
    const prevLocalMaps = [...app.state.localMaps];
    const prevConn = app.state.online.connected;
    const prevRoom = { ...app.state.online.room };
    const prevPaired = app.state.online.qm.paired;
    const prevSeats = [...app.state.activeRoom.seats];
    try {
      mocks.isTauriRuntime.mockReturnValue(true);
      app.state.engine.veraBin = '/bin/vera20k';
      app.state.engine.ra2Dir = '/game/ra2';
      app.state.online.connected = true;
      app.state.engine.liveProbeJson = {
        version: '0.4.8:abc',
        rules_digest: 'r'.repeat(64),
        quick_match_maps: [
          { file: 'XMP29U2.MAP', name: 'Urban Rush (2)' },
          { file: 'XMP02T2.MAP', name: 'Dustbowl (2)' },
        ],
      };
      // Even with a loose custom 2P map on disk, Quick Match prefers the official retail pool.
      app.state.localMaps = [
        {
          name: 'Custom Loose 2P',
          filename: 'custom2p.map',
          path: '/maps/custom2p.map',
          theater: 'Temperate',
          maxPlayers: 2,
          sizeBytes: 90_000,
          modifiedEpochMs: 1,
          source: 'custom',
          quickMatchEligible: true,
        },
      ];
      app.state.online.room.inRoom = true;
      app.state.online.room.isHost = true;
      app.state.online.room.isQuickMatch = true;
      // Stale previous-room metadata for a different official map must NOT leak onto the picked QM map.
      app.state.online.room.hostOptions = {
        launch: { selected_map_file: 'XMP03T4.MAP' },
        map_metadata: { official: true, display_name: 'Anytown, Amerika (2-4)', digest: 'stale-digest' },
      };
      app.state.online.qm.paired = {
        seed: 42, // 42 % 2 === 0 -> XMP29U2.MAP
        host: { name: 'LauncherHost', country: 0, color: 0 },
        guest: { name: 'WolGuest', country: 8, color: 1 },
      };

      app.applyResolvedQuickMatchSetup();
      expect(app.state.online.room.localMapPath).toBeNull();
      expect(app.state.online.room.officialMapFileName).toBe('XMP29U2.MAP');

      const sha = 'a'.repeat(64);
      const eff = 'b'.repeat(64);
      mocks.probeRoomMap.mockResolvedValueOnce({
        version: '0.4.8:abc',
        rulesDigest: 'r'.repeat(64),
        sourceSha256: sha,
        effectiveDigest: eff,
        mapDigest: 'oq62Q/p53TRlELkqP5Vwc/W87kk=',
        byteLength: 83573,
        maxStartWaypoints: 2,
        displayName: 'XMP29U2.MAP',
        mapFileName: 'XMP29U2.MAP',
        officialRulesVersion: '',
        officialRulesDigest: '',
      });
      mocks.sendLobbyCommand.mockResolvedValueOnce({ events: [] });
      mocks.uploadRoomMap.mockClear();

      await app.publishHostOptions(true);

      expect(mocks.probeRoomMap).toHaveBeenCalledWith(
        '/bin/vera20k',
        '/game/ra2',
        app.state.user.activeMod,
        'XMP29U2.MAP',
        1
      );
      expect(mocks.uploadRoomMap).not.toHaveBeenCalled();
      const sent = (mocks.sendLobbyCommand.mock.calls as unknown as [string, unknown][]).find(
        ([op]) => op === 'options'
      )?.[1] as {
        options: {
          launch: { selected_map_file: string };
          map_metadata: { official: boolean; digest: string; display_name: string; source_sha256: string };
        };
      };
      expect(sent.options.launch.selected_map_file).toBe('XMP29U2.MAP');
      expect(sent.options.map_metadata.official).toBe(true);
      expect(sent.options.map_metadata.digest).toBe('oq62Q/p53TRlELkqP5Vwc/W87kk=');
      expect(sent.options.map_metadata.display_name).toBe('Urban Rush (2)');
      expect(sent.options.map_metadata.source_sha256).toBe(sha);

      // Stale previous-room metadata WITHOUT launch.selected_map_file must also NOT leak onto the new map.
      app.state.online.room.hostOptions = {
        map_metadata: { official: true, display_name: 'Stale Missing Launch', digest: 'stale-no-launch' },
      };
      const built = app.buildHostOptionsPayload() as {
        map_metadata: { display_name: string; digest: string };
      };
      expect(built.map_metadata.display_name).toBe('Urban Rush (2)');
      expect(built.map_metadata.digest).toBe('oq62Q/p53TRlELkqP5Vwc/W87kk=');

      // Entering a custom room (game_flags: 0) must clear any stale isQuickMatch flag.
      app.state.online.room.isQuickMatch = true;
      app.applyLobbyEvents({
        cursor: 9999,
        events: [
          {
            sequence: 9999,
            kind: 'joined',
            payload: {
              channel: { id: 'c-custom', name: 'Custom Room', kind: 41, max_users: 4, tournament: 0, game_flags: 0 },
              members: [{ player_id: 'p1', name: 'LauncherHost', flags: 1 }],
            },
          },
        ],
      });
      expect(app.state.online.room.isQuickMatch).toBe(false);
      expect(app.state.online.room.tournament).toBe(0);

      // Quick Match refuses queueing when a mod is active (matching Native WOL VERA:QuickMatchNoMod),
      // and awaits an initial --probe when liveProbeJson is null before calling startQuickMatchQueue.
      const prevMod = app.state.user.activeMod;
      const prevSearching = app.state.qm.searching;
      const prevInQueue = app.state.online.qm.inQueue;
      try {
        app.state.online.room.inRoom = false;
        app.state.qm.searching = false;
        app.state.online.qm.inQueue = false;
        app.state.user.activeMod = 'mo336';
        mocks.startQuickMatchQueue.mockClear();
        app.setTopSection('multiplayer', 'quickmatch');
        document.getElementById('qm-start-btn')!.click();
        expect(mocks.startQuickMatchQueue).not.toHaveBeenCalled();
        expect(app.state.qm.searching).toBe(false);

        // Even if a mod is toggled after pairing, Quick Match launches with modFolder=null (--no-mod).
        mocks.launchOnlineMatch.mockClear();
        app.state.online.room.inRoom = true;
        app.state.online.room.isQuickMatch = true;
        app.state.online.room.tournament = 1;
        app.applyLobbyEvents({
          cursor: 10001,
          events: [
            {
              sequence: 10001,
              kind: 'game_started',
              payload: {
                match_id: '44444444-2222-3333-4444-555555555555',
                users: [{ name: 'LauncherHost' }, { name: 'WolGuest' }],
              },
            },
          ],
        });
        await flushAsync();
        expect(mocks.launchOnlineMatch).toHaveBeenLastCalledWith(
          '/bin/vera20k',
          '/game/ra2',
          null,
          expect.objectContaining({ match_id: '44444444-2222-3333-4444-555555555555' }),
          expect.any(Object),
          null,
          false,
          1
        );

        // When liveProbeJson is null, Start Quick Match runs --probe first and only then queues.
        app.state.user.activeMod = null;
        app.state.online.room.inRoom = false;
        app.state.online.room.isQuickMatch = false;
        app.state.engine.liveProbeJson = null;
        let resolveProbe!: (v: Record<string, unknown>) => void;
        mocks.runVeraProbe.mockImplementationOnce(
          () =>
            new Promise((resolve) => {
              resolveProbe = resolve as (v: Record<string, unknown>) => void;
            })
        );
        mocks.startQuickMatchQueue.mockResolvedValueOnce({ events: [] });
        app.setTopSection('multiplayer', 'quickmatch');
        document.getElementById('qm-start-btn')!.click();
        expect(mocks.startQuickMatchQueue).not.toHaveBeenCalled();
        resolveProbe({
          version: '0.4.8:abc',
          rules_digest: 'r'.repeat(64),
          quick_match_maps: [{ file: 'XMP29U2.MAP', name: 'The Alamo (2)' }],
        });
        await flushAsync();
        await flushAsync();
        expect(mocks.startQuickMatchQueue).toHaveBeenCalledTimes(1);
        expect(
          (app.state.engine.liveProbeJson as { quick_match_maps?: unknown[] } | null)?.quick_match_maps?.length
        ).toBe(1);

        // Cancelling while --probe is still in flight aborts before startQuickMatchQueue is called.
        app.state.qm.searching = false;
        app.state.online.qm.inQueue = false;
        app.state.engine.liveProbeJson = null;
        mocks.startQuickMatchQueue.mockClear();
        mocks.cancelQuickMatchQueue.mockResolvedValueOnce({ events: [] });
        let resolveCanceledProbe!: (v: Record<string, unknown>) => void;
        mocks.runVeraProbe.mockImplementationOnce(
          () =>
            new Promise((resolve) => {
              resolveCanceledProbe = resolve as (v: Record<string, unknown>) => void;
            })
        );
        app.setTopSection('multiplayer', 'quickmatch');
        document.getElementById('qm-start-btn')!.click();
        // Click Cancel while probe is still pending
        document.getElementById('qm-cancel-btn')!.click();
        resolveCanceledProbe({
          version: '0.4.8:abc',
          rules_digest: 'r'.repeat(64),
          quick_match_maps: [{ file: 'XMP29U2.MAP', name: 'The Alamo (2)' }],
        });
        await flushAsync();
        await flushAsync();
        expect(mocks.startQuickMatchQueue).not.toHaveBeenCalled();
        // Quick Co-op rooms (game_flags: 0x800, tournament: 0) preserve tournament=0 (never clobbered to 1).
        mocks.launchOnlineMatch.mockClear();
        app.applyLobbyEvents({
          cursor: 10002,
          events: [
            {
              sequence: 10002,
              kind: 'joined',
              payload: {
                channel: { id: 'c-coop', name: "CoopHost's_game", kind: 41, max_users: 2, tournament: 0, game_flags: 0x800 },
                members: [{ player_id: 'p1', name: 'CoopHost', flags: 1 }],
              },
            },
          ],
        });
        expect(app.state.online.room.isQuickMatch).toBe(true);
        expect(app.state.online.room.tournament).toBe(0);
        app.applyLobbyEvents({
          cursor: 10003,
          events: [
            {
              sequence: 10003,
              kind: 'game_started',
              payload: {
                match_id: '55555555-2222-3333-4444-555555555555',
                users: [{ name: 'CoopHost' }, { name: 'LauncherHost' }],
              },
            },
          ],
        });
        await flushAsync();
        expect(mocks.launchOnlineMatch).toHaveBeenLastCalledWith(
          '/bin/vera20k',
          '/game/ra2',
          null,
          expect.objectContaining({ match_id: '55555555-2222-3333-4444-555555555555' }),
          expect.any(Object),
          null,
          false,
          undefined
        );
        expect(app.state.online.resumableMatch?.tournament).toBe(0);

        // Activating a mod while queued in Quick Match cancels the queue cleanly (no stranded searching state).
        app.state.user.activeMod = null;
        app.state.online.room.inRoom = false;
        app.state.online.room.isQuickMatch = false;
        app.state.online.room.tournament = null;
        app.state.qm.searching = true;
        app.state.online.qm.inQueue = true;
        app.state.localMods = {
          mods: [{ folder: 'mo336', title: 'Mental Omega', path: '/mods/mo336' }],
        } as unknown as typeof app.state.localMods;
        mocks.cancelQuickMatchQueue.mockClear();
        mocks.cancelQuickMatchQueue.mockResolvedValueOnce({ events: [] });
        mocks.runVeraProbe.mockResolvedValueOnce({ version: '0.4.8:abc', rules_digest: 'r'.repeat(64) });
        app.setTopSection('library', 'mods');
        const modBtn = document.querySelector<HTMLButtonElement>('[data-select-mod="mo336"]');
        expect(modBtn).not.toBeNull();
        modBtn!.click();
        await flushAsync();
        expect(app.state.user.activeMod).toBe('mo336');
        expect(app.state.qm.searching).toBe(false);
        expect(app.state.online.qm.inQueue).toBe(false);
        expect(mocks.cancelQuickMatchQueue).toHaveBeenCalledTimes(1);
        await flushAsync();
        await flushAsync();

        // Selecting a mod while QM --probe is still in flight stops searching instead of stranding timer.
        app.state.user.activeMod = null;
        app.state.qm.searching = false;
        app.state.online.qm.inQueue = false;
        app.state.engine.liveProbeJson = null;
        mocks.startQuickMatchQueue.mockClear();
        let resolveModRaceProbe!: (v: Record<string, unknown>) => void;
        mocks.runVeraProbe.mockImplementationOnce(
          () =>
            new Promise((resolve) => {
              resolveModRaceProbe = resolve as (v: Record<string, unknown>) => void;
            })
        );
        app.setTopSection('multiplayer', 'quickmatch');
        document.getElementById('qm-start-btn')!.click();
        expect(app.state.qm.searching).toBe(true);
        app.state.user.activeMod = 'mo336';
        resolveModRaceProbe({ version: '0.4.8:abc', rules_digest: 'r'.repeat(64) });
        await flushAsync();
        await flushAsync();
        expect(app.state.qm.searching).toBe(false);
        expect(mocks.startQuickMatchQueue).not.toHaveBeenCalled();

        // Awaiting an already-running refreshEngineProbe() reuses it instead of launching a second probe.
        app.state.user.activeMod = null;
        app.state.qm.searching = false;
        app.state.online.qm.inQueue = false;
        app.state.engine.liveProbeJson = null;
        mocks.startQuickMatchQueue.mockClear();
        mocks.runVeraProbe.mockClear();
        let resolveExistingProbe!: (v: Record<string, unknown>) => void;
        mocks.runVeraProbe.mockImplementationOnce(
          () =>
            new Promise((resolve) => {
              resolveExistingProbe = resolve as (v: Record<string, unknown>) => void;
            })
        );
        app.setTopSection('library', 'mods');
        document.getElementById('rerun-probe-btn')!.click();
        await flushAsync();
        mocks.startQuickMatchQueue.mockResolvedValueOnce({ events: [] });
        app.setTopSection('multiplayer', 'quickmatch');
        document.getElementById('qm-start-btn')!.click();
        expect(mocks.runVeraProbe).toHaveBeenCalledTimes(1);
        expect(mocks.startQuickMatchQueue).not.toHaveBeenCalled();
        resolveExistingProbe({
          version: '0.4.8:abc',
          rules_digest: 'r'.repeat(64),
          quick_match_maps: [{ file: 'XMP29U2.MAP', name: 'The Alamo (2)' }],
        });
        await flushAsync();
        await flushAsync();
        expect(mocks.runVeraProbe).toHaveBeenCalledTimes(1);
        expect(mocks.startQuickMatchQueue).toHaveBeenCalledTimes(1);
      } finally {
        app.state.user.activeMod = prevMod;
        app.state.qm.searching = prevSearching;
        app.state.online.qm.inQueue = prevInQueue;
      }
    } finally {
      mocks.probeRoomMap.mockReset();
      mocks.sendLobbyCommand.mockReset();
      app.state.engine.veraBin = prevBin;
      app.state.engine.ra2Dir = prevRa2;
      app.state.engine.liveProbeJson = prevProbe;
      app.state.localMaps = prevLocalMaps;
      app.state.online.connected = prevConn;
      Object.assign(app.state.online.room, prevRoom);
      app.state.online.qm.paired = prevPaired;
      app.state.activeRoom.seats = prevSeats;
      mocks.isTauriRuntime.mockReturnValue(prevTauri);
    }
  });
});

describe('From a Quick Match search to its room', () => {
  let sequence = 90_000;
  let failSearch: (reason: string) => void;
  const hear = (...events: [string, Record<string, unknown>][]) =>
    app.applyLobbyEvents({
      cursor: sequence + events.length,
      events: events.map(([kind, payload]) => ({ sequence: ++sequence, kind, payload })),
    });
  const pairs = (...names: [string, string]) => {
    const [host, guest] = names.map((name) => ({ name, country: 0, color: 0 }));
    hear(['chat', { from: { name: 'matchbot' }, private: true, text: 'Start', quick_match: { seed: 77, host, guest } }]);
  };
  // The lobby says only that a player has left, not what.
  const enters = (name: 'Lob_40_0' | 'Lob_41_2') =>
    hear(['channel_left', {}], ['joined', { channel: { name, kind: 0 }, members: [] }]);
  const room = (...names: string[]) => ({
    channel: { id: 'qm', name: `${names[0]}'s_game`, kind: 41, max_users: 2, tournament: 1, game_flags: 0x800 },
    members: names.map((name, i) => ({ player_id: name, name, flags: i === 0 ? 1 : 0 })),
  });
  const entersRoom = (kind: 'created' | 'joined', ...names: string[]) =>
    hear(['channel_left', {}], [kind, room(...names)]);
  // An ordinary one, which has the same name.
  const entersOwnRoom = (host: string) => {
    const channel = { id: 'own', name: `${host}'s_game`, kind: 41, max_users: 8, tournament: 0, game_flags: 0 };
    hear(['joined', { channel, members: [{ player_id: host, name: host, flags: 1 }] }]);
  };
  const press = (id: string) => document.getElementById(id)!.click();
  const publicChat = ['join', { channel: 'Lob_41_2', key: '' }];
  const returns = () => mocks.sendLobbyCommand.mock.calls.filter(([command]) => command === 'join');
  const heading = () => document.getElementById('qm-searching-heading')?.textContent ?? '';
  const toasts = () => document.getElementById('toast-root')?.textContent ?? '';

  beforeEach(() => {
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.online.connected = true;
    app.state.online.nickname = 'Halvor';
    document.getElementById('toast-root')?.replaceChildren();
    app.setTopSection('multiplayer', 'quickmatch');
    mocks.startQuickMatchQueue.mockReturnValueOnce(new Promise((_, reject) => { failSearch = reject; }));
    press('qm-start-btn');
    enters('Lob_40_0');
    mocks.cancelQuickMatchQueue.mockClear();
  });

  afterEach(async () => {
    await app.performSignOut();
    mocks.isTauriRuntime.mockReturnValue(false);
  });

  it('stays a search until the room opens, which takes the seed of the pairing', () => {
    expect(heading()).toContain('Searching');
    mocks.createLobbyRoom.mockReturnValueOnce(new Promise(() => {}));
    pairs('Halvor', 'Tanya');
    expect(mocks.createLobbyRoom).toHaveBeenCalledTimes(1);
    expect(heading()).toContain('Match found');
    expect(document.getElementById('qm-window-phase')?.textContent).toBe('Halvor vs Tanya');
    expect(document.getElementById('qm-cancel-btn')).not.toBeNull();
    entersRoom('created', 'Halvor');
    expect(app.state.qm.searching).toBe(false);
    expect(app.state.online.room).toMatchObject({ inRoom: true, isQuickMatch: true, seed: 77 });
    hear(['channel_left', {}]);
    app.setTopSection('multiplayer', 'quickmatch');
    press('qm-start-btn');
    expect(heading()).toContain('Searching');
  });

  it.each([
    ['still waits', () => {}, true],
    ['has cancelled', () => press('qm-cancel-btn'), false],
    ['has asked for another room', () => {
      mocks.joinLobbyRoom.mockReturnValueOnce(new Promise(() => {}));
      void app.handleDeepLinkAction({ kind: 'join', roomName: 'Fun', password: null, raw: '' });
    }, false],
  ])('checks the game before opening the room, and opens it only if the host %s', async (_, meanwhile, opens) => {
    const { engine } = app.state;
    const kept = { veraBin: engine.veraBin, liveProbeJson: engine.liveProbeJson };
    Object.assign(engine, { veraBin: '/bin/vera20k', liveProbeJson: null });
    let checked!: () => void;
    mocks.runVeraProbe.mockReturnValueOnce(new Promise((done) => { checked = () => done(sampleProbe()); }));
    if (opens) mocks.createLobbyRoom.mockReturnValueOnce(new Promise(() => {}));
    pairs('Halvor', 'Tanya');
    meanwhile();
    await flushAsync();
    expect(mocks.createLobbyRoom).not.toHaveBeenCalled();
    checked();
    await flushAsync();
    expect(mocks.createLobbyRoom).toHaveBeenCalledTimes(opens ? 1 : 0);
    expect(app.state.qm.searching).toBe(opens);
    Object.assign(engine, kept);
  });

  it.each([
    ['ends, says why and leaves the queue', 'Lobby offline', false, true],
    ['goes on if it has found a match', 'Lobby offline', true, false],
    ['ends in silence where the player has gone', 'gave_way', false, false],
    ['ends without leaving the room that the player was in', 'Lobby offline', false, true, true],
  ])('a search that never reaches the matchbot %s', async (_, reason, found, told, inRoom = false) => {
    if (found) {
      mocks.createLobbyRoom.mockReturnValueOnce(new Promise(() => {}));
      pairs('Halvor', 'Tanya');
    }
    app.state.online.room.inRoom = inRoom;
    mocks.sendLobbyCommand.mockClear();
    failSearch(reason);
    await flushAsync();
    expect(app.state.qm.searching).toBe(found);
    expect(toasts().includes(reason)).toBe(told);
    expect(returns()).toEqual(told && !inRoom ? [publicChat] : []);
    // The lobby may put them in the queue only now.
    enters('Lob_40_0');
    expect(app.state.qm.searching).toBe(found);
  });

  it.each([
    ['had even joined the queue', true, true],
    ['had even joined the queue, and before the launcher heard of that', true, false],
    ['was answered', false, true],
    ['was heard of', false, false],
  ])('goes on with a search begun before the Cancel of the last one %s', async (_, late, heardFirst) => {
    press('qm-cancel-btn');
    press('qm-start-btn');
    if (late) enters('Lob_40_0');
    if (heardFirst) enters('Lob_41_2');
    await flushAsync();
    if (!heardFirst) enters('Lob_41_2');
    expect(app.state.qm.searching).toBe(true);
    enters('Lob_40_0');
    expect(app.state.qm.searching).toBe(true);
    hear(['channel_left', {}]);
    expect(app.state.qm.searching).toBe(false);
  });

  it('goes on with a search begun before the Cancel of the last one has failed', async () => {
    mocks.cancelQuickMatchQueue.mockRejectedValueOnce('Lobby offline');
    press('qm-cancel-btn');
    enters('Lob_40_0');
    press('qm-start-btn');
    await flushAsync();
    expect(mocks.cancelQuickMatchQueue).toHaveBeenCalledTimes(1);
    expect(app.state.qm.searching).toBe(true);
  });

  it.each([
    ['joins the queue again once the lobby has answered the last Cancel', true, false],
    ['joins the queue again once the last Cancel has had 5 seconds', false, false],
    ['takes a match found meanwhile, and does not join the queue again', true, true],
    ['does not join the queue again either if the room of that match does not open', true, true, true],
  ])('%s', async (_, answers, found, fails = false) => {
    vi.useFakeTimers();
    try {
      const answer: (() => void)[] = [];
      for (const i of [0, 1]) {
        mocks.cancelQuickMatchQueue.mockReturnValueOnce(new Promise((done, fail) => {
          answer[i] = () => (answers ? done({ events: [] }) : fail('Lobby offline'));
        }));
      }
      // The next search asks without an answer to the first Cancel, and is cancelled too.
      ['qm-cancel-btn', 'qm-start-btn'].forEach(press);
      await vi.advanceTimersByTimeAsync(5_000);
      press('qm-cancel-btn');
      expect(mocks.cancelQuickMatchQueue).toHaveBeenCalledTimes(2);
      mocks.startQuickMatchQueue.mockClear();
      answer[0]();
      await vi.advanceTimersByTimeAsync(0);
      press('qm-start-btn');
      await vi.advanceTimersByTimeAsync(4_900);
      expect(mocks.startQuickMatchQueue).not.toHaveBeenCalled();
      let fail!: (reason: string) => void;
      if (found) {
        mocks.joinPairedQuickMatch.mockReturnValueOnce(new Promise((_, reject) => { fail = reject; }));
        pairs('Tanya', 'Halvor');
      }
      if (answers) answer[1]();
      await vi.advanceTimersByTimeAsync(answers ? 0 : 100);
      if (fails) fail('Lobby offline');
      await vi.advanceTimersByTimeAsync(0);
      expect(mocks.startQuickMatchQueue).toHaveBeenCalledTimes(found ? 0 : 1);
      expect(app.state.qm.searching).toBe(!fails);
      // A Cancel as late as this takes the player out of the new search, which may not go on then.
      // It comes before the way to a match, though.
      enters('Lob_40_0');
      enters('Lob_41_2');
      expect(app.state.qm.searching).toBe(found && !fails);
    } finally {
      vi.useRealTimers();
    }
  });

  it.each([
    ['host', 'Halvor', 'Tanya'],
    ['guest', 'Tanya', 'Halvor'],
  ])('cancels a match at the lobby as its %s, even if the search has not asked for one yet', (role, host, guest) => {
    press('qm-cancel-btn');
    press('qm-start-btn');
    (role === 'host' ? mocks.createLobbyRoom : mocks.joinPairedQuickMatch).mockReturnValueOnce(new Promise(() => {}));
    pairs(host, guest);
    press('qm-cancel-btn');
    expect(mocks.cancelQuickMatchQueue).toHaveBeenCalledTimes(2);
  });

  it.each([
    ['before the cancel', ['Lob_40_0', 'Lob_41_2'], true, 1, 1],
    ['after it', ['Lob_41_2', 'Lob_40_0'], true, 2, 2],
    ['before a cancel that fails, and so does the next', ['Lob_40_0'], false, 1, 2],
    ['before a cancel that works, though its answer is lost', ['Lob_40_0', 'Lob_41_2'], false, 1, 1],
  ] as const)('does not search again for a place in the queue that comes %s', async (_, places, works, atOnce, cancels) => {
    let answer!: () => void;
    mocks.cancelQuickMatchQueue.mockReturnValueOnce(new Promise((done, fail) => {
      answer = () => (works ? done({ events: [] }) : fail('Lobby offline'));
    }));
    if (!works) mocks.cancelQuickMatchQueue.mockRejectedValueOnce('Lobby offline');
    press('qm-cancel-btn');
    places.forEach(enters);
    expect(mocks.cancelQuickMatchQueue).toHaveBeenCalledTimes(atOnce);
    answer();
    await flushAsync();
    expect(mocks.cancelQuickMatchQueue).toHaveBeenCalledTimes(cancels);
    enters('Lob_40_0');
    expect(mocks.cancelQuickMatchQueue).toHaveBeenCalledTimes(cancels + 1);
    expect(app.state.qm.searching).toBe(false);
  });

  it('searches again at once after a Cancel that the lobby has carried out, though its answer is lost', () => {
    mocks.cancelQuickMatchQueue.mockReturnValueOnce(new Promise(() => {}));
    press('qm-cancel-btn');
    enters('Lob_41_2');
    mocks.startQuickMatchQueue.mockClear();
    press('qm-start-btn');
    expect(mocks.startQuickMatchQueue).toHaveBeenCalledTimes(1);
  });

  it('leaves the queue again if a Cancel fails, though the next search has been cancelled before the lobby heard of it', async () => {
    let fail!: () => void;
    mocks.cancelQuickMatchQueue.mockReturnValueOnce(new Promise((_, reject) => { fail = () => reject('Lobby offline'); }));
    press('qm-cancel-btn');
    enters('Lob_40_0');
    ['qm-start-btn', 'qm-cancel-btn'].forEach(press);
    expect(mocks.cancelQuickMatchQueue).toHaveBeenCalledTimes(1);
    fail();
    await flushAsync();
    expect(mocks.cancelQuickMatchQueue).toHaveBeenCalledTimes(2);
  });

  it('brings a player back from a room that closes after two Cancels, of which only the last is answered', async () => {
    vi.useFakeTimers();
    try {
      mocks.cancelQuickMatchQueue.mockReturnValueOnce(new Promise(() => {}));
      ['qm-cancel-btn', 'qm-start-btn'].forEach(press);
      await vi.advanceTimersByTimeAsync(5_000);
      press('qm-cancel-btn');
      expect(mocks.cancelQuickMatchQueue).toHaveBeenCalledTimes(2);
      await vi.advanceTimersByTimeAsync(0);
      entersOwnRoom('Halvor');
      mocks.sendLobbyCommand.mockClear();
      hear(['channel_left', {}]);
      expect(returns()).toEqual([publicChat]);
    } finally {
      vi.useRealTimers();
    }
  });

  it.each([[false], [true]])('takes no match that is found after Cancel, but leaves the queue, unless in a room: %s', async (inRoom) => {
    press('qm-cancel-btn');
    await flushAsync();
    if (inRoom) entersOwnRoom('Halvor');
    pairs('Halvor', 'Tanya');
    await flushAsync();
    pairs('Tanya', 'Halvor');
    expect(mocks.createLobbyRoom).not.toHaveBeenCalled();
    expect(mocks.joinPairedQuickMatch).not.toHaveBeenCalled();
    expect(mocks.cancelQuickMatchQueue).toHaveBeenCalledTimes(inRoom ? 1 : 3);
  });

  it.each([
    ['takes that room from an invitation', () =>
      app.handleDeepLinkAction({ kind: 'join', roomName: "Tanya's_game", password: null, raw: '' }), true],
    ['takes another one', () =>
      app.handleDeepLinkAction({ kind: 'join', roomName: "Yuri's_game", password: null, raw: '' }), false],
  ])('enters the room of a match cancelled before only if the player %s', async (_, takes, enters) => {
    mocks.joinPairedQuickMatch.mockReturnValueOnce(new Promise(() => {}));
    pairs('Tanya', 'Halvor');
    press('qm-cancel-btn');
    await flushAsync();
    await takes();
    entersRoom('joined', 'Tanya', 'Halvor');
    expect(app.state.online.room.inRoom).toBe(enters);
  });

  it.each(['was answered', 'gave way'])('stays in the room of a cancelled match that the player has picked before the Cancel %s', async (how) => {
    let answer!: () => void;
    mocks.cancelQuickMatchQueue.mockReturnValueOnce(new Promise((done, fail) => {
      answer = () => (how === 'gave way' ? fail('gave_way') : done({ events: [] }));
    }));
    mocks.joinPairedQuickMatch.mockReturnValueOnce(new Promise(() => {}));
    pairs('Tanya', 'Halvor');
    press('qm-cancel-btn');
    entersRoom('joined', 'Tanya', 'Halvor');
    await app.handleDeepLinkAction({ kind: 'join', roomName: "Tanya's_game", password: null, raw: '' });
    // They are in there already, so the lobby takes them out of nowhere.
    hear(['joined', room('Tanya', 'Halvor')]);
    expect(app.state.online.room.inRoom).toBe(true);
    answer();
    await flushAsync();
    expect(mocks.cancelQuickMatchQueue).toHaveBeenCalledTimes(1);
  });

  it('brings a player back from the room of a cancelled match that they have picked after all, as soon as it closes', () => {
    for (const request of [mocks.joinPairedQuickMatch, mocks.cancelQuickMatchQueue, mocks.joinLobbyRoom]) {
      request.mockReturnValueOnce(new Promise(() => {}));
    }
    pairs('Tanya', 'Halvor');
    press('qm-cancel-btn');
    entersRoom('joined', 'Tanya', 'Halvor');
    void app.handleDeepLinkAction({ kind: 'join', roomName: "Tanya's_game", password: null, raw: '' });
    hear(['joined', room('Tanya', 'Halvor')]);
    expect(app.state.online.room.inRoom).toBe(true);
    mocks.sendLobbyCommand.mockClear();
    hear(['channel_left', {}]);
    expect(returns()).toEqual([publicChat]);
  });

  it('forgets the search, and what was cancelled, when the lobby signs the player out', () => {
    mocks.cancelQuickMatchQueue.mockReturnValueOnce(new Promise(() => {}));
    pairs('Tanya', 'Halvor');
    press('qm-cancel-btn');
    enters('Lob_40_0');
    const status = { lobbyUrl: '', streamMode: 'offline', playerId: null, nickname: null, account: false, features: [], motd: null };
    app.applyLobbyStatus({ ...status, connected: false, error: null } as any);
    const fresh = { inQueue: false, paired: null, cancelled: false, dropped: null, cancelling: null, stray: false };
    expect(app.state.online.qm).toMatchObject(fresh);
  });

  it.each([
    ['', 1, false],
    [', also in a new search', 1, true],
    [', also once a new search has been cancelled too', 2, false],
  ])('stays out of the room of a match cancelled before%s', async (_, cancels, searches) => {
    mocks.joinPairedQuickMatch.mockReturnValueOnce(new Promise(() => {}));
    pairs('Tanya', 'Halvor');
    press('qm-cancel-btn');
    await flushAsync();
    if (searches || cancels > 1) press('qm-start-btn');
    if (cancels > 1) press('qm-cancel-btn');
    await flushAsync();
    entersRoom('joined', 'Tanya', 'Halvor');
    expect(app.state.online.room.inRoom).toBe(false);
    expect(app.state.qm.searching).toBe(searches);
    // The new search takes the player out of there by itself.
    expect(mocks.cancelQuickMatchQueue).toHaveBeenCalledTimes(searches ? cancels : cancels + 1);
    if (searches) {
      pairs('Tanya', 'Halvor');
      entersRoom('joined', 'Tanya', 'Halvor');
    } else {
      entersOwnRoom('Tanya');
    }
    expect(app.state.online.room.inRoom).toBe(true);
  });

  it.each([
    ['still waits', () => {}, 'Lobby offline', true, false],
    ['has gone elsewhere', () => {}, 'gave_way', false, false],
    ['has cancelled', () => press('qm-cancel-btn'), 'Lobby offline', false, false],
    ['searches again', () => { press('qm-cancel-btn'); press('qm-start-btn'); }, 'Lobby offline', false, true],
    ['has signed out', () => app.performSignOut(), 'Lobby offline', false, false],
    ['is in the room after all', () => entersRoom('joined', 'Tanya', 'Halvor'), 'Lobby offline', false, false],
  ])('hears of a room that did not open, and leaves the queue, only if the player %s', async (_, meanwhile, reason, told, searching) => {
    let fail!: (reason: string) => void;
    mocks.joinPairedQuickMatch.mockReturnValueOnce(new Promise((_, reject) => { fail = reject; }));
    pairs('Tanya', 'Halvor');
    await meanwhile();
    mocks.sendLobbyCommand.mockClear();
    fail(reason);
    await flushAsync();
    expect(toasts().includes(reason)).toBe(told);
    if (told) {
      expect(toasts()).toContain(`Quick Match join failed: ${reason}`);
      expect(app.state.online.room.isQuickMatch).toBe(false);
    }
    expect(returns()).toEqual(told ? [publicChat] : []);
    expect(app.state.qm.searching).toBe(searching);
    expect(app.state.online.qm.paired !== null).toBe(app.state.online.room.inRoom);
  });

  it.each([
    ['is still alone', () => {}, true],
    ['has company', () => hear(['member_joined', { member: { player_id: 'Tanya', name: 'Tanya', flags: 0 } }]), false],
    ['has left', () => hear(['channel_left', {}]), false],
    ['is in another room', () => entersOwnRoom('Halvor'), false],
  ])('tells a host after 30 seconds who %s', async (_, meanwhile, told) => {
    vi.useFakeTimers();
    try {
      // Even if the answer to the launcher's own request never comes.
      mocks.createLobbyRoom.mockReturnValueOnce(new Promise(() => {}));
      pairs('Halvor', 'Tanya');
      entersRoom('created', 'Halvor');
      const lines = app.state.online.room.roomChatLines;
      await vi.advanceTimersByTimeAsync(29_000);
      expect(toasts()).not.toContain('opponent is not here');
      meanwhile();
      await vi.advanceTimersByTimeAsync(2_000);
      expect(toasts().includes('opponent is not here')).toBe(told);
      expect(lines.some(({ text }) => text.includes('opponent is not here'))).toBe(told);
    } finally {
      vi.useRealTimers();
    }
  });

  it('expects no opponent in the room that reopens after the match', async () => {
    vi.useFakeTimers();
    try {
      mocks.createLobbyRoom.mockReturnValueOnce(new Promise(() => {}));
      pairs('Halvor', 'Tanya');
      entersRoom('created', 'Halvor', 'Tanya');
      await vi.advanceTimersByTimeAsync(31_000);
      hear(['room_reopened', room('Halvor')]);
      await vi.advanceTimersByTimeAsync(31_000);
      expect(toasts()).not.toContain('opponent is not here');
    } finally {
      vi.useRealTimers();
    }
  });
});
