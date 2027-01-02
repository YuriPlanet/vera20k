import {
  campaignDifficulty,
  campaignSpeed,
  currentDefaults,
  forgetMatchDefaults,
  loadMatchDefaults,
  offlineCheats,
  skirmishSpeed,
} from '../state/matchDefaults';
import { playText, replayFormatMessage } from '../features/playText';
import {
  exportDiagnosticsZip,
  isTauriRuntime,
  launchCampaign,
  launchReplay,
  launchSkirmish,
  launchVeraDirect,
  listLocalMaps,
  listLocalMods,
  listLocalReplays,
  openInFileManager,
  pickSaveDiagZipDialog,
  queryVeraVersion,
  refreshLobbySnapshot,
  runVeraProbe,
  sendLobbyCommand,
  type EngineExitEvent,
  type LobbyEventsPayload,
  type LobbySnapshotEvent,
} from '../backend/tauriBridge';
import {
  achievementName,
  evaluateAchievements,
  recordCampaignVictory,
  recordLauncherAchievementAction,
  recordOnlineVictory,
  recordSkirmishVictory,
  saveAchievementRecord,
  summarizeAchievements,
  syncAchievementUnlocks,
  type AchievementEvalContext,
  type AchievementSummary,
  type EvaluatedAchievement,
} from '../features/achievementBadges';
import {
  buildCampaignUiGroups,
  getMissionFlavor,
  resolveLocalizedMissionName,
  saveCampaignMedal,
} from '../features/campaignMeta';
import { resolveOnlineGameMode } from '../features/onlineCompat';
import { countryForSkirmishLaunch, skirmishSidePools } from '../features/skirmishCountries';
import {
  openEnhancedExitDiagModal,
  openPostMatchModal,
  type LastLaunchMeta,
  type PostMatchContext,
} from '../features/postMatch';
import type { SettingsTab } from '../features/settingsModal';
import {
  aiDifficultyToOs,
  balanceTeams,
  buildFallbackSpawns,
  computeColorsByTeam,
  computePresetTeams,
  planTeamSides,
  type SkirmishTeamToolId,
  computeStartsByTeam,
  fillDifficulty,
  pickFreeColorIndex,
  skirmishSeatStrength,
  teamsInUse,
  type AiDifficultyCode,
  type ColorEntry,
  type SeatActionId,
  type SpawnPoint,
  type TeamSeatView,
  type TeamToolId,
} from '../features/teamTools';
import type { ResumableMatchInfo } from '../state/catalog';
import { persistConfig, recordRecentMap, scheduleSkirmishPersist } from '../state/persistence';
import { L, captureProbeTarget, getActiveRoomMode, isLiveOnline, state, tr } from '../state/store';
import { showToast } from '../ui/dom';
import {
  ensureHdPreview,
  findMatchingLocalMapForFeatured,
  refreshCachedHdMapPaths,
} from '../ui/mapPreviews';
import {
  clampSkirmishSeatsToMap,
  getProbeCampaigns,
  getRoomColorPalette,
  getSelectableColors,
  getSelectableCountries,
  getSkirmishMapWaypoints,
  getSkirmishMaxTeams,
  lookupLadderEntry,
  nextAiNumber,
  setSkirmishMapPath,
} from '../ui/rosterAndLobbyFormat';
import { closeModal, openModal } from '../views/modals/modalHost';

export interface EngineControllerDeps {
  onModChanged: () => void;
  renderAll: () => void;
  setTopSection: (section: string, preferredSub?: string) => void;
  openAccountModal: (initialTab?: SettingsTab) => void;
  syncEarthBackdropState: () => void;
  syncMenuMusicState: (fromUserGesture?: boolean) => void;
  publishHostOptions: (forceMapRefresh: boolean) => Promise<void>;
  promoteRoomQueue: () => boolean;
  balanceTeamsByOs: () => void;
  applyTeamStarts: () => void;
  applyTeamColors: () => void;
  applyLobbyEvents: (payload: LobbyEventsPayload) => void;
  applyLobbySnapshot: (snap: LobbySnapshotEvent) => void;
  ensureMyProfileLoaded: (force?: boolean) => Promise<void>;
  abandonUnstartedMatch: (matchId: string) => Promise<boolean>;
  leaveQuickMatchRoom: (match: ResumableMatchInfo | null) => void;
}

/** The lobby gives a started match this long for every game to connect. */
const CONNECTION_WINDOW_SECONDS = 60;

export function createEngineController(deps: EngineControllerDeps) {
  const {
    renderAll,
    setTopSection,
    openAccountModal,
    syncEarthBackdropState,
    syncMenuMusicState,
    publishHostOptions,
    promoteRoomQueue,
    balanceTeamsByOs,
    applyTeamStarts,
    applyTeamColors,
    applyLobbyEvents,
    applyLobbySnapshot,
    ensureMyProfileLoaded,
    abandonUnstartedMatch,
    leaveQuickMatchRoom,
  } = deps;

  function addSkirmishAiToTeam(teamIdx: number, maxSeats: number, difficulty: AiDifficultyCode = 1): void {
    const sk = state.skirmish;
    if (sk.seats.length >= maxSeats) return;
    const colors = getSelectableColors();
    const palette: ColorEntry[] = colors.map((c) => ({ index: c.index, hex: c.hex }));
    const n = nextAiNumber(sk.seats.map((s) => s.name));
    const colorIndex = pickFreeColorIndex(
      sk.seats.map((s) => s.colorIndex),
      palette,
      sk.seats.length + 1
    );
    const effectiveTeam = sk.gameMode === 2 || sk.teamsCount === 0 ? -1 : teamIdx;
    sk.seats.push({
      id: `sk-ai-${Date.now()}-${n}`,
      name: `VERA AI #${n}`,
      isAi: true,
      sideIndex: -1,
      colorIndex,
      team: effectiveTeam,
      start: 0,
      aiDifficulty: difficulty,
    });
    scheduleSkirmishPersist();
    renderAll();
  }

  function applySkirmishSeatAction(action: SeatActionId, maxSeats: number, mapWaypoints = 8): void {
    const sk = state.skirmish;
    const colors = getSelectableColors();
    const maxTeams = getSkirmishMaxTeams();
    if (action === 'remove-ai') {
      const before = sk.seats.length;
      sk.seats = sk.seats.filter((s) => !s.isAi);
      if (sk.seats.length !== before) {
        scheduleSkirmishPersist();
        renderAll();
      }
      return;
    }
    const addBatch = (count: number, pickDiff: () => AiDifficultyCode) => {
      const toAdd = Math.max(0, Math.min(count, maxSeats - sk.seats.length));
      if (toAdd === 0) return;
      let nextNum = nextAiNumber(sk.seats.map((s) => s.name));
      const palette: ColorEntry[] = colors.map((c) => ({ index: c.index, hex: c.hex }));
      const activeTeamCount = sk.gameMode === 2 ? 0 : Math.min(sk.teamsCount, maxTeams);
      for (let i = 0; i < toAdd; i++) {
        const diff = pickDiff();
        const colorIndex = pickFreeColorIndex(
          sk.seats.map((s) => s.colorIndex),
          palette,
          sk.seats.length + 1
        );
        let team = -1;
        if (activeTeamCount > 0) {
          let bestTeam = 0;
          let bestCount = Infinity;
          for (let tm = 0; tm < activeTeamCount; tm++) {
            const cnt = sk.seats.filter((s) => s.team === tm).length;
            if (cnt < bestCount) {
              bestCount = cnt;
              bestTeam = tm;
            }
          }
          team = bestTeam;
        }
        sk.seats.push({
          id: `sk-ai-${Date.now()}-${i}-${nextNum}`,
          name: `VERA AI #${nextNum}`,
          isAi: true,
          sideIndex: -1,
          colorIndex,
          team,
          start: 0,
          aiDifficulty: diff,
        });
        nextNum++;
      }
      scheduleSkirmishPersist();
      renderAll();
    };
    if (action === 'add-4-ai') {
      addBatch(4, () => 1);
      return;
    }
    if (action === 'add-8-ai') {
      addBatch(8, () => 1);
      return;
    }
    if (
      action === 'fill-easy' ||
      action === 'fill-normal' ||
      action === 'fill-hard' ||
      action === 'fill-vera' ||
      action === 'fill-random'
    ) {
      const targetFill = Math.max(2, Math.min(maxSeats, mapWaypoints));
      const open = sk.seats.length < targetFill ? targetFill - sk.seats.length : Math.min(4, maxSeats - sk.seats.length);
      addBatch(open, () => fillDifficulty(action));
    }
  }

  function applySkirmishTeamTool(
    tool: SkirmishTeamToolId,
    maxSeats: number,
    maxTeams: number,
    spawns: readonly SpawnPoint[]
  ): void {
    const sk = state.skirmish;
    const seatViews: TeamSeatView[] = sk.seats.map((s) => ({ isAi: s.isAi, team: s.team }));

    if (tool === 'west-east' || tool === 'north-south') {
      const plan = planTeamSides(tool, spawns, sk.seats.map((s) => s.start), maxTeams);
      if (!plan.ok) return;
      sk.teamsCount = 2;
      sk.seats.forEach((seat, i) => {
        seat.start = plan.starts[i];
        seat.team = plan.teams[i];
      });
      renderAll();
      return;
    }

    if (tool === 'starts') {
      const effectiveSpawns = spawns.length > 0 ? spawns : buildFallbackSpawns(maxSeats);
      const assigned = computeStartsByTeam(
        effectiveSpawns,
        sk.seats.map((s) => s.team)
      );
      sk.seats.forEach((s, i) => {
        s.start = assigned[i] ?? 0;
      });
      renderAll();
      return;
    }

    if (tool === 'colors') {
      const active = teamsInUse(seatViews);
      if (active.length < 2) return;
      const palette: ColorEntry[] = getSelectableColors().map((c) => ({ index: c.index, hex: c.hex }));
      const teamSlots = sk.seats.map((s) => (s.team >= 0 ? active.indexOf(s.team) : -1));
      const assigned = computeColorsByTeam(palette, teamSlots, active.length);
      const usedColors = new Set<number>();
      sk.seats.forEach((s, i) => {
        const col = assigned[i];
        if (col !== null) {
          s.colorIndex = col;
          usedColors.add(col);
        }
      });
      const collidingUnteamed: number[] = [];
      sk.seats.forEach((s, i) => {
        if (assigned[i] === null) {
          if (usedColors.has(s.colorIndex)) {
            collidingUnteamed.push(i);
          } else {
            usedColors.add(s.colorIndex);
          }
        }
      });
      for (const i of collidingUnteamed) {
        const nextCol = pickFreeColorIndex(usedColors, palette, i);
        sk.seats[i].colorIndex = nextCol;
        usedColors.add(nextCol);
      }
      renderAll();
      return;
    }

    if (tool === 'balance') {
      if (sk.seats.length < 2 || maxTeams < 2) return;
      let active = teamsInUse(seatViews);
      if (active.length < 2) {
        const count = Math.min(sk.seats.length, Math.max(2, sk.teamsCount || 2), maxTeams);
        active = Array.from({ length: count }, (_, i) => i);
      }
      active = active.slice(0, Math.min(sk.seats.length, maxTeams));
      sk.teamsCount = Math.max(sk.teamsCount, active.length);
      const ratings = sk.seats.map((s) => skirmishSeatStrength(s.isAi, s.aiDifficulty));
      const current = sk.seats.map((s) => {
        const idx = active.indexOf(s.team);
        return idx >= 0 ? idx : null;
      });
      const split = balanceTeams(ratings, current, active.length);
      sk.seats.forEach((s, i) => {
        s.team = active[split[i]] ?? 0;
      });
      renderAll();
      return;
    }

    const presetRes = computePresetTeams(tool, seatViews, false, maxTeams);
    if (!presetRes.ok) return;
    const wasFfa = sk.teamsCount === 0;
    if (tool === 'free-for-all') {
      sk.teamsCount = 0;
      sk.seats.forEach((s) => {
        s.team = -1;
      });
    } else {
      const neededTeams =
        tool === 'players-vs-ai'
          ? 2
          : tool === 'ai-teams-2'
            ? 2
            : tool === 'ai-teams-3'
              ? 3
              : 4;
      const targetCount =
        wasFfa && tool !== 'players-vs-ai' && neededTeams < maxTeams
          ? neededTeams + 1
          : Math.max(sk.teamsCount, neededTeams);
      sk.teamsCount = Math.min(maxTeams, targetCount);
      sk.seats.forEach((s, i) => {
        const nextTeam = presetRes.teams[i];
        if (nextTeam !== null) {
          s.team = nextTeam;
        } else if (wasFfa && !s.isAi && neededTeams < sk.teamsCount) {
          s.team = neededTeams;
        } else if (s.team < 0) {
          s.team = 0;
        }
      });
    }
    renderAll();
  }

  function syncRoomAfterHostBulkEdit(): void {
    if (isTauriRuntime() && state.online.connected && state.online.room.inRoom && state.online.room.isHost) {
      void publishHostOptions(false);
    }
  }

  function applyRoomSeatAction(action: SeatActionId): void {
    const r = state.activeRoom;
    if (isTauriRuntime() && state.online.connected && state.online.room.inRoom && !state.online.room.isHost) {
      return;
    }
    const palette: ColorEntry[] = getRoomColorPalette().map((c) => ({ index: c.index, hex: c.hex }));

    if (action === 'close-all') {
      const open = Math.max(0, r.maxUsers - r.seats.length - r.closedSeats);
      const closable = Math.max(0, Math.min(open, r.seats.length + open - 2));
      if (closable === 0) return;
      r.closedSeats += closable;
      r.revision++;
      renderAll();
      syncRoomAfterHostBulkEdit();
      return;
    }

    if (action === 'open-closed') {
      if (r.closedSeats <= 0) return;
      r.closedSeats = 0;
      promoteRoomQueue();
      r.revision++;
      renderAll();
      syncRoomAfterHostBulkEdit();
      return;
    }

    if (action === 'remove-ai') {
      const before = r.seats.length;
      r.seats = r.seats.filter((s) => !s.isAi);
      if (r.seats.length === before) return;
      r.closedSeats = Math.min(r.closedSeats, Math.max(0, r.maxUsers - r.seats.length));
      promoteRoomQueue();
      r.revision++;
      renderAll();
      syncRoomAfterHostBulkEdit();
      return;
    }

    if (
      action === 'fill-easy' ||
      action === 'fill-normal' ||
      action === 'fill-hard' ||
      action === 'fill-vera' ||
      action === 'fill-random' ||
      action === 'add-4-ai' ||
      action === 'add-8-ai'
    ) {
      const modeDef = resolveOnlineGameMode(getActiveRoomMode().id, state.engine.liveProbeJson);
      if (!modeDef.allowsAi) return;
      const open = Math.max(0, r.maxUsers - r.seats.length - r.closedSeats);
      const toAdd = action === 'add-4-ai' ? Math.min(4, open) : action === 'add-8-ai' ? Math.min(8, open) : open;
      if (toAdd === 0) return;
      let nextNum = nextAiNumber(r.seats.map((s) => s.name));
      for (let i = 0; i < toAdd; i++) {
        const diff = fillDifficulty(action);
        const colorIdx = pickFreeColorIndex(
          r.seats.map((s) => s.colorIdx),
          palette,
          r.seats.length + 2
        );
        let team = 0;
        if (r.teamsCount > 0) {
          let bestTeam = 0;
          let bestCount = Infinity;
          for (let t = 0; t < r.teamsCount; t++) {
            const cnt = r.seats.filter((s) => s.team === t).length;
            if (cnt < bestCount) {
              bestCount = cnt;
              bestTeam = t;
            }
          }
          team = bestTeam;
        }
        r.seats.push({
          id: `ai-${Date.now()}-${i}-${nextNum}`,
          name: `VERA AI (#${nextNum})`,
          isHost: false,
          isMe: false,
          isAi: true,
          os: aiDifficultyToOs(diff),
          badge: 'AI',
          team,
          country: 'Random',
          colorIdx,
          start: 0,
          ready: true,
          aiDifficulty: diff,
        });
        nextNum++;
      }
      r.revision++;
      renderAll();
      syncRoomAfterHostBulkEdit();
    }
  }

  function applyRoomTeamTool(tool: TeamToolId): void {
    const r = state.activeRoom;
    if (isTauriRuntime() && state.online.connected && state.online.room.inRoom && !state.online.room.isHost) {
      return;
    }
    if (tool === 'balance') {
      balanceTeamsByOs();
      return;
    }
    if (tool === 'starts') {
      applyTeamStarts();
      return;
    }
    if (tool === 'colors') {
      applyTeamColors();
      return;
    }

    const mode = getActiveRoomMode();
    const maxTeams = 15;
    const seatViews: TeamSeatView[] = r.seats.map((s) => ({
      isAi: s.isAi,
      team: r.teamsCount > 0 ? s.team : -1,
    }));
    const presetRes = computePresetTeams(tool, seatViews, mode.must_ally, maxTeams);
    if (!presetRes.ok) return;

    const wasFfa = r.teamsCount === 0;
    if (tool === 'free-for-all') {
      r.teamsCount = 0;
      r.gameModeId = 2;
      r.modeId = 2;
      r.mode = 'FFA';
      state.online.room.localMapProbe = null;
      state.online.room.localMapProbeModeId = null;
      r.seats.forEach((s) => {
        s.team = 0;
      });
    } else {
      const neededTeams =
        tool === 'players-vs-ai'
          ? 2
          : tool === 'ai-teams-2'
            ? 2
            : tool === 'ai-teams-3'
              ? 3
              : 4;
      const hasHumans = r.seats.some((s) => !s.isAi);
      const targetTeamCount =
        wasFfa && tool !== 'players-vs-ai' && hasHumans && neededTeams < maxTeams
          ? neededTeams + 1
          : Math.max(r.teamsCount, neededTeams);
      r.teamsCount = Math.min(maxTeams, targetTeamCount);
      if (r.mode === 'FFA' || r.gameModeId === 2 || r.modeId === 2) {
        r.gameModeId = 1;
        r.modeId = 1;
        r.mode = 'Battle';
        state.online.room.localMapProbe = null;
        state.online.room.localMapProbeModeId = null;
      }
      r.seats.forEach((s, i) => {
        const nextTeam = presetRes.teams[i];
        if (nextTeam !== null && nextTeam >= 0) {
          s.team = nextTeam;
        } else if (wasFfa && !s.isAi && neededTeams < r.teamsCount) {
          s.team = neededTeams;
        } else if (s.team < 0 || s.team >= r.teamsCount) {
          s.team = 0;
        }
      });
    }
    r.revision++;
    renderAll();
    syncRoomAfterHostBulkEdit();
  }

  let modCatalogSeq = 0;
  async function refreshMods(): Promise<void> {
    if (!isTauriRuntime()) return;
    const bin = state.engine.veraBin;
    const seq = ++modCatalogSeq;
    try {
      const mods = await listLocalMods(bin);
      if (seq !== modCatalogSeq || bin !== state.engine.veraBin || !mods) return;
      if (JSON.stringify(mods) === JSON.stringify(state.localMods)) return;
      state.localMods = mods;
      renderAll();
    } catch (err) {
      if (seq === modCatalogSeq && state.subTab === 'mods') showToast(String(err), 'warning');
    }
  }

  async function refreshLocalCatalogs(): Promise<void> {
    if (!isTauriRuntime()) return;
    state.hdPreviewFailed.clear();
    state.mapCardInspected.clear();
    const [mapsCat, replaysCat] = await Promise.all([
      listLocalMaps(state.engine.veraBin, state.engine.ra2Dir, state.engine.customMapsDir).catch(() => null),
      listLocalReplays(state.engine.veraBin).catch(() => null),
      refreshMods(),
    ]);
    if (mapsCat) {
      state.localMaps = mapsCat.maps;
      state.localMapsDirs = mapsCat.dirsScanned;
      if (!state.skirmish.mapPath && mapsCat.maps.length > 0) {
        // Prefer a verified two-start battle map over loose missions or test maps.
        // A featured name alone can also match an oversized custom variant.
        const seats = Math.max(2, state.skirmish.seats.length);
        const featured = findMatchingLocalMapForFeatured('heck');
        const fits = mapsCat.maps.filter(map => map.maxPlayers >= seats);
        const preferredDefault = fits.find(map => map.maxPlayers === 2 && map.quickMatchEligible)
          ?? (featured && featured.maxPlayers >= seats && featured.maxPlayers <= 8 ? featured : null)
          ?? fits.find(map => map.maxPlayers <= 4) ?? fits.find(map => map.maxPlayers <= 8)
          ?? fits[0] ?? mapsCat.maps[0];
        setSkirmishMapPath(preferredDefault.path);
      } else if (state.skirmish.mapPath) {
        setSkirmishMapPath(state.skirmish.mapPath);
      }
      const roomLocal =
        state.online.room.localMapPath || findMatchingLocalMapForFeatured(state.activeRoom.mapId)?.path || null;
      if (roomLocal) ensureHdPreview(roomLocal, true);
      if (state.skirmish.mapPath) ensureHdPreview(state.skirmish.mapPath, false);
      refreshCachedHdMapPaths(true);
    }
    if (replaysCat) {
      state.localReplays = replaysCat.replays;
    }
    renderAll();
  }

  let activeEngineProbeSeq = 0;
  let activeEngineProbePromise: Promise<void> | null = null;
  let skirmishRulesNeedRefresh = false;

  async function ensureQuickMatchProbeReady(): Promise<void> {
    if (state.engine.liveProbeJson || !state.engine.veraBin || !isTauriRuntime() || state.user.activeMod) {
      return;
    }
    while (
      !state.engine.liveProbeJson &&
      state.engine.probing &&
      activeEngineProbePromise &&
      !state.user.activeMod
    ) {
      await activeEngineProbePromise;
    }
    if (state.engine.liveProbeJson || !state.engine.veraBin || !isTauriRuntime() || state.user.activeMod) {
      return;
    }
    const seq = activeEngineProbeSeq;
    const target = captureProbeTarget(state);
    try {
      const probe = await runVeraProbe(state.engine.veraBin, target.ra2Dir, null, null, state.lang);
      if (seq === activeEngineProbeSeq && target.isCurrent()) {
        state.engine.liveProbeJson = probe;
        if (typeof probe.version === 'string' && !state.engine.versionStr) {
          state.engine.versionStr = probe.version;
        }
      }
    } catch {
      // Fall back gracefully if the engine binary cannot be probed right now.
    }
  }

  function canChangeMod(): boolean {
    const room = state.online.room;
    return !state.engine.running && !(room.inRoom && (room.isQuickMatch || room.startPending || room.activeMatchId));
  }

  function activateMod(folder: string | null): void {
    state.user.activeMod = folder;
    state.user.originalGame = folder === null;
    state.campaign.search = '';
    state.engine.modError = undefined;
  }

  async function selectMod(folder: string | null): Promise<void> {
    if (!canChangeMod()) return;
    if (!isTauriRuntime()) {
      activateMod(folder);
      deps.onModChanged();
      renderAll();
    } else if (!state.engine.veraBin) {
      openAccountModal('install');
    } else {
      await refreshEngineProbe(false, folder);
    }
  }

  async function refreshEngineProbe(silent = false, selection?: string | null): Promise<void> {
    if (!state.engine.veraBin || !isTauriRuntime()) {
      forgetMatchDefaults();
      activeEngineProbeSeq += 1;
      activeEngineProbePromise = null;
      state.engine.checkingMod = undefined;
      const wasProbing = state.engine.probing;
      state.engine.probing = false;
      if (wasProbing) {
        renderAll();
      }
      if (!silent) {
        showToast(
          L(
            'Configure your vera20k binary in Settings to run a live --probe',
            '请先在“设置”中指定 vera20k 可执行文件以运行实时 --probe',
            'Bitte zuerst die vera20k-Programmdatei in den Einstellungen angeben, um --probe auszuführen',
            'กรุณาระบุไฟล์ vera20k ในตั้งค่าเพื่อรัน --probe สด',
            'Hãy chọn tệp vera20k trong Cài đặt để chạy --probe trực tiếp'
          ),
          'warning'
        );
      }
      return;
    }
    const seq = ++activeEngineProbeSeq;
    const target = captureProbeTarget(state);
    const probeBin = state.engine.veraBin;
    const requested = selection === undefined ? target.activeMod : selection;
    const probeLang = state.lang;
    // A candidate is not the selected options target until it passes.
    let defaultsRead = selection === undefined ? loadMatchDefaults(!silent) : Promise.resolve();
    const run = (async () => {
      state.engine.probing = true;
      state.engine.checkingMod = selection;
      renderAll();
      try {
        if ((!silent && selection === undefined) || !state.engine.versionStr) {
          const ver = await queryVeraVersion(probeBin).catch(() => null);
          if (seq !== activeEngineProbeSeq || !target.isCurrent()) return;
          if (ver && typeof ver.version === 'string') {
            state.engine.versionStr = ver.version;
          }
        }
        const probe = await runVeraProbe(
          probeBin,
          target.ra2Dir,
          requested,
          null,
          probeLang
        );
        if (seq !== activeEngineProbeSeq || !target.isCurrent()) return;
        // Keep the working choice and its rules until the replacement loads.
        // Older engines omit countries. An explicitly empty list cannot
        // resolve even the first seat when the scenario loads.
        if (requested && probe.countries?.length === 0) {
          throw new Error(playText('noModCountries'));
        }
        if (requested && probe.rules_parts?.settings?.mod === null) {
          throw new Error(`${playText('checkFailed')} · ${playText('mods')}`);
        }
        if (selection !== undefined) {
          if (!canChangeMod()) return;
          activateMod(selection);
          defaultsRead = loadMatchDefaults(true);
        }
        state.engine.liveProbeJson = probe;
        state.engine.modError = undefined;
        skirmishRulesNeedRefresh = false;
        if (typeof probe.version === 'string') {
          state.engine.versionStr = probe.version;
        }
        const camps = getProbeCampaigns();
        const groups = buildCampaignUiGroups(camps, {
          alliedTag: tr().campaign.alliedTag,
          sovietTag: tr().campaign.sovietTag,
          lang: state.lang,
        });
        if (probe.campaigns?.length && groups.length > 0) {
          const matchedGroup =
            groups.find((g) => g.id === state.campaign.selectedCampaignId) ||
            groups.find((g) =>
              g.missions.some(
                (m) =>
                  m.sourceCampaignId === state.campaign.selectedCampaignId ||
                  m.scenario === state.campaign.selectedScenario
              )
            );
          if (!matchedGroup) {
            state.campaign.selectedCampaignId = groups[0].id;
            state.campaign.selectedScenario = groups[0].missions[0]?.scenario || 'ALL01UMD.MAP';
            state.campaign.search = '';
          } else {
            state.campaign.selectedCampaignId = matchedGroup.id;
            if (!matchedGroup.missions.some((m) => m.scenario === state.campaign.selectedScenario)) {
              state.campaign.selectedScenario = matchedGroup.missions[0]?.scenario || 'ALL01UMD.MAP';
            }
          }
        }
        if (selection !== undefined) {
          void persistConfig();
          deps.onModChanged();
        } else if (!silent) {
          showToast(
            L(
              'Live vera20k --probe completed',
              'vera20k --probe 实时校验完成',
              'Live vera20k --probe abgeschlossen',
              'ตรวจสอบ vera20k --probe เสร็จสมบูรณ์',
              'Hoàn tất kiểm tra vera20k --probe'
            ),
            'success'
          );
        }
      } catch (err) {
        if (seq !== activeEngineProbeSeq || !target.isCurrent()) return;
        if (requested && requested === target.activeMod) {
          state.engine.modError = String(err);
          state.engine.liveProbeJson = null;
          skirmishRulesNeedRefresh = true;
        }
        if (!silent) showToast(String(err), 'warning');
      } finally {
        await defaultsRead;
        if (seq === activeEngineProbeSeq) {
          activeEngineProbePromise = null;
          state.engine.probing = false;
          state.engine.checkingMod = undefined;
          renderAll();
        }
      }
    })();
    activeEngineProbePromise = run;
    return run;
  }

  // Keep the country and mode lists available during a refresh, but never
  // reuse a rejected agreement if the probe fails or is superseded.
  async function ensureSkirmishRulesReady(invalidate = false): Promise<boolean> {
    if (state.engine.checkingMod !== undefined || state.engine.importingMod) return false;
    const target = captureProbeTarget(state);
    if (target.activeMod && isTauriRuntime() && !state.engine.probing) invalidate = true;
    if (invalidate) skirmishRulesNeedRefresh = true;
    if (invalidate || (skirmishRulesNeedRefresh && !state.engine.probing)) {
      await refreshEngineProbe(true);
    }
    while (state.engine.probing && activeEngineProbePromise) {
      await activeEngineProbePromise;
    }
    return target.isCurrent() && !skirmishRulesNeedRefresh &&
      (!target.activeMod || !isTauriRuntime() || !!state.engine.liveProbeJson);
  }

  function buildAchievementEvalContext(): AchievementEvalContext {
    const live = isLiveOnline();
    const connected = state.online.connected;
    const isGuestLive = live && connected && state.user.isGuest;
    const prof = live && connected && !isGuestLive ? state.online.myProfile : null;
    const selfLadder =
      live && connected && !isGuestLive && state.online.nickname
        ? lookupLadderEntry(state.online.nickname)
        : null;

    const onlineWins = live
      ? connected && !isGuestLive
        ? prof?.wins ?? selfLadder?.wins ?? 0
        : 0
      : state.user.wins;
    const onlineOs = live
      ? connected && !isGuestLive
        ? prof?.os ?? (selfLadder && (selfLadder.os > 0 || selfLadder.rank > 0) ? selfLadder.os : null)
        : null
      : state.user.os;

    const onlineAccountKey =
      live && connected && !isGuestLive && state.online.nickname
        ? `${state.online.lobbyUrl}::${state.online.nickname.toLowerCase()}`
        : null;

    return {
      campaignMedals: state.campaign.medals,
      favoriteMapCount: state.favoriteMaps.length,
      rmgHistoryCount: state.rmgHistory.length,
      onlineWins,
      onlineOs,
      onlineAccountKey,
      allowPersistOnline: Boolean(onlineAccountKey && (prof || selfLadder)),
    };
  }

  function getEvaluatedAchievements(): {
    items: EvaluatedAchievement[];
    summary: AchievementSummary;
  } {
    const ctx = buildAchievementEvalContext();
    const items = evaluateAchievements(state.achievements.record, ctx);
    const summary = summarizeAchievements(items, state.achievements.record, state.campaign.medals);
    return { items, summary };
  }

  function notifyUnlockedAchievements(newlyUnlocked: readonly EvaluatedAchievement[]): void {
    if (newlyUnlocked.length === 0) return;
    if (newlyUnlocked.length === 1) {
      const b = newlyUnlocked[0];
      showToast(
        `★ ${L('Badge Unlocked', '解锁成就徽章', 'Abzeichen freigeschaltet', 'ปลดล็อกเหรียญตรา', 'Mở khóa Huy hiệu')}: ${achievementName(b.def, state.lang)}`,
        'success'
      );
      return;
    }
    const names = newlyUnlocked
      .slice(0, 2)
      .map((b) => achievementName(b.def, state.lang))
      .join(', ');
    const extra = newlyUnlocked.length > 2 ? ` +${newlyUnlocked.length - 2}` : '';
    showToast(
      `★ ${L(
        `${newlyUnlocked.length} Badges Unlocked`,
        `解锁 ${newlyUnlocked.length} 枚徽章`,
        `${newlyUnlocked.length} Abzeichen freigeschaltet`,
        `ปลดล็อก ${newlyUnlocked.length} เหรียญตรา`,
        `Mở khóa ${newlyUnlocked.length} Huy hiệu`
      )}: ${names}${extra}`,
      'success'
    );
  }

  function syncAchievementsNow(opts: { notify?: boolean } = {}): EvaluatedAchievement[] {
    const ctx = buildAchievementEvalContext();
    const res = syncAchievementUnlocks(state.achievements.record, ctx);
    if (res.changed) {
      state.achievements.record = res.record;
    }
    if (opts.notify && res.newlyUnlocked.length > 0) {
      notifyUnlockedAchievements(res.newlyUnlocked);
    }
    return res.newlyUnlocked;
  }

  function getPostMatchContext(ev: EngineExitEvent, launch: LastLaunchMeta | null): PostMatchContext {
    const probe = state.engine.liveProbeJson;
    const rulesDigest = ev.mode === 'skirmish'
      ? launch?.expectedRulesDigest ?? null
      : probe?.rules_digest ?? null;
    return {
      get lang() {
        return state.lang;
      },
      isTauri: isTauriRuntime(),
      veraBin: state.engine.veraBin,
      veraDataDir: state.engine.veraDataDir,
      versionStr: state.engine.versionStr,
      rulesDigest,
      openModal,
      closeModal,
      showToast,
      onWatchReplay: (replayPath: string) => {
        void triggerRealReplayLaunch(replayPath);
      },
      onRematch: (meta: LastLaunchMeta) => {
        if (meta.mode === 'campaign' && meta.campaignScenario) {
          void triggerRealCampaignLaunch(
            meta.campaignScenario,
            meta.campaignDifficulty ?? campaignDifficulty(),
            meta.mapName,
            meta
          );
        } else {
          void triggerRealSkirmishLaunch(meta);
        }
      },
      onOpenFolder: async (path: string, createDir = false) => {
        try {
          await openInFileManager(path, createDir);
        } catch (err) {
          showToast(String(err), 'warning');
        }
      },
      onExportDiagZip: async (ev: EngineExitEvent) => {
        const stamp = new Date().toISOString().replace(/[:.]/g, '-').slice(0, 19);
        const destPath = await pickSaveDiagZipDialog(`vera20k-diag-${stamp}.zip`).catch(() => null);
        if (destPath === null) return null;
        return exportDiagnosticsZip({
          pid: ev.pid,
          veraBin: state.engine.veraBin,
          runDir: ev.runDir,
          destPath,
          exitSummary: ev,
          probeSummary: probe
            ? {
                version: probe.version,
                rules_digest: rulesDigest,
                build_identity: probe.build_identity,
              }
            : null,
        });
      },
      onOpenBadges: (badgeId?: string) => {
        if (badgeId) state.achievements.selectedId = badgeId;
        setTopSection('library', 'badges');
      },
    };
  }

  function handleEngineExit(ev: EngineExitEvent): void {
    const startedEpochMs = state.engine.running?.startedEpochMs;
    state.engine.running = null;
    // Game Options may have been explicitly edited in the game.
    void loadMatchDefaults(true).then(() => {
      if (!state.engine.probing && currentDefaults()) renderAll();
    });
    state.engine.handoffPhase = null;
    state.engine.lastExit = ev;
    const launchMeta = state.engine.lastLaunchMeta;
    syncEarthBackdropState();
    syncMenuMusicState();
    const eu = tr().engineUi;
    const completed = [0, 10, 11, 12, 13].includes(ev.exitCode) && ev.result !== 'failed';
    let newlyUnlockedBadges: EvaluatedAchievement[] = [];
    if (ev.result === 'cancelled') {
      showToast(L('VERA20k stopped', '已停止 VERA20k 进程', 'VERA20k beendet', 'หยุดโปรเซส VERA20k แล้ว', 'Đã dừng VERA20k'), 'info');
    } else if (completed) {
      const labelMap: Record<string, string> = {
        won: eu.resultWon,
        lost: eu.resultLost,
        draw: eu.resultDraw,
        quit: eu.resultQuit,
      };
      const resLabel = labelMap[ev.result] || ev.result;
      const dur = ev.durationSeconds > 0 ? ` · ${Math.round(ev.durationSeconds)}s` : '';
      if (
        ev.mode === 'campaign' &&
        ev.result === 'won' &&
        launchMeta?.mode === 'campaign' &&
        launchMeta.campaignScenario
      ) {
        state.campaign.medals = saveCampaignMedal(
          state.campaign.medals,
          launchMeta.campaignScenario,
          launchMeta.campaignDifficulty ?? campaignDifficulty()
        );
        state.achievements.record = recordCampaignVictory(state.achievements.record, {
          durationSeconds: ev.durationSeconds,
        });
        saveAchievementRecord(state.achievements.record);
        newlyUnlockedBadges = syncAchievementsNow({ notify: false });
      } else if (ev.mode === 'skirmish' && ev.result === 'won') {
        state.achievements.record = recordSkirmishVictory(state.achievements.record, {
          mapPath: launchMeta?.mapPath,
          mapName: launchMeta?.mapName || ev.label,
          durationSeconds: ev.durationSeconds,
          enemyAiCount: launchMeta?.enemyAiCount,
          enemyBrutalCount: launchMeta?.enemyBrutalCount,
          superweapons: launchMeta?.superweapons,
        });
        saveAchievementRecord(state.achievements.record);
        newlyUnlockedBadges = syncAchievementsNow({ notify: false });
      } else if (ev.mode === 'online' && ev.result === 'won') {
        const nextRec = recordOnlineVictory(state.achievements.record, {
          durationSeconds: ev.durationSeconds,
        });
        if (nextRec !== state.achievements.record) {
          state.achievements.record = nextRec;
          saveAchievementRecord(state.achievements.record);
          newlyUnlockedBadges = syncAchievementsNow({ notify: false });
        }
      }
      showToast(
        ev.canReturn
          ? L(
              'You left the match. The computer plays your base until you reconnect.',
              '你已离开对局。在你重连之前，由电脑操作你的基地。',
              'Du hast das Match verlassen. Der Computer spielt deine Basis, bis du dich wieder verbindest.',
              'คุณออกจากแมตช์แล้ว คอมพิวเตอร์จะเล่นฐานของคุณจนกว่าคุณจะเชื่อมต่อกลับ',
              'Bạn đã rời trận. Máy chơi căn cứ của bạn cho đến khi bạn kết nối lại.'
            )
          : `${ev.label} — ${resLabel}${dur}`,
        ev.result === 'won' ? 'success' : 'info'
      );
      if (newlyUnlockedBadges.length > 0) {
        notifyUnlockedAchievements(newlyUnlockedBadges);
      }
    } else {
      const ctx = getPostMatchContext(ev, launchMeta);
      if (ev.mode === 'skirmish' && ev.failure === 'rules_mismatch') {
        showToast(eu.skirmishRulesMismatch, 'warning');
        openEnhancedExitDiagModal(ev, ctx, ensureSkirmishRulesReady(true));
      } else {
        showToast(`${eu.resultFailed}: ${ev.reason || `exit ${ev.exitCode}`}`, 'warning');
        openEnhancedExitDiagModal(ev, ctx);
      }
    }
    renderAll();
    const isOnlinePlayerExit = ev.mode === 'online' && !ev.watch;
    if (isOnlinePlayerExit) {
      const hadActiveMatch = Boolean(state.online.room.activeMatchId);
      const startRejected = hadActiveMatch && state.online.room.rejectedMatchId === state.online.room.activeMatchId;
      state.online.room.activeMatchId = state.online.room.rejectedMatchId = null;
      if (hadActiveMatch) {
        const cleanlyFinished =
          ev.result === 'won' ||
          ev.result === 'lost' ||
          ev.result === 'draw' ||
          (ev.result === 'quit' && ev.exitCode === 0);
        // A restart restores the match type without opening a room.
        const qmFinishedOrDisconnected =
          state.online.room.isQuickMatch &&
          (cleanlyFinished || startRejected || ev.result === 'disconnected');
        const prevResumable = state.online.resumableMatch;
        const offerReconnect = () =>
          showToast(
            L(
              'Match exited abnormally — click "Reconnect to Match" to resume',
              '对局意外中断 — 可点击「重连对局」恢复比赛',
              'Match unerwartet beendet — klicke „Wiederverbinden“, um fortzusetzen',
              'แมตช์หลุดผิดปกติ — คลิก "เชื่อมต่อกลับเข้าแมตช์" เพื่อเล่นต่อ',
              'Trận đấu thoát bất thường — nhấn "Kết nối lại trận" để tiếp tục'
            ),
            'warning'
          );
        // A game that closed before play began leaves the others waiting for it.
        // A crash reports no frames or play time, so go by the clock.
        const ranSeconds = startedEpochMs ? (Date.now() - startedEpochMs) / 1000 : Infinity;
        const unstarted =
          !cleanlyFinished && !ev.canReturn && Boolean(prevResumable) && !prevResumable?.pingsConfirmed &&
          !ev.frames && ranSeconds >= 0 && ranSeconds <= CONNECTION_WINDOW_SECONDS;
        // The game's own record is what a player who left for now comes back by.
        if (cleanlyFinished || ev.canReturn) {
          state.online.resumableMatch = null;
        } else if (prevResumable && unstarted) {
          void abandonUnstartedMatch(prevResumable.matchId).then((abandoned) => {
            if (abandoned || state.online.resumableMatch !== prevResumable) return;
            offerReconnect();
            if (qmFinishedOrDisconnected) leaveQuickMatchRoom(prevResumable);
          });
        } else if (prevResumable) {
          offerReconnect();
        }
        if (qmFinishedOrDisconnected && !unstarted) leaveQuickMatchRoom(prevResumable);
      }
      if (state.online.connected) {
        if (!state.user.isGuest) {
          state.online.myProfileLoadedFor = null;
          if (state.subTab === 'profile' || state.subTab === 'badges') {
            void ensureMyProfileLoaded(true);
          }
        }
        void refreshLobbySnapshot()
          .then((snap) => applyLobbySnapshot(snap))
          .catch(() => {});
      }
    }
    state.engine.lastLaunchMeta = null;
    // The game menu can save new rules while the launcher is in the background.
    if (ev.mode === 'direct') void ensureSkirmishRulesReady(true);
    void listLocalReplays(state.engine.veraBin)
      .then((cat) => {
        if (cat) {
          state.localReplays = cat.replays;
          renderAll();
        }
        if (
          completed &&
          ev.result !== 'cancelled' &&
          (ev.mode === 'skirmish' || ev.mode === 'campaign') &&
          !state.engine.running &&
          document.getElementById('modal-root')?.classList.contains('hidden')
        ) {
          const cutoff = (launchMeta?.startedEpochMs ?? Date.now() - 60000) - 2000;
          const latestReplay =
            state.localReplays.find((r) => r.playable && r.modifiedEpochMs >= cutoff) || null;
          openPostMatchModal(ev, launchMeta, latestReplay, getPostMatchContext(ev, launchMeta), newlyUnlockedBadges);
        }
      })
      .catch(() => {});
  }

  async function triggerRealCampaignLaunch(
    scenario: string,
    difficulty: number | null,
    missionTitle?: string,
    rematch?: LastLaunchMeta
  ): Promise<void> {
    if (!(await ensureSkirmishRulesReady())) {
      showToast(state.engine.modError || tr().engineUi.skirmishRulesRefreshFailed, 'warning');
      return;
    }
    const flavor = getMissionFlavor(scenario);
    const displayName = resolveLocalizedMissionName(
      { scenario, name: missionTitle || '' },
      flavor,
      state.lang
    );
    if (isTauriRuntime() && state.engine.veraBin && state.engine.ra2Dir) {
      try {
        await loadMatchDefaults();
        const effectiveDifficulty = difficulty ?? campaignDifficulty();
        const gameSpeed = rematch?.gameSpeed ?? campaignSpeed();
        const cheats = rematch?.offlineCheats ?? offlineCheats('campaign');
        const res = await launchCampaign({
          veraBin: state.engine.veraBin,
          ra2Dir: state.engine.ra2Dir,
          scenario,
          difficulty: effectiveDifficulty,
          gameSpeed,
          offlineCheats: cheats,
          modFolder: state.user.activeMod,
        });
        state.engine.lastLaunchMeta = {
          mode: 'campaign',
          mapName: displayName,
          campaignScenario: scenario,
          campaignDifficulty: effectiveDifficulty,
          gameSpeed,
          offlineCheats: cheats,
          modFolder: state.user.activeMod,
          startedEpochMs: Date.now(),
        };
        showToast(
          L(
            `Launched VERA20k Campaign ${displayName} (PID ${res.pid})`,
            `已启动 VERA20k 战役 ${displayName} (PID ${res.pid})`,
            `VERA20k-Kampagne ${displayName} gestartet (PID ${res.pid})`,
            `เริ่มแคมเปญ VERA20k ${displayName} แล้ว (PID ${res.pid})`,
            `Đã khởi chạy Chiến dịch VERA20k ${displayName} (PID ${res.pid})`
          ),
          'success'
        );
        return;
      } catch (err) {
        showToast(String(err), 'warning');
        return;
      }
    }
    showToast(
      L(
        `Configure vera20k & ra2_dir in Settings to launch ${displayName}`,
        `请先在设置中配置 vera20k 与 ra2_dir（当前目标：${displayName}）`,
        `vera20k & ra2_dir in den Einstellungen konfigurieren, um ${displayName} zu starten`,
        `กรุณาตั้งค่า vera20k และ ra2_dir ในตั้งค่าเพื่อเริ่ม ${displayName}`,
        `Hãy cấu hình vera20k & ra2_dir trong Cài đặt để chạy ${displayName}`
      ),
      'info'
    );
    openAccountModal();
  }

  async function triggerRealSkirmishLaunch(rematch?: LastLaunchMeta): Promise<void> {
    if (!(await ensureSkirmishRulesReady())) {
      showToast(state.engine.modError || tr().engineUi.skirmishRulesRefreshFailed, 'warning');
      return;
    }
    if (!isTauriRuntime() || !state.engine.veraBin || !state.engine.ra2Dir) {
      showToast(
        L(
          'Configure vera20k executable & ra2_dir in Settings first',
          '请先在设置中配置 vera20k 程序与原版游戏目录',
          'Bitte zuerst vera20k-Programmdatei & ra2_dir in den Einstellungen konfigurieren',
          'กรุณาตั้งค่าไฟล์โปรแกรม vera20k และ ra2_dir ในตั้งค่าก่อน',
          'Hãy cấu hình tệp vera20k & ra2_dir trong Cài đặt trước'
        ),
        'info'
      );
      openAccountModal();
      return;
    }
    const sk = state.skirmish;
    if (!sk.mapPath) {
      showToast(tr().engineUi.noMapSelected, 'warning');
      return;
    }
    if (!sk.seats.some((s) => s.isAi)) {
      showToast(tr().engineUi.needAiToLaunch, 'warning');
      return;
    }
    const selectedMap = state.localMaps.find((m) => m.path === sk.mapPath);
    clampSkirmishSeatsToMap(getSkirmishMapWaypoints(selectedMap));
    // Older engines only report network rules, which exclude offline settings
    // such as per-factory queues. Leave the optional check unset on those builds.
    const expectedRulesDigest =
      state.engine.liveProbeJson?.game_modes?.find((m) => m.id === sk.gameMode)?.offline_rules_digest ?? null;

    try {
      await loadMatchDefaults();
      const selectableIndices = getSelectableCountries().map((c) => c.index);
      if (!selectableIndices.length) {
        showToast(playText('noModCountries'), 'warning');
        return;
      }
      const sidePools = skirmishSidePools(state.engine.liveProbeJson?.countries);
      const countries: number[] = [];
      for (const seat of sk.seats) {
        const country = countryForSkirmishLaunch(seat.sideIndex, sidePools);
        if (country === null) {
          const player = seat.isAi ? seat.name : state.user.name;
          showToast(`${player} · ${tr().countries.RandomSideUnavailable}`, 'warning');
          return;
        }
        // A saved country may not exist in the new mod. Match the Random
        // entry shown by the picker, without rewriting the saved roster.
        countries.push(country >= 0 && !selectableIndices.includes(country) ? -1 : country);
      }
      const gameSpeed = rematch?.gameSpeed ?? skirmishSpeed();
      const cheats = rematch?.offlineCheats ?? offlineCheats('skirmish');
      const res = await launchSkirmish({
        veraBin: state.engine.veraBin,
        ra2Dir: state.engine.ra2Dir,
        mapPath: sk.mapPath,
        scenario: selectedMap?.name || selectedMap?.filename || 'Skirmish',
        playerName: state.user.name,
        gameMode: sk.gameMode,
        gameSpeed,
        offlineCheats: cheats,
        credits: sk.credits,
        unitCount: sk.unitCount,
        techLevel: sk.techLevel,
        shortGame: sk.shortGame,
        superweapons: sk.superweapons,
        mcvRepacks: sk.mcvRepacks,
        bases: sk.bases,
        crates: sk.crates,
        bridgeDestroy: sk.bridgeDestroy,
        buildOffAlly: sk.buildOffAlly,
        fogOfWar: sk.fogOfWar,
        multiEngineer: sk.multiEngineer,
        harvesterTruce: sk.harvesterTruce,
        alliesAllowed: sk.alliesAllowed,
        modFolder: state.user.activeMod,
        selectableCountryIndices: selectableIndices,
        expectedVersion: state.engine.liveProbeJson?.version ?? null,
        expectedRulesDigest,
        seats: sk.seats.map((s, i) => ({
          name: s.isAi ? s.name : state.user.name,
          isAi: s.isAi,
          sideIndex: countries[i],
          colorIndex: s.colorIndex,
          team: sk.gameMode === 2 ? -1 : s.team,
          start: s.start,
          aiDifficulty: s.aiDifficulty,
        })),
      });
      const playerSeat = sk.seats.find((s) => !s.isAi);
      const playerTeam = sk.gameMode === 2 ? -1 : (playerSeat?.team ?? -1);
      const enemyAiSeats = sk.seats.filter(
        (s) => s.isAi && (playerTeam < 0 || s.team < 0 || s.team !== playerTeam)
      );
      state.engine.lastLaunchMeta = {
        mode: 'skirmish',
        gameSpeed,
        offlineCheats: cheats,
        expectedRulesDigest,
        mapPath: sk.mapPath,
        mapName: selectedMap?.name || selectedMap?.filename || 'Skirmish',
        modFolder: state.user.activeMod,
        enemyAiCount: enemyAiSeats.length,
        enemyBrutalCount: enemyAiSeats.filter((s) => s.aiDifficulty === 0).length,
        superweapons: sk.superweapons,
        startedEpochMs: Date.now(),
      };
      recordRecentMap(sk.mapPath);
      showToast(
        L(
          `Launched Skirmish via vera20k -SPAWN (PID ${res.pid})`,
          `已通过 vera20k -SPAWN 启动遭遇战 (PID ${res.pid})`,
          `Gefecht über vera20k -SPAWN gestartet (PID ${res.pid})`,
          `เริ่มศึกประลองผ่าน vera20k -SPAWN แล้ว (PID ${res.pid})`,
          `Đã khởi chạy Giao tranh qua vera20k -SPAWN (PID ${res.pid})`
        ),
        'success'
      );
    } catch (err) {
      showToast(String(err), 'warning');
    }
  }

  async function triggerRealDirectLaunch(): Promise<void> {
    if (!(await ensureSkirmishRulesReady())) {
      showToast(state.engine.modError || tr().engineUi.skirmishRulesRefreshFailed, 'warning');
      return;
    }
    if (isTauriRuntime() && state.engine.veraBin && state.engine.ra2Dir) {
      try {
        state.engine.lastLaunchMeta = null;
        const res = await launchVeraDirect(
          state.engine.veraBin,
          state.engine.ra2Dir,
          state.user.activeMod
        );
        showToast(
          L(
            `Launched VERA20k directly (PID ${res.pid})`,
            `已直接启动 VERA20k (PID ${res.pid})`,
            `VERA20k direkt gestartet (PID ${res.pid})`,
            `เปิดเกม VERA20k โดยตรงแล้ว (PID ${res.pid})`,
            `Đã mở trực tiếp VERA20k (PID ${res.pid})`
          ),
          'success'
        );
        return;
      } catch (err) {
        showToast(String(err), 'warning');
        return;
      }
    }
    openAccountModal();
  }

  async function triggerRealReplayLaunch(replayPath: string): Promise<void> {
    if (!isTauriRuntime() || !state.engine.veraBin || !state.engine.ra2Dir) {
      showToast(
        L(
          'Configure vera20k & ra2_dir in Settings first',
          '请先在设置中配置 vera20k 与原版游戏目录',
          'Bitte zuerst vera20k & ra2_dir in den Einstellungen konfigurieren',
          'กรุณาตั้งค่า vera20k และโฟลเดอร์เกมในตั้งค่าก่อน',
          'Hãy cấu hình vera20k & thư mục game trong Cài đặt trước'
        ),
        'info'
      );
      openAccountModal();
      return;
    }
    if (state.engine.running) {
      showToast(
        L(
          'VERA20k is already running — close the active game before launching a replay.',
          'VERA20k 正在运行，请先关闭当前游戏再启动录像。',
          'VERA20k läuft bereits — schließe zuerst das laufende Spiel, bevor du ein Replay startest.',
          'VERA20k กำลังทำงานอยู่ — กรุณาปิดเกมที่เปิดอยู่ก่อนเล่นรีเพลย์',
          'VERA20k đang chạy — hãy đóng trò chơi hiện tại trước khi mở replay.'
        ),
        'warning'
      );
      return;
    }
    try {
      const res = await launchReplay(
        state.engine.veraBin, state.engine.ra2Dir, replayPath, state.engine.liveProbeJson?.replay_version,
      );
      state.engine.lastLaunchMeta = null;
      state.achievements.record = recordLauncherAchievementAction(
        state.achievements.record,
        'replay_watched'
      );
      saveAchievementRecord(state.achievements.record);
      syncAchievementsNow({ notify: true });
      showToast(
        L(
          `Launched replay in Observer mode (PID ${res.pid})`,
          `已以观战模式启动录像 (PID ${res.pid})`,
          `Replay im Zuschauermodus gestartet (PID ${res.pid})`,
          `เปิดรีเพลย์ในโหมดผู้สังเกตการณ์แล้ว (PID ${res.pid})`,
          `Đã mở replay ở chế độ Quan sát (PID ${res.pid})`
        ),
        'success'
      );
    } catch (err) {
      const mismatch = /^REPLAY_FORMAT:(\d+):(\d+)$/.exec(String(err));
      showToast(mismatch ? replayFormatMessage(Number(mismatch[1]), Number(mismatch[2])) : String(err), 'warning');
    }
  }

  return {
    addSkirmishAiToTeam,
    applySkirmishSeatAction,
    applySkirmishTeamTool,
    applyRoomSeatAction,
    applyRoomTeamTool,
    refreshLocalCatalogs,
    refreshMods,
    selectMod,
    canChangeMod,
    ensureQuickMatchProbeReady,
    ensureSkirmishRulesReady,
    refreshEngineProbe,
    buildAchievementEvalContext,
    getEvaluatedAchievements,
    notifyUnlockedAchievements,
    syncAchievementsNow,
    getPostMatchContext,
    handleEngineExit,
    triggerRealCampaignLaunch,
    triggerRealSkirmishLaunch,
    triggerRealDirectLaunch,
    triggerRealReplayLaunch,
  };
}
