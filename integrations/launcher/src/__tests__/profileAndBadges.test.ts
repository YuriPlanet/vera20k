import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import fs from 'node:fs';
import path from 'node:path';
import { COMMANDER_AVATARS, DEFAULT_AVATAR_ID, normalizeAvatarId, resolveAvatarUrl } from '../features/avatars';
import {
  assertNoDuplicateIds, flushAsync, mocks, mountFreshDom, resetLauncherState,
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

describe('Live season leaderboard', () => {
  const empty = { season: 1, running: 1, started_at: 100, ends_at: null, updated_at: 110, total: 0, players: [], seasons: [] };
  const player = { name: 'Sasha', os: 19.57, rank: 1, wins: 1, losses: 0, badge: 1 };
  const text = () => document.getElementById('main-stage')!.textContent;

  beforeEach(() => {
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.online.ladderSeason = 1;
    app.setTopSection('multiplayer', 'leaderboard');
  });

  it('only says no season is running after the lobby confirms it', async () => {
    expect(text()).toContain('Loading leaderboard');
    mocks.fetchLobbyLeaderboard.mockRejectedValueOnce(new Error('offline'));
    document.getElementById('lb-refresh-btn')!.click();
    await flushAsync();
    expect(text()).toContain('Couldn’t load the leaderboard');
    expect(text()).not.toContain('No ranked season');

    mocks.fetchLobbyLeaderboard.mockResolvedValueOnce({ ...empty, season: null, started_at: null, running: null });
    document.getElementById('lb-refresh-btn')!.click();
    await flushAsync();
    expect(text()).toContain('No ranked season is currently running');

    mocks.fetchLobbyLeaderboard.mockResolvedValueOnce(empty);
    app.applyLobbyEvents({ cursor: 1, events: [{ kind: 'ladder', payload: { season: 1, records: [] } }] });
    await flushAsync();
    expect(text()).toContain('Season 1 is live');
    expect(text()).toContain('Finish a ranked match');
    expect(text()).not.toContain('No ranked season');
    app.state.lang = 'zh-CN';
    app.renderAll();
    expect(text()).toContain('第 1 赛季进行中');
    expect(text()).not.toContain('暂无正在进行的排位赛季');
  });

  it('fetches the full board on the first result and keeps an empty search distinct', async () => {
    app.state.online.leaderboard = empty;
    app.renderAll();
    const second = { ...player, name: 'Lin', os: 14.3, rank: 2, wins: 0, losses: 1, badge: 0 };
    mocks.fetchLobbyLeaderboard.mockResolvedValueOnce({ ...empty, total: 2, players: [player, second] });
    const result = { kind: 'ladder', payload: { season: 1, records: [player] } };
    app.applyLobbyEvents({ cursor: 2, events: [result, result] });
    await flushAsync();
    expect(mocks.fetchLobbyLeaderboard).toHaveBeenCalledTimes(1);
    expect(document.querySelectorAll('#main-stage [data-player-card]')).toHaveLength(2);
    app.state.leaderboardSearch = 'missing';
    app.renderAll();
    expect(text()).toContain('No matching commanders');
    expect(text()).not.toContain('No ranked season');
    expect(text()).not.toContain('No one is ranked yet');
    document.getElementById('lb-clear-search')!.click();
    expect(app.state.leaderboardSearch).toBe('');
    expect(document.querySelectorAll('#main-stage [data-player-card]')).toHaveLength(2);
  });

  it('keeps Quick Match in the live season when the first standings refresh fails', async () => {
    app.state.online.leaderboard = empty;
    mocks.fetchLobbyLeaderboard.mockRejectedValueOnce(new Error('offline'));
    app.applyLobbyEvents({ cursor: 1, events: [{ kind: 'ladder', payload: { season: 1, records: [player] } }] });
    app.setTopSection('multiplayer', 'quickmatch');
    expect(text()).toContain('SEASON 1 · RANKED 1v1');
    await flushAsync();
    expect(app.state.online.leaderboard).toBeNull();
    expect(text()).toContain('SEASON 1 · RANKED 1v1');
    app.setSubTab('leaderboard');
    expect(text()).toContain('Couldn’t load the leaderboard');
  });

  it('does not replace a pending archive request with an automatic live refresh', async () => {
    const live = { ...empty, season: 2, running: 2, seasons: [{ number: 1, started_at: 100, ended_at: 200 }] };
    app.state.online.leaderboard = live;
    app.state.online.ladderSeason = 2;
    app.renderAll();
    let reply!: (board: typeof live) => void;
    mocks.fetchLobbyLeaderboard.mockReturnValueOnce(new Promise<typeof live>(resolve => { reply = resolve; }));
    const select = document.querySelector<HTMLSelectElement>('#lb-season-select')!;
    select.value = '1';
    select.dispatchEvent(new Event('change', { bubbles: true }));
    expect(mocks.fetchLobbyLeaderboard).toHaveBeenCalledWith(app.state.online.lobbyUrl, 1);
    app.applyLobbyEvents({ cursor: 1, events: [{ kind: 'ladder', payload: { season: 2, records: [player] } }] });
    reply({ ...live, season: 1 });
    await flushAsync();
    expect(mocks.fetchLobbyLeaderboard).toHaveBeenCalledTimes(1);
    expect(app.state.online.selectedSeason).toBe(1);
    expect(text()).toContain('No players were ranked in this season');
    app.setSubTab('quickmatch');
    expect(text()).toContain('SEASON 2 · RANKED 1v1');
  });

  it('keeps an empty archived season on screen when the live ladder changes', () => {
    app.state.online.selectedSeason = 1;
    app.state.online.leaderboard = { ...empty, running: null, seasons: [{ number: 1, started_at: 100, ended_at: 200 }] };
    app.renderAll();
    app.applyLobbyEvents({ cursor: 1, events: [{ kind: 'ladder', payload: { season: 2, records: [player] } }] });
    expect(mocks.fetchLobbyLeaderboard).not.toHaveBeenCalled();
    expect(text()).toContain('No players were ranked in this season');
    expect(text()).not.toContain('Season 1 is live');
    app.setSubTab('quickmatch');
    expect(text()).toContain('SEASON 2 · RANKED 1v1');
  });
});

describe('Commander Profile, Avatars, Rank & Achievement Badges', () => {
  it('lets a guest log out from Profile and shows Sign In after disconnecting', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.online.connected = true;
    app.state.online.nickname = 'Guest';
    app.state.user.isGuest = true;
    app.setTopSection('multiplayer', 'profile');
    const button = document.querySelector<HTMLButtonElement>('#prof-signout-btn')!;
    expect(button.textContent?.trim()).toBe('Log Out');
    button.click();
    await flushAsync();
    expect(mocks.signOutLobby).toHaveBeenCalledTimes(1);
    expect(app.state.online.connected).toBe(false);
    expect(document.getElementById('prof-signout-btn')).toBeNull();
    expect(document.getElementById('prof-signin-btn')).not.toBeNull();
  });

  it('ends the simulated lobby locally without touching a real account', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.isSimulatedLobby.mockReturnValue(true);
    app.setTopSection('multiplayer', 'profile');
    expect(document.querySelector('#sub-nav [data-sub="room"]')).not.toBeNull();
    document.getElementById('prof-signout-btn')!.click();
    await flushAsync();
    expect(mocks.signOutLobby).not.toHaveBeenCalled();
    expect(document.getElementById('prof-signin-btn')).not.toBeNull();
    expect(document.getElementById('prof-signout-btn')).toBeNull();
    expect(document.querySelector('#sub-nav [data-sub="room"]')).toBeNull();
  });

  it('bundles all 21 commander avatars and updates header, leaderboard, and persisted config via the Profile portrait picker', async () => {
    const readJpegDimensions = (filePath: string): { width: number; height: number } => {
      const buf = fs.readFileSync(filePath);
      expect(buf[0], `${filePath} JPEG SOI byte 0`).toBe(0xff);
      expect(buf[1], `${filePath} JPEG SOI byte 1`).toBe(0xd8);
      let offset = 2;
      while (offset + 4 < buf.length) {
        if (buf[offset] !== 0xff) break;
        const marker = buf[offset + 1];
        if (marker === 0xd9 || marker === 0xda) break;
        const len = buf.readUInt16BE(offset + 2);
        if (marker === 0xc0 || marker === 0xc1 || marker === 0xc2) {
          return {
            height: buf.readUInt16BE(offset + 5),
            width: buf.readUInt16BE(offset + 7),
          };
        }
        offset += 2 + len;
      }
      throw new Error(`No JPEG SOF marker found in ${filePath}`);
    };

    const publicDir = path.resolve(process.cwd(), 'public');
    const seenIds = new Set<string>();
    const referencedFiles = new Set<string>();
    expect(COMMANDER_AVATARS.length).toBe(21);
    for (const av of COMMANDER_AVATARS) {
      expect(av.id).toMatch(/^[a-z0-9-]{1,32}$/);
      expect(seenIds.has(av.id)).toBe(false);
      seenIds.add(av.id);
      const diskPath = path.join(publicDir, av.src.replace(/^\/+/, ''));
      expect(fs.existsSync(diskPath), `Missing avatar asset ${diskPath}`).toBe(true);
      const dims = readJpegDimensions(diskPath);
      expect(dims.width, `${av.id} must be square`).toBe(dims.height);
      if (av.src.startsWith('/assets/avatars/')) {
        expect(dims.width, `${av.id} must be 256x256`).toBe(256);
        referencedFiles.add(path.basename(diskPath));
      } else {
        expect(dims.width, `${av.id} default portrait size`).toBeGreaterThanOrEqual(128);
      }
    }
    const diskAvatarFiles = fs
      .readdirSync(path.join(publicDir, 'assets/avatars'))
      .filter((f) => !f.startsWith('.'))
      .sort();
    expect(diskAvatarFiles).toEqual([...referencedFiles].sort());

    expect(normalizeAvatarId('WAR-BEAR')).toBe('war-bear');
    expect(normalizeAvatarId('  sonar-dolphin  ')).toBe('sonar-dolphin');
    expect(normalizeAvatarId('  YURI-PRIME  ')).toBe('yuri-prime');
    expect(normalizeAvatarId('unknown-id')).toBe(DEFAULT_AVATAR_ID);
    expect(normalizeAvatarId(null)).toBe(DEFAULT_AVATAR_ID);
    expect(resolveAvatarUrl('tesla-coil')).toBe('/assets/avatars/tesla-coil.jpg');
    expect(resolveAvatarUrl('tanya')).toBe('/assets/avatars/tanya.jpg');
    expect(resolveAvatarUrl('red-commissar')).toBe('/assets/avatars/red-commissar.jpg');
    expect(resolveAvatarUrl('desolator')).toBe('/assets/avatars/desolator.jpg');
    expect(resolveAvatarUrl('yuri-prime')).toBe('/assets/avatars/yuri-prime.jpg');
    expect(resolveAvatarUrl('invalid')).toBe('/assets/avatar.jpg');

    app.state.user.avatarId = DEFAULT_AVATAR_ID;
    // Settings Install & Paths no longer duplicates the commander portrait/identity card
    app.openAccountModal('install');
    expect(document.querySelector('#modal-root [data-avatar-id]')).toBeNull();
    expect(document.querySelector('#modal-root #acc-avatar-preview')).toBeNull();
    expect(document.querySelector('#modal-root #acc-player-name')).toBeNull();
    app.closeModal();

    // Leaderboard self avatar opens Commander Profile with portrait picker active
    app.setTopSection('multiplayer', 'leaderboard');
    document.getElementById('lb-self-avatar-btn')!.click();
    expect(app.state.subTab).toBe('profile');

    const tiles = document.querySelectorAll<HTMLButtonElement>('#prof-avatar-picker [data-profile-avatar]');
    expect(tiles.length).toBe(21);
    assertNoDuplicateIds('profile avatar picker');

    const warBearBtn = document.querySelector<HTMLButtonElement>('#prof-avatar-picker [data-profile-avatar="war-bear"]')!;
    expect(warBearBtn).not.toBeNull();
    warBearBtn.click();
    await flushAsync();

    expect(app.state.user.avatarId).toBe('war-bear');
    const warBearAfter = document.querySelector<HTMLButtonElement>('#prof-avatar-picker [data-profile-avatar="war-bear"]')!;
    expect(warBearAfter.classList.contains('active')).toBe(true);
    expect(warBearAfter.getAttribute('aria-checked')).toBe('true');
    expect(document.querySelector<HTMLImageElement>('#prof-avatar-toggle img')!.getAttribute('src')).toBe(
      '/assets/avatars/war-bear.jpg'
    );
    expect(document.getElementById('prof-avatar-name')!.textContent).toBe('War Bear');
    expect(document.getElementById('account-top-avatar')!.getAttribute('src')).toBe(
      '/assets/avatars/war-bear.jpg'
    );
    app.setTopSection('multiplayer', 'leaderboard');
    expect(document.querySelector<HTMLImageElement>('#lb-self-avatar-btn img')!.getAttribute('src')).toBe(
      '/assets/avatars/war-bear.jpg'
    );
    expect(mocks.saveConfig).toHaveBeenCalledWith(
      expect.objectContaining({ avatarId: 'war-bear' })
    );

    // Selecting one of the new RA2/YR character portraits updates UI and persists cleanly
    document.getElementById('lb-self-avatar-btn')!.click();
    const yuriPrimeBtn = document.querySelector<HTMLButtonElement>('#prof-avatar-picker [data-profile-avatar="yuri-prime"]')!;
    expect(yuriPrimeBtn).not.toBeNull();
    yuriPrimeBtn.click();
    await flushAsync();
    expect(app.state.user.avatarId).toBe('yuri-prime');
    expect(document.querySelector<HTMLImageElement>('#prof-avatar-toggle img')!.getAttribute('src')).toBe(
      '/assets/avatars/yuri-prime.jpg'
    );
    expect(document.getElementById('prof-avatar-name')!.textContent).toBe('Yuri Prime');
    expect(document.getElementById('account-top-avatar')!.getAttribute('src')).toBe(
      '/assets/avatars/yuri-prime.jpg'
    );
    app.setTopSection('multiplayer', 'leaderboard');
    expect(document.querySelector<HTMLImageElement>('#lb-self-avatar-btn img')!.getAttribute('src')).toBe(
      '/assets/avatars/yuri-prime.jpg'
    );
    expect(mocks.saveConfig).toHaveBeenCalledWith(
      expect.objectContaining({ avatarId: 'yuri-prime' })
    );

    app.state.online.profileAvatarPickerOpen = false;
    app.state.user.avatarId = DEFAULT_AVATAR_ID;
    app.renderAll();
  });

  it('renders HD rank badges in Commander Profile, top bar, lobby rosters, active room seats, and parses high_scores ladder events safely', async () => {
    app.state.user.name = 'Halvor';
    app.state.user.isGuest = false;
    app.state.user.os = 34.8;
    app.state.user.rank = 12;
    app.state.user.badge = 'Colonel';
    app.renderAll();

    // 1. Top bar badge pill opens Commander Profile; gear button opens Settings
    expect(document.querySelector('#top-player-badge [data-rank-badge="5"]')).not.toBeNull();
    document.getElementById('account-top-btn')!.click();
    expect(app.state.topSection).toBe('multiplayer');
    expect(app.state.subTab).toBe('profile');

    // 2. Commander Profile keeps your rank emblem without OS clutter and highlights Campaign / Badges progress
    expect(document.querySelectorAll('[data-profile-badge-idx]').length).toBe(0);
    expect(document.getElementById('prof-badge-inspector')).toBeNull();
    const heroRankBadge = document.querySelector('#main-stage .rank-badge-hero[data-rank-badge="5"]');
    expect(heroRankBadge).not.toBeNull();
    expect(heroRankBadge!.querySelector('title')?.textContent).toBe('Colonel');
    const profileStageText = document.getElementById('main-stage')!.textContent || '';
    expect(profileStageText).toContain('Colonel');
    expect(profileStageText).not.toContain('OS 34.8');
    expect(profileStageText).not.toContain('OS 32+');
    expect(document.getElementById('prof-kpi-campaign')?.textContent).toContain('0/14');
    expect(document.getElementById('prof-kpi-badges')?.textContent).toContain('/24');
    expect(document.querySelectorAll('#prof-campaign-progress [data-prof-open-campaign]').length).toBe(14);

    document.getElementById('prof-avatar-toggle')!.click();
    const prismBtn = document.querySelector<HTMLButtonElement>('[data-profile-avatar="prism-tank"]')!;
    expect(prismBtn).not.toBeNull();
    prismBtn.click();
    expect(app.state.user.avatarId).toBe('prism-tank');
    expect(document.querySelector<HTMLImageElement>('#account-top-avatar')!.getAttribute('src')).toBe(
      '/assets/avatars/prism-tank.jpg'
    );

    // Settings gear button still opens Settings modal cleanly (Install & Paths without duplicate identity card)
    document.getElementById('settings-top-btn')!.click();
    expect(document.querySelector('#modal-root #acc-lobby-url')).not.toBeNull();
    expect(document.querySelector('#modal-root #acc-avatar-preview')).toBeNull();
    app.closeModal();

    // 3. Lobby Browser host & inspector roster slots + Chat drawer render HD rank badges; summary placeholders are not clickable cards
    app.setTopSection('multiplayer', 'lobbies');
    expect(document.querySelectorAll('[data-lobby-player-card] [data-rank-badge]').length).toBeGreaterThanOrEqual(4);
    expect(document.querySelectorAll('#chat-messages [data-rank-badge]').length).toBeGreaterThanOrEqual(1);
    const arcticRow = document.querySelector<HTMLElement>('[data-lobby-row="room-arctic-30p"]');
    if (arcticRow) {
      arcticRow.click();
      expect(document.querySelector('[data-lobby-player-card="+8 seated"]')).toBeNull();
    }

    // 4. Active Room renders HD rank badges on human seats (and omits them on AI seats)
    app.state.activeRoom.joined = true;
    app.state.activeRoom.seats = [
      { id: 's1', name: 'Halvor', isHost: true, isMe: true, isAi: false, os: 34.8, badge: 'Colonel', team: 0, country: 'America', colorIdx: 2, start: 1, ready: true },
      { id: 's2', name: 'Kironix', isHost: false, isMe: false, isAi: false, os: 47.2, badge: 'Commander in Chief', team: 1, country: 'Korea', colorIdx: 5, start: 2, ready: true },
      { id: 'ai-1', name: 'VERA AI #1', isHost: false, isMe: false, isAi: true, os: null, badge: 'AI', team: 1, country: 'Random', colorIdx: 1, start: 0, ready: true },
    ];
    app.setTopSection('multiplayer', 'room');
    const stageEl = document.getElementById('main-stage')!;
    expect(stageEl.querySelector('[data-rank-badge="5"]')).not.toBeNull();
    expect(stageEl.querySelector('[data-rank-badge="9"]')).not.toBeNull();
    const aiRows = stageEl.querySelectorAll('[data-room-ai-diff="ai-1"]');
    expect(aiRows).toHaveLength(1);
    const aiRow = aiRows[0].closest('.roster-row')!;
    expect(aiRow.querySelector('.room-player-name')?.textContent?.trim().startsWith('AI #1')).toBe(true);
    expect(aiRow.querySelector('[data-rank-badge]')).toBeNull();

    // 5. Live protocol: ladder event parses high_scores (WOL points) + season reset + live Player Card happy path & modal-safety
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.online.connected = true;
    app.state.online.nickname = 'Halvor';
    app.state.online.account = true;
    app.state.user.isGuest = false;
    app.state.online.room.inRoom = true;
    app.state.online.ladderSeason = 1;
    app.state.online.ladderMap['StaleUser'] = { os: 20, rank: 50, wins: 1, losses: 1, badge: 'Corporal' };

    app.applyLobbyEvents({
      cursor: 101,
      events: [
        {
          kind: 'ladder',
          payload: {
            season: 2,
            records: [{ name: 'Kironix', os: 48.1, rank: 1, wins: 30, losses: 4 }],
            high_scores: [
              { name: 'Kironix', points: 2001, rank: 1 },
              { name: 'Halvor', points: 501, rank: 0 },
            ],
          },
        },
      ],
    });
    expect(app.state.online.ladderSeason).toBe(2);
    expect(app.state.online.ladderMap['StaleUser']).toBeUndefined();
    expect(app.state.online.ladderMap['Kironix'].badge).toBe('Commander in Chief');
    expect(app.state.online.ladderMap['Halvor'].badge).toBe('Brigadier General');
    expect(app.state.user.badge).toBe('Brigadier General');
    expect(app.state.activeRoom.seats.find((s) => s.name === 'Halvor')?.badge).toBe('Brigadier General');

    // Live openPlayerCard happy path: resolved profile renders badge, OS, recent match, and past season badge
    mocks.fetchLobbyPlayerProfile.mockResolvedValueOnce({
      name: 'Kironix',
      os: 48.1,
      badge: 9,
      season: 2,
      rank: 1,
      ranked: 100,
      wins: 30,
      losses: 4,
      disconnects: 0,
      games: [
        { ended: 1700000000, season: 2, sides: 2, size: 2, map: 'Tour of Egypt', mode: '1v1', teams: [], won: true, os: 48.1, change: 1.2 },
      ],
      trend: [],
      seasons: [{ season: 1, rank: 2, total: 80, os: 46.5, badge: 8, wins: 22, losses: 5, disconnects: 0 }],
    });
    app.openPlayerCard('Kironix');
    await flushAsync();
    const modalRoot = document.getElementById('modal-root')!;
    expect(modalRoot.textContent).toContain('Tour of Egypt');
    expect(modalRoot.textContent).toContain('48.1');
    expect(modalRoot.querySelector('[data-rank-badge="9"]')).not.toBeNull();
    expect(modalRoot.querySelector('[data-rank-badge="8"]')).not.toBeNull();
    app.closeModal();

    // Modal-safe openPlayerCard: switching to Settings while fetchLobbyPlayerProfile is in flight must not clobber Settings
    let resolveProfile!: (p: any) => void;
    mocks.fetchLobbyPlayerProfile.mockImplementationOnce(
      () =>
        new Promise((res) => {
          resolveProfile = res;
        })
    );
    app.openPlayerCard('Kironix');
    app.openAccountModal('launcher');
    resolveProfile({
      name: 'Kironix',
      os: 48.1,
      badge: 9,
      season: 2,
      rank: 1,
      ranked: 100,
      wins: 30,
      losses: 4,
      disconnects: 0,
      games: [],
      trend: [],
      seasons: [],
    });
    await flushAsync();
    expect(document.querySelector('#modal-root #ln-audio-enabled')).not.toBeNull();
    app.closeModal();

    // 6. Season rollover clears stale user & seat badges, and unranked live profile never leaks demo Colonel/#12
    app.applyLobbyEvents({
      cursor: 102,
      events: [{ kind: 'ladder', payload: { season: null, records: [], high_scores: [] } }],
    });
    expect(app.state.online.ladderSeason).toBeNull();
    expect(app.state.user.badge).toBe('');
    expect(app.state.activeRoom.seats.find((s) => s.name === 'Halvor')?.badge).toBe('');

    // Concurrent profile refresh race: slower older request resolving last must not overwrite newer response
    let resolveSlow!: (p: any) => void;
    let resolveFast!: (p: any) => void;
    mocks.fetchLobbyPlayerProfile
      .mockImplementationOnce(() => new Promise((res) => { resolveSlow = res; }))
      .mockImplementationOnce(() => new Promise((res) => { resolveFast = res; }));
    app.setTopSection('multiplayer', 'profile'); // triggers slow fetch #1
    void app.ensureMyProfileLoaded(true); // triggers concurrent forced fetch #2 while #1 is in flight
    resolveFast({
      name: 'Halvor',
      os: null,
      badge: null,
      season: null,
      rank: null,
      ranked: 0,
      wins: 0,
      losses: 0,
      disconnects: 0,
      games: [],
      trend: [],
      seasons: [],
    });
    await flushAsync();
    resolveSlow({
      name: 'Halvor',
      os: 39.5,
      badge: 6,
      season: 1,
      rank: 4,
      ranked: 50,
      wins: 10,
      losses: 2,
      disconnects: 0,
      games: [],
      trend: [],
      seasons: [],
    });
    await flushAsync();
    // Unranked fast response won; slow stale Brigadier response was ignored
    expect(app.state.user.badge).toBe('');
    expect(document.querySelector('#top-player-badge [data-rank-badge]')).toBeNull();
    expect(document.querySelector('#main-stage .rank-badge-hero')).toBeNull();
    expect(document.getElementById('main-stage')!.textContent).toContain('Unranked');

    // Sign-out clears online ladder/profile state cleanly; signed-out Commander Profile stays uncluttered
    await app.performSignOut();
    expect(app.state.online.connected).toBe(false);
    expect(app.state.online.myProfile).toBeNull();
    expect(app.state.user.badge).toBe('');
    app.setTopSection('multiplayer', 'profile');
    expect(document.getElementById('prof-signin-btn')).not.toBeNull();
    expect(document.getElementById('prof-empty-signin')).toBeNull();
    expect(document.getElementById('prof-settings-btn')).toBeNull();
    expect(document.querySelectorAll('[data-profile-badge-idx]').length).toBe(0);
    expect(document.getElementById('prof-badge-inspector')).toBeNull();
    expect(document.querySelector('#main-stage .rank-badge-hero')).toBeNull();
    document.getElementById('prof-signin-btn')!.click();
    expect(document.querySelector('#modal-root #auth-signin-form')).not.toBeNull();
    expect(document.querySelector('#modal-root #auth-cover-art')).toBeNull();
    expect(document.querySelector('#modal-root img[src*="vera-online-cover"]')).toBeNull();
    app.closeModal();
    app.setTopSection('multiplayer', 'quickmatch');
    expect(document.getElementById('main-stage')!.querySelector('[data-rank-badge]')).toBeNull();

    // Reset live mocks cleanly
    app.state.online.room.inRoom = false;
    app.state.online.ladderMap = {};
    app.state.online.ladderSeason = null;
    mocks.isTauriRuntime.mockReturnValue(false);
  });

  it('renders Collection Achievement Badges sub-tab, cross-links Map Mastery pips onto map cards, and showcases pinned badges on Profile', async () => {
    try {
      window.localStorage?.removeItem?.('vera20k.achievements.v1');
    } catch {
      // ignore in environments without storage
    }
    app.state.achievements.record = {
      version: 1,
      skirmishWins: 0,
      skirmishBrutalWins: 0,
      skirmishOutnumberedWins: 0,
      skirmishNoSwWins: 0,
      fastWins: 0,
      marathonWins: 0,
      campaignWins: 0,
      replaysWatched: 0,
      rmgMapsGenerated: 0,
      onlineMapsDownloaded: 0,
      mapMastery: {},
      unlockedAt: {},
      onlineUnlockedByAccount: {},
      pinnedIds: [],
    };
    app.state.achievements.category = 'all';
    app.state.achievements.statusFilter = 'all';
    app.state.localMaps = [
      {
        name: 'Heck Freezes Over',
        filename: 'heck.yrm',
        path: '/maps/heck.yrm',
        theater: 'Snow',
        maxPlayers: 8,
        sizeBytes: 320_000,
        modifiedEpochMs: Date.now(),
        source: 'vera-maps',
      },
    ];

    // 1. Collection sub-bar exposes MAPS, BADGES (X/24), and MODS & --PROBE
    app.setTopSection('library', 'maps');
    const subTabs = Array.from(document.querySelectorAll<HTMLButtonElement>('#sub-nav [data-sub]'));
    expect(subTabs.map((b) => b.dataset.sub)).toEqual(['maps', 'badges', 'mods']);
    expect(subTabs[0].textContent?.trim()).toBe('MAPS');
    expect(subTabs[1].textContent?.trim()).toMatch(/^BADGES \(\d+\/24\)$/);

    // 2. Winning a Skirmish match vs Brutal AI in <= 6m with Superweapons OFF unlocks badges + map mastery
    app.state.engine.lastLaunchMeta = {
      mode: 'skirmish',
      mapPath: '/maps/heck.yrm',
      mapName: 'Heck Freezes Over',
      modFolder: null,
      enemyAiCount: 3,
      enemyBrutalCount: 1,
      superweapons: false,
      startedEpochMs: Date.now() - 250_000,
    };
    app.handleEngineExit({
      pid: 4242,
      mode: 'skirmish',
      label: 'Heck Freezes Over',
      exitCode: 0,
      result: 'won',
      reason: null,
      failure: null,
      rulesParts: null,
      durationSeconds: 245,
      frames: 7350,
      watch: false,
      logTail: null,
      runDir: '/tmp/run',
    });
    await flushAsync();
    await flushAsync();

    // Post-match modal shows Achievement Badge Unlocked strip with "+1 more" for 5th badge & Collection shortcut
    const modalText = document.getElementById('modal-root')?.textContent ?? '';
    expect(modalText).toContain('5 Achievement Badges Unlocked');
    expect(modalText).toContain('+1 more');
    expect(document.getElementById('pm-view-badges')).not.toBeNull();
    document.getElementById('pm-view-badges')!.click();
    expect(app.state.topSection).toBe('library');
    expect(app.state.subTab).toBe('badges');

    // 3. Badges tab renders all 24 medallions, inspector, category/status filters, ARIA & stable width, and Map Mastery ledger
    expect(document.querySelectorAll('[data-ach-select]').length).toBeGreaterThanOrEqual(24);
    expect(document.getElementById('ach-map-mastery-list')?.textContent).toContain('Heck Freezes Over');

    // Pin First Deployment to Profile Showcase
    const firstBtn = document.querySelector<HTMLButtonElement>('[data-ach-select="first_blood"]')!;
    firstBtn.click();
    expect(
      document.querySelector<HTMLButtonElement>('[data-ach-select="first_blood"]')?.getAttribute('aria-pressed')
    ).toBe('true');
    expect(document.getElementById('ach-inspector')?.textContent).toContain('First Deployment');
    const pinBtn = document.getElementById('ach-pin-toggle-btn') as HTMLButtonElement;
    expect(pinBtn.disabled).toBe(false);
    expect(pinBtn.classList.contains('stable-label-btn')).toBe(true);
    expect(pinBtn.getAttribute('aria-pressed')).toBe('false');
    pinBtn.click();
    expect(app.state.achievements.record.pinnedIds).toContain('first_blood');
    expect(document.getElementById('ach-pin-toggle-btn')?.getAttribute('aria-pressed')).toBe('true');
    expect(document.getElementById('ach-pinned-strip')?.textContent).toContain('First Deployment');

    // Filter by Skirmish category + Locked status + reset
    document.querySelector<HTMLButtonElement>('[data-ach-cat="skirmish"]')!.click();
    expect(document.querySelectorAll('#ach-grid-scroll [data-ach-select]').length).toBe(6);
    document.querySelector<HTMLButtonElement>('[data-ach-status="locked"]')!.click();
    expect(document.querySelectorAll('#ach-grid-scroll [data-ach-select]').length).toBe(1);
    document.querySelector<HTMLButtonElement>('[data-ach-status="all"]')!.click();
    document.querySelector<HTMLButtonElement>('[data-ach-cat="all"]')!.click();

    // Map Mastery Ledger Play jumps straight into Skirmish with matched local map
    document.querySelector<HTMLButtonElement>('[data-ach-play-map]')!.click();
    expect(app.state.topSection).toBe('skirmish');
    expect(app.state.skirmish.mapPath).toBe('/maps/heck.yrm');

    // 4. Cross-linked Map Mastery pip appears on BOTH Local and Featured Heck Freezes Over map cards
    app.state.mapLibView = 'local';
    app.setTopSection('library', 'maps');
    const heckCard = document.querySelector<HTMLElement>('[data-map-card-path="/maps/heck.yrm"]');
    expect(heckCard).not.toBeNull();
    const pip = heckCard!.querySelector<HTMLElement>('[data-map-mastery-pip]');
    expect(pip).not.toBeNull();
    expect(pip!.textContent).toContain('★');
    expect(pip!.textContent).toContain('⚡');

    app.state.mapLibView = 'featured';
    app.renderAll();
    const featuredPip = document.querySelector<HTMLElement>('[data-featured-lightbox="heck"] [data-map-mastery-pip]');
    expect(featuredPip).not.toBeNull();
    expect(featuredPip!.textContent).toContain('★');

    // 5. Pinned badge appears in Commander Profile showcase and clicks back to Collection -> Badges
    app.setTopSection('multiplayer', 'profile');
    const profilePinned = document.getElementById('prof-pinned-badges');
    expect(profilePinned?.textContent).toContain('First Deployment');
    document.querySelector<HTMLButtonElement>('[data-prof-open-badge="first_blood"]')!.click();
    expect(app.state.topSection).toBe('library');
    expect(app.state.subTab).toBe('badges');

    // Unpin from showcase strip cleanly
    document.querySelector<HTMLButtonElement>('[data-ach-unpin="first_blood"]')!.click();
    expect(app.state.achievements.record.pinnedIds).toEqual([]);

    // 6. triggerRealSkirmishLaunch excludes same-team Ally Brutal AI and counts enemy AIs accurately
    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.launchSkirmish.mockResolvedValue({ pid: 7777, runDir: '/tmp/sk', args: [] });
    app.state.engine.veraBin = '/usr/local/bin/vera20k';
    app.state.engine.ra2Dir = '/Games/RA2';
    app.state.skirmish.mapPath = '/maps/heck.yrm';
    app.state.skirmish.gameMode = 1;
    app.state.skirmish.superweapons = false;
    app.state.skirmish.seats = [
      { id: 'p1', name: 'Halvor', isAi: false, sideIndex: 0, colorIndex: 0, team: 0, start: 0, aiDifficulty: 1 },
      { id: 'ai1', name: 'Ally Brutal', isAi: true, sideIndex: 1, colorIndex: 1, team: 0, start: 1, aiDifficulty: 0 },
      { id: 'ai2', name: 'Enemy Normal', isAi: true, sideIndex: 2, colorIndex: 2, team: 1, start: 2, aiDifficulty: 1 },
      { id: 'ai3', name: 'Enemy Brutal', isAi: true, sideIndex: 3, colorIndex: 3, team: 1, start: 3, aiDifficulty: 0 },
    ];
    await app.triggerRealSkirmishLaunch();
    expect(app.state.engine.lastLaunchMeta?.enemyAiCount).toBe(2);
    expect(app.state.engine.lastLaunchMeta?.enemyBrutalCount).toBe(1);
    expect(app.state.engine.lastLaunchMeta?.superweapons).toBe(false);

    // FFA (gameMode === 2) treats all AI seats as enemies
    app.state.skirmish.gameMode = 2;
    await app.triggerRealSkirmishLaunch();
    expect(app.state.engine.lastLaunchMeta?.enemyAiCount).toBe(3);
    expect(app.state.engine.lastLaunchMeta?.enemyBrutalCount).toBe(2);
    mocks.isTauriRuntime.mockReturnValue(false);
    app.state.engine.lastLaunchMeta = null;

    // 7. Clean localization check (German)
    app.setTopSection('library', 'badges');
    app.setUiLang('de');
    const deSubTabs = Array.from(document.querySelectorAll<HTMLButtonElement>('#sub-nav [data-sub]'));
    expect(deSubTabs[0].textContent?.trim()).toBe('KARTEN');
    expect(deSubTabs[1].textContent?.trim()).toMatch(/^ABZEICHEN \(\d+\/24\)$/);
    app.setUiLang('en');
  });

  it('showcases 6 accomplishment medallions ahead of Service Record on Commander Profile', () => {
    const prevTauri = mocks.isTauriRuntime();
    const prevAch = app.state.achievements.record;
    const prevCampaignMedals = app.state.campaign.medals;
    try {
      mocks.isTauriRuntime.mockReturnValue(true);
      app.state.online.connected = false;
      app.state.achievements.record = {
        version: 1,
        skirmishWins: 2,
        skirmishBrutalWins: 1,
        skirmishOutnumberedWins: 0,
        skirmishNoSwWins: 0,
        fastWins: 0,
        marathonWins: 0,
        campaignWins: 1,
        replaysWatched: 0,
        rmgMapsGenerated: 0,
        onlineMapsDownloaded: 0,
        mapMastery: {
          heck: {
            key: 'heck',
            displayName: 'Heck Freeze Over',
            aliases: ['heck'],
            wins: 2,
            brutalWins: 1,
            fastWins: 0,
            bestWinSec: 420,
            lastWonAt: 1700000001000,
          },
        },
        unlockedAt: { first_blood: 1700000000000, brutal_slayer: 1700000001000 },
        onlineUnlockedByAccount: {},
        pinnedIds: ['first_blood'],
      };
      app.state.campaign.medals = { ALL01UMD: 2, SOV03UMD: 1 };
      app.setUiLang('en');
      app.setTopSection('multiplayer', 'profile');

      const showcase = document.getElementById('prof-pinned-badges');
      expect(showcase).not.toBeNull();
      expect(showcase!.textContent).toContain('Accomplishments');
      expect(document.getElementById('prof-kpi-campaign')?.textContent).toContain('2/14');
      expect(document.getElementById('prof-kpi-badges')?.textContent).toContain('/24');
      expect(document.getElementById('prof-kpi-skirmish')?.textContent).toContain('2');
      expect(document.getElementById('prof-kpi-maps')?.textContent).toContain('1');

      // Campaign progress card displays 14 Allied/Soviet mission pips (Brutal star on ALL01UMD) and offline activity shows Mastered Maps
      const campaignCard = document.getElementById('prof-campaign-progress');
      expect(campaignCard).not.toBeNull();
      expect(campaignCard!.textContent).toContain('2 / 14');
      expect(campaignCard!.querySelectorAll('[data-prof-open-campaign]').length).toBe(14);
      expect(campaignCard!.querySelector('[data-prof-open-campaign="ALL01UMD"]')?.textContent).toBe('★');
      const activityCard = document.getElementById('prof-recent-activity');
      expect(activityCard?.textContent).toContain('Mastered Maps');
      expect(activityCard?.textContent).toContain('Heck Freeze Over');

      // Appears above Recent Activity in document order without any static Rank Insignia legend chart
      expect(document.getElementById('prof-badge-inspector')).toBeNull();
      expect(document.querySelectorAll('[data-profile-badge-idx]').length).toBe(0);
      const openLbBtn = document.getElementById('prof-open-lb-btn');
      expect(openLbBtn).not.toBeNull();
      expect(
        Boolean(showcase!.compareDocumentPosition(openLbBtn!) & Node.DOCUMENT_POSITION_FOLLOWING)
      ).toBe(true);

      // Clicking a non-local Mastered Map Play button from Profile switches topSection to 'library' (not stuck on 'multiplayer')
      const prevLocalMaps = app.state.localMaps;
      const prevLibSearch = app.state.librarySearch;
      app.state.localMaps = [];
      document.querySelector<HTMLButtonElement>('[data-prof-play-map="heck"]')!.click();
      expect(app.state.topSection).toBe('library');
      expect(app.state.subTab).toBe('maps');
      expect(app.state.librarySearch).toBe('Heck Freeze Over');

      // Clicking a local Mastered Map Play button from Profile opens Skirmish with that map selected
      app.state.localMaps = [
        { path: '/maps/heck.yrm', filename: 'heck.yrm', name: 'Heck Freeze Over', maxPlayers: 8, width: 120, height: 120, description: '', gameModes: ['Battle'] } as any,
      ];
      app.setTopSection('multiplayer', 'profile');
      document.querySelector<HTMLButtonElement>('[data-prof-play-map="heck"]')!.click();
      expect(app.state.topSection).toBe('skirmish');
      expect(app.state.skirmish.mapPath).toBe('/maps/heck.yrm');
      app.state.localMaps = prevLocalMaps;
      app.state.librarySearch = prevLibSearch;

      // Clicking a specific Soviet mission pip jumps straight to that Soviet mission in Campaign
      app.setTopSection('multiplayer', 'profile');
      document.querySelector<HTMLButtonElement>('[data-prof-open-campaign="SOV03UMD"]')!.click();
      expect(app.state.topSection).toBe('campaign');
      expect(app.state.subTab).toBe('campaign');
      expect(app.state.campaign.selectedScenario.toUpperCase()).toContain('SOV03UMD');

      // Hero KPI shortcuts navigate cleanly
      app.setTopSection('multiplayer', 'profile');
      document.getElementById('prof-kpi-maps')!.click();
      expect(app.state.topSection).toBe('library');
      expect(app.state.subTab).toBe('maps');
      app.setTopSection('multiplayer', 'profile');
      document.getElementById('prof-kpi-skirmish')!.click();
      expect(app.state.topSection).toBe('skirmish');
      app.setTopSection('multiplayer', 'profile');

      // 6 visual medallion tiles rendered; pinned badge comes first and resets stale Collection filters on click
      const tiles = document.querySelectorAll<HTMLButtonElement>('#prof-pinned-badges [data-prof-open-badge]');
      expect(tiles.length).toBe(6);
      expect(tiles[0].dataset.profOpenBadge).toBe('first_blood');
      expect(tiles[0].textContent).toContain('★');
      expect(tiles[0].querySelector('svg')).not.toBeNull();

      app.state.achievements.category = 'multiplayer';
      app.state.achievements.statusFilter = 'unlocked';
      const lockedTile = [...tiles].find((t) => t.classList.contains('locked'))!;
      expect(lockedTile).toBeTruthy();
      lockedTile.click();
      expect(app.state.topSection).toBe('library');
      expect(app.state.subTab).toBe('badges');
      expect(app.state.achievements.category).toBe('all');
      expect(app.state.achievements.statusFilter).toBe('all');
      expect(app.state.achievements.selectedId).toBe(lockedTile.dataset.profOpenBadge);
      expect(
        document.querySelector(`#ach-grid-scroll [data-ach-select="${lockedTile.dataset.profOpenBadge}"]`)
      ).not.toBeNull();

      // Clicking "All Badges ->" from Profile also clears stale category/status filters
      app.state.achievements.category = 'campaign';
      app.state.achievements.statusFilter = 'locked';
      app.setTopSection('multiplayer', 'profile');
      document.getElementById('prof-open-badges-btn')!.click();
      expect(app.state.topSection).toBe('library');
      expect(app.state.subTab).toBe('badges');
      expect(app.state.achievements.category).toBe('all');
      expect(app.state.achievements.statusFilter).toBe('all');
    } finally {
      app.state.achievements.category = 'all';
      app.state.achievements.statusFilter = 'all';
      app.state.achievements.record = prevAch;
      app.state.campaign.medals = prevCampaignMedals;
      mocks.isTauriRuntime.mockReturnValue(prevTauri);
      app.setTopSection('multiplayer', 'profile');
    }
  });
});
