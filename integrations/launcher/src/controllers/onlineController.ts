import { roomPreferences } from '../state/playPreferences';
import {
  cancelQuickMatchQueue,
  createLobbyRoom,
  downloadRoomMap,
  fetchLobbyLeaderboard,
  fetchLobbyPlayerProfile,
  fetchLobbyStats,
  fetchOnlineMapCatalog,
  fetchRememberedAccount,
  fetchRejoinOffer,
  forgetRejoin,
  rejoinSavedMatch,
  isTauriRuntime,
  joinLobbyRoom,
  joinPairedQuickMatch,
  launchOnlineMatch,
  probeRoomMap,
  refreshLobbySnapshot,
  resumeOnlineMatch,
  sendLobbyCommand,
  signInLobby,
  signOutLobby,
  translateLobbyText,
  uploadRoomMap,
  watchLiveMatch,
  type DeepLinkAction,
  type LobbyEventsPayload,
  type LobbySignInRequest,
  type LobbySnapshotEvent,
  type ProbeRoom,
  type RoomMapProbeResult,
  type SessionStatusEvent,
} from '../backend/tauriBridge';
import type { EvaluatedAchievement } from '../features/achievementBadges';
import {
  isWhisperOrMention,
  type AudioCueKind,
} from '../features/audioCues';
import { QUICK_MATCH_GAVE_WAY, selectQuickMatchLocalMaps } from '../features/liveHudAndQm';
import { openConfirmModal } from '../features/modals';
import {
  LOBBY_COLORS,
  OBSERVER_COLOR_INDEX,
  buildLaunchAiControllerFields,
  buildProtocolModeDescriptor,
  buildVeraChangesJson,
  classifyLobbyError,
  cloneAiSeatMetadata,
  computeStagingDigestHex,
  detectRoomEdition,
  extractAiSeatMetadataBySlot,
  extractPreservedHostRules,
  getLobbyColor,
  hasNewReleasePhrase,
  isSafeBareLogicalMapName,
  normalizeUpgradeCrateLimit,
  pickQuickMatchMapIndex,
  resolveOnlineGameModeForEdition,
  resolveQuickMatchPicks,
  seatCreditsFor,
} from '../features/onlineCompat';
import { badgeFromOs, badgeFromWolPoints } from '../features/rankBadges';
import { translateTargetCode } from '../features/rmgAndChat';
import type { SettingsTab } from '../features/settingsModal';
import {
  aiDifficultyToOs,
  aiDifficultyToWireName,
  byRoomRow,
  countStartsNeeded,
  pickFreeColorIndex,
  roomStartOwners,
  wireNameToAiDifficulty,
  type ColorEntry,
} from '../features/teamTools';
import {
  MAPS,
  STOCK_ROOM_MODES,
  getStockRoomModeById,
  type ChatMessage,
  type HostMapDraft,
  type QuickMatchPairing,
  type ResumableMatchInfo,
  type RoomSeat,
} from '../state/catalog';
import { persistConfig, recordRecentMap } from '../state/persistence';
import { allParticipantsReady, participantReadiness, resetRoomReports, withoutNotices } from '../features/roomReadiness';
import { createRoomNotices } from '../features/roomNotices';
import { playText } from '../features/playText';
import {
  L,
  getActiveRoomMode,
  hasActiveRoom,
  isLiveOnline,
  mapText,
  state,
  tr,
} from '../state/store';
import { formatTimeFromEpoch, showToast } from '../ui/dom';
import {
  CHANNEL_KEYED,
  badgeNameFromIndex,
  clearLiveRoomState,
  countryIndexToLabel,
  countryLabelToIndex,
  getRoomColorPalette,
  getSelectableCountries,
  guessFeaturedMapId,
  isCountryBannedInRoom,
  isGenericRosterPlaceholder,
  lobbyHostLabel,
  lookupLadderEntry,
  profileRuntime,
  resetLiveUserLadderStats,
  resetOnlineLadderAndProfileState,
  resolveDefaultRoomMapPath,
  setLadderEntry,
  speedCodeToLabel,
  speedLabelToCode,
} from '../ui/rosterAndLobbyFormat';
import type { OnlineAuthTab } from '../views/modals/authAndPlayerModals';
import { closeModal, isModalOpen, openModal } from '../views/modals/modalHost';

export interface LiveTickDirtyFlags {
  roomLiveDirty?: boolean;
  qmLiveDirty?: boolean;
  ladderRatingsDirty?: boolean;
  chatDirty?: boolean;
  membersDirty?: boolean;
  snapshotDirty?: boolean;
}

export interface OnlineControllerDeps {
  renderAll: () => void;
  renderChrome: () => void;
  applyLiveTickDomPatches: (flags: LiveTickDirtyFlags) => void;
  patchChatMessageTranslation: (msg: ChatMessage) => void;
  openAccountModal: (initialTab?: SettingsTab) => void;
  openOnlineAuthModal: (initialTab?: OnlineAuthTab) => void;
  openCreateRoomModal: (opts?: { preselectedMap?: HostMapDraft | null }) => void;
  openJoinPasswordModal: (roomName: string, joined?: () => void) => void;
  getInstalledEngineVersionString: () => string | null;
  refreshUpdates: (silent?: boolean) => Promise<unknown>;
  ensureQuickMatchProbeReady: () => Promise<void>;
  ensureQuickMatchSearchTimerStarted: () => void;
  stopQuickMatchSearchTimer: () => void;
  leaveQuickMatchQueueIfActive: (notifyServer: boolean) => void;
  invalidatePendingBotTakeover: () => void;
  promoteRoomQueue: () => boolean;
  syncAchievementsNow: (opts?: { notify?: boolean }) => EvaluatedAchievement[];
  triggerLobbyCue: (kind: AudioCueKind, title?: string, body?: string, force?: boolean) => void;
  handleDeepLinkAction: (action: DeepLinkAction, replayed?: boolean) => Promise<void>;
}

const ONLINE_CATALOG_RETRY_COOLDOWN_MS = 30_000;

/** The room that the host's launcher opens for a match. */
const quickMatchRoomName = (match: QuickMatchPairing) => `${match.host.name}'s_game`;

export function createOnlineController(deps: OnlineControllerDeps) {
  const {
    renderAll,
    renderChrome,
    applyLiveTickDomPatches,
    patchChatMessageTranslation,
    openAccountModal,
    openOnlineAuthModal,
    openCreateRoomModal,
    openJoinPasswordModal,
    getInstalledEngineVersionString,
    refreshUpdates,
    ensureQuickMatchProbeReady,
    ensureQuickMatchSearchTimerStarted,
    stopQuickMatchSearchTimer,
    leaveQuickMatchQueueIfActive,
    invalidatePendingBotTakeover,
    promoteRoomQueue,
    syncAchievementsNow,
    triggerLobbyCue,
    handleDeepLinkAction,
  } = deps;

  let initialSnapshotSeq = 0;
  let pendingLeaderboard: { url: string; season: number | null } | null = null;
  let watchLaunchPending = false;
  let offerExpiry: ReturnType<typeof setTimeout> | undefined;

  function requestLadderForNames(names: string[]): void {
    const needed: string[] = [];
    const seen = new Set<string>();
    for (const raw of names) {
      const n = (raw || '').trim();
      if (!n || isGenericRosterPlaceholder(n)) continue;
      const lower = n.toLowerCase();
      if (seen.has(lower) || lookupLadderEntry(n) || state.online.ladderRequestedNames.has(lower)) continue;
      seen.add(lower);
      needed.push(n);
    }
    if (!needed.length) return;
    if (!state.online.connected) {
      for (const n of needed) {
        state.online.pendingLadderNames.add(n);
      }
      return;
    }
    for (const n of needed) {
      state.online.pendingLadderNames.delete(n);
      state.online.ladderRequestedNames.add(n.toLowerCase());
    }
    for (let i = 0; i < needed.length; i += 64) {
      const batch = needed.slice(i, i + 64);
      void sendLobbyCommand('ladder', { names: batch })
        .then((ev) => applyLobbyEvents(ev))
        .catch(() => {
          for (const n of batch) {
            state.online.ladderRequestedNames.delete(n.toLowerCase());
          }
        });
    }
  }

  function getOfficialQuickMatchMaps(): { file: string; name: string }[] {
    if (state.user.activeMod) return [];
    const raw = state.engine.liveProbeJson?.quick_match_maps;
    if (!Array.isArray(raw)) return [];
    const out: { file: string; name: string }[] = [];
    for (const item of raw) {
      if (!item || typeof item !== 'object') continue;
      const file = typeof item.file === 'string' ? item.file.trim() : '';
      if (!isSafeBareLogicalMapName(file)) continue;
      const name = typeof item.name === 'string' && item.name.trim() ? item.name.trim() : file;
      out.push({ file, name });
    }
    return out;
  }

  function hostRoster() {
    const r = state.activeRoom;
    const rm = state.online.room;
    const mode = getActiveRoomMode();
    const modeDef = resolveOnlineGameModeForEdition(mode.id, state.engine.liveProbeJson, rm.roomEdition);
    const humanSeats = r.seats.filter((s) => !s.isAi);
    const aiSeats = !rm.isQuickMatch && modeDef.allowsAi ? r.seats.filter((s) => s.isAi) : [];
    const teams = r.teamsCount >= 2 && mode.class !== 'FreeForAll' && mode.class !== 'Cooperative' && !rm.isQuickMatch;
    return { mode, modeDef, humanSeats, aiSeats, teams };
  }

  // Validate the seats that will actually be published. Spectators need rows,
  // shared human armies need one start, and each computer keeps its own army.
  function checkedHostMap(probe: RoomMapProbeResult | null): RoomMapProbeResult {
    if (onlineRoomModFolder() && getSelectableCountries().length === 0) {
      throw new Error(playText('noModCountries'));
    }
    if (
      !probe || probe !== state.online.room.localMapProbe ||
      !Number.isInteger(probe.byteLength) || probe.byteLength < 1 || probe.byteLength > 8 * 1024 * 1024 ||
      !Number.isInteger(probe.maxStartWaypoints) || probe.maxStartWaypoints < 1
    ) {
      // A later attempt must be able to reprobe the same selection.
      if (probe && probe === state.online.room.localMapProbe) state.online.room.localMapProbe = null;
      throw new Error(L(
        'Choose a valid map before sharing room settings.',
        '请先选择有效地图再同步房间设置。',
        'Wähle eine gültige Karte, um die Raumeinstellungen zu teilen.',
        'เลือกแผนที่ที่ถูกต้องก่อนแชร์การตั้งค่าห้อง',
        'Chọn bản đồ hợp lệ trước khi chia sẻ cài đặt phòng.'
      ));
    }
    const { mode, modeDef, humanSeats, aiSeats, teams } = hostRoster();
    const people = [...humanSeats, ...state.activeRoom.spectators];
    if (
      !people.length || people.length + aiSeats.length > 30 ||
      new Set(people.map((p) => p.name.toLowerCase())).size !== people.length
    ) {
      throw new Error(L(
        'Check the room roster. Players, computers and spectators share 30 seats.',
        '请检查房间名单。玩家、电脑和观众共用 30 个席位。',
        'Prüfe die Raumbelegung. Spieler, Computer und Zuschauer teilen sich 30 Plätze.',
        'ตรวจสอบรายชื่อในห้อง ผู้เล่น คอมพิวเตอร์ และผู้ชมใช้ที่นั่งร่วมกัน 30 ที่',
        'Kiểm tra danh sách phòng. Người chơi, máy và khán giả dùng chung 30 chỗ.'
      ));
    }
    const owners = roomStartOwners([...humanSeats, ...aiSeats], mode);
    const needed = teams && modeDef.allies_allowed
      ? countStartsNeeded(owners.map((s) => s.team))
      : owners.length;
    const capacity = Math.min(probe.maxStartWaypoints, 30);
    if (needed > capacity) throw new Error(tr().room.tooManyStarts(needed, capacity));
    return probe;
  }

  function roomCountry(label: string) {
    const index = isCountryBannedInRoom(label) ? -1 : countryLabelToIndex(label);
    return { country: Math.max(0, index), country_random: index < 0 };
  }

  function buildHostOptionsPayload(buildOpts?: { omitAutoReady?: boolean }): Record<string, unknown> {
    const r = state.activeRoom;
    const rm = state.online.room;
    const probe = rm.localMapProbe;
    const { mode, modeDef, humanSeats, aiSeats, teams } = hostRoster();
    const modeIsFfa = !modeDef.allies_allowed || r.teamsCount === 0;
    // launch.humans is in network source order. Compact its independent
    // raw rows without changing who leads a shared start.
    const humansByRow = [...humanSeats].sort(byRoomRow);
    const humanRows = new Map(humansByRow.map((seat, row) => [seat, row]));
    const allHumans = [
      ...humanSeats.map((s) => ({
        name: s.name,
        raw_slot_index: humanRows.get(s)!,
        role: { Player: { group: 0 } },
        slot: {
          color_index: s.colorIdx,
          color_random: Boolean(s.colorRandom),
          ...roomCountry(s.country),
          start_position: s.start > 0 ? { Position: s.start - 1 } : 'Auto',
          team: !modeIsFfa && r.teamsCount >= 2 && s.team >= 0 ? { Team: s.team } : 'None',
        },
      })),
      ...r.spectators.map((sp, i) => ({
        name: sp.name,
        raw_slot_index: Math.min(29, humanSeats.length + aiSeats.length + i),
        role: 'Observer',
        slot: {
          color_index: 8,
          color_random: false,
          country: 0,
          country_random: false,
          start_position: 'Auto',
          team: 'None',
        },
      })),
    ];

    const opponents = aiSeats.map((ai, i) => ({
      color_index: ai.colorIdx,
      color_random: Boolean(ai.colorRandom),
      ...roomCountry(ai.country),
      difficulty: aiDifficultyToWireName(ai.aiDifficulty),
      raw_slot_index: humanSeats.length + i,
      start_position: ai.start > 0 ? { Position: ai.start - 1 } : 'Auto',
      team: !modeIsFfa && r.teamsCount >= 2 && ai.team >= 0 ? { Team: ai.team } : 'None',
    }));

    const occupiedCount = humanSeats.length + opponents.length;
    // The engine keeps eight raw AI rows and extends them only as far
    // as the last AI, independent of how many people may join.
    const aiSlotCap = Math.max(8, opponents.length ? occupiedCount : 0);
    const aiSlots = Array.from({ length: aiSlotCap }, (_, idx) => ({
      slot_index: idx,
      valid: idx >= humanSeats.length && idx < occupiedCount,
    }));

    // Keep every controller in the network roster. Only the lowest seated
    // row on an explicit start constructs a House, in the engine's colour
    // order. Random players and observers keep independent entries.
    const claimedStarts = new Set<number>();
    const byRow = [...allHumans].sort((a, b) => a.raw_slot_index - b.raw_slot_index);
    const humanNodes = byRow.flatMap((human) => {
      const start = human.slot.start_position;
      if (mode.shared_start_positions && human.role !== 'Observer' && typeof start === 'object') {
        if (claimedStarts.has(start.Position)) return [];
        claimedStarts.add(start.Position);
      }
      return [{
        observer: human.role === 'Observer',
        priority: human.slot.color_index,
        source_order: human.raw_slot_index,
      }];
    }).sort((a, b) => a.priority - b.priority || a.source_order - b.source_order);

    const openCount = Math.max(0, r.maxUsers - occupiedCount - Math.max(0, r.closedSeats));
    const observersAllowed = mode.observers_allowed && r.allowSpectators;
    const vacancies = Array.from({ length: 30 }, (_, idx) => {
      if (idx < occupiedCount) return 'closed';
      if (idx < occupiedCount + openCount) return 'open';
      if (observersAllowed && idx === 29 && occupiedCount + openCount < 30) return 'observer';
      return 'closed';
    });

    const mapCap = probe?.maxStartWaypoints || (MAPS[r.mapId]?.capacity ?? 8);
    const sha = probe?.sourceSha256 || '0'.repeat(64);
    const eff = probe?.effectiveDigest || sha;
    const isOfficialMixMap = Boolean(!rm.localMapPath && rm.officialMapFileName);
    const prevHostMeta = (rm.hostOptions?.map_metadata || {}) as Record<string, unknown>;
    const prevLaunch = (rm.hostOptions?.launch || {}) as Record<string, unknown>;
    const prevOpts = (prevLaunch.options || {}) as Record<string, unknown>;
    const prevSelectedMap =
      typeof prevLaunch.selected_map_file === 'string' ? prevLaunch.selected_map_file.trim() : '';
    const prevOfficialMatches =
      isOfficialMixMap &&
      Boolean(
        prevSelectedMap &&
          rm.officialMapFileName &&
          prevSelectedMap.toLowerCase() === rm.officialMapFileName.toLowerCase()
      );
    const preservedOfficialDigest =
      prevOfficialMatches && typeof prevHostMeta.digest === 'string' && prevHostMeta.digest.trim()
        ? prevHostMeta.digest.trim()
        : '';
    const preservedOfficialDisplayName =
      prevOfficialMatches &&
      typeof prevHostMeta.display_name === 'string' &&
      prevHostMeta.display_name.trim()
        ? prevHostMeta.display_name.trim()
        : '';
    const probedOfficialDisplayName =
      isOfficialMixMap && rm.officialMapFileName
        ? getOfficialQuickMatchMaps().find(
            (m) => m.file.toLowerCase() === rm.officialMapFileName!.toLowerCase()
          )?.name || ''
        : '';
    const mapFileName = probe?.mapFileName || rm.officialMapFileName || MAPS[r.mapId]?.scenario || 'HECK.MAP';
    const mapDisplayName =
      preservedOfficialDisplayName || probedOfficialDisplayName || probe?.displayName || mapText(r.mapId).name;

    const opts: Record<string, unknown> = {
      ally_change_allowed: modeDef.allies_allowed && r.options.allyChangeAllowed,
      bases: mode.requires_bases ? true : r.options.bases,
      bridges_destroyable: r.options.bridgesDestroyable,
      build_off_ally: modeDef.allies_allowed && r.options.buildOffAlly,
      crates: r.options.crates,
      default_ai_difficulty:
        !rm.isQuickMatch &&
        typeof prevOpts.default_ai_difficulty === 'number' &&
        Number.isInteger(prevOpts.default_ai_difficulty)
          ? prevOpts.default_ai_difficulty
          : 1,
      fog_of_war: r.options.fogOfWar,
      game_speed: speedLabelToCode(r.options.speed),
      harvester_truce: r.options.harvesterTruce,
      mcv_redeploy: r.options.mcvRepacks,
      multi_engineer: r.options.multiEngineer,
      short_game: r.options.shortGame,
      shroud: !rm.isQuickMatch && typeof prevOpts.shroud === 'boolean' ? prevOpts.shroud : true,
      starting_credits: r.options.credits,
      super_weapons: r.options.superweapons,
      tech_level: r.options.techLevel,
      tiberium_grows:
        !rm.isQuickMatch && typeof prevOpts.tiberium_grows === 'boolean' ? prevOpts.tiberium_grows : true,
      unit_count: r.options.unitCount,
    };
    if (teams) {
      opts.teams = Math.min(15, r.teamsCount);
    }
    if (!rm.isQuickMatch) {
      if (mode.class !== 'Cooperative') {
        // Leaving players and gaps disappear when the launcher rebuilds raw rows.
        // Only House owners can carry an assignment into the new roster.
        const ownerRows = new Set(humanNodes.filter((node) => !node.observer).map((node) => node.source_order));
        const credits = [...humansByRow, ...aiSeats].flatMap((seat, row) => {
          const grant = seat.seatCredits;
          if (!grant || (!seat.isAi && !ownerRows.has(row))) return [];
          if (grant.player !== (seat.isAi ? undefined : seat.name)) return [];
          return [{ row, ...grant }];
        });
        if (credits.length) opts.seat_credits = credits;
      }
      if (r.options.noHarvesterAutoAttack) {
        opts.no_harvester_auto_attack = true;
      }
      if (r.options.computerTakeover) {
        opts.computer_takeover = true;
      }
      const crateLimit = normalizeUpgradeCrateLimit(r.options.upgradeCrateLimit);
      if (crateLimit >= 2) {
        opts.upgrade_crate_limit = crateLimit;
      }
      if (r.options.extraUpgradeCrates) {
        opts.extra_upgrade_crates = true;
      }
      const bans = r.options.bans;
      if (bans.yuri || bans.france || bans.spy || bans.stolenTech) {
        opts.bans = {
          yuri: Boolean(bans.yuri),
          france: Boolean(bans.france),
          spy: Boolean(bans.spy),
          stolen_tech: Boolean(bans.stolenTech),
        };
      }
      const observerByLower = new Map(r.spectators.map((sp) => [sp.name.toLowerCase(), sp.name]));
      const seenQueue = new Set<string>();
      const queueNames: string[] = [];
      for (const rawName of [...r.queue.map((q) => q.name), ...r.spectatorQueue]) {
        const lower = rawName.toLowerCase();
        const canonical = observerByLower.get(lower);
        if (!canonical || seenQueue.has(lower)) continue;
        seenQueue.add(lower);
        queueNames.push(canonical);
      }
      if (queueNames.length > 0) {
        opts.queue = queueNames.slice(0, 30);
      }
      const hostRules = extractPreservedHostRules(prevOpts.host_rules);
      if (r.options.terrainDeformation) hostRules.terrain_deformation = true;
      if (r.options.superweaponLimit >= 2 && r.options.superweaponLimit <= 20) {
        hostRules.superweapon_limit = r.options.superweaponLimit;
      }
      if (r.options.buildingQueue) hostRules.building_production_queue = true;
      if (Object.keys(hostRules).length > 0) {
        opts.host_rules = hostRules;
      }
    }

    const aiControllerFields = buildLaunchAiControllerFields(aiSeats, humanSeats.length);
    const cooperativeDifficulty =
      !rm.isQuickMatch &&
      typeof rm.hostOptions?.cooperative_difficulty === 'number' &&
      Number.isInteger(rm.hostOptions.cooperative_difficulty)
        ? rm.hostOptions.cooperative_difficulty
        : 1;

    const payload: Record<string, unknown> = {
      cooperative_difficulty: cooperativeDifficulty,
      launch: {
        ai_player_count: opponents.length,
        humans: allHumans,
        local_player_index: 0,
        mode: buildProtocolModeDescriptor(modeDef),
        opponents,
        options: opts,
        pre_fill_house_roster: {
          ai_slots: aiSlots,
          fixed_tail: ['Neutral', 'Special'],
          human_nodes: humanNodes,
        },
        selected_map_file: mapFileName,
        ...aiControllerFields,
      },
      map_metadata: {
        byte_length: probe?.byteLength ?? 0,
        digest: probe?.mapDigest || preservedOfficialDigest || sha.slice(0, 32),
        display_name: mapDisplayName,
        effective_digest: eff,
        official: isOfficialMixMap,
        player_capacity: Math.min(mapCap, 30),
        source_sha256: sha,
      },
      observer_row: observersAllowed ? 29 : null,
      seed:
        typeof rm.seed === 'number' &&
        Number.isInteger(rm.seed) &&
        rm.seed >= 0 &&
        rm.seed <= 0xffff_ffff
          ? rm.seed
          : 4242,
      vacancies,
      watching: 'live',
    };
    if (
      !rm.isQuickMatch &&
      !rm.autoReady &&
      !buildOpts?.omitAutoReady &&
      state.online.features.includes('auto_ready_option')
    ) {
      payload.auto_ready = false;
    }
    if (rm.randomMapMeta && !rm.isQuickMatch) {
      payload.random_map = rm.randomMapMeta;
    }
    return payload;
  }

  function onlineRoomModFolder(isQuickMatch = state.online.room.isQuickMatch): string | null {
    return isQuickMatch ? null : state.user.activeMod;
  }

  function refreshRoomMod(): void {
    const room = state.online.room;
    room.localMapProbe = null;
    room.localMapProbeModeId = null;
    room.roomProbe = null;
    room.pendingReadyPayload = null;
    if (!isLiveOnline() || !room.inRoom || room.isQuickMatch) return;
    // Changing just the rules may leave the lobby revision unchanged. Retire
    // in-flight replies by replacing the report maps, preserving other players.
    const me = state.online.nickname || state.user.name;
    room.mapStatusMap = { ...room.mapStatusMap };
    room.readyMap = { ...room.readyMap };
    delete room.mapStatusMap[me];
    delete room.readyMap[me];
    room.localSync = null;
    room.readyTogglePending = false;
    const seat = state.activeRoom.seats.find(s => s.isMe);
    if (seat) seat.ready = false;
    if (room.isHost) void publishHostOptions(false);
    else if (room.hostOptions) void syncGuestMapAndReady(room.revision, room.hostOptions, true);
  }

  function roomForProbe(options: Record<string, unknown> | null): ProbeRoom | null {
    const ruleset = state.online.room.officialRuleset;
    const launch = options?.launch;
    if (!ruleset || !options || !launch || typeof launch !== 'object') return null;
    return { official_ruleset: ruleset, options };
  }

  function hostMapTarget() {
    const rm = state.online.room;
    const modFolder = onlineRoomModFolder();
    const { channelId, hostName } = rm;
    const isOfficialTarget = !rm.localMapPath && Boolean(rm.officialMapFileName);
    const mapPath = isOfficialTarget ? rm.officialMapFileName : resolveDefaultRoomMapPath();
    const current = () =>
      state.online.connected && state.online.room === rm && rm.inRoom && rm.isHost &&
      modFolder === onlineRoomModFolder() &&
      rm.channelId === channelId && rm.hostName === hostName &&
      isOfficialTarget === (!rm.localMapPath && Boolean(rm.officialMapFileName)) &&
      mapPath === (isOfficialTarget ? rm.officialMapFileName : resolveDefaultRoomMapPath());
    return { isOfficialTarget, mapPath, current };
  }

  async function ensureHostMapProbed(target = hostMapTarget()): Promise<RoomMapProbeResult | null> {
    const rm = state.online.room;
    const { isOfficialTarget, mapPath } = target;
    if (!mapPath || !state.engine.veraBin) return null;
    const activeMode = getActiveRoomMode();
    const modeDef = resolveOnlineGameModeForEdition(
      activeMode.id,
      state.engine.liveProbeJson,
      rm.roomEdition
    );
    if (
      (isOfficialTarget ? rm.officialMapFileName === mapPath : rm.localMapPath === mapPath) &&
      rm.localMapProbe &&
      rm.localMapProbeModeId === modeDef.id
    ) {
      return rm.localMapProbe;
    }
    try {
      const modFolder = onlineRoomModFolder();
      const probeRoom = roomForProbe(rm.hostOptions);
      const probed = probeRoom
        ? await probeRoomMap(
            state.engine.veraBin,
            state.engine.ra2Dir,
            modFolder,
            mapPath,
            modeDef.id,
            probeRoom
          )
        : await probeRoomMap(
            state.engine.veraBin,
            state.engine.ra2Dir,
            modFolder,
            mapPath,
            modeDef.id
          );
      // A slower probe must not replace a newer map or a different host's selection.
      if (!target.current() || activeMode.id !== getActiveRoomMode().id) return null;
      if (isOfficialTarget) {
        rm.localMapPath = null;
        rm.officialMapFileName = mapPath;
      } else {
        rm.localMapPath = mapPath;
        rm.officialMapFileName = null;
      }
      rm.localMapProbe = probed;
      rm.localMapProbeModeId = modeDef.id;
      return probed;
    } catch (err) {
      throw new Error(
        L(
          `Map probe failed: ${String(err)}`,
          `地图校验失败：${String(err)}`,
          `Kartenprüfung fehlgeschlagen: ${String(err)}`,
          `ตรวจสอบแผนที่ล้มเหลว: ${String(err)}`,
          `Kiểm tra bản đồ thất bại: ${String(err)}`
        )
      );
    }
  }

  async function probeRoomAgreement(
    mapPath: string,
    room: ProbeRoom,
    retry = false,
    current: () => boolean = () => true
  ): Promise<RoomMapProbeResult | null> {
    const rm = state.online.room;
    const modFolder = onlineRoomModFolder();
    const key = JSON.stringify([
      state.engine.veraBin,
      getInstalledEngineVersionString(),
      state.engine.ra2Dir,
      mapPath,
      modFolder,
      room,
    ]);
    if (rm.roomProbe?.key === key && (rm.roomProbe.result || !retry)) return rm.roomProbe.result;
    if (!state.engine.veraBin) return null;
    const mode = (room.options.launch as Record<string, unknown>).mode as Record<string, unknown> | undefined;
    let result: RoomMapProbeResult | null = null;
    let error = '';
    try {
      result = await probeRoomMap(
        state.engine.veraBin,
        state.engine.ra2Dir,
        modFolder,
        mapPath,
        Number(mode?.id ?? 1),
        room
      );
    } catch (err) {
      if (!current()) return null;
      error = String(err);
      showToast(
        L(
          `Room rules probe failed: ${error}`,
          `房间规则校验失败：${error}`,
          `Raumregel-Prüfung fehlgeschlagen: ${error}`,
          `ตรวจสอบกติกาห้องล้มเหลว: ${error}`,
          `Kiểm tra luật phòng thất bại: ${error}`
        ),
        'warning'
      );
    }
    if (!current() || onlineRoomModFolder() !== modFolder) return null;
    rm.roomProbe = { key, result, error };
    return result;
  }

  function officialRulesFields(agreement: RoomMapProbeResult | null): Record<string, string> {
    return agreement
      ? {
          official_rules_version: agreement.officialRulesVersion,
          official_rules_digest: agreement.officialRulesDigest,
        }
      : {};
  }

  // A rejected map selection may be repaired by a seat edit. Keep its upload
  // until the lobby accepts settings for that same room and local file.
  let pendingHostUpload: ReturnType<typeof hostMapTarget> | null = null;
  /** The settings as the lobby last sent them, on which every player reports. */
  let announcedOptions: Record<string, unknown> | null = null;
  /** The lobby's number for those settings, or for the entry into a room that has
   * sent none yet. Settings with a lower number were overtaken on the way. */
  let announcedAt = 0;

  let publishing: Promise<unknown> = Promise.resolve();
  /** Send settings once those before them have arrived. Older settings that
   * arrive last would stay in the room, and without a player who has joined
   * since, the lobby would tell nobody. A request without an answer holds up
   * the next settings for three seconds at most, and once they have gone out
   * it is not sent again. */
  function sendHostOptions(options: Record<string, unknown>, publication: { sent: boolean }, current: () => boolean) {
    const sent = publishing.then(() => {
      publication.sent = current();
      return publication.sent ? sendLobbyCommand('options', { options }) : null;
    });
    publishing = publishing.then(() =>
      Promise.race([sent.catch(() => {}), new Promise((resolve) => setTimeout(resolve, 3000))])
    );
    return sent;
  }

  /** Send the room's own map to the lobby. A failed upload stays pending, so
   * the next accepted settings or the room's Retry button sends it again. */
  async function uploadPendingMap(): Promise<void> {
    const rm = state.online.room;
    const upload = pendingHostUpload;
    const path = upload?.mapPath;
    const wanted = () => Boolean(upload?.current()) && rm.localMapPath === path;
    if (!upload || !path || !wanted()) return;
    pendingHostUpload = null;
    rm.mapUploading = true;
    rm.mapUploadFailed = null;
    applyLiveTickDomPatches({ roomLiveDirty: true });
    try {
      await uploadRoomMap(path);
    } catch (err) {
      // Choosing another map ends an upload on purpose. So does the match's
      // start, after which the room can still come back needing this map.
      if (wanted()) {
        pendingHostUpload ??= upload;
        rm.mapUploadFailed = path;
        if (!rm.startPending && !rm.activeMatchId) {
          showToast(playText('mapUploadFailed').replace('{error}', () => String(err)), 'warning');
        }
      }
    } finally {
      rm.mapUploading = false;
      applyLiveTickDomPatches({ roomLiveDirty: true });
    }
  }

  async function retryMapUpload(): Promise<void> {
    const target = hostMapTarget();
    if (state.online.room.mapUploading || !target.mapPath || target.isOfficialTarget) return;
    pendingHostUpload = target;
    await uploadPendingMap();
  }

  const mapDigestOf = (options: Record<string, unknown>) =>
    String(((options.map_metadata || {}) as Record<string, unknown>).source_sha256 || '').toLowerCase();

  async function publishHostOptions(
    uploadMapIfNeeded = false,
    publishOpts?: { omitAutoReady?: boolean }
  ): Promise<void> {
    if (!isTauriRuntime() || !state.online.connected || !state.online.room.inRoom || !state.online.room.isHost) {
      return;
    }
    const rm = state.online.room;
    const target = hostMapTarget();
    if (!pendingHostUpload?.current()) pendingHostUpload = null;
    if (uploadMapIfNeeded && target.mapPath && !target.isOfficialTarget) pendingHostUpload ??= target;
    const upload = pendingHostUpload;
    const publication = (rm.unpublished = { sent: false });
    if (uploadMapIfNeeded) {
      // The host has picked a map. A report still under way would put the old one back.
      latestSync++;
      rm.localSync = null;
    }
    try {
      const probe = await ensureHostMapProbed(target);
      if (!target.current()) return;
      checkedHostMap(probe);
    } catch (error) {
      if (!target.current()) return;
      showToast(error instanceof Error ? error.message : String(error), 'warning');
      return;
    }
    const prevStartSuppressed = rm.startSuppressedAutoReady;
    rm.startSuppressedAutoReady = Boolean(publishOpts?.omitAutoReady);
    const payload = buildHostOptionsPayload(publishOpts);
    const accepted = state.online.room.hostOptions;
    state.online.room.hostOptions = payload;
    try {
      let res: Awaited<ReturnType<typeof sendHostOptions>>;
      try {
        res = await sendHostOptions(payload, publication, target.current);
      } catch (err) {
        if (state.online.room.hostOptions === payload) state.online.room.hostOptions = accepted;
        if (publishOpts?.omitAutoReady) rm.startSuppressedAutoReady = prevStartSuppressed;
        if (rm.unpublished !== publication) return; // Newer settings took their place.
        throw err;
      }
      if (!res) return;
      if (rm.unpublished === publication) rm.unpublished = null;
      applyLobbyEvents(res);
      // The lobby sends out only settings that changed. The host still has to
      // report on the ones this publication found there, such as a reopened room's.
      // A report on settings with another map would put that map back.
      const me = state.online.nickname || state.user.name;
      const checked = rm.localSync ? rm.localSync === 'syncing' || rm.localSync === 'downloading' : rm.mapStatusMap[me] === 1;
      if (!rm.unpublished && rm.hostOptions === payload && announcedOptions && !checked &&
        mapDigestOf(announcedOptions) === mapDigestOf(payload)) {
        rm.hostOptions = announcedOptions;
        void syncGuestMapAndReady(rm.revision, announcedOptions, true);
      }
      if (upload && pendingHostUpload === upload) await uploadPendingMap();
    } catch (err) {
      showToast(String(err), 'warning');
    }
  }

  async function sendGuestChoice(observer = false): Promise<void> {
    if (!isTauriRuntime() || !state.online.connected || !state.online.room.inRoom || state.online.room.isHost) {
      return;
    }
    const r = state.activeRoom;
    const me = r.seats.find((s) => s.isMe);
    const row = me ? Math.max(0, r.seats.indexOf(me)) : 0;
    const slot: Record<string, unknown> =
      !observer && !me
        ? {
            color_index: 0,
            color_random: true,
            country: 0,
            country_random: true,
            start_position: 'Auto',
            team: 'None',
          }
        : {
            color_index: observer ? OBSERVER_COLOR_INDEX : me?.colorIdx ?? 2,
            color_random: observer ? false : Boolean(me?.colorRandom),
            ...roomCountry(me?.country ?? 'Random'),
            start_position: me && me.start > 0 ? { Position: me.start - 1 } : 'Auto',
            team: !observer && r.teamsCount > 0 && me && me.team >= 0 ? { Team: me.team } : 'None',
          };
    try {
      const reports = state.online.room.readyMap;
      const name = state.online.nickname || state.user.name;
      const res = await sendLobbyCommand('choices', { row, slot, observer });
      // Only other players receive the choices event. The sender must
      // wait for the host's next publication before counting as ready.
      if (reports === state.online.room.readyMap) {
        reports[name] = false;
        state.online.room.pendingReadyPayload = null;
        if (me) me.ready = false;
        notices.observe();
        applyLiveTickDomPatches({ roomLiveDirty: true });
      }
      applyLobbyEvents(res);
    } catch (err) {
      showToast(String(err), 'warning');
    }
  }

  const notices = createRoomNotices(() => applyLiveTickDomPatches({ chatDirty: true }), () => {
    triggerLobbyCue(
      'allReady',
      L('All Players Ready', '全员已准备就绪', 'Alle Spieler bereit', 'ผู้เล่นพร้อมครบทุกคน', 'Tất cả người chơi đã sẵn sàng'),
      L(
        `Everyone in "${state.online.room.channelName}" is ready`,
        `房间「${state.online.room.channelName}」全员已准备`,
        `Alle in „${state.online.room.channelName}“ sind bereit`,
        `ทุกคนในห้อง "${state.online.room.channelName}" พร้อมแล้ว`,
        `Mọi người trong "${state.online.room.channelName}" đã sẵn sàng`
      )
    );
  });
  let latestSync = 0;
  let availableDuringSync = -1;
  async function syncGuestMapAndReady(
    revision: number,
    hostOptions: Record<string, unknown>,
    retry = false
  ): Promise<void> {
    if (!isTauriRuntime() || !state.online.connected || !state.online.room.inRoom) return;
    const rm = state.online.room;
    // Options, host transfers and leaving the room replace the report set.
    // A retry can also supersede a slow map fetch within the same revision.
    const reports = rm.mapStatusMap;
    const attempt = ++latestSync;
    const modFolder = onlineRoomModFolder();
    const current = () => attempt === latestSync && reports === rm.mapStatusMap &&
      rm.inRoom && state.online.connected && onlineRoomModFolder() === modFolder;
    const localName = state.online.nickname || state.user.name;
    const progress = (phase: typeof rm.localSync) => {
      rm.localSync = phase;
      notices.observe();
      applyLiveTickDomPatches({ roomLiveDirty: true });
    };
    progress('syncing');
    const meta = (hostOptions.map_metadata || {}) as Record<string, unknown>;
    const targetSha = mapDigestOf(hostOptions);
    const launch = (hostOptions.launch || {}) as Record<string, unknown>;
    const modeId = Number(((launch.mode as Record<string, unknown> | undefined)?.id ?? 1));
    const rawSelectedMap = typeof launch.selected_map_file === 'string' ? launch.selected_map_file.trim() : '';
    const isOfficialMap = Boolean(meta.official);
    const safeOfficialMapName =
      isOfficialMap && isSafeBareLogicalMapName(rawSelectedMap) ? rawSelectedMap : null;
    const downloadFileName = isSafeBareLogicalMapName(rawSelectedMap) ? rawSelectedMap : 'custom.map';
    const room = roomForProbe(hostOptions);

    const version =
      state.engine.liveProbeJson?.version ||
      rm.localMapProbe?.version ||
      state.engine.versionStr ||
      '';
    const rulesDigest =
      state.engine.liveProbeJson?.game_modes?.find((m) => m.id === modeId)?.rules_digest ||
      state.engine.liveProbeJson?.rules_digest ||
      rm.localMapProbe?.rulesDigest ||
      '';

    let probeRes: RoomMapProbeResult | null = null;
    let agreement: RoomMapProbeResult | null = null;
    let mapCheckFailed = false;
    let archiveProbeFailed = false;
    const cacheTargetMatches = isOfficialMap
      ? Boolean(rm.localMapPath || (safeOfficialMapName && rm.officialMapFileName === safeOfficialMapName))
      : Boolean(rm.localMapPath);
    if (
      cacheTargetMatches &&
      rm.localMapProbe &&
      rm.localMapProbe.sourceSha256 === targetSha &&
      rm.localMapProbeModeId === modeId
    ) {
      probeRes = rm.localMapProbe;
    } else if (targetSha.length === 64 && state.engine.veraBin) {
      if (safeOfficialMapName) {
        try {
          const directProbe = room
            ? await probeRoomAgreement(safeOfficialMapName, room, retry, current)
            : await probeRoomMap(
                state.engine.veraBin,
                state.engine.ra2Dir,
                onlineRoomModFolder(),
                safeOfficialMapName,
                modeId
              );
          if (!current()) return;
          archiveProbeFailed = !directProbe;
          if (directProbe && directProbe.sourceSha256 === targetSha) {
            rm.localMapPath = null;
            rm.officialMapFileName = safeOfficialMapName;
            rm.localMapProbe = directProbe;
            rm.localMapProbeModeId = modeId;
            probeRes = directProbe;
            if (room) agreement = directProbe;
          }
        } catch {
          archiveProbeFailed = true; // Still try the library or a loose copy.
        }
      }
      if (!probeRes) {
        if (!current()) return;
        // The native lookup checks installed files first. Only announce a
        // transfer when the request actually goes out to the map service.
        let transfer: Promise<void> | undefined;
        let fetching = true;
        const onTransfer = () => {
          if (!fetching || transfer || !current()) return;
          progress('downloading');
          if (version) transfer = sendLobbyCommand('map_status', {
            status: 2, revision, version, rules_digest: rulesDigest,
            map_digest: '', effective_map_digest: '0'.repeat(64), staging_digest: '',
          }).then(applyLobbyEvents).catch(() => {});
        };
        try {
          const dl = await downloadRoomMap(state.engine.veraBin, targetSha, downloadFileName, onTransfer);
          fetching = false;
          if (!current()) return;
          progress('syncing');
          rm.localMapPath = dl.path;
          rm.officialMapFileName = null;
          probeRes = await probeRoomMap(
            state.engine.veraBin,
            state.engine.ra2Dir,
            onlineRoomModFolder(),
            dl.path,
            modeId
          );
          if (!current()) return;
          rm.localMapProbe = probeRes;
          rm.localMapProbeModeId = modeId;
        } catch {
          // A verified file that the engine cannot read is not a missing map.
          mapCheckFailed = !fetching || archiveProbeFailed;
          fetching = false;
          probeRes = null;
        }
        // Order the final status after the transfer report even on failure.
        await transfer;
        if (!current()) return;
        if (probeRes) renderAll(); // Refresh artwork for a newly resolved local path.
      }
    }

    const randomMapObj = (hostOptions.random_map || null) as Record<string, unknown> | null;
    const stagingDigest = await computeStagingDigestHex(randomMapObj?.start_staging);
    if (!current()) return;
    rm.stagingDigest = stagingDigest;

    const hasMap = Boolean(probeRes && (targetSha.length !== 64 || probeRes.sourceSha256 === targetSha));
    const probeMapTarget =
      rm.localMapPath || (safeOfficialMapName ? rm.officialMapFileName || safeOfficialMapName : null);
    if (!agreement && room && hasMap && probeMapTarget) {
      agreement = await probeRoomAgreement(probeMapTarget, room, retry, current);
      if (!current()) return;
    }
    const mapDigest = hasMap && probeRes ? probeRes.sourceSha256 : '';
    const effDigest = hasMap && probeRes ? probeRes.effectiveDigest : '0'.repeat(64);
    const verToSend = agreement?.version || probeRes?.version || version;
    const rulesToSend = agreement?.rulesDigest || probeRes?.rulesDigest || rulesDigest;
    const officialRules = officialRulesFields(agreement);
    let issue: typeof rm.localSync = null;
    if (mapCheckFailed || (room && hasMap && !agreement)) issue = 'checkFailed';
    else if (!hasMap) issue = 'mapNeeded';
    else if (typeof meta.effective_digest === 'string' && meta.effective_digest.length === 64 &&
      meta.effective_digest.toLowerCase() !== effDigest.toLowerCase()) issue = 'mapMismatch';

    try {
      const ms = await sendLobbyCommand('map_status', {
        status: hasMap ? 1 : 0,
        revision,
        version: verToSend,
        rules_digest: rulesToSend,
        ...officialRules,
        map_digest: mapDigest,
        effective_map_digest: effDigest,
        staging_digest: stagingDigest,
      });
      applyLobbyEvents(ms);
      if (!current()) return;
      // The service broadcasts map and ready events to the other members only.
      reports[localName] = hasMap ? 1 : 0;
      const roomAutoReady = rm.isQuickMatch || hostOptions.auto_ready !== false;
      if (!rm.isHost || !rm.startSuppressedAutoReady) {
        rm.autoReady = roomAutoReady;
      }
      const shouldAutoReady = rm.isHost || roomAutoReady;
      if (!issue) {
        const readyPayload = {
          revision,
          version: verToSend,
          rules_digest: rulesToSend,
          ...officialRules,
          map_digest: mapDigest,
          effective_map_digest: effDigest,
          staging_digest: stagingDigest,
        };
        rm.pendingReadyPayload = readyPayload;
        if (shouldAutoReady) {
          const rd = await sendLobbyCommand('ready', {
            ready: true,
            ...readyPayload,
          });
          applyLobbyEvents(rd);
          if (!current()) return;
          rm.readyMap[localName] = true;
          const mySeat = state.activeRoom.seats.find(
            (s) => s.name === localName || s.name.toLowerCase() === localName.toLowerCase()
          );
          if (mySeat) mySeat.ready = true;
        } else {
          rm.readyMap[localName] = false;
          const mySeat = state.activeRoom.seats.find(
            (s) => s.name === localName || s.name.toLowerCase() === localName.toLowerCase()
          );
          if (mySeat) mySeat.ready = false;
        }
      } else {
        rm.pendingReadyPayload = null;
      }
      progress(issue);
      if (!issue && shouldAutoReady) maybeAutoStartQuickMatch();
    } catch {
      if (current()) progress(issue ?? 'syncFailed');
    }
    // A library map can become available during the first lookup. Retry a
    // miss once, after the original request has released the download file.
    if (current() && !hasMap && availableDuringSync === attempt) {
      await syncGuestMapAndReady(revision, hostOptions, true);
    }
  }

  async function toggleGuestReady(): Promise<void> {
    if (!isTauriRuntime() || !state.online.connected || !state.online.room.inRoom) return;
    const rm = state.online.room;
    if (rm.isHost || rm.isQuickMatch || rm.autoReady || rm.readyTogglePending) return;
    const localName = state.online.nickname || state.user.name;
    const payload = rm.pendingReadyPayload;
    if (
      !payload ||
      payload.revision !== rm.revision ||
      rm.localSync !== null ||
      rm.mapStatusMap[localName] !== 1
    ) {
      return;
    }
    const reports = rm.mapStatusMap;
    const nextReady = rm.readyMap[localName] !== true;
    rm.readyTogglePending = true;
    applyLiveTickDomPatches({ roomLiveDirty: true });
    try {
      const rd = await sendLobbyCommand('ready', {
        ready: nextReady,
        ...payload,
      });
      applyLobbyEvents(rd);
      if (reports === rm.mapStatusMap && rm.inRoom && state.online.connected && rm.revision === payload.revision) {
        rm.readyMap[localName] = nextReady;
        const mySeat = state.activeRoom.seats.find(
          (s) => s.name === localName || s.name.toLowerCase() === localName.toLowerCase()
        );
        if (mySeat) mySeat.ready = nextReady;
        if (!nextReady) rm.allReadyNotifiedKey = null;
      }
    } catch {
      if (reports === rm.mapStatusMap && rm.inRoom && state.online.connected) {
        rm.localSync = 'syncFailed';
      }
    } finally {
      if (reports === rm.mapStatusMap) {
        rm.readyTogglePending = false;
        notices.observe();
        applyLiveTickDomPatches({ roomLiveDirty: true });
      }
    }
  }

  function hydrateActiveRoomFromHostOptions(revision: number, hostOptions: Record<string, unknown>): void {
    const r = state.activeRoom;
    const rm = state.online.room;
    rm.revision = revision;
    rm.hostOptions = hostOptions;
    if (!rm.isHost || !rm.startSuppressedAutoReady) {
      rm.autoReady = rm.isQuickMatch || hostOptions.auto_ready !== false;
    }
    if (
      typeof hostOptions.seed === 'number' &&
      Number.isInteger(hostOptions.seed) &&
      hostOptions.seed >= 0 &&
      hostOptions.seed <= 0xffff_ffff
    ) {
      rm.seed = hostOptions.seed;
      rm.seedFromHostOptions = true;
    }
    rm.randomMapMeta =
      hostOptions.random_map && typeof hostOptions.random_map === 'object'
        ? (hostOptions.random_map as Record<string, unknown>)
        : null;
    r.revision = revision;

    const launch = (hostOptions.launch || {}) as Record<string, unknown>;
    const opts = (launch.options || {}) as Record<string, unknown>;
    const humans = Array.isArray(launch.humans) ? (launch.humans as Record<string, unknown>[]) : [];
    const opponents = Array.isArray(launch.opponents) ? (launch.opponents as Record<string, unknown>[]) : [];
    const meta = (hostOptions.map_metadata || {}) as Record<string, unknown>;
    const displayName = String(meta.display_name || launch.selected_map_file || '');
    if (displayName) {
      r.mapId = guessFeaturedMapId(displayName);
    }
    const targetSha = mapDigestOf(hostOptions);
    const rawSelected = typeof launch.selected_map_file === 'string' ? launch.selected_map_file.trim() : '';
    const nextOfficialMap =
      Boolean(meta.official) && isSafeBareLogicalMapName(rawSelected) ? rawSelected : null;
    if (nextOfficialMap) {
      if (rm.officialMapFileName !== nextOfficialMap || rm.localMapPath !== null) {
        rm.officialMapFileName = nextOfficialMap;
        rm.localMapPath = null;
        if (targetSha.length === 64 && rm.localMapProbe?.sourceSha256 !== targetSha) {
          rm.localMapProbe = null;
          rm.localMapProbeModeId = null;
        }
      }
    } else {
      const hadOfficial = Boolean(rm.officialMapFileName);
      rm.officialMapFileName = null;
      if (
        (hadOfficial && !rm.localMapPath) ||
        (targetSha.length === 64 && rm.localMapProbe && rm.localMapProbe.sourceSha256 !== targetSha)
      ) {
        rm.localMapProbe = null;
        rm.localMapProbeModeId = null;
      }
    }
    const hasExplicitTeams = typeof opts.teams === 'number';
    r.teamsCount = hasExplicitTeams ? Math.max(0, Math.min(15, Number(opts.teams))) : 0;
    const launchMode = (launch.mode || {}) as Record<string, unknown>;
    rm.roomEdition = detectRoomEdition(rm.officialRuleset, launchMode);
    const resolvedMode =
      typeof launchMode.id === 'number'
        ? getStockRoomModeById(launchMode.id)
        : launchMode.class === 'FreeForAll' || (!hasExplicitTeams && r.teamsCount === 0)
          ? STOCK_ROOM_MODES[1]
          : STOCK_ROOM_MODES[0];
    const resolvedOnlineMode = resolveOnlineGameModeForEdition(
      resolvedMode.id,
      state.engine.liveProbeJson,
      rm.roomEdition
    );
    if (r.gameModeId !== resolvedMode.id || r.modeId !== resolvedMode.id) {
      rm.localMapProbe = null;
      rm.localMapProbeModeId = null;
    }
    r.gameModeId = resolvedMode.id;
    r.modeId = resolvedMode.id;
    r.mode = resolvedMode.name;
    r.options.speed = speedCodeToLabel(Number(opts.game_speed ?? 0));
    r.options.credits = Number(opts.starting_credits ?? 10000);
    r.options.unitCount = Number(opts.unit_count ?? 10);
    r.options.techLevel = Number(opts.tech_level ?? 10);
    r.options.shortGame = Boolean(opts.short_game ?? true);
    r.options.superweapons = Boolean(opts.super_weapons ?? false);
    r.options.mcvRepacks = Boolean(opts.mcv_redeploy ?? true);
    r.options.bases = Boolean(opts.bases ?? true);
    r.options.crates = Boolean(opts.crates ?? false);
    r.options.upgradeCrateLimit = normalizeUpgradeCrateLimit(opts.upgrade_crate_limit);
    r.options.extraUpgradeCrates = Boolean(opts.extra_upgrade_crates ?? false);
    r.options.fogOfWar = Boolean(opts.fog_of_war ?? false);
    r.options.buildOffAlly = Boolean(opts.build_off_ally ?? true);
    r.options.multiEngineer = Boolean(opts.multi_engineer ?? false);
    r.options.harvesterTruce = Boolean(opts.harvester_truce ?? false);
    r.options.bridgesDestroyable = Boolean(opts.bridges_destroyable ?? true);
    r.options.allyChangeAllowed = Boolean(opts.ally_change_allowed ?? true);
    r.options.noHarvesterAutoAttack = Boolean(opts.no_harvester_auto_attack ?? false);
    r.options.computerTakeover = Boolean(opts.computer_takeover ?? false);
    const bansObj = (opts.bans || {}) as Record<string, unknown>;
    r.options.bans = {
      yuri: Boolean(bansObj.yuri ?? false),
      france: Boolean(bansObj.france ?? false),
      spy: Boolean(bansObj.spy ?? false),
      stolenTech: Boolean(bansObj.stolen_tech ?? false),
    };
    const hostRules = (opts.host_rules || {}) as Record<string, unknown>;
    r.options.terrainDeformation = Boolean(hostRules.terrain_deformation ?? false);
    r.options.buildingQueue = Boolean(hostRules.building_production_queue ?? false);
    const swLim = Number(hostRules.superweapon_limit ?? 0);
    r.options.superweaponLimit = swLim >= 2 && swLim <= 20 ? swLim : 0;
    r.allowSpectators =
      hostOptions.observer_row === undefined
        ? resolvedMode.observers_allowed
        : hostOptions.observer_row !== null;
    r.watching = 'live';
    const myNick = (state.online.nickname || state.user.name).toLowerCase();
    const rawQueue = Array.isArray(opts.queue) ? (opts.queue as unknown[]) : [];

    const credits = rm.isQuickMatch || resolvedMode.class === 'Cooperative' ? undefined : opts.seat_credits;
    const newSeats: RoomSeat[] = [];
    const newSpecs: { id: string; name: string; os: number; isMe: boolean }[] = [];
    let maxExplicitTeam = -1;

    for (const h of humans) {
      const name = String(h.name || 'Player');
      const isMe = name.toLowerCase() === myNick;
      const isHost = name.toLowerCase() === rm.hostName.toLowerCase();
      const lad = lookupLadderEntry(name);
      const isObs = h.role === 'Observer';
      if (isObs) {
        newSpecs.push({ id: `spec-${name}`, name, os: lad?.os ?? 16.67, isMe });
        continue;
      }
      const slot = (h.slot || {}) as Record<string, unknown>;
      const startObj = slot.start_position as Record<string, unknown> | string | undefined;
      const startPos =
        startObj && typeof startObj === 'object' && typeof startObj.Position === 'number'
          ? startObj.Position + 1
          : 0;
      const teamObj = slot.team as Record<string, unknown> | string | undefined;
      const explicitTeam =
        teamObj && typeof teamObj === 'object' && typeof teamObj.Team === 'number'
          ? Math.max(0, Math.min(14, teamObj.Team))
          : null;
      if (explicitTeam !== null && explicitTeam > maxExplicitTeam) {
        maxExplicitTeam = explicitTeam;
      }
      const teamIdx = explicitTeam ?? 0;
      const rawColor = Number(slot.color_index ?? 0);
      newSeats.push({
        id: `human-${name}`,
        name,
        isHost,
        isMe,
        isAi: false,
        os: lad?.os ?? null,
        badge: lad?.badge || '',
        team: teamIdx,
        country: countryIndexToLabel(Number(slot.country ?? 0), Boolean(slot.country_random)),
        colorIdx: getLobbyColor(rawColor).index,
        colorRandom: Boolean(slot.color_random),
        start: startPos,
        ready: Boolean(rm.readyMap[name]),
        rawSlotIndex: typeof h.raw_slot_index === 'number' && Number.isInteger(h.raw_slot_index) &&
          h.raw_slot_index >= 0 && h.raw_slot_index < 120 ? h.raw_slot_index : undefined,
        seatCredits: typeof h.name === 'string' ? seatCreditsFor(credits, h.raw_slot_index, h.name) : undefined,
      });
    }

    const aiMetadataBySlot = extractAiSeatMetadataBySlot(launch);
    const nonObserverHumanCount = newSeats.length;
    opponents.forEach((ai, i) => {
      const startObj = ai.start_position as Record<string, unknown> | string | undefined;
      const startPos =
        startObj && typeof startObj === 'object' && typeof startObj.Position === 'number'
          ? startObj.Position + 1
          : 0;
      const teamObj = ai.team as Record<string, unknown> | string | undefined;
      const explicitTeam =
        teamObj && typeof teamObj === 'object' && typeof teamObj.Team === 'number'
          ? Math.max(0, Math.min(14, teamObj.Team))
          : null;
      if (explicitTeam !== null && explicitTeam > maxExplicitTeam) {
        maxExplicitTeam = explicitTeam;
      }
      const teamIdx = explicitTeam ?? 0;
      const aiDiff = wireNameToAiDifficulty(ai.difficulty);
      const rawColor = Number(ai.color_index ?? ((i + 2) % 8));
      const wireSlot =
        typeof ai.raw_slot_index === 'number' && Number.isInteger(ai.raw_slot_index)
          ? ai.raw_slot_index
          : nonObserverHumanCount + i;
      const aiMetadata = cloneAiSeatMetadata(aiMetadataBySlot.get(wireSlot));
      newSeats.push({
        id: `ai-${i}`,
        name: `VERA AI (#${i + 1})`,
        isHost: false,
        isMe: false,
        isAi: true,
        os: aiDifficultyToOs(aiDiff),
        badge: 'AI',
        team: teamIdx,
        country: countryIndexToLabel(Number(ai.country ?? 0), Boolean(ai.country_random)),
        colorIdx: getLobbyColor(rawColor).index,
        colorRandom: Boolean(ai.color_random),
        start: startPos,
        ready: true,
        aiDifficulty: aiDiff,
        ...(aiMetadata ? { aiMetadata } : {}),
        seatCredits: seatCreditsFor(credits, ai.raw_slot_index),
      });
    });

    if (!hasExplicitTeams && maxExplicitTeam >= 0 && resolvedOnlineMode.allies_allowed) {
      r.teamsCount = Math.max(2, Math.min(15, maxExplicitTeam + 1));
    }

    if (newSeats.length > 0 || newSpecs.length > 0) {
      r.seats = newSeats;
      r.spectators = newSpecs;
    } else {
      // An empty wire roster gives no existing seat a verified identity.
      for (const seat of r.seats) delete seat.seatCredits;
    }
    const seatedLower = new Set(r.seats.map((s) => s.name.toLowerCase()));
    const seenHydratedQueue = new Set<string>();
    const hydratedQueueNames: string[] = [];
    for (const item of rawQueue) {
      const qName = String(item || '').trim();
      const lower = qName.toLowerCase();
      if (!qName || seatedLower.has(lower) || seenHydratedQueue.has(lower)) continue;
      seenHydratedQueue.add(lower);
      hydratedQueueNames.push(qName);
    }
    r.spectatorQueue = [...hydratedQueueNames];
    r.queue = hydratedQueueNames.map((qName) => ({
      id: `q-${qName}`,
      name: qName,
      os: state.online.ladderMap[qName]?.os ?? 16.67,
      isMe: qName.toLowerCase() === myNick,
    }));
    if (Array.isArray(hostOptions.vacancies)) {
      const cap = Math.max(r.maxUsers, r.seats.length);
      const openVacancies = (hostOptions.vacancies as unknown[])
        .slice(0, cap)
        .filter((v) => v === 'open').length;
      r.closedSeats = Math.max(0, cap - r.seats.length - openVacancies);
    }
  }

  function resolveRoomRandomPicksBeforeStart(): boolean {
    const r = state.activeRoom;
    let changed = false;
    const selectable = getSelectableCountries();
    const allowedCountries = selectable.filter(
      (c) => !isCountryBannedInRoom(c.label) && !isCountryBannedInRoom(c.name || '')
    );
    const countryPool = allowedCountries.length > 0 ? allowedCountries : selectable;
    const usedColors = new Set<number>();
    for (const s of r.seats) {
      if (!s.colorRandom) usedColors.add(s.colorIdx);
    }
    const pickFreeColor = (): number => {
      const retail = LOBBY_COLORS.filter((c) => c.retail && !usedColors.has(c.index));
      if (retail.length > 0) return retail[0].index;
      const anyFree = LOBBY_COLORS.filter((c) => !usedColors.has(c.index));
      if (anyFree.length > 0) return anyFree[0].index;
      return LOBBY_COLORS[0].index;
    };
    const seenConcrete = new Set<number>();
    for (const s of r.seats) {
      if (roomCountry(s.country).country_random && countryPool.length > 0) {
        const idx = Math.floor(Math.random() * countryPool.length);
        s.country = countryIndexToLabel(countryPool[idx].index, false);
        changed = true;
      }
      if (s.colorRandom || (r.seats.length <= 8 && seenConcrete.has(s.colorIdx))) {
        const nextColor = pickFreeColor();
        s.colorIdx = nextColor;
        s.colorRandom = false;
        usedColors.add(nextColor);
        changed = true;
      }
      seenConcrete.add(s.colorIdx);
    }
    return changed;
  }

  async function startOnlineRoomMatch(): Promise<void> {
    const rm = state.online.room;
    if (!isTauriRuntime() || !state.online.connected || !rm.inRoom) return;
    if (!rm.isHost) {
      showToast(
        L(
          'Only the room host can start the match.',
          '只有房主可以开始比赛',
          'Nur der Raum-Host kann das Match starten.',
          'เฉพาะโฮสต์ของห้องเท่านั้นที่เริ่มแมตช์ได้',
          'Chỉ chủ phòng mới có thể bắt đầu trận đấu.'
        ),
        'warning'
      );
      return;
    }
    const r = state.activeRoom;
    const mode = getActiveRoomMode();
    const playable = resolveOnlineGameModeForEdition(mode.id, state.engine.liveProbeJson, rm.roomEdition);
    if (roomStartOwners(r.seats.filter((s) => !s.isAi || playable.allowsAi), mode).length < 2) {
      showToast(
        L(
          'Add an opponent or choose separate starts. Players sharing a start control one army.',
          '请添加对手或选择不同的出生点。共享出生点的玩家共同控制一支部队。',
          'Füge einen Gegner hinzu oder wählt getrennte Startplätze. Spieler am selben Startplatz teilen sich eine Armee.',
          'เพิ่มคู่ต่อสู้หรือเลือกจุดเริ่มต้นแยกกัน ผู้เล่นที่ใช้จุดเริ่มต้นเดียวกันจะควบคุมกองทัพเดียวกัน',
          'Thêm đối thủ hoặc chọn vị trí xuất phát khác nhau. Người chơi chung vị trí điều khiển cùng một đội quân.'
        ),
        'warning'
      );
      return;
    }
    if (!state.engine.veraBin || !state.engine.ra2Dir) {
      showToast(
        L(
          'Configure VERA20k binary and Retail YR folder first.',
          '请先配置 VERA20k 程序路径和原版游戏目录。',
          'Bitte zuerst VERA20k-Programmdatei und Original-YR-Ordner konfigurieren.',
          'กรุณาตั้งค่าไฟล์โปรแกรม VERA20k และโฟลเดอร์เกม YR ก่อน',
          'Hãy cấu hình tệp VERA20k và thư mục YR gốc trước.'
        ),
        'warning'
      );
      openAccountModal();
      return;
    }

    // Without the settings the lobby never got, the players have nothing to report on.
    if (rm.unpublished && !rm.isQuickMatch) {
      await publishHostOptions(false);
      if (!rm.unpublished) showToast(playText('startAgain'), 'info');
      return;
    }

    // The lobby refuses a start until every player has reported ready, also
    // when their launchers do it for them.
    if (!rm.isQuickMatch) {
      const participants = participantReadiness(withoutNotices(rm), r, true);
      const accounted = new Set([...participants.keys()].map((name) => name.toLowerCase()));
      const everyoneReady =
        [...participants.values()].every((status) => status === 'ready') &&
        rm.members.every(
          (member) =>
            member.name.toLowerCase() === 'matchbot' || accounted.has(member.name.toLowerCase())
        );
      if (!everyoneReady) {
        // A report may have been missed. The reply to any command brings unread news.
        void sendLobbyCommand('ping', {}).then(applyLobbyEvents).catch(() => {});
        showToast(
          L(
            'Wait for all players to ready up before starting.',
            '请等待所有玩家准备就绪后再开始。',
            'Warte, bis alle Spieler bereit sind, bevor du startest.',
            'รอให้ผู้เล่นทุกคนพร้อมก่อนเริ่มเกม',
            'Hãy chờ tất cả người chơi sẵn sàng trước khi bắt đầu.'
          ),
          'warning'
        );
        return;
      }
    }

    if (!rm.isQuickMatch && resolveRoomRandomPicksBeforeStart()) {
      r.revision++;
      renderAll();
      showToast(
        L(
          'Resolved random colors/countries and synced room — click Start once players re-sync.',
          '已解析随机颜色/国家并同步给房间成员，请再次点击开始',
          'Zufällige Farben/Länder aufgelöst & synchronisiert — erneut Start klicken, sobald alle synchron sind.',
          'สุ่มสี/ประเทศและซิงค์ห้องแล้ว — คลิกเริ่มเกมอีกครั้งเมื่อผู้เล่นซิงค์ครบ',
          'Đã chốt màu/quốc gia ngẫu nhiên và đồng bộ phòng — nhấn Bắt đầu khi mọi người đồng bộ xong.'
        ),
        'info'
      );
      const suppressAutoReady = !rm.autoReady && state.online.features.includes('auto_ready_option');
      await publishHostOptions(false, { omitAutoReady: suppressAutoReady });
      return;
    }

    rm.startPending = true;
    applyLiveTickDomPatches({ roomLiveDirty: true });
    let revision = rm.revision;
    try {
      const probed = checkedHostMap(await ensureHostMapProbed());
      const room = roomForProbe(rm.hostOptions);
      const agreementMapTarget = rm.localMapPath || rm.officialMapFileName;
      const agreement =
        room && agreementMapTarget ? await probeRoomAgreement(agreementMapTarget, room, true) : null;
      if (room && !agreement) {
        throw new Error(rm.roomProbe?.error || 'VERA20k could not probe this room.');
      }
      const reported = agreement ?? probed;
      const users = [
        ...r.seats.filter((s) => !s.isAi).map((s) => s.name),
        ...r.spectators.map((sp) => sp.name),
      ];
      revision = rm.revision;
      const res = await sendLobbyCommand('start', {
        users,
        revision,
        version: reported.version,
        rules_digest: reported.rulesDigest,
        ...officialRulesFields(agreement),
        effective_map_digest: probed.effectiveDigest,
        staging_digest: rm.stagingDigest || '',
      });
      if (rm.localMapPath) recordRecentMap(rm.localMapPath);
      applyLobbyEvents(res);
    } catch (err) {
      rm.startPending = false;
      rm.qmAutoStarted = false;
      if (rm.startSuppressedAutoReady && !rm.autoReady && rm.isHost && !rm.isQuickMatch) {
        rm.startSuppressedAutoReady = false;
        void publishHostOptions(false);
      }
      applyLiveTickDomPatches({ roomLiveDirty: true });
      if (!state.online.connected) return; // The lost sign-in has its own notice.
      // The launcher has caught up with the room by now, and so may the reports have.
      const roomChanged = String(err).includes('(stale_revision)');
      if (roomChanged && rm.isQuickMatch && rm.revision !== revision) maybeAutoStartQuickMatch();
      else showToast(roomChanged && !rm.isQuickMatch ? playText('startAgain') : String(err), 'warning');
    }
  }

  // The start this launcher is giving back. Its own `start_rejected` must not
  // replace the reason already on screen.
  let returningStart: { rejected: boolean } | null = null;
  // A start it could not give back. The lobby's own `start_rejected` ends it.
  let unreturnedStart: { matchId: string; channelId: string } | null = null;

  /** The lobby has committed this match for everyone. Without this player's
   * game the others would wait out the whole connection window, so finish the
   * match: the lobby then cancels a start that is still connecting and frees
   * the room. Never for a match in play, which it would end for this player. */
  async function abandonStart(matchId: string): Promise<void> {
    const rm = state.online.room;
    const { channelId } = rm;
    const held = () => rm.activeMatchId === matchId || state.online.resumableMatch?.matchId === matchId;
    if (!matchId || !held()) return;
    const returning = { rejected: false };
    returningStart = returning;
    try {
      applyLobbyEvents(await sendLobbyCommand('finish', { match_id: matchId, back_to_room: !rm.isQuickMatch }));
    } catch (err) {
      // Another player, or this player's own game, can have cancelled it first.
      if (!returning.rejected && !String(err).includes('unknown_match')) {
        if (held()) unreturnedStart = { matchId, channelId };
        return;
      }
    } finally {
      if (returningStart === returning) returningStart = null;
    }
    if (dropStart(matchId, channelId)) returnToLobby();
    renderAll();
  }

  /** Forget a start that is over before it became a match. Says whether that
   * closed a Quick Match room here, which the lobby still has to hear. */
  function dropStart(matchId: string, channelId: string): boolean {
    const rm = state.online.room;
    if (rm.activeMatchId === matchId) rm.activeMatchId = null;
    if (state.online.resumableMatch?.matchId === matchId) state.online.resumableMatch = null;
    // A newer match or room is none of its business.
    if (!rm.isQuickMatch || rm.activeMatchId || rm.channelId !== channelId) return false;
    // The pair would start again as soon as both were ready, and fail again.
    clearLiveRoomState();
    return true;
  }

  // The join under way that takes this player out of a Quick Match.
  let returningToLobby: { rejected: boolean } | null = null;

  /** Leave a Quick Match room whose game has closed. The lobby refuses while
   * the match is still on, so `match` then stays open to reconnect to. */
  function leaveQuickMatchRoom(match: ResumableMatchInfo | null = null): void {
    clearLiveRoomState();
    renderAll();
    returnToLobby(match);
  }

  /** A search, Cancel or Leave since then outdates a move to a room. A failed one has no answer to wait for. */
  type Move = { to: string; answer: Promise<LobbyEventsPayload> | null; outdated: boolean };
  /** The player's moves to a room, or by a Cancel to the public lobby, until they are there or the
   * lobby has answered, and the last one to a room. */
  const moves = new Set<Move>();
  let lastMove: Move = { to: '', answer: null, outdated: false };
  /** The last move to each room, by its name in lower case. */
  const picks = new Map<string, Move>();
  /** The answers to the moves made since the last search began. */
  const newPicks = () => [...picks.values()].flatMap(({ answer, outdated }) => answer && !outdated ? [answer] : []);
  /** What the player does next outdates the rooms they picked before. Once the lobby has heard of it,
   * nothing is left to do in the last one either. */
  function outdatePicks(heard = true): void {
    for (const move of picks.values()) move.outdated = true;
    if (heard) lastMove = { to: '', answer: null, outdated: true };
  }

  /** Whether the player is in this room, and nothing that the lobby has heard of takes them out of it. */
  function staysIn(name: string): boolean {
    const { room, qm } = state.online;
    const there = room.channelName.toLowerCase() === name.toLowerCase();
    return there && moves.size === 0 && !(state.qm.searching && qm.asked);
  }

  /** The lobby has let the player in there, or has answered that move. It is done with the ones before too. */
  function arrive(place: string, move = [...moves].find(({ to }) => to.toLowerCase() === place.toLowerCase())): void {
    if (!move || !moves.has(move)) return;
    for (const done of moves) {
      moves.delete(done);
      if (done === move) break;
    }
    if (![...moves].some(({ to }) => to === 'Lob_41_2')) state.online.qm.cancelling = null;
  }

  /** Moves the player to the room that `ask` joins or creates. */
  async function moveTo(name: string, ask: () => Promise<LobbyEventsPayload>): Promise<void> {
    const answer = ask(), move: Move = { to: name, answer, outdated: false };
    lastMove = move;
    moves.add(move);
    picks.set(name.toLowerCase(), move);
    try {
      applyLobbyEvents(await answer);
      moves.delete(move);
    } catch (err) {
      move.answer = null;
      // A Cancel since then takes the player to the public lobby by itself.
      if (moves.delete(move)) returnFromFailedMove(err);
      throw err;
    }
  }

  /** What follows once the player is in the room they have asked for last. */
  let whenIn: (() => void) | undefined;

  /** Joins a room once, however often the player asks, unless they have gone elsewhere since.
   * The last `joined` runs once the player is in, if they are not on their way out again. */
  async function joinRoom(name: string, key = '', joined?: () => void): Promise<void> {
    const wanted = () => lastMove.to === name && !lastMove.outdated;
    whenIn = joined;
    if (moves.has(lastMove) && wanted()) return;
    const { qm } = state.online;
    // The player may pick even the room of a match they have cancelled.
    if (qm.dropped && name.toLowerCase() === quickMatchRoomName(qm.dropped).toLowerCase()) qm.dropped = null;
    try {
      const done = moveTo(name, () => joinLobbyRoom(name, key)), move = lastMove;
      await done;
      if (lastMove === move) whenIn?.();
    } catch (err) {
      // An invite can come before the room list that shows the lock, or with an old password.
      const asks = String(err).includes('room_password') && wanted() && !isModalOpen();
      if (asks) openJoinPasswordModal(name, whenIn);
      if (key || !asks) showToast(String(err), 'warning');
    }
  }

  /** The room the player was in can have closed meanwhile. A match that is still on keeps them there. */
  function returnFromFailedMove(err: unknown): void {
    if (err === QUICK_MATCH_GAVE_WAY) return;
    if (!state.online.resumableMatch || !String(err).includes('match_active')) returnToLobby();
  }

  /** The player may have moved on to another room or search already, or be on their way. A Cancel
   * takes them to the public lobby by itself. */
  const movedOn = () => moves.size > 0 || state.online.room.inRoom || state.qm.searching || state.online.qm.inQueue;

  /** The player's room has closed, which they hear only if they have not moved on. */
  let roomClosed = false;

  function returnToLobby(match: ResumableMatchInfo | null = null): void {
    if (!state.online.connected || movedOn()) return;
    if (roomClosed) showToast(L('Room closed', '房间已关闭', 'Raum geschlossen', 'ห้องถูกปิดแล้ว', 'Phòng đã đóng'), 'info');
    roomClosed = false;
    const returning = { rejected: false };
    returningToLobby = returning;
    void sendLobbyCommand('join', { channel: 'Lob_41_2', key: '' })
      .then((r) => {
        if (state.online.resumableMatch === match) state.online.resumableMatch = null;
        applyLobbyEvents(r);
        renderAll();
      })
      .catch((err) => {
        // The start was called off since the lobby was asked, so ask again.
        if (returning.rejected) {
          returnToLobby();
          return;
        }
        if (!String(err || '').toLowerCase().includes('match_active')) return;
        if (match) {
          state.online.resumableMatch = match;
          renderAll();
        }
          showToast(
            L(
              'Match is still active on the lobby — click "Reconnect to Match" to rejoin',
              '大厅中对局仍在进行 — 请点击「重连对局」返回比赛',
              'Match ist in der Lobby noch aktiv — klicke „Wiederverbinden“',
              'แมตช์ยังดำเนินอยู่บนล็อบบี้ — คลิก "เชื่อมต่อกลับเข้าแมตช์" เพื่อกลับเข้าสู่เกม',
              'Trận đấu vẫn đang diễn ra trên sảnh — nhấn "Kết nối lại trận" để vào lại'
            ),
            'warning'
          );
      })
      .finally(() => {
        if (returningToLobby === returning) returningToLobby = null;
      });
  }

  /** The game closed without a sign that the match had begun. Its own record
   * of a match in play settles it, as the lobby's word can have been missed. */
  async function abandonUnstartedMatch(matchId: string): Promise<boolean> {
    const recorded = await fetchRejoinOffer().then((offer) => offer?.matchId === matchId, () => true);
    const match = state.online.resumableMatch;
    if (recorded || (match?.matchId === matchId && match.pingsConfirmed)) return false;
    await abandonStart(matchId);
    return true;
  }

  async function handleGameStartedEvent(payload: Record<string, unknown>): Promise<void> {
    const rm = state.online.room;
    rm.startPending = false;
    rm.startSuppressedAutoReady = false;
    rm.visitingLobby = false;
    rm.visitLobbyPending = false;
    const matchId = String(payload.match_id || '');
    // A repeated start fails because this match's own game is already open.
    const alreadyOpen = Boolean(state.engine.running) && state.online.resumableMatch?.matchId === matchId;
    unreturnedStart = null;
    rm.rejectedMatchId = null;
    rm.activeMatchId = matchId;
    rm.compatibility.clear();
    triggerLobbyCue(
      'matchStarting',
      L('VERA20k — Match Starting!', 'VERA20k — 对局启动！', 'VERA20k — Match startet!', 'VERA20k — เริ่มแมตช์แล้ว!', 'VERA20k — Trận đấu bắt đầu!'),
      rm.channelName
        ? L(
            `Launching VERA20k for room "${rm.channelName}"`,
            `房间「${rm.channelName}」正在启动游戏`,
            `VERA20k wird für Raum „${rm.channelName}“ gestartet`,
            `กำลังเริ่ม VERA20k สำหรับห้อง "${rm.channelName}"`,
            `Đang khởi chạy VERA20k cho phòng "${rm.channelName}"`
          )
        : L(
            'Launching VERA20k via Cloudflare Relay',
            '正在通过 Cloudflare 中继启动 VERA20k',
            'VERA20k wird über Cloudflare-Relay gestartet',
            'กำลังเริ่ม VERA20k ผ่านรีเลย์ Cloudflare',
            'Đang khởi chạy VERA20k qua Cloudflare Relay'
          )
    );
    if (!state.engine.veraBin || !state.engine.ra2Dir) {
      showToast(
        L(
          'Match started, but VERA20k binary/RA2 folder is not configured!',
          '对局已开始，但尚未配置 VERA20k 程序或 RA2 目录！',
          'Match gestartet, aber VERA20k-Programm/RA2-Ordner nicht konfiguriert!',
          'แมตช์เริ่มแล้ว แต่ยังไม่ได้ตั้งค่าไฟล์ VERA20k หรือโฟลเดอร์ RA2!',
          'Trận đấu đã bắt đầu nhưng chưa cấu hình VERA20k / thư mục RA2!'
        ),
        'warning'
      );
      openAccountModal();
      await abandonStart(matchId);
      return;
    }
    const hostOpts = rm.hostOptions || buildHostOptionsPayload();
    const mapMeta = (hostOpts.map_metadata || {}) as Record<string, unknown>;
    const mapName = String(mapMeta.display_name || mapText(state.activeRoom.mapId).name);
    if (rm.localMapPath) recordRecentMap(rm.localMapPath);
    const backToRoom = !rm.isQuickMatch;
    const tournament = rm.tournament ?? (rm.isQuickMatch ? 1 : 0);
    if (matchId) {
      const usersArr = Array.isArray(payload.users) ? payload.users : [];
      state.online.resumableMatch = {
        matchId,
        gameStarted: payload,
        hostOptions: hostOpts,
        pings: new Array<number>(usersArr.length).fill(0),
        pingsConfirmed: false,
        mapPath: rm.localMapPath,
        mapName,
        backToRoom,
        tournament,
      };
    }
    showToast(
      L(
        'Match started — launching VERA20k via Cloudflare Relay…',
        '比赛已启动 — 正在通过 Cloudflare 中继启动 VERA20k…',
        'Match gestartet — VERA20k wird über Cloudflare-Relay gestartet…',
        'แมตช์เริ่มแล้ว — กำลังเปิด VERA20k ผ่านรีเลย์ Cloudflare…',
        'Trận đã bắt đầu — đang mở VERA20k qua Cloudflare Relay…'
      ),
      'success'
    );
    try {
      state.engine.lastLaunchMeta = null;
      const res = await launchOnlineMatch(
        state.engine.veraBin,
        state.engine.ra2Dir,
        onlineRoomModFolder(rm.isQuickMatch),
        payload,
        hostOpts,
        rm.localMapPath,
        backToRoom,
        tournament > 0 ? tournament : undefined
      );
      showToast(
        L(
          `Online multiplayer match launched (PID ${res.pid})`,
          `多人对战已启动 (PID ${res.pid})`,
          `Online-Mehrspielerpartie gestartet (PID ${res.pid})`,
          `เริ่มแมตช์ออนไลน์แล้ว (PID ${res.pid})`,
          `Đã khởi chạy trận trực tuyến (PID ${res.pid})`
        ),
        'success'
      );
    } catch (err) {
      showToast(
        L(
          `Failed to launch online match: ${String(err)}`,
          `启动在线对战失败：${String(err)}`,
          `Online-Match konnte nicht gestartet werden: ${String(err)}`,
          `เริ่มแมตช์ออนไลน์ล้มเหลว: ${String(err)}`,
          `Không thể khởi chạy trận trực tuyến: ${String(err)}`
        ),
        'warning'
      );
      if (!alreadyOpen) await abandonStart(matchId);
    }
  }

  // How often an offer was dropped. One the launcher is still reading then is void as well.
  let drops = 0;

  async function refreshRejoinOffer(): Promise<boolean> {
    if (!isLiveOnline() || state.engine.running || state.online.resumableMatch) return false;
    const base = state.online.lobbyUrl;
    const player = state.online.playerId;
    const before = drops;
    const offer = await fetchRejoinOffer().catch(() => null);
    if (base !== state.online.lobbyUrl || player !== state.online.playerId ||
        state.engine.running || state.online.resumableMatch) return false;
    // The room can reopen before the game has closed, or before its offer is read.
    if (offer && (drops !== before || offer.matchId === state.online.endedMatchId)) {
      void forgetRejoin(offer.matchId).catch(() => {});
      return false;
    }
    clearTimeout(offerExpiry);
    state.online.rejoinOffer = offer && offer.expiresEpochMs > Date.now() ? offer : null;
    if (offer && state.online.rejoinOffer) {
      offerExpiry = setTimeout(() => {
        if (state.online.rejoinOffer !== offer) return;
        state.online.rejoinOffer = null;
        // Let the native owner expire the file, unless a new game holds it.
        void fetchRejoinOffer().catch(() => {});
        renderAll();
      }, offer.expiresEpochMs - Date.now());
    }
    return Boolean(state.online.rejoinOffer);
  }

  /** The match on offer is over, or the player has gone on to other players: the lobby lets
   * nobody back into it then. */
  function dropRejoinOffer(): void {
    drops += 1;
    const offer = state.online.rejoinOffer;
    if (!offer) return;
    clearTimeout(offerExpiry);
    state.online.rejoinOffer = null;
    void forgetRejoin(offer.matchId).catch(() => {});
  }

  async function triggerResumeOnlineMatch(): Promise<void> {
    const rmMatch = state.online.resumableMatch;
    const match = rmMatch ?? state.online.rejoinOffer;
    if (!match || state.online.rejoining || state.engine.running || state.online.signInBusy) return;
    if (!isTauriRuntime() || (rmMatch && !state.online.connected)) {
      openOnlineAuthModal('signin');
      return;
    }
    if (!state.engine.veraBin || !state.engine.ra2Dir) {
      showToast(
        L(
          'Configure VERA20k binary and Retail YR folder first.',
          '请先配置 VERA20k 程序与原版尤里的复仇目录。',
          'Bitte zuerst das VERA20k-Programm und den Original-YR-Ordner konfigurieren.',
          'กรุณาตั้งค่าไฟล์โปรแกรม VERA20k และโฟลเดอร์เกม YR ก่อน',
          'Hãy cấu hình tệp VERA20k và thư mục YR gốc trước.'
        ),
        'warning'
      );
      openAccountModal('install');
      return;
    }
    state.online.rejoining = true;
    renderAll();
    try {
      showToast(
        L(
          'Requesting fresh match resume grant…',
          '正在请求中继重连票据…',
          'Fordere neue Wiederverbindungs-Freigabe an…',
          'กำลังขอตั๋วเชื่อมต่อแมตช์ใหม่…',
          'Đang yêu cầu vé kết nối lại trận đấu…'
        ),
        'info'
      );
      state.engine.lastLaunchMeta = null;
      const res = rmMatch
        ? await resumeOnlineMatch(
            state.engine.veraBin,
            state.engine.ra2Dir,
            onlineRoomModFolder(rmMatch.backToRoom === false || state.online.room.isQuickMatch),
            rmMatch.matchId,
            rmMatch.gameStarted,
            rmMatch.hostOptions,
            rmMatch.pings,
            rmMatch.mapPath,
            rmMatch.backToRoom ?? !state.online.room.isQuickMatch,
            rmMatch.tournament ?? (state.online.room.tournament ?? (state.online.room.isQuickMatch ? 1 : 0))
          )
        : await rejoinSavedMatch(state.engine.veraBin, state.engine.ra2Dir, match.matchId);
      if ('backToRoom' in res) {
        // Restore the host's starting point before room_reopened rebuilds
        // the returning roster. The lobby omits options if anyone left.
        const rm = state.online.room;
        rm.isQuickMatch = !res.backToRoom;
        if (res.backToRoom) {
          rm.localMapPath = res.mapPath;
          rm.officialRuleset = res.officialRuleset;
          hydrateActiveRoomFromHostOptions(0, res.hostOptions);
        }
      }
      state.online.rejoinOffer = null;
      // A place the lobby gave back is worth keeping, whatever happens next.
      if (rmMatch) rmMatch.pingsConfirmed = true;
      state.online.room.activeMatchId = match.matchId;
      showToast(
        L(
          `Reconnected to active match (PID ${res.pid})`,
          `已重连至对局 (PID ${res.pid})`,
          `Wieder mit laufendem Match verbunden (PID ${res.pid})`,
          `เชื่อมต่อกลับเข้าสู่แมตช์แล้ว (PID ${res.pid})`,
          `Đã kết nối lại trận đang diễn ra (PID ${res.pid})`
        ),
        'success'
      );
    } catch (err) {
      const msg = String(err);
      showToast(msg, 'warning');
      if (!rmMatch) {
        await refreshRejoinOffer();
      } else if (msg.toLowerCase().includes('unknown_match') || msg.toLowerCase().includes('404') || msg.toLowerCase().includes('409')) {
        state.online.resumableMatch = null;
        if (state.online.room.inRoom && state.online.room.isQuickMatch) leaveQuickMatchRoom();
        renderAll();
      }
    } finally {
      state.online.rejoining = false;
      renderAll();
    }
  }

  function applyResolvedQuickMatchSetup(): void {
    const paired = state.online.qm.paired;
    const rm = state.online.room;
    if (!paired || !rm.isHost || !rm.isQuickMatch) return;

    const selectable = getSelectableCountries().map((c) => c.index);
    const resolved = resolveQuickMatchPicks(paired.seed, paired.host, paired.guest, selectable);
    const r = state.activeRoom;
    r.gameModeId = 1;
    r.modeId = 1;
    r.mode = 'Battle';
    r.teamsCount = 0;
    r.maxUsers = 2;
    r.watching = 'live';
    r.options.speed = '60 FPS (Fast)';
    r.options.credits = 10000;
    r.options.unitCount = 10;
    r.options.techLevel = 10;
    r.options.shortGame = true;
    r.options.superweapons = false;
    r.options.mcvRepacks = true;
    r.options.noHarvesterAutoAttack = false;
    r.options.computerTakeover = false;
    r.options.upgradeCrateLimit = 0;
    r.options.extraUpgradeCrates = false;
    r.options.terrainDeformation = false;
    r.options.buildingQueue = false;
    r.options.superweaponLimit = 0;
    r.options.bans = { yuri: false, france: false, spy: false, stolenTech: false };
    rm.autoReady = true;
    rm.startSuppressedAutoReady = false;
    rm.pendingReadyPayload = null;
    rm.readyTogglePending = false;
    rm.officialMapFileName = null;
    rm.roomEdition = 'yr';
    rm.randomMapMeta = null;
    rm.stagingDigest = '';
    rm.localMapProbe = null;
    rm.localMapProbeModeId = null;

    const official2p = getOfficialQuickMatchMaps();
    const local2p = selectQuickMatchLocalMaps({
      localMaps: state.localMaps,
      hdPreviews: state.hdPreviews,
      cardPreviews: state.mapCardPreviews,
    });
    if (official2p.length > 0) {
      const picked = official2p[pickQuickMatchMapIndex(paired.seed, official2p.length)];
      rm.localMapPath = null;
      rm.officialMapFileName = picked.file;
      rm.localMapProbe = null;
      r.mapId = guessFeaturedMapId(picked.name || picked.file);
    } else if (local2p.length > 0) {
      const picked = local2p[pickQuickMatchMapIndex(paired.seed, local2p.length)];
      rm.localMapPath = picked.path;
      rm.officialMapFileName = null;
      rm.localMapProbe = null;
      r.mapId = guessFeaturedMapId(picked.name || picked.filename);
    } else {
      rm.localMapPath = null;
      rm.officialMapFileName = null;
      rm.localMapProbe = null;
      const featured2p = Object.values(MAPS).filter((m) => m.capacity === 2 || m.spawns.length === 2);
      if (featured2p.length > 0) {
        const picked = featured2p[pickQuickMatchMapIndex(paired.seed, featured2p.length)];
        r.mapId = picked.id;
      }
    }

    const myNick = (state.online.nickname || state.user.name).toLowerCase();
    const makeSeat = (entry: { name: string; country: number; color: number }, isHostSeat: boolean): RoomSeat => {
      const lad = lookupLadderEntry(entry.name);
      return {
        id: `human-${entry.name}`,
        name: entry.name,
        isHost: isHostSeat,
        isMe: entry.name.toLowerCase() === myNick,
        isAi: false,
        os: lad?.os ?? null,
        badge: lad?.badge || '',
        team: 0,
        country: countryIndexToLabel(entry.country, false),
        colorIdx: getLobbyColor(entry.color).index,
        colorRandom: false,
        start: 0,
        ready: false,
      };
    };
    r.seats = [makeSeat(resolved.host, true), makeSeat(resolved.guest, false)];
    r.spectators = [];
    r.queue = [];
    r.spectatorQueue = [];
  }

  function maybeAutoStartQuickMatch(): void {
    const rm = state.online.room;
    if (!rm.inRoom || !rm.isHost || !rm.isQuickMatch || rm.qmAutoStarted || rm.startPending || rm.activeMatchId) return;
    const humans = state.activeRoom.seats.filter(s => !s.isAi);
    if (humans.length !== 2 || !humans.every(s => rm.readyMap[s.name])) return;
    if (!allParticipantsReady(rm, participantReadiness(rm, state.activeRoom, true))) return;
    rm.qmAutoStarted = true;
    void startOnlineRoomMatch();
  }

  async function handleQuickMatchPairing(qmData: QuickMatchPairing): Promise<void> {
    invalidatePendingBotTakeover();
    // The search stays on the page, with its Cancel button, until the room opens.
    ensureQuickMatchSearchTimerStarted();
    state.online.qm.paired = qmData;
    state.online.qm.dropped = null;
    state.online.room.isQuickMatch = true;
    state.online.room.qmAutoStarted = false;
    const myNick = (state.online.nickname || state.user.name).toLowerCase();
    const roomName = quickMatchRoomName(qmData);
    const isHost = qmData.host.name.toLowerCase() === myNick;
    const opponentName = isHost ? qmData.guest.name : qmData.host.name;
    triggerLobbyCue(
      'matchFound',
      L('VERA20k — Quick Match Found!', 'VERA20k — 快速匹配成功！', 'VERA20k — Schnellspiel gefunden!', 'VERA20k — พบคู่ต่อสู้จับคู่ด่วน!', 'VERA20k — Đã tìm thấy trận Đấu Nhanh!'),
      L(`Opponent: ${opponentName}`, `对手：${opponentName}`, `Gegner: ${opponentName}`, `คู่ต่อสู้: ${opponentName}`, `Đối thủ: ${opponentName}`)
    );
    state.online.qm.statusLines.push(
      L(
        `Match found! ${qmData.host.name} vs ${qmData.guest.name} (seed ${qmData.seed})`,
        `匹配成功！${qmData.host.name} 对阵 ${qmData.guest.name}（种子 ${qmData.seed}）`,
        `Match gefunden! ${qmData.host.name} gegen ${qmData.guest.name} (Seed ${qmData.seed})`,
        `พบแมตช์แล้ว! ${qmData.host.name} ปะทะ ${qmData.guest.name} (ซี้ด ${qmData.seed})`,
        `Đã tìm thấy trận! ${qmData.host.name} vs ${qmData.guest.name} (seed ${qmData.seed})`
      )
    );
    showToast(
      L(
        `Quick Match found! Opponent: ${opponentName}`,
        `匹配成功！对手：${opponentName}`,
        `Schnellspiel gefunden! Gegner: ${opponentName}`,
        `จับคู่ด่วนสำเร็จ! คู่ต่อสู้: ${opponentName}`,
        `Tìm trận thành công! Đối thủ: ${opponentName}`
      ),
      'success'
    );
    renderAll();

    const over = () => !state.qm.searching || state.online.qm.paired !== qmData;
    const createRoom = async () => {
      if (isTauriRuntime() && state.engine.veraBin && !state.engine.liveProbeJson && !state.user.activeMod) {
        await ensureQuickMatchProbeReady();
        // The player can have picked another room since the search began.
        if (over() || newPicks().length > 1) throw QUICK_MATCH_GAVE_WAY;
      }
      state.online.room.seed = qmData.seed;
      state.online.room.seedFromHostOptions = false;
      state.online.room.autoReady = true;
      state.online.room.startSuppressedAutoReady = false;
      return createLobbyRoom(roomName, 2, '', true, 1, true);
    };
    try {
      await moveTo(roomName, isHost ? createRoom : () => joinPairedQuickMatch(roomName));
    } catch (err) {
      // The room is there after all, or the player has not waited for it.
      if (over()) return;
      state.online.room.isQuickMatch = false;
      state.online.room.tournament = null;
      failQuickMatch(
        err,
        L(
          `Quick Match join failed: ${String(err)}`,
          `加入快速匹配失败：${String(err)}`,
          `Beitritt zum Schnellen Spiel fehlgeschlagen: ${String(err)}`,
          `เข้าร่วมจับคู่ด่วนล้มเหลว: ${String(err)}`,
          `Tham gia Đấu Nhanh thất bại: ${String(err)}`
        )
      );
    }
  }

  /** Gives the opponent of a Quick Match 30 seconds to come into this new room, as the game does. */
  function waitForOpponent(): void {
    const { channelId } = state.online.room;
    setTimeout(() => {
      const rm = state.online.room;
      if (rm.channelId !== channelId || rm.members.length > 1) return;
      const text = L(
        'Your opponent is not here. You can leave the room and search again.',
        '对手不在房间内。您可以离开房间并重新匹配。',
        'Dein Gegner ist nicht da. Du kannst den Raum verlassen und neu suchen.',
        'คู่ต่อสู้ไม่อยู่ในห้อง คุณสามารถออกจากห้องแล้วค้นหาใหม่ได้',
        'Đối thủ không có trong phòng. Bạn có thể rời phòng và tìm lại.'
      );
      rm.roomChatLines.push({ time: formatTimeFromEpoch(), from: 'System', system: true, text });
      showToast(text, 'warning');
      renderAll();
    }, 30_000);
  }

  /** The search is over, so what the lobby has yet to say of it or its match no longer counts. */
  function dropQuickMatch(): void {
    const { qm } = state.online;
    qm.cancelled = true;
    qm.dropped = qm.paired ?? qm.dropped;
    qm.paired = null;
  }

  /** A search, or the way to the room of its match, has failed. */
  function failQuickMatch(err: unknown, notice = String(err)): void {
    leaveQuickMatchQueueIfActive(false);
    dropQuickMatch();
    if (err !== QUICK_MATCH_GAVE_WAY) showToast(notice, 'warning');
    // That takes them out of the queue too, where the lobby may still have them.
    returnFromFailedMove(err);
    renderAll();
  }

  /** Takes the player out of the queue, or out of the room of a match found there. */
  function cancelQuickMatch(): void {
    const { qm, room } = state.online;
    const heard = qm.asked || qm.paired !== null;
    dropQuickMatch();
    // The lobby has not heard of this search yet: the player stays in their room, or on the way to one.
    if (!heard && (room.inRoom || moves.size > 0)) return;
    qm.stray = false;
    // It also takes them out of any room they have asked for before.
    outdatePicks();
    const move: Move = { to: 'Lob_41_2', answer: null, outdated: false };
    moves.add(move);
    qm.cancelling = cancelQuickMatchQueue().then((news) => {
      applyLobbyEvents(news);
      arrive(move.to, move);
    }, () => {
      moves.delete(move);
      if (qm.cancelled && qm.stray) strayed();
    });
  }

  /** A request from before the Cancel was slow, and has put the player in the queue or the room
   * after all. The cancel still on its way takes them out of there, or the room they have asked
   * for since, or else another cancel does. */
  function strayed(): void {
    state.online.qm.stray = true;
    if (moves.size === 0) cancelQuickMatch();
  }

  /** The lobby has moved this player, which ends the search that had put them in the queue. */
  function leftQuickMatchQueue(): void {
    if (state.online.qm.inQueue) leaveQuickMatchQueueIfActive(false);
  }

  function applyLobbyEvents(payload: LobbyEventsPayload): void {
    if (!payload || !Array.isArray(payload.events) || payload.events.length === 0) return;
    let structuralDirty = false;
    let roomLiveDirty = false;
    let checkQuickMatch = false;
    let left = false;
    let qmLiveDirty = false;
    let ladderRatingsDirty = false;
    let chatDirty = false;
    let membersDirty = false;
    let pendingHostPublish: 'none' | 'options' | 'upload' = 'none';
    const scheduleHostPublish = (upload: boolean): void => {
      if (upload) pendingHostPublish = 'upload';
      else if (pendingHostPublish === 'none') pendingHostPublish = 'options';
    };
    const namesToFetch: string[] = [];

    for (const ev of payload.events) {
      if (typeof ev.sequence === 'number') {
        if (state.online.seenSeqs.has(ev.sequence)) continue;
        if (state.online.seenSeqs.size > 5000) state.online.seenSeqs.clear();
        state.online.seenSeqs.add(ev.sequence);
      }
      const p = (ev.payload || {}) as Record<string, unknown>;
      if (ev.kind === 'joined' || ev.kind === 'created' || ev.kind === 'room_reopened') {
        const ch = p.channel as Record<string, unknown> | undefined;
        const chName = String(ch?.name || '');
        const chKind = Number(ch?.kind ?? 0);
        const rawMembers = Array.isArray(p.members) ? (p.members as Record<string, unknown>[]) : [];
        const parsedMembers = rawMembers.map((m) => ({
          player_id: String(m.player_id || ''),
          name: String(m.name || ''),
          flags: Number(m.flags || 0),
          squad: m.squad ? String(m.squad) : undefined,
          clan_tag: m.clan_tag ? String(m.clan_tag) : undefined,
        }));
        for (const m of parsedMembers) {
          if (m.name && m.name !== 'matchbot') namesToFetch.push(m.name);
        }
        left = roomClosed = false;

        if (chName === 'Lob_41_2') {
          state.online.members = parsedMembers;
          if (p.visit === true) {
            state.online.room.visitLobbyPending = false;
            if (
              state.online.room.inRoom &&
              state.subTab === 'room' &&
              state.chatChannel === 'room'
            ) {
              state.online.room.visitingLobby = false;
              if (isTauriRuntime() && state.online.connected && state.online.features.includes('visit_lobby')) {
                void sendLobbyCommand('end_visit', {})
                  .then((r) => applyLobbyEvents(r))
                  .catch(() => {});
              }
            } else {
              state.online.room.visitingLobby = true;
            }
            membersDirty = true;
          } else {
            arrive(chName);
            leftQuickMatchQueue();
            structuralDirty = true;
          }
        } else if (chName === 'Lob_40_0') {
          if (state.online.qm.cancelled) {
            strayed();
            continue;
          }
          // The last search is still being cancelled, and the new one has yet to ask.
          if (state.qm.searching && !state.online.qm.asked) continue;
          state.online.qm.inQueue = true;
          dropRejoinOffer();
          ensureQuickMatchSearchTimerStarted();
          structuralDirty = true;
        } else if (chKind === 41 && chName) {
          arrive(chName);
          const { dropped } = state.online.qm;
          const isQuickMatch = (Number(ch?.game_flags) & 0x1800) !== 0;
          if (isQuickMatch && dropped && chName === quickMatchRoomName(dropped)) {
            // A search begun since the Cancel takes the player out of this room by itself.
            if (!state.qm.searching) strayed();
            continue;
          }
          // A search begun on the way to this room, or at the end of its match, goes on, and its page stays open.
          const before = ev.kind === 'room_reopened' || picks.get(chName.toLowerCase())?.outdated === true;
          const searchesOn = state.qm.searching && before;
          if (!searchesOn) {
            leaveQuickMatchQueueIfActive(false);
            state.online.qm.cancelled = true;
            state.topSection = 'multiplayer';
            state.subTab = 'room';
          }
          state.chatChannel = 'room';
          state.online.qm.stray = false;
          structuralDirty = true;
          const rm = state.online.room;
          const myNick = (state.online.nickname || state.user.name).toLowerCase();
          const hostMem = parsedMembers.find((m) => Boolean(m.flags & 1)) || parsedMembers[0];
          // Whoever joins twice is there already, and does not get the settings again.
          const again = ev.kind === 'joined' && rm.inRoom && rm.channelId === String(ch?.id || chName);
          if (!again) dropRejoinOffer();
          if (ev.kind === 'room_reopened') state.online.endedMatchId = rm.activeMatchId;
          if (again && rm.hostName === hostMem?.name) continue;
          pendingHostUpload = null;
          rm.mapUploadFailed = null;
          pendingHostPublish = 'none';
          rm.inRoom = true;
          rm.channelName = chName;
          rm.channelId = String(ch?.id || chName);
          state.queuedRunningIds.delete(rm.channelId);
          state.queuedRunningIds.delete(chName);
          rm.tournament = ch && ch.tournament !== undefined ? Number(ch.tournament) || 0 : null;
          if (ch && ch.game_flags !== undefined) {
            rm.isQuickMatch = isQuickMatch;
          }
          rm.members = parsedMembers;
          rm.hostName = hostMem?.name || state.online.nickname || state.user.name;
          rm.isHost = rm.hostName.toLowerCase() === myNick;
          notices.reset();
          if (ev.kind === 'joined') notices.joined(state.online.nickname || state.user.name);
          resetRoomReports(rm);
          rm.activeMatchId = null;
          rm.startPending = false;
          rm.startSuppressedAutoReady = false;
          rm.visitingLobby = false;
          rm.visitLobbyPending = false;
          if (ev.kind === 'room_reopened') {
            rm.roomChatLines.push({
              time: formatTimeFromEpoch(),
              from: 'System',
              system: true,
              text: L(
                'Match ended — room reopened for rematch.',
                '上一局已结束，房间已重新开放，可立即开始下一局！',
                'Match beendet — Raum für Revanche wieder geöffnet.',
                'จบแมตช์แล้ว — เปิดห้องอีกครั้งสำหรับนัดล้างตา',
                'Trận đấu kết thúc — phòng đã mở lại để tái đấu.'
              ),
            });
          } else {
            rm.officialMapFileName = null;
            rm.roomEdition = 'yr';
            if (ev.kind === 'created' || ev.kind === 'joined') {
              rm.officialRuleset = null;
              rm.revision = 0;
              rm.hostOptions = null;
              announcedOptions = null;
              announcedAt = ev.sequence ?? 0;
              rm.roomProbe = null;
              rm.autoReady = true;
              if (ev.kind === 'joined' || (!rm.isQuickMatch && rm.seedFromHostOptions)) {
                rm.seed = 4242;
                rm.seedFromHostOptions = false;
              }
            }
            if (!rm.isHost) {
              rm.localMapPath = null;
              rm.localMapProbe = null;
              rm.localMapProbeModeId = null;
              rm.officialRuleset = null;
              rm.roomProbe = null;
            }
            rm.roomChatLines = [];
          }

          const r = state.activeRoom;
          const prevSeatsByName = new Map(
            r.seats.filter((s) => !s.isAi).map((s) => [s.name.toLowerCase(), s])
          );
          const prevAiSeats =
            ev.kind === 'room_reopened' &&
            resolveOnlineGameModeForEdition(
              getActiveRoomMode().id,
              state.engine.liveProbeJson,
              rm.roomEdition
            ).allowsAi
              ? r.seats
                  .filter((s) => s.isAi)
                  .map((s) => ({
                    ...s,
                    ready: true,
                    ...(s.aiMetadata ? { aiMetadata: cloneAiSeatMetadata(s.aiMetadata) } : {}),
                  }))
              : [];
          r.joined = true;
          r.id = rm.channelId;
          r.name = chName;
          r.nameZh = chName;
          r.nameDe = chName;
          r.maxUsers = Number(ch?.max_users || r.maxUsers || 30);
          r.closedSeats = 0;
          const joinPalette: ColorEntry[] = getRoomColorPalette().map((c) => ({ index: c.index, hex: c.hex }));
          const usedJoinColors: number[] = [];
          const reopenedHumans: RoomSeat[] = parsedMembers.map((m, idx) => {
            const prev = ev.kind === 'room_reopened' ? prevSeatsByName.get(m.name.toLowerCase()) : undefined;
            const lad = lookupLadderEntry(m.name);
            const colorIdx = prev ? prev.colorIdx : pickFreeColorIndex(usedJoinColors, joinPalette, idx);
            usedJoinColors.push(colorIdx);
            return {
              id: `human-${m.name}`,
              name: m.name,
              isHost: m.name.toLowerCase() === rm.hostName.toLowerCase(),
              isMe: m.name.toLowerCase() === myNick,
              isAi: false,
              os: lad?.os ?? prev?.os ?? null,
              badge: lad?.badge || prev?.badge || '',
              team: prev ? prev.team : r.teamsCount > 0 ? idx % r.teamsCount : 0,
              country: prev ? prev.country : 'Random',
              colorIdx,
              colorRandom: prev?.colorRandom,
              rawSlotIndex: prev?.rawSlotIndex,
              seatCredits: prev?.name === m.name ? prev.seatCredits : undefined,
              start: prev ? prev.start : 0,
              ready: false,
            };
          });
          const keptAiSeats = prevAiSeats.slice(0, Math.max(0, r.maxUsers - reopenedHumans.length));
          r.seats = [...reopenedHumans, ...keptAiSeats];
          r.spectators = [];
          r.queue = [];
          r.spectatorQueue = [];

          if (ev.kind === 'room_reopened') {
            state.online.resumableMatch = null;
          }
          if (rm.isHost && (ev.kind === 'created' || ev.kind === 'room_reopened')) {
            if (rm.isQuickMatch) {
              if (ev.kind === 'created') waitForOpponent();
              if (state.online.qm.paired && parsedMembers.length >= 2) {
                applyResolvedQuickMatchSetup();
                scheduleHostPublish(true);
              }
            } else {
              // Only seed newly created rooms. A reopened room already has
              // the host's chosen speed, and Quick Match has its own rules.
              if (ev.kind === 'created') r.options = roomPreferences(state.hostRules);
              scheduleHostPublish(true);
            }
          }
        }
      } else if (ev.kind === 'member_joined') {
        const m = p.member as Record<string, unknown> | undefined;
        if (m && m.name) {
          const entry = {
            player_id: String(m.player_id || ''),
            name: String(m.name || ''),
            flags: Number(m.flags || 0),
            squad: m.squad ? String(m.squad) : undefined,
            clan_tag: m.clan_tag ? String(m.clan_tag) : undefined,
          };
          if (entry.name !== 'matchbot') namesToFetch.push(entry.name);
          if (p.visit === true || !state.online.room.inRoom) {
            const idx = state.online.members.findIndex((x) => x.name === entry.name);
            if (idx >= 0) state.online.members[idx] = entry;
            else state.online.members.push(entry);
            membersDirty = true;
          } else {
            const rm = state.online.room;
            const idx = rm.members.findIndex((x) => x.name.toLowerCase() === entry.name.toLowerCase());
            const wasAlreadyInRoom = idx >= 0;
            if (idx >= 0) rm.members[idx] = entry;
            else rm.members.push(entry);
            if (!wasAlreadyInRoom) {
              notices.joined(entry.name);
              rm.allReadyNotifiedKey = null;
            }
            const myNickLower = (state.online.nickname || state.user.name).toLowerCase();
            if (
              !wasAlreadyInRoom &&
              entry.name.toLowerCase() !== myNickLower &&
              entry.name.toLowerCase() !== 'matchbot'
            ) {
              triggerLobbyCue(
                'playerJoined',
                L('Player Joined Room', '玩家加入房间', 'Spieler hat Raum betreten', 'ผู้เล่นเข้าร่วมห้อง', 'Người chơi vào phòng'),
                L(
                  `${entry.name} joined ${rm.channelName}`,
                  `${entry.name} 加入了 ${rm.channelName}`,
                  `${entry.name} ist ${rm.channelName} beigetreten`,
                  `${entry.name} เข้าร่วม ${rm.channelName}`,
                  `${entry.name} đã vào ${rm.channelName}`
                )
              );
            }
            if (
              rm.isHost &&
              rm.isQuickMatch &&
              state.online.qm.paired &&
              entry.name.toLowerCase() === state.online.qm.paired.guest.name.toLowerCase()
            ) {
              applyResolvedQuickMatchSetup();
              scheduleHostPublish(true);
            } else {
              if (
                entry.name.toLowerCase() !== 'matchbot' &&
                !state.activeRoom.seats.some((s) => s.name.toLowerCase() === entry.name.toLowerCase()) &&
                !state.activeRoom.spectators.some((s) => s.name.toLowerCase() === entry.name.toLowerCase())
              ) {
                const lad = lookupLadderEntry(entry.name);
                const openSlots = Math.max(
                  0,
                  state.activeRoom.maxUsers -
                    state.activeRoom.seats.length -
                    Math.max(0, state.activeRoom.closedSeats)
                );
                if (openSlots > 0) {
                  const joinPalette: ColorEntry[] = getRoomColorPalette().map((c) => ({ index: c.index, hex: c.hex }));
                  state.activeRoom.seats.push({
                    id: `human-${entry.name}`,
                    name: entry.name,
                    isHost: false,
                    isMe: entry.name.toLowerCase() === (state.online.nickname || '').toLowerCase(),
                    isAi: false,
                    os: lad?.os ?? null,
                    badge: lad?.badge || '',
                    team:
                      state.activeRoom.teamsCount > 0
                        ? state.activeRoom.seats.length % state.activeRoom.teamsCount
                        : 0,
                    country: 'Random',
                    colorIdx: pickFreeColorIndex(
                      state.activeRoom.seats.map((s) => s.colorIdx),
                      joinPalette,
                      state.activeRoom.seats.length
                    ),
                    start: 0,
                    ready: false,
                  });
                  state.activeRoom.closedSeats = Math.min(
                    state.activeRoom.closedSeats,
                    Math.max(0, state.activeRoom.maxUsers - state.activeRoom.seats.length)
                  );
                } else {
                  const isMeJoiner = entry.name.toLowerCase() === (state.online.nickname || '').toLowerCase();
                  state.activeRoom.spectators.push({
                    id: `spec-${entry.name}`,
                    name: entry.name,
                    os: lad?.os ?? 16.67,
                    isMe: isMeJoiner,
                  });
                  if (!state.activeRoom.queue.some((q) => q.name.toLowerCase() === entry.name.toLowerCase())) {
                    state.activeRoom.queue.push({
                      id: `q-${entry.name}`,
                      name: entry.name,
                      os: lad?.os ?? 16.67,
                      isMe: isMeJoiner,
                    });
                  }
                  if (!state.activeRoom.spectatorQueue.includes(entry.name)) {
                    state.activeRoom.spectatorQueue.push(entry.name);
                  }
                }
              }
              if (rm.isHost) {
                scheduleHostPublish(false);
              }
            }
            structuralDirty = true;
          }
        }
      } else if (ev.kind === 'member_left') {
        const name = String(p.name || '');
        if (name) {
          if (p.visit === true || !state.online.room.inRoom) {
            state.online.members = state.online.members.filter((x) => x.name !== name);
            membersDirty = true;
          } else {
            const rm = state.online.room;
            const nameLower = name.toLowerCase();
            const wasSeated = state.activeRoom.seats.some(
              (s) => !s.isAi && s.name.toLowerCase() === nameLower
            );
            const wasTracked =
              wasSeated ||
              rm.members.some((x) => x.name.toLowerCase() === nameLower) ||
              state.activeRoom.spectators.some((s) => s.name.toLowerCase() === nameLower) ||
              state.activeRoom.queue.some((q) => q.name.toLowerCase() === nameLower) ||
              state.activeRoom.spectatorQueue.some((q) => q.toLowerCase() === nameLower);
            rm.members = rm.members.filter((x) => x.name.toLowerCase() !== nameLower);
            delete rm.readyMap[name];
            rm.allReadyNotifiedKey = null;
            delete rm.mapStatusMap[name];
            rm.compatibility.delete(name);
            notices.forget(name);
            state.activeRoom.seats = state.activeRoom.seats.filter(
              (s) => s.isAi || s.name.toLowerCase() !== nameLower
            );
            state.activeRoom.spectators = state.activeRoom.spectators.filter(
              (s) => s.name.toLowerCase() !== nameLower
            );
            state.activeRoom.queue = state.activeRoom.queue.filter(
              (q) => q.name.toLowerCase() !== nameLower
            );
            state.activeRoom.spectatorQueue = state.activeRoom.spectatorQueue.filter(
              (q) => q.toLowerCase() !== nameLower
            );
            if (rm.isHost && wasTracked) {
              if (wasSeated) promoteRoomQueue();
              scheduleHostPublish(false);
            }
            structuralDirty = true;
          }
        }
      } else if (ev.kind === 'host_changed') {
        const m = (p.member || {}) as Record<string, unknown>;
        const ch = (p.channel || null) as Record<string, unknown> | null;
        const newHost = String(m.name || '');
        if (newHost) {
          const rm = state.online.room;
          pendingHostUpload = null;
          const wasHost = rm.isHost;
          const prevHostName = rm.hostName;
          const newHostLower = newHost.toLowerCase();
          const myNick = (state.online.nickname || state.user.name).toLowerCase();
          rm.hostName = newHost;
          rm.isHost = newHostLower === myNick;
          rm.members = rm.members.map((member) => ({
            ...member,
            flags:
              member.name.toLowerCase() === newHostLower
                ? member.flags | 1
                : member.flags & ~1,
          }));
          notices.reset();
          resetRoomReports(rm);
          rm.startPending = false;
          rm.startSuppressedAutoReady = false;
          rm.allReadyNotifiedKey = null;
          if (ch && typeof ch.name === 'string' && ch.name.trim()) {
            rm.channelName = ch.name;
            state.activeRoom.name = ch.name;
            state.activeRoom.nameZh = ch.name;
            state.activeRoom.nameDe = ch.name;
          }
          if (!wasHost && rm.isHost && prevHostName && prevHostName.toLowerCase() !== newHostLower) {
            // Host handover only fires when the previous host left; remove them immediately so
            // split-batch `host_changed` + `member_left` never publishes a departed player.
            const prevLower = prevHostName.toLowerCase();
            const prevWasSeated = state.activeRoom.seats.some(
              (s) => !s.isAi && s.name.toLowerCase() === prevLower
            );
            rm.members = rm.members.filter((x) => x.name.toLowerCase() !== prevLower);
            state.activeRoom.seats = state.activeRoom.seats.filter(
              (s) => s.isAi || s.name.toLowerCase() !== prevLower
            );
            state.activeRoom.spectators = state.activeRoom.spectators.filter(
              (s) => s.name.toLowerCase() !== prevLower
            );
            state.activeRoom.queue = state.activeRoom.queue.filter(
              (q) => q.name.toLowerCase() !== prevLower
            );
            state.activeRoom.spectatorQueue = state.activeRoom.spectatorQueue.filter(
              (q) => q.toLowerCase() !== prevLower
            );
            if (prevWasSeated) promoteRoomQueue();
          }
          state.activeRoom.seats.forEach((s) => {
            s.isHost = !s.isAi && s.name.toLowerCase() === newHostLower;
            s.ready = false;
          });
          if (!wasHost && rm.isHost) {
            triggerLobbyCue(
              'playerJoined',
              L('You Are Now Host', '您已成为房主', 'Du bist jetzt Host', 'คุณเป็นโฮสต์แล้ว', 'Bạn hiện là Chủ phòng'),
              L(
                `Host privileges for "${rm.channelName}" transferred to you`,
                `房间「${rm.channelName}」的房主权限已移交给您`,
                `Host-Rechte für „${rm.channelName}“ wurden an dich übertragen`,
                `สิทธิ์โฮสต์ของห้อง "${rm.channelName}" ถูกโอนให้คุณแล้ว`,
                `Quyền chủ phòng "${rm.channelName}" đã chuyển cho bạn`
              )
            );
          }
          const handoverMsg = L(
            `Host handed over to ${newHost}`,
            `房主已移交给 ${newHost}`,
            `Host-Rolle an ${newHost} übergeben`,
            `โอนสิทธิ์โฮสต์ให้ ${newHost} แล้ว`,
            `Đã chuyển quyền chủ phòng cho ${newHost}`
          );
          rm.roomChatLines.push({
            time: formatTimeFromEpoch(),
            from: 'System',
            system: true,
            text: handoverMsg,
          });
          showToast(handoverMsg, 'info');
          if (rm.isHost) scheduleHostPublish(false);
          structuralDirty = true;
        }
      } else if (ev.kind === 'channel_left' || ev.kind === 'kicked') {
        state.online.qm.stray = false;
        const leftChName = String(
          ((p.channel as Record<string, unknown> | undefined)?.name) || p.channel_name || p.name || ''
        );
        const isQmChannelLeave =
          leftChName === 'Lob_40_0' ||
          (!state.online.room.inRoom &&
            (state.online.qm.inQueue || state.qm.searching) &&
            leftChName === '');
        if (isQmChannelLeave) {
          leftQuickMatchQueue();
          structuralDirty = true;
          continue;
        }
        const wasInRoom = state.online.room.inRoom;
        pendingHostPublish = 'none';
        notices.reset();
        clearLiveRoomState();
        if (ev.kind === 'kicked') {
          const by = String(((p.by as Record<string, unknown> | undefined)?.name) || 'Host');
          triggerLobbyCue(
            'roomAlert',
            L('Kicked from Room', '已被移出房间', 'Aus Raum entfernt', 'ถูกเชิญออกจากห้อง', 'Bị đuổi khỏi phòng'),
            L(`Removed by ${by}`, `操作者：${by}`, `Entfernt von ${by}`, `ดำเนินการโดย ${by}`, `Thực hiện bởi ${by}`)
          );
          showToast(
            L(
              `You were kicked from the room by ${by}`,
              `您已被 ${by} 移出房间`,
              `Du wurdest von ${by} aus dem Raum entfernt`,
              `คุณถูก ${by} เชิญออกจากห้อง`,
              `Bạn đã bị ${by} mời khỏi phòng`
            ),
            'warning'
          );
        } else if (wasInRoom) {
          roomClosed = true;
        }
        if (wasInRoom) left = true;
        structuralDirty = true;
      } else if (ev.kind === 'watch_kicked') {
        const banned = Boolean(p.banned);
        const by = String(p.by || 'Host');
        const kickedMatchId = String(p.match_id || '');
        if (kickedMatchId) {
          state.online.liveMatches = state.online.liveMatches.filter(
            (m) => m.match_id !== kickedMatchId
          );
        }
        showToast(
          banned
            ? L(
                `Banned from watching ${by}'s games`,
                `您已被 ${by} 禁止观看其对局`,
                `Vom Zuschauen bei ${by}s Spielen ausgeschlossen`,
                `คุณถูก ${by} แบนจากการชมเกม`,
                `Bạn đã bị ${by} cấm xem trận`
              )
            : L(
                `Removed from watching by ${by}`,
                `您已被 ${by} 移出观战`,
                `Von ${by} aus dem Zuschauermodus entfernt`,
                `คุณถูก ${by} นำออกจากการชมเกม`,
                `Bạn đã bị ${by} mời khỏi chế độ xem`
              ),
          'warning'
        );
        structuralDirty = true;
      } else if (ev.kind === 'options') {
        const rm = state.online.room;
        const rev = Number(p.revision ?? 0);
        const sentAt = ev.sequence ?? announcedAt;
        if (sentAt < announcedAt) continue; // Overtaken by newer settings or by the next room.
        const optsObj = (p.options || {}) as Record<string, unknown>;
        announcedOptions = optsObj;
        announcedAt = sentAt;
        rm.officialRuleset =
          p.official_ruleset && typeof p.official_ruleset === 'object'
            ? (p.official_ruleset as Record<string, unknown>)
            : null;
        const incomingHumans = Array.isArray(
          (optsObj.launch as Record<string, unknown> | undefined)?.humans
        )
          ? ((optsObj.launch as Record<string, unknown>).humans as Record<string, unknown>[])
          : [];
        const memberSet = new Set(rm.members.map((m) => m.name.toLowerCase()));
        const hasDepartedHumans =
          rm.members.length > 0 &&
          incomingHumans.some((h) => {
            const hName = String(h.name || '').toLowerCase();
            return Boolean(hName) && !memberSet.has(hName);
          });
        if (rm.isHost && (pendingHostPublish !== 'none' || hasDepartedHumans || rm.unpublished?.sent === false)) {
          // Do not let a stale pre-match or pre-mutation `options` echo resurrect departed
          // players onto the host's live roster, or take back what the host has changed
          // since, before the host's own publish lands.
          rm.revision = rev;
          state.activeRoom.revision = rev;
          resetRoomReports(rm, true);
          structuralDirty = true;
          continue;
        }
        resetRoomReports(rm, true);
        hydrateActiveRoomFromHostOptions(rev, optsObj);
        notices.settings(state.activeRoom.options.speed);
        void syncGuestMapAndReady(rev, optsObj);
        structuralDirty = true;
      } else if (ev.kind === 'choices') {
        if (typeof p.from === 'string') {
          state.online.room.readyMap[p.from] = false;
          roomLiveDirty = true;
        }
        if (state.online.room.isHost) {
          const from = String(p.from || '');
          const isObs = Boolean(p.observer);
          const slot = (p.slot || {}) as Record<string, unknown>;
          if (from) {
            // The player stays unready until the lobby sends new settings. With another
            // seed they are new even if the choice is taken back before they go out.
            if (!state.online.room.isQuickMatch) state.online.room.seed = Math.floor(Math.random() * 0x7fffffff);
            if (isObs) {
              const wasSeated = state.activeRoom.seats.some((s) => s.name === from);
              state.activeRoom.seats = state.activeRoom.seats.filter((s) => s.name !== from);
              state.activeRoom.spectatorQueue = state.activeRoom.spectatorQueue.filter((q) => q !== from);
              if (!state.activeRoom.spectators.some((sp) => sp.name === from)) {
                state.activeRoom.spectators.push({
                  id: `spec-${from}`,
                  name: from,
                  os: state.online.ladderMap[from]?.os ?? 16.67,
                  isMe: false,
                });
              }
              state.activeRoom.queue = state.activeRoom.queue.filter((q) => q.name !== from);
              if (wasSeated) promoteRoomQueue();
            } else {
              let seat = state.activeRoom.seats.find((s) => s.name === from);
              const newlySeated = !seat;
              if (!seat) {
                const openSlots = Math.max(
                  0,
                  state.activeRoom.maxUsers -
                    state.activeRoom.seats.length -
                    Math.max(0, state.activeRoom.closedSeats)
                );
                if (openSlots <= 0) {
                  if (!state.activeRoom.spectators.some((sp) => sp.name === from)) {
                    state.activeRoom.spectators.push({
                      id: `spec-${from}`,
                      name: from,
                      os: state.online.ladderMap[from]?.os ?? 16.67,
                      isMe: false,
                    });
                  }
                  if (!state.activeRoom.queue.some((q) => q.name === from)) {
                    state.activeRoom.queue.push({
                      id: `q-${from}`,
                      name: from,
                      os: state.online.ladderMap[from]?.os ?? 16.67,
                      isMe: false,
                    });
                  }
                  if (!state.activeRoom.spectatorQueue.includes(from)) {
                    state.activeRoom.spectatorQueue.push(from);
                  }
                  scheduleHostPublish(false);
                  structuralDirty = true;
                  continue;
                }
                state.activeRoom.spectators = state.activeRoom.spectators.filter((sp) => sp.name !== from);
                state.activeRoom.queue = state.activeRoom.queue.filter((q) => q.name !== from);
                state.activeRoom.spectatorQueue = state.activeRoom.spectatorQueue.filter((q) => q !== from);
                const lad = lookupLadderEntry(from);
                seat = {
                  id: `human-${from}`,
                  name: from,
                  isHost: false,
                  isMe: false,
                  isAi: false,
                  os: lad?.os ?? null,
                  badge: lad?.badge || '',
                  team: 0,
                  country: 'Random',
                  colorIdx: pickFreeColorIndex(
                    state.activeRoom.seats.map((s) => s.colorIdx),
                    getRoomColorPalette().map((c) => ({ index: c.index, hex: c.hex })),
                    state.activeRoom.seats.length
                  ),
                  start: 0,
                  ready: false,
                };
                state.activeRoom.seats.push(seat);
              }
              if (slot.country !== undefined || slot.country_random !== undefined) {
                const nextCountry = countryIndexToLabel(Number(slot.country ?? 0), Boolean(slot.country_random));
                seat.country = isCountryBannedInRoom(nextCountry) ? 'Random' : nextCountry;
              }
              if (
                newlySeated &&
                (Boolean(slot.color_random) || slot.color_index === OBSERVER_COLOR_INDEX)
              ) {
                seat.colorRandom = false;
              } else {
                if (typeof slot.color_index === 'number') {
                  seat.colorIdx = getLobbyColor(slot.color_index).index;
                }
                if (slot.color_random !== undefined) {
                  seat.colorRandom = Boolean(slot.color_random);
                }
              }
              if (slot.start_position !== undefined) {
                const startObj = slot.start_position as Record<string, unknown> | string | undefined;
                seat.start =
                  startObj && typeof startObj === 'object' && typeof startObj.Position === 'number'
                    ? startObj.Position + 1
                    : 0;
              }
              const teamObj = slot.team as Record<string, unknown> | string | undefined;
              if (teamObj && typeof teamObj === 'object' && typeof teamObj.Team === 'number') {
                seat.team = Math.max(0, Math.min(14, teamObj.Team));
              }
            }
            scheduleHostPublish(false);
            structuralDirty = true;
          }
        }
      } else if (ev.kind === 'ready') {
        const from = String(p.from || '');
        const evRev = typeof p.revision === 'number' ? p.revision : null;
        if (from && (evRev === null || evRev === state.online.room.revision)) {
          const isReady = Boolean(p.ready);
          state.online.room.readyMap[from] = isReady;
          const seat = state.activeRoom.seats.find(
            (s) => s.name === from || s.name.toLowerCase() === from.toLowerCase()
          );
          if (seat) seat.ready = isReady;
          if (!isReady) {
            state.online.room.allReadyNotifiedKey = null;
          }
          checkQuickMatch = true;
          roomLiveDirty = true;
        }
      } else if (ev.kind === 'map_status') {
        const from = String(p.from || '');
        const evRev = typeof p.revision === 'number' ? p.revision : null;
        if (from && (evRev === null || evRev === state.online.room.revision)) {
          if (p.status !== 0 && p.status !== 1 && p.status !== 2) continue;
          state.online.room.mapStatusMap[from] = p.status;
          checkQuickMatch = true;
          roomLiveDirty = true;
        }
      } else if (ev.kind === 'timing_confirmed') {
        const matchId = String(p.match_id || '');
        const pings = Array.isArray(p.pings) ? (p.pings as unknown[]).map((x) => Math.max(0, Number(x) || 0)) : [];
        if (
          state.online.resumableMatch &&
          (!matchId || state.online.resumableMatch.matchId === matchId) &&
          pings.length > 0
        ) {
          state.online.resumableMatch.pings = pings;
          state.online.resumableMatch.pingsConfirmed = true;
        }
      } else if (ev.kind === 'located') {
        const ch = p.channel as Record<string, unknown> | null | undefined;
        const who = state.pendingLocateName || L('Commander', '该玩家', 'Kommandant', 'ผู้บัญชาการ', 'Chỉ huy');
        state.pendingLocateName = null;
        const chName = ch && typeof ch.name === 'string' && ch.name ? ch.name : null;
        const label = chName === 'Lob_41_2' ? 'VERA20K Online' : chName;
        const chatText = label
          ? L(`${who} is currently in: ${label}`, `${who} 当前位于：${label}`, `${who} befindet sich in: ${label}`, `${who} อยู่ที่: ${label}`, `${who} đang ở: ${label}`)
          : L(
              `${who} is offline or not in a channel.`,
              `${who} 当前不在线或不在任何房间内`,
              `${who} ist offline oder in keinem Kanal.`,
              `${who} ออฟไลน์หรือไม่ได้อยู่ในแชนเนล`,
              `${who} đang ngoại tuyến hoặc không ở trong kênh nào.`
            );
        const list =
          state.chatChannel === 'room' && state.online.room.inRoom
            ? state.online.room.roomChatLines
            : state.online.chatLines;
        list.push({ time: formatTimeFromEpoch(), from: 'System', system: true, text: chatText });
        chatDirty = true;
        if (!chName) {
          showToast(
            L(
              'Player is offline or not in a channel.',
              '该玩家当前不在线或不在任何房间内',
              'Spieler ist offline oder in keinem Kanal.',
              'ผู้เล่นออฟไลน์หรือไม่ได้อยู่ในแชนเนล',
              'Người chơi đang ngoại tuyến hoặc không ở trong kênh nào.'
            ),
            'info'
          );
        } else {
          const chKind = Number(ch?.kind ?? 0);
          if (chKind === 41) {
            openConfirmModal({
              title: L('Player Located in Game Room', '已定位玩家所在房间', 'Spieler im Spielraum gefunden', 'พบผู้เล่นในห้องเกม', 'Đã tìm thấy người chơi trong phòng đấu'),
              message: L(
                `Player is currently in game room "${chName}". Join this room now?`,
                `该玩家正在游戏房间「${chName}」中。是否立即加入该房间？`,
                `Der Spieler befindet sich im Spielraum „${chName}“. Jetzt beitreten?`,
                `ผู้เล่นอยู่ในห้องเกม "${chName}" ต้องการเข้าร่วมห้องนี้ทันทีหรือไม่?`,
                `Người chơi đang ở phòng "${chName}". Tham gia phòng này ngay?`
              ),
              confirmLabel: L('Join Room', '加入房间', 'Raum beitreten', 'เข้าร่วมห้อง', 'Vào phòng'),
              cancelLabel: L('Close', '关闭', 'Schließen', 'ปิด', 'Đóng'),
              openModal,
              closeModal,
              onConfirm: () => {
                void handleDeepLinkAction({
                  kind: 'join',
                  roomName: chName,
                  password: null,
                  raw: `vera20k://join/${encodeURIComponent(chName)}`,
                });
              },
            });
          } else {
            showToast(
              L(`Player is in channel: ${label}`, `该玩家位于公共频道：${label}`, `Spieler ist im Kanal: ${label}`, `ผู้เล่นอยู่ในแชนเนล: ${label}`, `Người chơi đang ở kênh: ${label}`),
              'info'
            );
          }
        }
      } else if (ev.kind === 'map_available') {
        const rm = state.online.room;
        const meta = rm.hostOptions?.map_metadata as { source_sha256?: string } | undefined;
        if (!rm.inRoom || !rm.hostOptions || (p.resource && p.resource !== 'map') || (p.digest && p.digest !== meta?.source_sha256)) continue;
        if (rm.localSync === 'syncing' || rm.localSync === 'downloading') {
          availableDuringSync = latestSync;
        } else if (rm.mapStatusMap[state.online.nickname || state.user.name] !== 1) {
          void syncGuestMapAndReady(rm.revision, rm.hostOptions, true);
        }
      } else if (ev.kind === 'balance') {
        if (state.online.room.isHost && Array.isArray(p.teams)) {
          for (const item of p.teams as Record<string, unknown>[]) {
            const name = String(item.name || '');
            const team = Number(item.team ?? 0);
            const seat = state.activeRoom.seats.find((s) => s.name === name);
            if (seat) seat.team = team;
          }
          scheduleHostPublish(false);
          structuralDirty = true;
        }
      } else if (ev.kind === 'game_started') {
        void handleGameStartedEvent(p);
        structuralDirty = true;
      } else if (ev.kind === 'relay_renewed') {
        const mid = String(p.match_id || '');
        if (mid) state.online.room.activeMatchId = mid;
        if (
          state.online.resumableMatch &&
          (!mid || state.online.resumableMatch.matchId === mid) &&
          p.relay &&
          typeof p.relay === 'object'
        ) {
          state.online.resumableMatch.gameStarted = {
            ...state.online.resumableMatch.gameStarted,
            relay: p.relay,
          };
        }
        const msgText = L(
          'Online match relay connection resumed ✓',
          '已恢复在线对局中继连接 ✓',
          'Relay-Verbindung zum Online-Match wiederhergestellt ✓',
          'เชื่อมต่อรีเลย์แมตช์ออนไลน์อีกครั้งแล้ว ✓',
          'Đã khôi phục kết nối relay trận trực tuyến ✓'
        );
        showToast(msgText, 'success');
        roomLiveDirty = true;
      } else if (ev.kind === 'start_rejected') {
        const rm = state.online.room;
        rm.startPending = false;
        rm.qmAutoStarted = false;
        if (rm.startSuppressedAutoReady && !rm.autoReady && rm.isHost && !rm.isQuickMatch) {
          rm.startSuppressedAutoReady = false;
          scheduleHostPublish(false);
        }
        // The match is gone, so nothing is left to reconnect to. A Quick Match
        // room keeps its match until the game closes, or it would start again
        // while that game is still open. Once it has closed, leave the room,
        // even one already left here: the lobby refuses that during a start.
        const quickMatch = rm.isQuickMatch || state.online.resumableMatch?.backToRoom === false;
        if (state.online.resumableMatch || unreturnedStart) structuralDirty = true;
        state.online.resumableMatch = null;
        if (returningStart) returningStart.rejected = true;
        if (returningToLobby) returningToLobby.rejected = true;
        if (unreturnedStart) left = dropStart(unreturnedStart.matchId, unreturnedStart.channelId);
        else if (!quickMatch) rm.activeMatchId = null;
        else if (rm.activeMatchId) rm.rejectedMatchId = rm.activeMatchId;
        else if (!returningStart && !returningToLobby) {
          if (rm.isQuickMatch) clearLiveRoomState();
          left = structuralDirty = true;
        }
        unreturnedStart = null;
        if (!returningStart) {
          const reason = String(p.message || 'Match start was rejected.');
          triggerLobbyCue(
            'roomAlert',
            L('Match Start Rejected', '比赛启动被拒绝', 'Match-Start abgelehnt', 'การเริ่มแมตช์ถูกปฏิเสธ', 'Bắt đầu trận bị từ chối'),
            reason
          );
          showToast(reason, 'warning');
        }
        roomLiveDirty = true;
      } else if (ev.kind === 'buddies') {
        if (Array.isArray(p.names)) {
          state.online.buddies = new Set((p.names as unknown[]).map((n) => String(n)));
          membersDirty = true;
        }
      } else if (ev.kind === 'ladder') {
        if ('season' in p) {
          const nextSeason = typeof p.season === 'number' ? p.season : null;
          // A ladder event only lists some players. Fetch the full standings when
          // a season changes or the first result makes the cached empty board stale.
          const board = state.online.leaderboard;
          const firstResult = board?.total === 0 && Array.isArray(p.records) && p.records.length > 0;
          if (board && state.online.selectedSeason !== null) {
            // Quick Match still needs the live season while these rows stay archived.
            board.running = nextSeason;
          } else if (board && (board.season !== nextSeason || firstResult) &&
                     pendingLeaderboard?.season == null && isLiveOnline()) {
            state.online.leaderboard = undefined;
            void loadLeaderboard(null).then(() => {
              if (state.subTab === 'leaderboard' || state.subTab === 'quickmatch') renderAll();
            });
          }
          if (nextSeason !== state.online.ladderSeason) {
            state.online.ladderSeason = nextSeason;
            state.online.ladderMap = {};
            state.online.ladderRequestedNames.clear();
            state.online.myProfile = null;
            state.online.myProfileLoadedFor = null;
            if (isLiveOnline()) {
              resetLiveUserLadderStats();
              for (const s of state.activeRoom.seats) {
                if (!s.isAi) {
                  s.os = null;
                  s.badge = '';
                }
              }
            }
            const incomingNames = new Set<string>();
            for (const rec of (Array.isArray(p.records) ? p.records : []) as Record<string, unknown>[]) {
              if (rec?.name) incomingNames.add(String(rec.name).toLowerCase());
            }
            for (const hs of (Array.isArray(p.high_scores) ? p.high_scores : []) as Record<string, unknown>[]) {
              if (hs?.name) incomingNames.add(String(hs.name).toLowerCase());
            }
            for (const m of state.online.members) {
              if (m.name && m.name !== 'matchbot' && !incomingNames.has(m.name.toLowerCase())) {
                namesToFetch.push(m.name);
              }
            }
            for (const s of state.activeRoom.seats) {
              if (!s.isAi && s.name && !incomingNames.has(s.name.toLowerCase())) {
                namesToFetch.push(s.name);
              }
            }
            if (state.online.nickname && !incomingNames.has(state.online.nickname.toLowerCase())) {
              namesToFetch.push(state.online.nickname);
            }
            if (state.subTab === 'profile') {
              void ensureMyProfileLoaded(true);
            }
            structuralDirty = true;
          }
        }
        const syncLadderPlayer = (
          name: string,
          next: { os: number; rank: number; wins: number; losses: number; badge: string }
        ) => {
          setLadderEntry(name, next);
          const lower = name.toLowerCase();
          if (state.online.nickname && lower === state.online.nickname.toLowerCase()) {
            if (next.os > 0 || next.rank > 0 || next.wins > 0 || next.losses > 0) {
              state.user.os = next.os;
              state.user.rank = next.rank;
              state.user.wins = next.wins;
              state.user.losses = next.losses;
            }
            state.user.badge = next.badge;
            syncAchievementsNow({ notify: false });
          }
          const seat = state.activeRoom.seats.find((s) => !s.isAi && s.name.toLowerCase() === lower);
          if (seat) {
            if (next.os > 0 || next.rank > 0) seat.os = next.os;
            seat.badge = next.badge;
          }
          ladderRatingsDirty = true;
        };
        const records = Array.isArray(p.records) ? (p.records as Record<string, unknown>[]) : [];
        for (const rec of records) {
          const name = String(rec.name || '');
          if (!name) continue;
          const os = Number(rec.os ?? rec.points ?? 0);
          const rank = Number(rec.rank ?? 0);
          const wins = Number(rec.wins ?? 0);
          const losses = Number(rec.losses ?? 0);
          const badge =
            typeof rec.badge === 'number'
              ? badgeNameFromIndex(rec.badge, rank, os)
              : badgeFromOs(os, rank).nameEn;
          syncLadderPlayer(name, { os, rank, wins, losses, badge });
        }
        const highScores = Array.isArray(p.high_scores) ? (p.high_scores as Record<string, unknown>[]) : [];
        for (const hs of highScores) {
          const name = String(hs.name || '');
          if (!name) continue;
          const prev = lookupLadderEntry(name);
          const points = Number(hs.points ?? 0);
          const rank = prev && prev.rank > 0 ? prev.rank : Number(hs.rank ?? 0);
          const badge = badgeFromWolPoints(points).nameEn;
          syncLadderPlayer(name, {
            os: prev?.os ?? 0,
            rank,
            wins: prev?.wins ?? 0,
            losses: prev?.losses ?? 0,
            badge,
          });
        }
      } else if (ev.kind === 'chat') {
        const fromObj = (p.from || {}) as Record<string, unknown>;
        const fromName = String(fromObj.name || 'System');
        if (notices.receive(p)) {
          roomLiveDirty = true;
          chatDirty = true;
          continue;
        }
        const rawText = String(p.text || '');
        if (!rawText) continue;

        if (fromName.toLowerCase() === 'matchbot') {
          const poolMatch = /^Pool\s+(\d+)/i.exec(rawText.trim());
          if (poolMatch) {
            state.qm.pool = Number(poolMatch[1]);
            qmLiveDirty = true;
          } else if (/^Working$/i.test(rawText.trim())) {
            state.online.qm.statusLines.push('Matchbot: Searching for an evenly matched opponent…');
            qmLiveDirty = true;
          } else if (/^Info\s+/i.test(rawText.trim())) {
            state.online.qm.statusLines.push(rawText.trim().replace(/^Info\s+/i, ''));
            if (state.online.qm.statusLines.length > 8) {
              state.online.qm.statusLines.shift();
            }
            qmLiveDirty = true;
          }
          const qmPayload = p.quick_match as
            | {
                seed: number;
                host: { name: string; country: number; color: number };
                guest: { name: string; country: number; color: number };
              }
            | undefined;
          if (qmPayload && qmPayload.host && qmPayload.guest) {
            if (!state.online.room.inRoom) {
              if (state.online.qm.cancelled) strayed();
              else void handleQuickMatchPairing(qmPayload);
            }
            structuralDirty = true;
          }
          continue;
        }

        if (fromName && !isGenericRosterPlaceholder(fromName)) {
          namesToFetch.push(fromName);
        }
        const isPrivate = Boolean(p.private);
        const isAction = Boolean(p.action);
        if (
          isPrivate &&
          fromName &&
          fromName.toLowerCase() !== (state.online.nickname || state.user.name).toLowerCase()
        ) {
          state.online.lastPageSender = fromName;
        }
        if (hasNewReleasePhrase(p.phrases)) {
          state.engine.skippedEngineVersion = null;
          void refreshUpdates(false);
        }
        const text = isPrivate ? `[PM] ${rawText}` : isAction ? `* ${rawText}` : rawText;
        const msg: ChatMessage = {
          time: formatTimeFromEpoch(typeof p.sent_at === 'number' ? p.sent_at : undefined),
          from: fromName,
          text,
        };
        const isRoomMsg = state.online.room.inRoom && p.visit !== true;
        const targetList = isRoomMsg ? state.online.room.roomChatLines : state.online.chatLines;
        targetList.push(msg);
        if (targetList.length > 250) {
          targetList.splice(0, targetList.length - 250);
        }
        const msgChan: 'lobby' | 'room' = isRoomMsg ? 'room' : 'lobby';
        const myNick = state.online.nickname || state.user.name;
        const isMe = Boolean(myNick && fromName.toLowerCase() === myNick.toLowerCase());
        if (isPrivate && !isMe && fromName) {
          state.lastPagerName = fromName;
        }
        if (!isMe && (!state.chatOpen || state.chatChannel !== msgChan)) {
          state.chatUnread[msgChan] = true;
        }
        chatDirty = true;

        const target = translateTargetCode(state.translateLang);
        if (!isMe && isWhisperOrMention(rawText, myNick, isPrivate)) {
          triggerLobbyCue(
            'whisper',
            isPrivate
              ? L(`Whisper from ${fromName}`, `来自 ${fromName} 的私聊`, `Flüsternachricht von ${fromName}`, `ข้อความกระซิบจาก ${fromName}`, `Tin nhắn riêng từ ${fromName}`)
              : L(`${fromName} mentioned you`, `${fromName} 提到了你`, `${fromName} hat dich erwähnt`, `${fromName} กล่าวถึงคุณ`, `${fromName} đã nhắc đến bạn`),
            rawText.slice(0, 120)
          );
        }
        if (target && !isMe && rawText.trim().length > 1) {
          void translateLobbyText(rawText, target)
            .then((res) => {
              const sameLang =
                Boolean(res.source) && res.source!.trim().toLowerCase() === target.toLowerCase();
              if (!sameLang && res.text && res.text.trim() && res.text.trim() !== rawText.trim()) {
                msg.translated = res.text.trim();
                if (state.chatOpen) {
                  patchChatMessageTranslation(msg);
                }
              }
            })
            .catch(() => {});
        }
      } else if (ev.kind === 'error') {
        const message = String(p.message || p.error || 'Lobby error');
        showToast(message, 'warning');
      }
    }

    if (pendingHostPublish !== 'none' && state.online.room.inRoom && state.online.room.isHost) {
      void publishHostOptions(pendingHostPublish === 'upload');
    }
    // Later events can have put the player somewhere else: joining a channel leaves the last.
    if (left) returnToLobby();
    if (roomLiveDirty || structuralDirty) notices.observe();
    if (checkQuickMatch) maybeAutoStartQuickMatch();
    if (namesToFetch.length) requestLadderForNames(namesToFetch);
    if (structuralDirty) {
      renderAll();
    } else if (roomLiveDirty || qmLiveDirty || ladderRatingsDirty || chatDirty || membersDirty) {
      applyLiveTickDomPatches({
        roomLiveDirty,
        qmLiveDirty,
        ladderRatingsDirty,
        chatDirty,
        membersDirty,
      });
    }
  }

  async function ensureMyProfileLoaded(force = false): Promise<void> {
    if (!isLiveOnline() || !state.online.connected || !state.online.nickname || state.user.isGuest) {
      return;
    }
    const targetName = state.online.nickname;
    const targetUrl = state.online.lobbyUrl;
    const cacheKey = `${targetUrl}::${targetName.toLowerCase()}`;
    if (!force && state.online.myProfileLoading) return;
    if (!force && state.online.myProfileLoadedFor === cacheKey) return;
    const reqSeq = ++profileRuntime.myProfileRequestSeq;
    state.online.myProfileLoading = true;
    if (state.subTab === 'profile') renderAll();
    try {
      const prof = await fetchLobbyPlayerProfile(targetUrl, targetName);
      if (
        reqSeq !== profileRuntime.myProfileRequestSeq ||
        !state.online.connected ||
        state.user.isGuest ||
        state.online.nickname !== targetName ||
        state.online.lobbyUrl !== targetUrl
      ) {
        return;
      }
      state.online.myProfile = prof;
      state.online.myProfileLoadedFor = cacheKey;
      const existingLad = lookupLadderEntry(targetName);
      if (prof) {
        const hasExplicitBadge = prof.badge != null || prof.os != null;
        const badge = hasExplicitBadge
          ? badgeNameFromIndex(prof.badge, prof.rank, prof.os)
          : existingLad?.badge || '';
        state.user.os = typeof prof.os === 'number' ? prof.os : 0;
        state.user.rank = typeof prof.rank === 'number' ? prof.rank : 0;
        state.user.wins = prof.wins ?? 0;
        state.user.losses = prof.losses ?? 0;
        state.user.badge = badge;
        if (badge || prof.os != null || (prof.rank ?? 0) > 0) {
          setLadderEntry(targetName, {
            os: prof.os ?? existingLad?.os ?? 0,
            rank: prof.rank ?? existingLad?.rank ?? 0,
            wins: prof.wins ?? 0,
            losses: prof.losses ?? 0,
            badge,
          });
        }
        const mySeat = state.activeRoom.seats.find(
          (s) => !s.isAi && s.name.toLowerCase() === targetName.toLowerCase()
        );
        if (mySeat) {
          mySeat.badge = badge;
          mySeat.os = typeof prof.os === 'number' ? prof.os : existingLad?.os ?? null;
        }
        syncAchievementsNow({ notify: false });
      } else if (!existingLad) {
        resetLiveUserLadderStats();
      }
    } catch {
      if (
        reqSeq === profileRuntime.myProfileRequestSeq &&
        state.online.connected &&
        !state.user.isGuest &&
        state.online.nickname === targetName &&
        state.online.lobbyUrl === targetUrl
      ) {
        state.online.myProfile = null;
        state.online.myProfileLoadedFor = cacheKey;
        if (!lookupLadderEntry(targetName)) {
          resetLiveUserLadderStats();
        }
      }
    } finally {
      if (reqSeq === profileRuntime.myProfileRequestSeq) {
        state.online.myProfileLoading = false;
        if (state.subTab === 'profile' || state.subTab === 'badges') {
          renderAll();
        } else {
          applyLiveTickDomPatches({ ladderRatingsDirty: true });
        }
      }
    }
  }

  function applyLobbyStatus(status: SessionStatusEvent): void {
    const prevNick = state.online.nickname;
    const prevUrl = state.online.lobbyUrl;
    const prevAccount = state.online.account;
    const prevConnected = state.online.connected;
    const prevPlayerId = state.online.playerId;
    const prevMotd = state.online.motd;
    const prevError = state.online.error;
    const prevFeaturesSig = state.online.features.join(',');
    const nextFeatures = status.features || [];
    const nextFeaturesSig = nextFeatures.join(',');
    state.online.connected = status.connected;
    state.online.streamMode = status.streamMode || (status.connected ? 'ws' : 'offline');
    if (status.lobbyUrl) state.online.lobbyUrl = status.lobbyUrl;
    state.online.playerId = status.playerId;
    state.online.nickname = status.nickname;
    state.online.account = status.account;
    state.online.features = nextFeatures;
    state.online.motd = status.motd;
    state.online.error = status.error;

    if (status.connected && status.nickname) {
      state.user.name = status.nickname;
      state.user.isGuest = !status.account;
      const identityChanged =
        !prevConnected ||
        prevPlayerId !== status.playerId ||
        prevNick !== status.nickname ||
        prevUrl !== state.online.lobbyUrl ||
        prevAccount !== status.account;
      if (identityChanged) {
        invalidatePendingBotTakeover();
        if (prevUrl !== state.online.lobbyUrl) {
          resetOnlineLadderAndProfileState();
        } else {
          profileRuntime.myProfileRequestSeq += 1;
          state.online.myProfile = null;
          state.online.myProfileLoadedFor = null;
          state.online.myProfileLoading = false;
        }
        if (isLiveOnline()) {
          resetLiveUserLadderStats();
          state.qm.pool = null;
        }
      }
      if (status.account) {
        void ensureMyProfileLoaded(false);
      }
      const ladderSeed: string[] = [
        status.nickname,
        ...Array.from(state.online.pendingLadderNames),
        ...state.online.members.map((m) => m.name),
        ...(hasActiveRoom() ? state.activeRoom.seats.filter((s) => !s.isAi).map((s) => s.name) : []),
      ];
      for (const m of [...state.online.liveMatches, ...state.online.liveRunning]) {
        for (const n of m.names || []) {
          if (n) ladderSeed.push(n);
        }
      }
      state.online.pendingLadderNames.clear();
      requestLadderForNames(ladderSeed);
    } else if (!status.connected) {
      if (status.error) showToast(playText('signedOut'), 'warning');
      initialSnapshotSeq += 1;
      state.online.initialSnapshotPending = false;
      invalidatePendingBotTakeover();
      state.online.members = [];
      state.online.buddies.clear();
      state.online.seenSeqs.clear();
      resetOnlineLadderAndProfileState();
      if (isLiveOnline()) {
        state.user.isGuest = false;
        resetLiveUserLadderStats();
        clearLiveRoomState();
        forgetQuickMatch();
      }
      state.online.liveChannels = [];
      state.online.liveMatches = [];
      state.online.liveRunning = [];
      state.online.resumableMatch = null;
    }
    const onlyStreamModeChanged =
      prevConnected === status.connected &&
      prevPlayerId === status.playerId &&
      prevNick === status.nickname &&
      prevUrl === state.online.lobbyUrl &&
      prevAccount === status.account &&
      prevMotd === status.motd &&
      prevError === status.error &&
      prevFeaturesSig === nextFeaturesSig;
    if (onlyStreamModeChanged && state.subTab !== 'profile') {
      applyLiveTickDomPatches({});
    } else {
      renderAll();
    }
  }

  function applyLobbySnapshot(snap: LobbySnapshotEvent): void {
    state.online.initialSnapshotPending = false;
    state.online.liveChannels = snap.channels || [];
    state.online.liveMatches = snap.matches || [];
    state.online.liveRunning = snap.running || [];
    if (snap.stats) state.online.stats = snap.stats;

    if (state.online.connected) {
      const visiblePlayerNames: string[] = [];
      for (const m of [...state.online.liveMatches, ...state.online.liveRunning]) {
        for (const n of m.names || []) {
          if (n) visiblePlayerNames.push(n);
        }
      }
      if (visiblePlayerNames.length) {
        requestLadderForNames(visiblePlayerNames);
      }
    }

    if (state.online.connected && !state.online.room.inRoom && state.queuedRunningIds.size > 0) {
      for (const ch of state.online.liveChannels) {
        if (ch.other_version) continue;
        const matchedKey = state.queuedRunningIds.has(ch.id)
          ? ch.id
          : state.queuedRunningIds.has(ch.name)
            ? ch.name
            : null;
        if (matchedKey) {
          const locked = Boolean(ch.flags & CHANNEL_KEYED);
          // Its password can wait for the next list, a dialog the player has open cannot.
          if (locked && isModalOpen()) continue;
          state.queuedRunningIds.delete(matchedKey);
          triggerLobbyCue(
            'matchFound',
            L('Queued Room Reopened!', '排队房间已开放！', 'Warteschlangen-Raum wieder offen!', 'ห้องที่ต่อคิวเปิดอีกครั้งแล้ว!', 'Phòng chờ đã mở lại!'),
            locked ? ch.name : L(`Auto-joining ${ch.name}`, `正在自动加入：${ch.name}`, `Trete ${ch.name} automatisch bei`, `กำลังเข้าร่วมอัตโนมัติ: ${ch.name}`, `Đang tự động vào ${ch.name}`)
          );
          if (locked) {
            openJoinPasswordModal(ch.name);
            break;
          }
          showToast(
            L(
              `Queued room reopened — joining ${ch.name}…`,
              `预约的房间已重新开放，正在自动加入：${ch.name}`,
              `Raum wieder offen — trete ${ch.name} bei…`,
              `ห้องที่ต่อคิวเปิดอีกครั้ง — กำลังเข้าร่วม ${ch.name}…`,
              `Phòng chờ đã mở lại — đang vào ${ch.name}…`
            ),
            'success'
          );
          void joinRoom(ch.name);
          break;
        }
      }
    }
    applyLiveTickDomPatches({ snapshotDirty: true });
  }

  // Keep the season selector and its rows together, even if an earlier
  // request finishes after the user has switched seasons.
  async function loadLeaderboard(season: number | null): Promise<boolean | undefined> {
    const request = { url: state.online.lobbyUrl, season };
    pendingLeaderboard = request;
    const board = await fetchLobbyLeaderboard(request.url, season).catch(() => null);
    if (request !== pendingLeaderboard) return;
    pendingLeaderboard = null;
    if (request.url !== state.online.lobbyUrl) return;
    if (board) {
      state.online.leaderboard = board;
      state.online.selectedSeason = season;
    } else if (!state.online.leaderboard) {
      state.online.leaderboard = null;
    }
    return !!board;
  }

  async function refreshOnlinePublicData(): Promise<void> {
    if (!isTauriRuntime()) return;
    const url = state.online.lobbyUrl;
    const [stats, rem] = await Promise.all([
      fetchLobbyStats(url).catch(() => null),
      fetchRememberedAccount(url).catch(() => null),
      loadLeaderboard(state.online.selectedSeason),
    ]);
    if (stats) state.online.stats = stats;
    state.online.remembered = rem;
    void ensureOnlineMapCatalog(false, true);
    renderAll();
  }

  async function ensureOnlineMapCatalog(force = false, silent = false): Promise<void> {
    if (!isTauriRuntime()) return;
    if (state.online.catalogLoading) return;
    if (state.online.catalog && !force) return;
    if (
      silent &&
      !force &&
      state.online.catalogLastFailedMs > 0 &&
      Date.now() - state.online.catalogLastFailedMs < ONLINE_CATALOG_RETRY_COOLDOWN_MS
    ) {
      return;
    }
    if (force) {
      state.onlinePreviewFailed.clear();
      state.online.catalogLastFailedMs = 0;
    }
    const requestedUrl = state.online.lobbyUrl;
    state.online.catalogLoading = true;
    let fetchedCatalog = false;
    if (!silent) renderAll();
    try {
      const cat = await fetchOnlineMapCatalog(requestedUrl, state.engine.veraBin);
      if (state.online.lobbyUrl !== requestedUrl) return;
      if (cat) {
        state.online.catalog = cat;
        state.online.catalogLastFailedMs = 0;
        fetchedCatalog = true;
      } else {
        state.online.catalogLastFailedMs = Date.now();
      }
    } catch (err) {
      if (state.online.lobbyUrl === requestedUrl) {
        state.online.catalogLastFailedMs = Date.now();
      }
      if (!silent) {
        showToast(
          L(
            `Online map library error: ${String(err)}`,
            `在线地图库错误：${String(err)}`,
            `Fehler in der Online-Kartenbibliothek: ${String(err)}`,
            `ข้อผิดพลาดคลังแผนที่ออนไลน์: ${String(err)}`,
            `Lỗi thư viện bản đồ trực tuyến: ${String(err)}`
          ),
          'warning'
        );
      }
    } finally {
      state.online.catalogLoading = false;
      const stageUsesCatalog =
        state.subTab === 'maps' ||
        state.subTab === 'lobbies' ||
        state.subTab === 'watch' ||
        state.subTab === 'replays';
      if (!silent || state.subTab === 'maps' || (fetchedCatalog && stageUsesCatalog)) {
        renderAll();
      }
    }
  }

  async function performSignIn(
    req: Partial<LobbySignInRequest> & { mode: 'guest' | 'password' | 'remembered' }
  ): Promise<string | null> {
    if (state.online.rejoining) return L('Reconnecting…', '正在重连…', 'Verbindung wird wiederhergestellt…', 'กำลังเชื่อมต่อใหม่…', 'Đang kết nối lại…');
    if (!isTauriRuntime()) {
      showToast(
        L(
          'VERA 20000 Online sign-in requires the native desktop app',
          'VERA 20000 Online 登录需要在原生桌面端应用中使用',
          'Die Anmeldung bei VERA 20000 Online erfordert die native Desktop-App',
          'การลงชื่อเข้าใช้ VERA 20000 Online ต้องใช้แอปเดสก์ท็อป',
          'Đăng nhập VERA 20000 Online yêu cầu ứng dụng máy tính'
        ),
        'info'
      );
      return L('Requires native desktop app', '需要原生桌面端应用', 'Erfordert die native Desktop-App', 'ต้องใช้แอปเดสก์ท็อป', 'Yêu cầu ứng dụng máy tính');
    }
    state.online.signInBusy = true;
    renderChrome();
    try {
      const activeModTitle =
        state.localMods?.mods.find((m) => m.folder === state.user.activeMod)?.title ||
        state.user.activeMod;
      const pkgVer =
        state.engine.liveProbeJson?.build_identity?.package_version ||
        state.engine.versionStr?.split(':')[0] ||
        null;
      const agreementBuild =
        state.engine.liveProbeJson?.version || state.engine.versionStr || null;
      const status = await signInLobby({
        ...req,
        lobbyUrl: state.online.lobbyUrl,
        veraVersion: pkgVer,
        veraBuild: agreementBuild,
        uiLang: state.lang,
        veraChanges: buildVeraChangesJson(state.engine.liveProbeJson, activeModTitle),
      });
      state.online.rejoinOffer = null;
      state.online.maintenanceMessage = null;
      state.online.upgradeRequiredMessage = null;
      state.online.chatLines = [];
      const now = formatTimeFromEpoch();
      state.online.chatLines.push({
        time: now,
        from: 'System',
        system: true,
        text: L(
          `Connected to ${lobbyHostLabel()} (Public channel: VERA20K Online · ${status.nickname || ''})`,
          `已连接 ${lobbyHostLabel()}（公共频道：VERA20K Online · ${status.nickname || ''}）`,
          `Verbunden mit ${lobbyHostLabel()} (Öffentlicher Kanal: VERA20K Online · ${status.nickname || ''})`,
          `เชื่อมต่อ ${lobbyHostLabel()} แล้ว (แชนเนลสาธารณะ: VERA20K Online · ${status.nickname || ''})`,
          `Đã kết nối ${lobbyHostLabel()} (Kênh chung: VERA20K Online · ${status.nickname || ''})`
        ),
      });
      if (status.motd) {
        state.online.chatLines.push({
          time: now,
          from: 'System',
          system: true,
          text: `MOTD: ${status.motd}`,
        });
      }
      const snapshotSeq = ++initialSnapshotSeq;
      state.online.initialSnapshotPending = true;
      applyLobbyStatus(status);
      void persistConfig();
      void fetchRememberedAccount(state.online.lobbyUrl)
        .then((r) => {
          state.online.remembered = r;
        })
        .catch(() => {});
      void refreshLobbySnapshot()
        .then((snap) => {
          if (snapshotSeq !== initialSnapshotSeq || !state.online.connected) return;
          applyLobbySnapshot(snap);
        })
        .catch(() => {
          if (snapshotSeq !== initialSnapshotSeq) return;
          state.online.initialSnapshotPending = false;
          renderAll();
        });
      if (!state.online.catalog) {
        state.online.catalogLastFailedMs = 0;
        void ensureOnlineMapCatalog(false, true);
      }
      showToast(
        L(
          `Connected to VERA 20000 Online as ${status.nickname || ''}`,
          `已登录 VERA 20000 Online：${status.nickname || ''}`,
          `Bei VERA 20000 Online angemeldet als ${status.nickname || ''}`,
          `เชื่อมต่อ VERA 20000 Online ในชื่อ ${status.nickname || ''}`,
          `Đã đăng nhập VERA 20000 Online với tên ${status.nickname || ''}`
        ),
        'success'
      );
      if (state.pendingDeepLink) {
        const dl = state.pendingDeepLink;
        state.pendingDeepLink = null;
        state.pendingHostMap = null;
        setTimeout(() => {
          void handleDeepLinkAction(dl, true);
        }, 0);
      } else if (state.pendingHostMap) {
        const hostDraft = state.pendingHostMap;
        state.pendingHostMap = null;
        setTimeout(() => {
          openCreateRoomModal({ preselectedMap: hostDraft });
        }, 0);
      }
      return null;
    } catch (err) {
      const msg = String(err);
      const kind = classifyLobbyError(msg);
      if (kind === 'upgrade_required') {
        state.online.upgradeRequiredMessage = msg;
        state.engine.skippedEngineVersion = null;
        void refreshUpdates(false);
      } else if (kind === 'maintenance') {
        state.online.maintenanceMessage = msg;
      }
      showToast(msg, 'warning');
      return msg;
    } finally {
      state.online.signInBusy = false;
      renderAll();
    }
  }

  /** A search ends with the sign-in it was made for, and so does the way to a room. */
  function forgetQuickMatch(): void {
    stopQuickMatchSearchTimer();
    moves.clear();
    roomClosed = false;
    Object.assign(state.online.qm, {
      inQueue: false, paired: null, asked: false, cancelled: false, dropped: null, cancelling: null, stray: false,
    });
  }

  function clearLocalOnlineSessionState(): void {
    initialSnapshotSeq += 1;
    state.online.initialSnapshotPending = false;
    invalidatePendingBotTakeover();
    state.online.connected = false;
    state.online.streamMode = 'offline';
    state.online.playerId = null;
    state.online.nickname = null;
    state.online.account = false;
    state.online.motd = null;
    state.online.members = [];
    state.online.buddies.clear();
    state.online.seenSeqs.clear();
    resetOnlineLadderAndProfileState();
    state.user.isGuest = false;
    resetLiveUserLadderStats();
    clearLiveRoomState();
    state.online.chatLines = [];
    state.online.liveChannels = [];
    state.online.liveMatches = [];
    state.online.liveRunning = [];
    state.online.resumableMatch = null;
    state.online.rejoinOffer = null;
    state.online.lastPageSender = null;
    forgetQuickMatch();
    state.pendingHostMap = null;
    state.pendingDeepLink = null;
  }

  async function performSignOut(): Promise<void> {
    if (!isTauriRuntime()) return;
    const live = isLiveOnline();
    if (live) {
      try {
        await signOutLobby();
      } catch (err) {
        // The native owner tolerates an offline lobby but refuses to claim
        // sign-out if it could not revoke local recovery.
        showToast(String(err), 'warning');
        return;
      }
    } else {
      // Leaving the development fixture must never sign out a real account.
      state.lobbyPreviewEnded = true;
    }
    clearLocalOnlineSessionState();
    showToast(L('Signed out of VERA 20000 Online', '已退出 VERA 20000 Online', 'Von VERA 20000 Online abgemeldet', 'ออกจากระบบ VERA 20000 Online แล้ว', 'Đã đăng xuất VERA 20000 Online'), 'info');
    renderAll();
    if (live) void refreshOnlinePublicData();
  }

  async function triggerRealWatchMatch(matchId: string, password?: string): Promise<void> {
    if (!isTauriRuntime()) {
      showToast(
        L(
          'Live relay watch requires the native Tauri desktop app',
          '直播中继观战需要桌面客户端',
          'Live-Relay-Zuschauen erfordert die Desktop-App',
          'การชมสดผ่านรีเลย์ต้องใช้แอปเดสก์ท็อป',
          'Xem trực tiếp qua relay yêu cầu ứng dụng máy tính'
        ),
        'info'
      );
      return;
    }
    if (watchLaunchPending || state.engine.running) {
      showToast(
        L(
          'VERA20k is already running — close the active game before watching another match',
          'VERA20k 正在运行 — 请先关闭当前对局再观战其他比赛',
          'VERA20k läuft bereits — schließe das aktive Spiel, bevor du ein anderes Match ansiehst',
          'VERA20k กำลังทำงานอยู่ — ปิดเกมที่เปิดอยู่ก่อนรับชมแมตช์อื่น',
          'VERA20k đang chạy — hãy đóng trận hiện tại trước khi xem trận khác'
        ),
        'warning'
      );
      return;
    }
    if (!state.online.connected) {
      openOnlineAuthModal();
      return;
    }
    if (!state.engine.veraBin || !state.engine.ra2Dir) {
      showToast(
        L(
          'Configure your VERA20k executable and Retail YR folder first',
          '请先在设置中配置 VERA20k 可执行文件与红警2路径',
          'Bitte zuerst VERA20k-Programmdatei und Original-YR-Ordner konfigurieren',
          'กรุณาตั้งค่าไฟล์โปรแกรม VERA20k และโฟลเดอร์เกม YR ก่อน',
          'Hãy cấu hình tệp VERA20k và thư mục YR gốc trước'
        ),
        'warning'
      );
      openAccountModal();
      return;
    }
    watchLaunchPending = true;
    try {
      showToast(
        L(
          'Acquiring watch ticket & launching VERA20k…',
          '正在获取观战票据并启动 VERA20k…',
          'Zuschauerticket wird abgerufen & VERA20k gestartet…',
          'กำลังรับตั๋วชมสดและเปิด VERA20k…',
          'Đang lấy vé xem trực tiếp & khởi chạy VERA20k…'
        ),
        'info'
      );
      const res = await watchLiveMatch(
        state.engine.veraBin,
        state.engine.ra2Dir,
        matchId,
        state.user.activeMod,
        password || null
      );
      showToast(
        L(
          `Live relay watch launched (PID ${res.pid})`,
          `观战流已启动 (PID ${res.pid})`,
          `Live-Zuschauerstream gestartet (PID ${res.pid})`,
          `เปิดสตรีมชมสดแล้ว (PID ${res.pid})`,
          `Đã mở luồng xem trực tiếp (PID ${res.pid})`
        ),
        'success'
      );
    } catch (err) {
      showToast(String(err), 'warning');
    } finally {
      watchLaunchPending = false;
    }
  }

  return {
    requestLadderForNames,
    buildHostOptionsPayload,
    refreshRoomMod,
    ensureHostMapProbed,
    publishHostOptions,
    sendGuestChoice,
    syncGuestMapAndReady,
    retryMapUpload,
    abandonUnstartedMatch,
    leaveQuickMatchRoom,
    moveTo,
    newPicks,
    outdatePicks,
    staysIn,
    joinRoom,
    toggleGuestReady,
    hydrateActiveRoomFromHostOptions,
    resolveRoomRandomPicksBeforeStart,
    startOnlineRoomMatch,
    handleGameStartedEvent,
    refreshRejoinOffer,
    triggerResumeOnlineMatch,
    getOfficialQuickMatchMaps,
    applyResolvedQuickMatchSetup,
    maybeAutoStartQuickMatch,
    handleQuickMatchPairing,
    failQuickMatch,
    cancelQuickMatch,
    applyLobbyEvents,
    ensureMyProfileLoaded,
    applyLobbyStatus,
    applyLobbySnapshot,
    loadLeaderboard,
    refreshOnlinePublicData,
    ensureOnlineMapCatalog,
    performSignIn,
    clearLocalOnlineSessionState,
    performSignOut,
    triggerRealWatchMatch,
  };
}
