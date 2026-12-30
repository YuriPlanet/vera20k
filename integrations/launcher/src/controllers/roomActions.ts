import {
  createLobbyRoom,
  isTauriRuntime,
  leaveLobbyRoom,
  sendLobbyChat,
  sendLobbyCommand,
  startQuickMatchQueue,
  type LobbyEventsPayload,
} from '../backend/tauriBridge';
import { resolveOnlineGameMode } from '../features/onlineCompat';
import {
  balanceTeams,
  computeColorsByTeam,
  computeSharedTeamStarts,
  computeStartsByTeam,
  pickFreeColorIndex,
  teamsInUse,
  type ColorEntry,
  type TeamSeatView,
} from '../features/teamTools';
import {
  MAPS,
  getStockRoomModeById,
  getStockRoomModeByName,
  type RoomSeat,
  type RoomSummary,
} from '../state/catalog';
import {
  L,
  canEditActiveRoomMap,
  getActiveRoomMode,
  isLiveOnline,
  state,
} from '../state/store';
import { formatTimeFromEpoch, showToast } from '../ui/dom';
import { ensureHdPreview, findMatchingLocalMapForFeatured } from '../ui/mapPreviews';
import {
  clearLiveRoomState,
  computeRoomOdds,
  countryLabelToIndex,
  getActiveRoomSpawns,
  getDisplayLobbies,
  getRoomColorPalette,
  guessFeaturedMapId,
  isCountryBannedInRoom,
  localizeRoomTitle,
  lookupLadderEntry,
  nextAiNumber,
  resolveStandingBotLobbyMap,
} from '../ui/rosterAndLobbyFormat';
import type { OnlineAuthTab } from '../views/modals/authAndPlayerModals';
import { closeModal } from '../views/modals/modalHost';

export const onlineSeqRuntime = {
  qmQueueStartSeq: 0,
};

export interface RoomActionsDeps {
  renderAll: () => void;
  openActiveRoom: () => void;
  openOnlineAuthModal: (tab?: OnlineAuthTab) => void;
  openJoinPasswordModal: (roomName: string, joined?: () => void) => void;
  openWatchLaunchModal: (id: string) => void;
  applyLobbyEvents: (payload: LobbyEventsPayload) => void;
  joinRoom: (name: string, key?: string, joined?: () => void) => Promise<void>;
  moveTo: (name: string, ask: () => Promise<LobbyEventsPayload>) => Promise<void>;
  newPicks: () => unknown[];
  outdatePicks: () => void;
  failQuickMatch: (err: unknown) => void;
  publishHostOptions: (forceMapRefresh: boolean) => Promise<void>;
  sendGuestChoice: (asSpectator?: boolean) => Promise<void>;
  isQuickMatchQueued: () => boolean;
  ensureQuickMatchSearchTimerStarted: () => void;
  stopQuickMatchSearchTimer: () => void;
  leaveQuickMatchQueueIfActive: (notifyServer: boolean) => void;
  ensureQuickMatchProbeReady: () => Promise<void>;
}

export function createRoomActions(deps: RoomActionsDeps) {
  const {
    renderAll,
    openActiveRoom,
    openOnlineAuthModal,
    openJoinPasswordModal,
    openWatchLaunchModal,
    applyLobbyEvents,
    joinRoom,
    moveTo,
    newPicks,
    outdatePicks,
    failQuickMatch,
    publishHostOptions,
    sendGuestChoice,
    isQuickMatchQueued,
    ensureQuickMatchSearchTimerStarted,
    stopQuickMatchSearchTimer,
    leaveQuickMatchQueueIfActive,
    ensureQuickMatchProbeReady,
  } = deps;

  let botTakeoverSeq = 0;
  let cancelPendingBotTakeover: (() => void) | null = null;

  function invalidatePendingBotTakeover(): void {
    botTakeoverSeq += 1;
    state.online.botTakeoverPending = false;
    const rollback = cancelPendingBotTakeover;
    cancelPendingBotTakeover = null;
    if (rollback) rollback();
  }

  async function takeOverBotLobby(): Promise<void> {
    if (!isLiveOnline()) return;
    if (!state.online.connected) {
      openOnlineAuthModal('signin');
      return;
    }
    if (state.online.room.inRoom) {
      openActiveRoom();
      return;
    }
    if (state.online.botTakeoverPending) return;

    const seq = ++botTakeoverSeq;
    const startPlayerId = state.online.playerId;
    const nick = (state.online.nickname || state.user.name || 'Commander').trim() || 'Commander';
    const roomName = `${nick}'s_game`;
    const pickedMode = getStockRoomModeById(1);
    const boundMap = resolveStandingBotLobbyMap();
    const prevChannelId = state.online.room.channelId;
    const prevOnlineRoom = {
      localMapPath: state.online.room.localMapPath,
      officialMapFileName: state.online.room.officialMapFileName,
      localMapProbe: state.online.room.localMapProbe,
      localMapProbeModeId: state.online.room.localMapProbeModeId,
      officialRuleset: state.online.room.officialRuleset,
      roomEdition: state.online.room.roomEdition,
      hostOptions: state.online.room.hostOptions,
      roomProbe: state.online.room.roomProbe,
      randomMapMeta: state.online.room.randomMapMeta,
      stagingDigest: state.online.room.stagingDigest,
      seed: state.online.room.seed,
      seedFromHostOptions: state.online.room.seedFromHostOptions,
      autoReady: state.online.room.autoReady,
      startSuppressedAutoReady: state.online.room.startSuppressedAutoReady,
      isQuickMatch: state.online.room.isQuickMatch,
      tournament: state.online.room.tournament,
    };
    const prevActiveRoom = {
      gameModeId: state.activeRoom.gameModeId,
      modeId: state.activeRoom.modeId,
      mode: state.activeRoom.mode,
      teamsCount: state.activeRoom.teamsCount,
      watching: state.activeRoom.watching,
      allowSpectators: state.activeRoom.allowSpectators,
      ranked: state.activeRoom.ranked,
      queue: [...state.activeRoom.queue],
      spectatorQueue: [...state.activeRoom.spectatorQueue],
      mapId: state.activeRoom.mapId,
    };

    let rolledBack = false;
    const rollbackOptimisticRoom = (): void => {
      if (rolledBack) return;
      rolledBack = true;
      if (state.online.room.channelId === prevChannelId && !state.online.room.inRoom) {
        state.online.room.localMapPath = prevOnlineRoom.localMapPath;
        state.online.room.officialMapFileName = prevOnlineRoom.officialMapFileName;
        state.online.room.localMapProbe = prevOnlineRoom.localMapProbe;
        state.online.room.localMapProbeModeId = prevOnlineRoom.localMapProbeModeId;
        state.online.room.officialRuleset = prevOnlineRoom.officialRuleset;
        state.online.room.roomEdition = prevOnlineRoom.roomEdition;
        state.online.room.hostOptions = prevOnlineRoom.hostOptions;
        state.online.room.roomProbe = prevOnlineRoom.roomProbe;
        state.online.room.randomMapMeta = prevOnlineRoom.randomMapMeta;
        state.online.room.stagingDigest = prevOnlineRoom.stagingDigest;
        state.online.room.seed = prevOnlineRoom.seed;
        state.online.room.seedFromHostOptions = prevOnlineRoom.seedFromHostOptions;
        state.online.room.autoReady = prevOnlineRoom.autoReady;
        state.online.room.startSuppressedAutoReady = prevOnlineRoom.startSuppressedAutoReady;
        state.online.room.isQuickMatch = prevOnlineRoom.isQuickMatch;
        state.online.room.tournament = prevOnlineRoom.tournament;
        state.activeRoom.gameModeId = prevActiveRoom.gameModeId;
        state.activeRoom.modeId = prevActiveRoom.modeId;
        state.activeRoom.mode = prevActiveRoom.mode;
        state.activeRoom.teamsCount = prevActiveRoom.teamsCount;
        state.activeRoom.watching = prevActiveRoom.watching;
        state.activeRoom.allowSpectators = prevActiveRoom.allowSpectators;
        state.activeRoom.ranked = prevActiveRoom.ranked;
        state.activeRoom.queue = prevActiveRoom.queue;
        state.activeRoom.spectatorQueue = prevActiveRoom.spectatorQueue;
        state.activeRoom.mapId = prevActiveRoom.mapId;
      }
    };

    cancelPendingBotTakeover = rollbackOptimisticRoom;
    state.online.botTakeoverPending = true;
    state.activeRoom.gameModeId = pickedMode.id;
    state.activeRoom.modeId = pickedMode.id;
    state.activeRoom.mode = pickedMode.name;
    state.activeRoom.teamsCount = 2;
    state.activeRoom.watching = 'live';
    state.activeRoom.allowSpectators = pickedMode.observers_allowed;
    state.activeRoom.ranked = true;
    state.activeRoom.queue = [];
    state.activeRoom.spectatorQueue = [];
    state.online.room.isQuickMatch = false;
    state.online.room.tournament = 0;
    state.online.room.localMapProbe = null;
    state.online.room.localMapProbeModeId = null;
    state.online.room.officialRuleset = null;
    state.online.room.roomEdition = 'yr';
    state.online.room.hostOptions = null;
    state.online.room.roomProbe = null;
    state.online.room.seed = Math.floor(Math.random() * 0x7fffffff);
    state.online.room.seedFromHostOptions = false;
    state.online.room.autoReady = true;
    state.online.room.startSuppressedAutoReady = false;
    if (boundMap) {
      state.online.room.localMapPath = boundMap.path;
      state.online.room.officialMapFileName = null;
      state.online.room.randomMapMeta = null;
      state.online.room.stagingDigest = '';
      state.activeRoom.mapId = guessFeaturedMapId(boundMap.name);
      ensureHdPreview(boundMap.path, true);
    } else {
      state.online.room.localMapPath = null;
      state.online.room.officialMapFileName = null;
      state.online.room.randomMapMeta = null;
      state.online.room.stagingDigest = '';
      state.activeRoom.mapId = 'heck';
    }
    renderAll();

    try {
      await moveTo(roomName, async () => {
        const answer = await createLobbyRoom(roomName, 30, '', true, 0);
        // One that outlasts its sign-in has nothing to say to the next.
        return seq === botTakeoverSeq ? answer : { ...answer, events: [] };
      });
      if (seq !== botTakeoverSeq) return;
      if (!state.online.connected || state.online.playerId !== startPlayerId) {
        if (!state.online.connected) rollbackOptimisticRoom();
        return;
      }
      if (!state.online.room.inRoom) {
        rollbackOptimisticRoom();
        return;
      }
      if (state.online.room.isHost && !state.online.room.isQuickMatch) {
        state.online.room.roomChatLines.push({
          time: formatTimeFromEpoch(),
          from: 'System',
          system: true,
          text: L(
            "You took over VeraBOT's lobby — you are now Host.",
            '你已接管 VeraBOT 的开放房间，现在你是房主。',
            'Du hast die Lobby von VeraBOT übernommen — du bist jetzt Host.',
            'คุณรับช่วงห้องจาก VeraBOT แล้ว — ตอนนี้คุณเป็นโฮสต์',
            'Bạn đã tiếp quản phòng của VeraBOT — hiện bạn là chủ phòng.'
          ),
        });
        showToast(
          L(
            "Took over VeraBOT's lobby — you are now Host",
            '已接管 VeraBOT 房间，你现在是房主',
            'Lobby von VeraBOT übernommen — du bist jetzt Host',
            'รับช่วงห้องจาก VeraBOT แล้ว — คุณเป็นโฮสต์แล้ว',
            'Đã tiếp quản phòng VeraBOT — bạn là chủ phòng'
          ),
          'success'
        );
      }
    } catch (err) {
      if (seq !== botTakeoverSeq) return;
      rollbackOptimisticRoom();
      if (state.online.connected && state.online.playerId === startPlayerId) {
        showToast(String(err), 'warning');
      }
    } finally {
      if (seq === botTakeoverSeq) {
        if (cancelPendingBotTakeover === rollbackOptimisticRoom) {
          cancelPendingBotTakeover = null;
        }
        state.online.botTakeoverPending = false;
        renderAll();
      }
    }
  }

  /** Whether the player is in this room, and no Cancel on its way takes them out of it. */
  function staysIn(id: string): boolean {
    const { room, qm } = state.online;
    return room.inRoom && room.channelId === id && !qm.cancelling;
  }

  function triggerLobbyPrimary(id: string): void {
    const r = getDisplayLobbies().find((x) => x.id === id);
    if (!r) return;
    if (r.otherVersion) {
      showToast(
        r.version
          ? L(
              `This game runs VERA20k v${r.version} (different from your version)`,
              `该对局运行 VERA20k v${r.version}（与您的版本不同）`,
              `Dieses Spiel läuft auf VERA20k v${r.version} (andere Version)`,
              `เกมนี้ใช้ VERA20k v${r.version} (ต่างจากเวอร์ชันของคุณ)`,
              `Trận này chạy VERA20k v${r.version} (khác phiên bản của bạn)`
            )
          : L(
              'This game runs a different VERA20k version',
              '该对局运行不同版本的 VERA20k',
              'Dieses Spiel läuft auf einer anderen VERA20k-Version',
              'เกมนี้ใช้ VERA20k คนละเวอร์ชัน',
              'Trận này chạy phiên bản VERA20k khác'
            ),
        'warning'
      );
      return;
    }
    if (r.isBotTakeover) {
      void takeOverBotLobby();
      return;
    }
    if (r.status === 'watch') {
      openWatchLaunchModal(id);
      return;
    }
    if (r.status === 'running') {
      if (r.roomId === null) {
        showToast(
          L(
            'This match is in progress and cannot be queued or watched.',
            '该对局正在进行中，无法预约排队或观战。',
            'Dieses Match läuft bereits und kann nicht vorgemerkt oder verfolgt werden.',
            'แมตช์นี้กำลังแข่งขันอยู่ ไม่สามารถเข้าคิวหรือรับชมได้',
            'Trận đấu này đang diễn ra và không thể xếp hàng hay xem.'
          ),
          'info'
        );
        return;
      }
      const queueKey = r.roomId || r.id;
      const rName = localizeRoomTitle(r.name, r.nameZh, r.nameDe);
      if (state.queuedRunningIds.has(queueKey) || state.queuedRunningIds.has(r.id)) {
        state.queuedRunningIds.delete(queueKey);
        state.queuedRunningIds.delete(r.id);
        showToast(L(`Removed from queue for ${rName}`, `已取消排队：${rName}`, `Aus Warteschlange für ${rName} entfernt`, `ยกเลิกคิวสำหรับห้อง ${rName} แล้ว`, `Đã rời hàng chờ phòng ${rName}`));
      } else {
        state.queuedRunningIds.add(queueKey);
        showToast(
          L(
            `Queued for ${rName} — auto-joining when reopened`,
            `已预约排队：${rName}`,
            `In Warteschlange für ${rName} — automatischer Beitritt bei Neueröffnung`,
            `เข้าคิวห้อง ${rName} แล้ว — จะเข้าร่วมอัตโนมัติเมื่อห้องเปิดใหม่`,
            `Đã xếp hàng chờ ${rName} — tự động vào khi phòng mở lại`
          ),
          'success'
        );
      }
      renderAll();
      return;
    }
    if (isLiveOnline()) {
      if (!state.online.connected) {
        openOnlineAuthModal('signin');
        return;
      }
      if (staysIn(r.id)) {
        openActiveRoom();
        return;
      }
      if (r.locked) {
        openJoinPasswordModal(r.name);
        return;
      }
      void joinRoom(r.name);
      return;
    }
    if (r.mod && state.user.activeMod !== 'mo336') {
      showToast(L(`Requires ${r.mod}`, `需要模组：${r.mod}`, `Benötigt ${r.mod}`, `ต้องใช้ม็อด ${r.mod}`, `Yêu cầu bản mod ${r.mod}`), 'warning');
      return;
    }
    enterRoom(r, false);
  }

  function joinAsSpectator(id: string): void {
    const r = getDisplayLobbies().find((x) => x.id === id);
    if (!r || r.status !== 'open' || r.isBotTakeover || r.otherVersion) return;
    if (isLiveOnline()) {
      if (!state.online.connected) {
        openOnlineAuthModal('signin');
        return;
      }
      // Joining the room again would bring it back without its settings.
      if (staysIn(r.id)) {
        openActiveRoom();
        void sendGuestChoice(true);
        return;
      }
      const spectate = () => void sendGuestChoice(true);
      if (r.locked) openJoinPasswordModal(r.name, spectate);
      else void joinRoom(r.name, '', spectate);
      return;
    }
    enterRoom(r, true);
  }

  function enterRoom(r: RoomSummary, asSpec: boolean): void {
    leaveQuickMatchQueueIfActive(true);
    if (!state.activeRoom.joined || state.activeRoom.id !== r.id) {
      const map = MAPS[r.mapId] || MAPS.heck;
      const seats: RoomSeat[] = [
        {
          id: 'h1',
          name: r.host,
          isHost: r.host === state.user.name,
          isMe: r.host === state.user.name,
          isAi: false,
          os: 32.4,
          badge: 'Brigadier',
          team: 0,
          country: 'Korea',
          colorIdx: 2,
          start: 1,
          ready: true,
        },
      ];
      if (r.host !== state.user.name && !asSpec) {
        seats.push({
          id: 'me',
          name: state.user.name,
          isHost: false,
          isMe: true,
          isAi: false,
          os: state.user.os,
          badge: state.user.badge,
          team: 1,
          country: 'America',
          colorIdx: 1,
          start: Math.min(2, map.spawns.length),
          ready: true,
        });
      }
      const resolvedMode = getStockRoomModeByName(r.mode);
      state.activeRoom = {
        joined: true,
        id: r.id,
        name: r.name,
        nameZh: r.nameZh,
        nameDe: r.nameDe ?? r.name,
        mode: resolvedMode.name,
        gameModeId: resolvedMode.id,
        modeId: resolvedMode.id,
        mapId: r.mapId,
        teamsCount: r.format === 'FFA' || resolvedMode.class === 'FreeForAll' || resolvedMode.class === 'Cooperative' ? 0 : 2,
        maxUsers: resolvedMode.setup_player_limit ? Math.min(r.maxUsers, resolvedMode.setup_player_limit) : r.maxUsers,
        closedSeats: 0,
        allowSpectators: resolvedMode.observers_allowed,
        optionsTab: 'options',
        ranked: r.ranked,
        watching: r.watching || 'live',
        revision: 1,
        options: {
          ...state.activeRoom.options,
          bans: { ...state.activeRoom.options.bans },
        },
        seats,
        spectators: asSpec ? [{ id: 'me-s', name: state.user.name, os: state.user.os, isMe: true }] : [],
        queue: [],
        spectatorQueue: [],
      };
    }
    state.topSection = 'multiplayer';
    state.subTab = 'room';
    state.chatChannel = 'room';
    renderAll();
  }

  function leaveActiveRoom(): void {
    const wasLiveRoom = isTauriRuntime() && state.online.connected && state.online.room.inRoom;
    clearLiveRoomState();
    renderAll();
    if (wasLiveRoom) {
      outdatePicks();
      void leaveLobbyRoom()
        .then((ev) => applyLobbyEvents(ev))
        .catch(() => {});
    }
  }

  function balanceTeamsByOs(): void {
    if (isTauriRuntime() && state.online.connected && state.online.room.inRoom) {
      if (!state.online.room.isHost) return;
      void sendLobbyChat('/balance', [], false, false)
        .then((ev) => applyLobbyEvents(ev))
        .catch((err) => showToast(String(err), 'warning'));
      return;
    }
    const r = state.activeRoom;
    if (r.seats.length < 2) return;
    const count = Math.min(r.seats.length, r.teamsCount > 0 ? r.teamsCount : 2);
    if (r.teamsCount === 0) {
      r.teamsCount = count;
      if (r.mode === 'FFA' || r.gameModeId === 2 || r.modeId === 2) {
        r.gameModeId = 1;
        r.modeId = 1;
        r.mode = 'Battle';
        state.online.room.localMapProbe = null;
        state.online.room.localMapProbeModeId = null;
      }
    }
    const ratings = r.seats.map((s) => s.os ?? 16.67);
    const current = r.seats.map((s) => (s.team >= 0 && s.team < count ? s.team : null));
    const split = balanceTeams(ratings, current, count);
    r.seats.forEach((s, i) => {
      s.team = split[i] ?? 0;
    });
    r.revision++;
    const odds = computeRoomOdds();
    renderAll();
    showToast(odds.label, 'success');
  }

  function applyTeamStarts(): void {
    if (isTauriRuntime() && state.online.connected && state.online.room.inRoom && !state.online.room.isHost) {
      return;
    }
    const r = state.activeRoom;
    const mode = getActiveRoomMode();
    const spawns = getActiveRoomSpawns();
    const teams = r.seats.map((s) => (r.teamsCount > 0 ? s.team : -1));
    const assigned =
      r.teamsCount >= 2 && mode.shared_start_positions
        ? computeSharedTeamStarts(spawns, teams)
        : computeStartsByTeam(spawns, teams);
    r.seats.forEach((s, i) => {
      s.start = assigned[i] ?? 0;
    });
    r.revision++;
    renderAll();
    if (isTauriRuntime() && state.online.room.inRoom && state.online.room.isHost) {
      void publishHostOptions(false);
    }
  }

  function applyTeamColors(): void {
    if (isTauriRuntime() && state.online.connected && state.online.room.inRoom && !state.online.room.isHost) {
      return;
    }
    const r = state.activeRoom;
    const seatViews: TeamSeatView[] = r.seats.map((s) => ({
      isAi: s.isAi,
      team: r.teamsCount > 0 ? s.team : -1,
    }));
    const active = teamsInUse(seatViews);
    if (active.length < 2) return;
    const palette: ColorEntry[] = getRoomColorPalette().map((c) => ({ index: c.index, hex: c.hex }));
    const teamSlots = r.seats.map((s) => (r.teamsCount > 0 ? active.indexOf(s.team) : -1));
    const assigned = computeColorsByTeam(palette, teamSlots, active.length);
    r.seats.forEach((s, i) => {
      const col = assigned[i];
      if (col !== null) s.colorIdx = col;
    });
    r.revision++;
    renderAll();
    if (isTauriRuntime() && state.online.room.inRoom && state.online.room.isHost) {
      void publishHostOptions(false);
    }
  }

  function pickLeastFilledRoomTeam(): number {
    const r = state.activeRoom;
    if (r.teamsCount <= 0) return 0;
    let bestTeam = 0;
    let bestCount = Infinity;
    for (let tm = 0; tm < r.teamsCount; tm++) {
      const cnt = r.seats.filter((s) => s.team === tm).length;
      if (cnt < bestCount) {
        bestCount = cnt;
        bestTeam = tm;
      }
    }
    return bestTeam;
  }

  function promoteRoomQueue(): boolean {
    const r = state.activeRoom;
    for (const name of r.spectatorQueue) {
      if (!r.queue.some((q) => q.name.toLowerCase() === name.toLowerCase())) {
        r.queue.push({
          id: `q-${name}`,
          name,
          os: state.online.ladderMap[name]?.os ?? 16.67,
          isMe: name.toLowerCase() === (state.online.nickname || state.user.name).toLowerCase(),
        });
      }
    }
    let promoted = false;
    while (r.queue.length > 0) {
      const openSlots = Math.max(0, r.maxUsers - r.seats.length - Math.max(0, r.closedSeats));
      if (openSlots <= 0) break;
      const next = r.queue.shift()!;
      r.spectatorQueue = r.spectatorQueue.filter((n) => n.toLowerCase() !== next.name.toLowerCase());
      if (r.seats.some((s) => s.name.toLowerCase() === next.name.toLowerCase())) continue;
      r.spectators = r.spectators.filter((sp) => sp.name.toLowerCase() !== next.name.toLowerCase());
      const lad = lookupLadderEntry(next.name);
      r.seats.push({
        id: `human-${next.name}`,
        name: next.name,
        isHost: state.online.room.inRoom && next.name.toLowerCase() === state.online.room.hostName.toLowerCase(),
        isMe: next.isMe || next.name.toLowerCase() === (state.online.nickname || state.user.name).toLowerCase(),
        isAi: false,
        os: lad?.os ?? next.os,
        badge: lad?.badge || '',
        team: pickLeastFilledRoomTeam(),
        country: 'Random',
        colorIdx: pickFreeColorIndex(
          r.seats.map((s) => s.colorIdx),
          getRoomColorPalette().map((c) => ({ index: c.index, hex: c.hex })),
          r.seats.length + 1
        ),
        start: 0,
        ready: true,
      });
      r.closedSeats = Math.min(r.closedSeats, Math.max(0, r.maxUsers - r.seats.length));
      promoted = true;
    }
    r.spectatorQueue = r.queue.map((q) => q.name);
    return promoted;
  }

  function toggleRoomJoinQueue(): void {
    const r = state.activeRoom;
    const myNick = state.online.nickname || state.user.name;
    const myLower = myNick.toLowerCase();
    const wasQueued =
      r.queue.some((q) => q.isMe || q.name.toLowerCase() === myLower) ||
      r.spectatorQueue.some((n) => n.toLowerCase() === myLower);
    if (wasQueued) {
      r.queue = r.queue.filter((q) => !q.isMe && q.name.toLowerCase() !== myLower);
      r.spectatorQueue = r.spectatorQueue.filter((n) => n.toLowerCase() !== myLower);
    } else {
      if (!r.spectators.some((sp) => sp.isMe || sp.name.toLowerCase() === myLower)) {
        r.spectators.push({ id: 'me-s', name: myNick, os: state.user.os, isMe: true });
      }
      r.queue.push({ id: `q-${myNick}`, name: myNick, os: state.user.os, isMe: true });
      r.spectatorQueue = r.queue.map((q) => q.name);
    }
    r.revision++;
    renderAll();
    if (isTauriRuntime() && state.online.room.inRoom) {
      if (state.online.room.isHost) void publishHostOptions(false);
      else void sendGuestChoice(wasQueued);
    }
  }

  function giveSeatToSpectator(specId: string): void {
    const r = state.activeRoom;
    if (isTauriRuntime() && state.online.room.inRoom && !state.online.room.isHost) return;
    const openSeats = Math.max(0, r.maxUsers - r.seats.length - Math.max(0, r.closedSeats));
    if (openSeats <= 0) return;
    const spec = r.spectators.find((sp) => sp.id === specId);
    if (!spec) return;
    r.spectators = r.spectators.filter((sp) => sp.id !== specId);
    r.queue = r.queue.filter((q) => q.name.toLowerCase() !== spec.name.toLowerCase());
    r.spectatorQueue = r.spectatorQueue.filter((n) => n.toLowerCase() !== spec.name.toLowerCase());
    const lad = lookupLadderEntry(spec.name);
    r.seats.push({
      id: `human-${spec.name}`,
      name: spec.name,
      isHost: spec.isMe && (!state.online.room.inRoom || state.online.room.isHost),
      isMe: spec.isMe,
      isAi: false,
      os: lad?.os ?? spec.os,
      badge: lad?.badge || '',
      team: pickLeastFilledRoomTeam(),
      country: 'Random',
      colorIdx: pickFreeColorIndex(
        r.seats.map((s) => s.colorIdx),
        getRoomColorPalette().map((c) => ({ index: c.index, hex: c.hex })),
        r.seats.length + 1
      ),
      start: 0,
      ready: true,
    });
    r.closedSeats = Math.min(r.closedSeats, Math.max(0, r.maxUsers - r.seats.length));
    r.revision++;
    renderAll();
    if (isTauriRuntime() && state.online.room.inRoom && state.online.room.isHost) {
      void publishHostOptions(false);
    }
  }

  function joinTeam(idx: number): void {
    const r = state.activeRoom;
    const me = r.seats.find((s) => s.isMe);
    if (me) me.team = idx;
    else {
      const openSeats = Math.max(0, r.maxUsers - r.seats.length - Math.max(0, r.closedSeats));
      if (openSeats <= 0) {
        showToast(
          L(
            'No open seats available — you can join the seat queue.',
            '房间当前没有开放的空席位，可点击排队等位',
            'Keine freien Plätze verfügbar — du kannst dich in die Platz-Warteschlange einreihen.',
            'ไม่มีที่นั่งว่างในขณะนี้ — คุณสามารถเข้าคิวรอที่นั่งได้',
            'Không còn ghế trống — bạn có thể xếp hàng chờ ghế.'
          ),
          'warning'
        );
        return;
      }
      const myNick = state.online.nickname || state.user.name;
      r.spectators = r.spectators.filter((sp) => !sp.isMe && sp.name.toLowerCase() !== myNick.toLowerCase());
      r.queue = r.queue.filter((q) => !q.isMe && q.name.toLowerCase() !== myNick.toLowerCase());
      r.spectatorQueue = r.spectatorQueue.filter((n) => n.toLowerCase() !== myNick.toLowerCase());
      r.seats.push({
        id: 'me',
        name: myNick,
        isHost: !state.online.room.inRoom || state.online.room.isHost,
        isMe: true,
        isAi: false,
        os: state.user.os,
        badge: state.user.badge,
        team: idx,
        country: isCountryBannedInRoom('America') ? 'Random' : 'America',
        colorIdx: pickFreeColorIndex(
          r.seats.map((s) => s.colorIdx),
          getRoomColorPalette().map((c) => ({ index: c.index, hex: c.hex })),
          2
        ),
        start: 0,
        ready: true,
      });
      r.closedSeats = Math.min(r.closedSeats, Math.max(0, r.maxUsers - r.seats.length));
    }
    r.revision++;
    renderAll();
    if (isTauriRuntime() && state.online.room.inRoom) {
      if (state.online.room.isHost) void publishHostOptions(false);
      else void sendGuestChoice(false);
    }
  }

  function moveMeToSpectators(): void {
    const r = state.activeRoom;
    const myNick = state.online.nickname || state.user.name;
    r.seats = r.seats.filter((s) => !s.isMe);
    if (!r.spectators.some((sp) => sp.isMe)) {
      r.spectators.push({
        id: 'me-s',
        name: myNick,
        os: state.user.os,
        isMe: true,
      });
    }
    promoteRoomQueue();
    r.revision++;
    renderAll();
    if (isTauriRuntime() && state.online.room.inRoom) {
      if (state.online.room.isHost) void publishHostOptions(false);
      else void sendGuestChoice(true);
    }
  }

  function moveSeatToSpectators(seatId: string): void {
    const r = state.activeRoom;
    if (isTauriRuntime() && state.online.room.inRoom && !state.online.room.isHost) return;
    const s = r.seats.find((x) => x.id === seatId);
    if (!s || s.isAi) return;
    r.seats = r.seats.filter((x) => x.id !== seatId);
    if (!r.spectators.some((sp) => sp.name.toLowerCase() === s.name.toLowerCase())) {
      r.spectators.push({ id: `spec-${s.name}`, name: s.name, os: s.os ?? 18, isMe: s.isMe });
    }
    promoteRoomQueue();
    r.revision++;
    renderAll();
    if (isTauriRuntime() && state.online.room.inRoom && state.online.room.isHost) {
      void publishHostOptions(false);
    }
  }

  function kickSeatFromRoom(seatId: string, keepOut: boolean): void {
    const r = state.activeRoom;
    const s = r.seats.find((x) => x.id === seatId);
    if (!s) return;
    if (isTauriRuntime() && state.online.room.inRoom) {
      if (!state.online.room.isHost) return;
      if (!s.isAi) {
        void sendLobbyCommand('kick', { name: s.name, keep_out: keepOut })
          .then((ev) => applyLobbyEvents(ev))
          .catch((err) => showToast(String(err), 'warning'));
        return;
      }
    }
    r.seats = r.seats.filter((x) => x.id !== seatId);
    r.spectators = r.spectators.filter((sp) => sp.name.toLowerCase() !== s.name.toLowerCase());
    r.queue = r.queue.filter((q) => q.name.toLowerCase() !== s.name.toLowerCase());
    r.spectatorQueue = r.spectatorQueue.filter((n) => n.toLowerCase() !== s.name.toLowerCase());
    promoteRoomQueue();
    r.revision++;
    renderAll();
    if (!s.isAi) {
      showToast(
        keepOut
          ? L(
              `Kicked & banned ${s.name} for 5 minutes`,
              `已将 ${s.name} 踢出房间并封禁 5 分钟`,
              `${s.name} gekickt und für 5 Minuten gesperrt`,
              `เตะและแบน ${s.name} เป็นเวลา 5 นาทีแล้ว`,
              `Đã đuổi & cấm ${s.name} trong 5 phút`
            )
          : L(
              `Kicked ${s.name} from the room`,
              `已将 ${s.name} 踢出房间`,
              `${s.name} aus dem Raum entfernt`,
              `เตะ ${s.name} ออกจากห้องแล้ว`,
              `Đã đuổi ${s.name} khỏi phòng`
            ),
        keepOut ? 'warning' : 'info'
      );
    }
    if (isTauriRuntime() && state.online.room.inRoom && state.online.room.isHost) {
      void publishHostOptions(false);
    }
  }

  function addAiToTeam(idx: number): void {
    const r = state.activeRoom;
    if (isTauriRuntime() && state.online.connected && state.online.room.inRoom && !state.online.room.isHost) return;
    const modeDef = resolveOnlineGameMode(getActiveRoomMode().id, state.engine.liveProbeJson);
    if (!modeDef.allowsAi) return;
    if (r.seats.length + Math.max(0, r.closedSeats) >= r.maxUsers) return;
    const n = nextAiNumber(r.seats.map((s) => s.name));
    const palette: ColorEntry[] = getRoomColorPalette().map((c) => ({ index: c.index, hex: c.hex }));
    const colorIdx = pickFreeColorIndex(
      r.seats.map((s) => s.colorIdx),
      palette,
      r.seats.length + 2
    );
    r.seats.push({
      id: `ai-${Date.now()}-${n}`,
      name: `VERA AI (#${n})`,
      isHost: false,
      isMe: false,
      isAi: true,
      os: 20,
      badge: 'AI',
      team: idx,
      country: 'Random',
      colorIdx,
      start: 0,
      ready: true,
      aiDifficulty: 1,
    });
    r.revision++;
    renderAll();
    if (isTauriRuntime() && state.online.room.inRoom && state.online.room.isHost) {
      void publishHostOptions(false);
    }
  }

  function pickMyStart(n: number): void {
    const r = state.activeRoom;
    const me = r.seats.find((s) => s.isMe);
    if (!me) return;
    const mode = getActiveRoomMode();
    if (me.start === n) {
      me.start = 0;
    } else {
      if (!mode.shared_start_positions) {
        r.seats.forEach((other) => {
          if (other.id !== me.id && other.start === n) other.start = 0;
        });
      } else {
        const hasOtherHuman = r.seats.some((other) => other.id !== me.id && !other.isAi && other.start === n);
        if (!hasOtherHuman) {
          r.seats.forEach((other) => {
            if (other.id !== me.id && other.isAi && other.start === n) other.start = 0;
          });
        }
      }
      me.start = n;
    }
    r.revision++;
    renderAll();
    if (isTauriRuntime() && state.online.room.inRoom) {
      if (state.online.room.isHost) void publishHostOptions(false);
      else void sendGuestChoice(false);
    }
  }

  function removeSeat(id: string): void {
    const s = state.activeRoom.seats.find((x) => x.id === id);
    if (!s) return;
    if (s.isAi) {
      if (isTauriRuntime() && state.online.room.inRoom && !state.online.room.isHost) return;
      state.activeRoom.seats = state.activeRoom.seats.filter((x) => x.id !== id);
      promoteRoomQueue();
      state.activeRoom.revision++;
      renderAll();
      if (isTauriRuntime() && state.online.room.inRoom && state.online.room.isHost) {
        void publishHostOptions(false);
      }
      return;
    }
    if (isTauriRuntime() && state.online.room.inRoom) {
      kickSeatFromRoom(id, false);
      return;
    }
    moveSeatToSpectators(id);
  }

  function useMapInRoom(id: string): void {
    if (!canEditActiveRoomMap()) return;
    state.activeRoom.mapId = id;
    state.activeRoom.revision++;
    state.online.room.randomMapMeta = null;
    state.online.room.stagingDigest = '';
    const matched = findMatchingLocalMapForFeatured(id);
    if (matched) {
      state.online.room.localMapPath = matched.path;
      state.online.room.officialMapFileName = null;
      state.online.room.localMapProbe = null;
      state.online.room.localMapProbeModeId = null;
    }
    closeModal();
    openActiveRoom();
    if (isTauriRuntime() && state.online.room.inRoom && state.online.room.isHost) {
      void publishHostOptions(true);
    }
  }

  function toggleQuickMatch(): void {
    const qm = state.qm;
    if (isLiveOnline()) {
      if (!state.online.connected) {
        openOnlineAuthModal('signin');
        return;
      }
      if (isQuickMatchQueued()) {
        leaveQuickMatchQueueIfActive(true);
        renderAll();
        return;
      }
      if (state.user.activeMod) {
        showToast(
          L(
            'Quick Match plays the original game. Select Original YR (No Mod) in Mods first, then try again.',
            '快速匹配仅使用原版游戏。请先在“模组”中选择原版尤里的复仇（无模组），然后重试。',
            'Schnellspiel spielt das Originalspiel. Wähle zuerst Original-YR (Kein Mod) unter Mods und versuche es erneut.',
            'จับคู่ด่วนใช้เกมต้นฉบับเท่านั้น กรุณาเลือก YR ต้นฉบับ (ไม่มีม็อด) ในหน้าม็อดก่อนแล้วลองอีกครั้ง',
            'Đấu Nhanh chỉ chơi bản gốc. Hãy chọn YR Gốc (Không Mod) trong mục Mod trước rồi thử lại.'
          ),
          'warning'
        );
        return;
      }
      stopQuickMatchSearchTimer();
      const startSeq = ++onlineSeqRuntime.qmQueueStartSeq;
      qm.elapsed = 0;
      state.online.qm.paired = null;
      state.online.qm.asked = false;
      state.online.qm.cancelled = false;
      state.online.qm.statusLines = [
        L(
          'Joining Quick Match channel (Lob_40_0)…',
          '正在加入快速匹配频道 (Lob_40_0)…',
          'Trete Schnellspiel-Kanal bei (Lob_40_0)…',
          'กำลังเข้าสู่แชนเนลจับคู่ด่วน (Lob_40_0)…',
          'Đang vào kênh Đấu Nhanh (Lob_40_0)…'
        ),
      ];
      ensureQuickMatchSearchTimerStarted();
      renderAll();
      const cou = countryLabelToIndex(qm.country);
      const col = qm.colorIdx;
      outdatePicks();
      const enterQueue = (): void => {
        if (startSeq !== onlineSeqRuntime.qmQueueStartSeq || !state.qm.searching) return;
        if (state.user.activeMod) {
          stopQuickMatchSearchTimer();
          state.online.qm.inQueue = false;
          renderAll();
          return;
        }
        const picks = newPicks();
        if (picks.length > 0) {
          // The player has picked a room while this search was waiting, but it may be full.
          void Promise.all(picks).catch(enterQueue);
          return;
        }
        state.online.qm.asked = true;
        void startQuickMatchQueue(cou, col)
          .then((ev) => {
            if (startSeq !== onlineSeqRuntime.qmQueueStartSeq) return;
            applyLobbyEvents(ev);
          })
          .catch((err) => {
            // A match means that only the matchbot's answer was lost.
            if (startSeq !== onlineSeqRuntime.qmQueueStartSeq || state.online.qm.paired) return;
            failQuickMatch(err);
          });
      };
      const { cancelling } = state.online.qm;
      const first = [
        isTauriRuntime() && state.engine.veraBin && !state.engine.liveProbeJson && ensureQuickMatchProbeReady(),
        // If the last Cancel came after this search, it would take the player out of the queue again.
        // A lost one goes out again within these 5 seconds.
        cancelling && Promise.race([cancelling, new Promise((done) => setTimeout(done, 5000))]),
      ].filter(Boolean);
      if (first.length > 0) void Promise.allSettled(first).then(enterQueue);
      else enterQueue();
      return;
    }

    if (qm.searching) {
      stopQuickMatchSearchTimer();
    } else {
      stopQuickMatchSearchTimer();
      qm.elapsed = 0;
      ensureQuickMatchSearchTimerStarted();
    }
    renderAll();
  }

  return {
    invalidatePendingBotTakeover,
    takeOverBotLobby,
    triggerLobbyPrimary,
    joinAsSpectator,
    enterRoom,
    leaveActiveRoom,
    balanceTeamsByOs,
    applyTeamStarts,
    applyTeamColors,
    pickLeastFilledRoomTeam,
    promoteRoomQueue,
    toggleRoomJoinQueue,
    giveSeatToSpectator,
    joinTeam,
    moveMeToSpectators,
    moveSeatToSpectators,
    kickSeatFromRoom,
    addAiToTeam,
    pickMyStart,
    removeSeat,
    useMapInRoom,
    toggleQuickMatch,
  };
}
