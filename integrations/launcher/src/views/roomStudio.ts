import { roomPreferences } from '../state/playPreferences';
import { freshRoomOptions } from '../state/store';
import { persistConfig } from '../state/persistence';
import { playText } from '../features/playText';
import { speedCodes } from '../ui/matchChoices';
import {
  resumeLobbyMatch,
  sendLobbyCommand,
  type LobbyEventsPayload,
} from '../backend/tauriBridge';
import { openColorPickerMenu } from '../features/colorPicker';
import { renderFlagSvg, resolveCountryFlagCode } from '../features/flags';
import { buildDiscordRoomInviteText, copyTextToClipboard } from '../features/invites';
import {
  UPGRADE_CRATE_LIMIT_VALUES,
  getAvailableOnlineModesForEdition,
  normalizeUpgradeCrateLimit,
  resolveOnlineGameModeForEdition,
} from '../features/onlineCompat';
import { rankBadgeLabel, renderRankBadgeSvg } from '../features/rankBadges';
import {
  aiDifficultyToOs,
  countStartsNeeded,
  type SeatActionId,
  type SeatCounts,
  type TeamSeatView,
  type TeamToolId,
} from '../features/teamTools';
import { COUNTRIES, MAPS, type RoomSeat } from '../state/catalog';
import { L, esc, getActiveRoomMode, hasActiveRoom, isLiveOnline, mapText, state, tr } from '../state/store';
import { setStageDelegation, showToast } from '../ui/dom';
import {
  getActiveRoomMapPreview,
  previewRuntime,
  renderRa2SpawnPinHtml,
  setHtmlPreservingImages,
  wireTeamDragAndDrop,
} from '../ui/mapPreviews';
import {
  computeRoomOdds,
  enforceRoomBansOnSeats,
  getActiveRoomSpawns,
  getColorByIndex,
  getColorLabel,
  getRoomColorPalette,
  isCountryBannedInRoom,
  lobbyHostLabel,
  localizeRoomTitle,
  renderNameSizedSelectHtml,
  renderSeatMenuOptionsHtml,
  renderTeamMenuOptionsHtml,
  resolvePlayerBadgeForDisplay,
  setActiveRoomGameMode,
  speedCodeToLabel,
} from '../ui/rosterAndLobbyFormat';

export interface RoomStudioViewContext {
  renderAll: () => void;
  setTopSection: (section: string, preferredSub?: string) => void;
  setSubTab: (id: string) => void;
  applyLobbyEvents: (payload: LobbyEventsPayload) => void;
  publishHostOptions: (uploadMapIfNeeded?: boolean) => Promise<void>;
  sendGuestChoice: (observer?: boolean) => Promise<void>;
  syncGuestMapAndReady: (revision: number, hostOptions: Record<string, unknown>, forceProbe?: boolean) => Promise<void>;
  startOnlineRoomMatch: () => Promise<void>;
  triggerResumeOnlineMatch: () => Promise<void>;
  openLaunchMatchModal: (custom?: { title: string; subtitle: string }) => void;
  openMapLightbox: (mapId: string, interactive?: boolean) => void;
  openMapPickerModal: () => void;
  openPlayerCard: (name: string) => void;
  leaveActiveRoom: () => void;
  applyRoomTeamTool: (tool: TeamToolId) => void;
  applyRoomSeatAction: (action: SeatActionId) => void;
  promoteRoomQueue: () => boolean;
  toggleRoomJoinQueue: () => void;
  giveSeatToSpectator: (specId: string) => void;
  joinTeam: (idx: number) => void;
  moveMeToSpectators: () => void;
  moveSeatToSpectators: (seatId: string) => void;
  kickSeatFromRoom: (seatId: string, keepOut: boolean) => void;
  addAiToTeam: (idx: number) => void;
  pickMyStart: (n: number) => void;
  removeSeat: (id: string) => void;
}

/**
 * Targeted in-place DOM update for high-frequency Room Studio ticks (`ready`, `map_status`,
 * `ladder` rating/badge updates, `timing_confirmed` / `relay_renewed` resume button state,
 * `start_rejected`, and upload/download badges).
 *
 * Returns `true` if the active Room Studio DOM was patched in-place without touching
 * `stage.innerHTML` (preserving open dropdowns, focus, hover, and scroll position), or
 * `false` if a structural banner/CTA change requires a full `renderRoomStudio` pass.
 */
export function patchRoomStudioLiveDom(stage: HTMLElement): boolean {
  const root = stage.querySelector<HTMLElement>('[data-room-studio-root]');
  if (!root || !hasActiveRoom()) return false;

  const r = state.activeRoom;
  const t = tr().room;
  const liveRoom = isLiveOnline() && state.online.connected && state.online.room.inRoom;
  const rm = state.online.room;
  const isHost = !liveRoom || rm.isHost;
  const liveMeta = (rm.hostOptions?.map_metadata || {}) as Record<string, unknown>;
  const myNick = state.online.nickname || state.user.name;
  const missingRoomMap =
    liveRoom &&
    !isHost &&
    typeof liveMeta.source_sha256 === 'string' &&
    liveMeta.source_sha256.length === 64 &&
    rm.mapStatusMap[myNick] === 0;
  const roomProbeError = liveRoom && !isHost && rm.roomProbe && !rm.roomProbe.result ? rm.roomProbe.error : '';

  // Fall back to full render if structural banners or host/guest role flipped.
  if (
    root.dataset.roomMissingMap !== (missingRoomMap ? '1' : '0') ||
    root.dataset.roomProbeErr !== (roomProbeError ? '1' : '0') ||
    root.dataset.roomIsHost !== (isHost ? '1' : '0')
  ) {
    return false;
  }

  // Verify seat roster IDs match current rendered rows 1-to-1 and index them directly (no CSS.escape querySelector needed).
  const seatRows = stage.querySelectorAll<HTMLElement>('[data-room-seat-row]');
  if (seatRows.length !== r.seats.length) return false;
  const seatsById = new Map(r.seats.map((s) => [s.id, s]));
  const rowsBySeatId = new Map<string, HTMLElement>();
  for (const row of Array.from(seatRows)) {
    const rowId = row.dataset.roomSeatRow || '';
    if (!seatsById.has(rowId)) return false;
    rowsBySeatId.set(rowId, row);
  }

  // 1. Upload / download status pills
  const uploadHost = stage.querySelector<HTMLElement>('[data-room-uploading-host]');
  if (uploadHost) {
    uploadHost.innerHTML = rm.mapUploading
      ? `<span class="px-2 py-0.5 rounded-[2px] text-xs font-mono bg-[#241b07] border border-[#f59e0b]/50 text-[#fbbf24]">${esc(L('Uploading map…', '上传地图中…', 'Karte wird hochgeladen…', 'กำลังอัปโหลดแผนที่…', 'Đang tải bản đồ lên…'))}</span>`
      : '';
  }
  const downloadHost = stage.querySelector<HTMLElement>('[data-room-downloading-host]');
  if (downloadHost) {
    downloadHost.innerHTML = rm.mapDownloading
      ? `<span class="px-2 py-0.5 rounded-[2px] text-xs font-mono bg-[#0d223c] border border-[#58b4ff]/50 text-[#7cc4ff]">${esc(L('Downloading map…', '下载地图中…', 'Karte wird geladen…', 'กำลังดาวน์โหลดแผนที่…', 'Đang tải bản đồ về…'))}</span>`
      : '';
  }

  // 2. Resume match CTA host (`relay_renewed` / `timing_confirmed`)
  const resumeHost = stage.querySelector<HTMLElement>('[data-room-resume-host]');
  if (resumeHost) {
    const showResume =
      !state.engine.running && ((liveRoom && Boolean(rm.activeMatchId)) || Boolean(state.online.resumableMatch));
    const existingBtn = resumeHost.querySelector('#room-resume-match-btn');
    if (showResume && !existingBtn) {
      resumeHost.innerHTML = `<button id="room-resume-match-btn" class="btn-amber h-8 px-3 rounded-[2px] text-xs font-bold uppercase cursor-pointer">${esc(
        L('Resume Match', '重连恢复对局', 'Match fortsetzen', 'กลับเข้าแมตช์ต่อ', 'Vào lại trận')
      )}</button>`;
    } else if (!showResume && existingBtn) {
      resumeHost.innerHTML = '';
    }
  }

  // 3. Odds & ranked summary
  const odds = computeRoomOdds();
  const oddsLabelEl = stage.querySelector<HTMLElement>('[data-room-odds-label]');
  if (oddsLabelEl) oddsLabelEl.textContent = odds.label;
  const oddsReasonEl = stage.querySelector<HTMLElement>('[data-room-odds-reason]');
  if (oddsReasonEl) {
    oddsReasonEl.textContent = odds.reason;
    oddsReasonEl.className = odds.ranked ? 'text-[#fbbf24]' : 'text-[#a2c4e8]';
  }

  // 4. Verified / ready count badge
  const humanSeats = r.seats.filter((s) => !s.isAi);
  const verifiedCount = liveRoom
    ? humanSeats.filter((s) => rm.readyMap[s.name] || s.isHost).length
    : r.seats.length;
  const verifiedEl = stage.querySelector<HTMLElement>('[data-room-verified-count]');
  if (verifiedEl) {
    verifiedEl.textContent = `✓ ${verifiedCount}`;
    verifiedEl.title = t.allVerified(verifiedCount);
  }

  // 5. Per-seat ready dots, rank badges, and OS ratings
  for (const seat of r.seats) {
    const row = rowsBySeatId.get(seat.id);
    if (!row) continue;
    const isReady = !liveRoom || seat.isAi || seat.isHost || Boolean(rm.readyMap[seat.name]);
    const dotEl = row.querySelector<HTMLElement>('[data-room-seat-ready]');
    if (dotEl) {
      dotEl.classList.toggle('bg-[#36e388]', isReady);
      dotEl.classList.toggle('bg-[#f59e0b]', !isReady);
      dotEl.title = isReady
        ? L('Ready', '已就绪', 'Bereit', 'พร้อม', 'Sẵn sàng')
        : L('Syncing', '同步中', 'Synchronisiert', 'กำลังซิงค์', 'Đang đồng bộ');
    }
    if (!seat.isAi) {
      const seatBadge = resolvePlayerBadgeForDisplay(seat.name, seat.badge, liveRoom ? null : seat.os);
      const badgeHost = row.querySelector<HTMLElement>('[data-room-seat-badge]');
      if (badgeHost) {
        const nextBadgeKey = seatBadge ? `${seatBadge}|${state.lang}` : '';
        if (badgeHost.dataset.badgeKey !== nextBadgeKey) {
          badgeHost.dataset.badgeKey = nextBadgeKey;
          badgeHost.innerHTML = seatBadge ? renderRankBadgeSvg(seatBadge, 20, { lang: state.lang }) : '';
        }
      }
      const nameBtn = row.querySelector<HTMLButtonElement>('[data-room-player-card]');
      if (nameBtn) {
        nameBtn.title = seatBadge
          ? `${seat.name} · ${rankBadgeLabel(seatBadge, state.lang)}`
          : seat.name;
      }
      const osHost = row.querySelector<HTMLElement>('[data-room-seat-os]');
      if (osHost) {
        osHost.textContent = seat.os != null ? seat.os.toFixed(1) : '';
        osHost.classList.toggle('hidden', seat.os == null);
      }
    }
  }

  // 5b. Spectator & queue rank badges (`ladder` updates)
  const specsByLower = new Map(r.spectators.map((sp) => [sp.name.toLowerCase(), sp]));
  stage.querySelectorAll<HTMLElement>('[data-room-spec-badge]').forEach((badgeHost) => {
    const specName = badgeHost.dataset.roomSpecBadge || '';
    const sp = specsByLower.get(specName.toLowerCase());
    if (!sp) return;
    const spBadge = resolvePlayerBadgeForDisplay(sp.name, null, liveRoom ? null : sp.os);
    const nextKey = spBadge ? `${spBadge}|${state.lang}` : '';
    if (badgeHost.dataset.badgeKey !== nextKey) {
      badgeHost.dataset.badgeKey = nextKey;
      badgeHost.innerHTML = spBadge ? renderRankBadgeSvg(spBadge, 15, { lang: state.lang }) : '';
    }
  });
  const queueByLower = new Map(r.queue.map((q) => [q.name.toLowerCase(), q]));
  stage.querySelectorAll<HTMLElement>('[data-room-queue-badge]').forEach((badgeHost) => {
    const qName = badgeHost.dataset.roomQueueBadge || '';
    const qItem = queueByLower.get(qName.toLowerCase());
    if (!qItem) return;
    const qb = resolvePlayerBadgeForDisplay(qItem.name, null, liveRoom ? null : qItem.os);
    const nextKey = qb ? `${qb}|${state.lang}` : '';
    if (badgeHost.dataset.badgeKey !== nextKey) {
      badgeHost.dataset.badgeKey = nextKey;
      badgeHost.innerHTML = qb ? renderRankBadgeSvg(qb, 14, { lang: state.lang }) : '';
    }
  });

  // 6. Team average OS headers
  const groups =
    r.teamsCount === 0
      ? [{ idx: -1, seats: r.seats }]
      : Array.from({ length: r.teamsCount }, (_, i) => ({
          idx: i,
          seats: r.seats.filter((s) => s.team === i),
        }));
  for (const g of groups) {
    const avgEl = stage.querySelector<HTMLElement>(`[data-room-team-avg="${g.idx}"]`);
    if (avgEl && g.seats.length > 0) {
      const avg = (g.seats.reduce((a, s) => a + (s.os ?? 16.67), 0) / g.seats.length).toFixed(1);
      avgEl.textContent = `${t.avgOs} ${avg}`;
    }
  }

  // 7. Start Match button state (`startPending`)
  const startBtn = document.getElementById('room-start-btn') as HTMLButtonElement | null;
  if (startBtn && isHost) {
    startBtn.disabled = rm.startPending;
    startBtn.classList.toggle('opacity-65', rm.startPending);
    startBtn.textContent = rm.startPending
      ? L('STARTING MATCH…', '正在启动中继对局…', 'MATCH WIRD GESTARTET…', 'กำลังเริ่มแมตช์…', 'ĐANG BẮT ĐẦU TRẬN…')
      : t.startMatch;
  }

  return true;
}

export function renderRoomStudio(stage: HTMLElement, ctx: RoomStudioViewContext): void {
  const r = state.activeRoom;
  if (!hasActiveRoom()) {
    ctx.setSubTab('lobbies');
    return;
  }
  const t = tr().room;
  const liveRoom = isLiveOnline() && state.online.connected && state.online.room.inRoom;
  const rm = state.online.room;
  const isHost = !liveRoom || rm.isHost;
  const map = MAPS[r.mapId] || MAPS.heck;
  const roomPreview = getActiveRoomMapPreview(map);
  const liveMeta = (rm.hostOptions?.map_metadata || {}) as Record<string, unknown>;
  const liveMapName = liveRoom
    ? String(liveMeta.display_name || rm.localMapProbe?.displayName || roomPreview.localEntry?.name || mapText(map.id).name)
    : rm.localMapPath && roomPreview.localEntry
      ? roomPreview.localEntry.name
      : mapText(map.id).name;
  const mText = { ...mapText(map.id), name: liveMapName };
  const roomMapCap = rm.localMapPath && roomPreview.localEntry ? roomPreview.localEntry.maxPlayers : map.capacity;
  const roomMapTheater = rm.localMapPath && roomPreview.localEntry ? roomPreview.localEntry.theater : map.theater;
  const roomMode = getActiveRoomMode();
  const roomOnlineMode = resolveOnlineGameModeForEdition(
    roomMode.id,
    state.engine.liveProbeJson,
    rm.roomEdition
  );
  const availableRoomModes = getAvailableOnlineModesForEdition(
    state.engine.liveProbeJson,
    rm.roomEdition
  );
  const roomModeOptions = availableRoomModes.some((m) => m.id === roomMode.id)
    ? availableRoomModes
    : [...availableRoomModes, roomOnlineMode];
  const odds = computeRoomOdds();
  const humanSeats = r.seats.filter((s) => !s.isAi);
  const verifiedCount = liveRoom
    ? humanSeats.filter((s) => rm.readyMap[s.name] || s.isHost).length
    : r.seats.length;
  const myNick = state.online.nickname || state.user.name;
  const missingRoomMap =
    liveRoom &&
    !isHost &&
    typeof liveMeta.source_sha256 === 'string' &&
    liveMeta.source_sha256.length === 64 &&
    rm.mapStatusMap[myNick] === 0;
  // A guest whose game could not probe the room (an older build, or the rules download failed)
  // stays unready, and the host cannot start, until a probe succeeds.
  const roomProbeError = liveRoom && !isHost && rm.roomProbe && !rm.roomProbe.result ? rm.roomProbe.error : '';
  const startOccupants: Record<number, RoomSeat[]> = {};
  r.seats.forEach((s) => {
    if (s.start > 0) {
      if (!startOccupants[s.start]) startOccupants[s.start] = [];
      startOccupants[s.start].push(s);
    }
  });
  const roomOpenSeats = Math.max(0, r.maxUsers - r.seats.length - Math.max(0, r.closedSeats));
  const roomAiCount = r.seats.filter((s) => s.isAi).length;
  const roomSeatViews: TeamSeatView[] = r.seats.map((s) => ({
    isAi: s.isAi,
    team: r.teamsCount > 0 ? s.team : -1,
  }));
  const roomUnclosedTotal = r.seats.length + roomOpenSeats;
  const roomSeatCounts: SeatCounts = {
    open: roomOpenSeats,
    closed: Math.max(0, r.closedSeats),
    ai: roomAiCount,
    closable: roomUnclosedTotal > 2,
    aiAllowed: roomOnlineMode.allowsAi,
  };
  const roomSpawns = getActiveRoomSpawns();
  const roomTeamDisabled = !isHost || roomMode.class === 'FreeForAll' || roomMode.class === 'Cooperative';
  const roomMaxCap = roomMode.setup_player_limit ?? 30;
  const roomTeamOptions = [2, 3, 4, 5, 6, 8, 10, 12, 15, ...(roomMode.must_ally ? [] : [0])];
  const startsNeeded = (() => {
    if (r.teamsCount >= 2 && roomMode.shared_start_positions) {
      return countStartsNeeded(roomSeatViews.map((s) => s.team));
    }
    const seenSharedStarts = new Set<number>();
    let total = 0;
    for (const s of r.seats) {
      if (!s.isAi && s.start > 0 && roomMode.shared_start_positions) {
        if (!seenSharedStarts.has(s.start)) {
          seenSharedStarts.add(s.start);
          total += 1;
        }
      } else {
        total += 1;
      }
    }
    return total;
  })();
  const roomSharesBases =
    r.teamsCount >= 2 && roomMode.shared_start_positions && r.seats.length > roomMapCap && startsNeeded <= roomMapCap;
  const roomOverStartCap = r.seats.length > roomMapCap && startsNeeded > roomMapCap;
  const activeExtraRoomTags: string[] = [];
  if (roomMode.id !== 1) activeExtraRoomTags.push(tr().gameModes[roomMode.id] || roomOnlineMode.label);
  if (r.options.bans.yuri) activeExtraRoomTags.push(t.banNoYuri);
  if (r.options.bans.france) activeExtraRoomTags.push(t.banNoFrance);
  if (r.options.bans.spy) activeExtraRoomTags.push(t.banNoSpy);
  if (r.options.bans.stolenTech) activeExtraRoomTags.push(t.banNoStolenTech);
  if (r.options.superweaponLimit >= 2) activeExtraRoomTags.push(`${t.superweaponLimit} ${r.options.superweaponLimit}`);
  if (r.options.upgradeCrateLimit >= 2) activeExtraRoomTags.push(`${t.upgradeCrateLimit} ${r.options.upgradeCrateLimit}`);
  if (r.watching !== 'live') {
    activeExtraRoomTags.push(`${t.watchingLabel}: ${r.watching === 'delayed' ? t.watchDelayed : t.watchOff}`);
  }
  if (r.options.terrainDeformation) activeExtraRoomTags.push(t.optTerrainDeform);
  if (r.options.buildingQueue) activeExtraRoomTags.push(t.optBuildingQueue);
  if (roomMode.observers_allowed && !r.allowSpectators) activeExtraRoomTags.push(L('No Spectators', '禁观战', 'Keine Zuschauer', 'ห้ามผู้ชม', 'Cấm khán giả'));
  if (r.options.techLevel !== 10) activeExtraRoomTags.push(`TL ${r.options.techLevel}`);
  if (!roomMode.requires_bases && !r.options.bases) activeExtraRoomTags.push(L('No Bases', '无基地', 'Keine Basen', 'ไม่มีฐาน', 'Không căn cứ'));
  if (!r.options.bridgesDestroyable) activeExtraRoomTags.push(L('Solid Bridges', '桥梁不可毁', 'Feste Brücken', 'สะพานไม่พัง', 'Cầu bất tử'));
  if (r.options.fogOfWar) activeExtraRoomTags.push(tr().engineUi.optFogOfWar);
  if (r.options.multiEngineer) activeExtraRoomTags.push(tr().engineUi.optMultiEngineer);
  if (r.options.harvesterTruce) activeExtraRoomTags.push(tr().engineUi.optHarvesterTruce);
  if (r.options.noHarvesterAutoAttack) activeExtraRoomTags.push(t.optNoHarv);
  if (roomOnlineMode.allies_allowed && !r.options.allyChangeAllowed) activeExtraRoomTags.push(L('No Allies', '禁结盟', 'Keine Bündnisse', 'ห้ามพันธมิตร', 'Cấm liên minh'));
  if (r.options.extraUpgradeCrates) activeExtraRoomTags.push(t.optExtraUpgradeCrates);

  const groups =
    r.teamsCount === 0
      ? [{ idx: -1, title: t.ffa, seats: r.seats, cap: r.maxUsers }]
      : Array.from({ length: r.teamsCount }, (_, i) => ({
          idx: i,
          title: t.teamTitle(i + 1),
          seats: r.seats.filter((s) => s.team === i),
          cap: Math.ceil(r.maxUsers / r.teamsCount),
        }));

  const mySeat = r.seats.find((s) => s.isMe);
  const myInQueue =
    r.queue.some((q) => q.isMe || q.name.toLowerCase() === myNick.toLowerCase()) ||
    r.spectatorQueue.some((n) => n.toLowerCase() === myNick.toLowerCase());
  const canSpectate = r.allowSpectators && roomMode.observers_allowed;
  const renderRoomSwitch = (attr: string, label: string, checked: boolean, disabled = false) => `
    <div ${disabled ? '' : attr} class="flex items-center justify-between gap-2 py-0.5 ${disabled ? 'opacity-45 cursor-not-allowed' : 'cursor-pointer'}">
      <span class="text-[#d8ecff] truncate">${esc(label)}</span>
      <div class="glow-switch shrink-0 ${checked ? 'on' : ''}"><div class="glow-switch-knob"></div></div>
    </div>
  `;

  setHtmlPreservingImages(
    stage,
    `
    <div data-room-studio-root data-room-missing-map="${missingRoomMap ? '1' : '0'}" data-room-probe-err="${roomProbeError ? '1' : '0'}" data-room-is-host="${isHost ? '1' : '0'}" class="shrink-0 mb-3 flex flex-wrap items-end justify-between gap-3">
      <div>
        <div class="flex items-center gap-2.5">
          <h1 class="text-xl sm:text-2xl font-bold uppercase text-white title-glow leading-none">${esc(localizeRoomTitle(r.name, r.nameZh, r.nameDe))}</h1>
          ${liveRoom ? `<span class="px-2 py-0.5 rounded-[2px] text-xs font-mono bg-[#0b2a1c]/85 border border-[#36e388]/50 text-[#5ef0a2]">LIVE · ${esc(lobbyHostLabel())}</span>` : ''}
          ${rm.isQuickMatch ? `<span class="px-2 py-0.5 rounded-[2px] text-xs font-mono bg-[#241b07] border border-[#f59e0b]/50 text-[#fbbf24]">${esc(L('QUICK MATCH', '快速匹配', 'SCHNELLSPIEL', 'จับคู่ด่วน', 'ĐẤU NHANH'))}</span>` : ''}
          <span data-room-uploading-host class="contents">${rm.mapUploading ? `<span class="px-2 py-0.5 rounded-[2px] text-xs font-mono bg-[#241b07] border border-[#f59e0b]/50 text-[#fbbf24]">${esc(L('Uploading map…', '上传地图中…', 'Karte wird hochgeladen…', 'กำลังอัปโหลดแผนที่…', 'Đang tải bản đồ lên…'))}</span>` : ''}</span>
          <span data-room-downloading-host class="contents">${rm.mapDownloading ? `<span class="px-2 py-0.5 rounded-[2px] text-xs font-mono bg-[#0d223c] border border-[#58b4ff]/50 text-[#7cc4ff]">${esc(L('Downloading map…', '下载地图中…', 'Karte wird geladen…', 'กำลังดาวน์โหลดแผนที่…', 'Đang tải bản đồ về…'))}</span>` : ''}</span>
        </div>
        <p class="text-xs mt-1.5 flex items-center gap-2 drop-shadow">
          <span data-room-odds-label class="text-[#7ec6ff] font-semibold">${esc(odds.label)}</span>
          <span class="text-[#5a80ac]">·</span>
          <span data-room-odds-reason class="${odds.ranked ? 'text-[#fbbf24]' : 'text-[#a2c4e8]'}">${esc(odds.reason)}</span>
          <span class="text-[#5a80ac]">·</span>
          <span data-room-verified-count class="font-mono text-[11px] text-[#5ef0a2]" title="${esc(t.allVerified(verifiedCount))}">✓ ${verifiedCount}</span>
        </p>
      </div>
      <div class="flex items-center gap-2 shrink-0">
        <span data-room-resume-host class="contents">${
          !state.engine.running && ((liveRoom && Boolean(rm.activeMatchId)) || Boolean(state.online.resumableMatch))
            ? `<button id="room-resume-match-btn" class="btn-amber h-8 px-3 rounded-[2px] text-xs font-bold uppercase cursor-pointer">${esc(
                L('Resume Match', '重连恢复对局', 'Match fortsetzen', 'กลับเข้าแมตช์ต่อ', 'Vào lại trận')
              )}</button>`
            : ''
        }</span>
        <button id="room-copy-invite-btn" class="btn-steel h-8 px-3 rounded-[2px] text-xs font-semibold cursor-pointer text-[#a8d4ff] hover:text-white">${esc(
          L('Copy Discord Invite', '复制 Discord 邀请', 'Discord-Einladung kopieren', 'คัดลอกคำเชิญ Discord', 'Sao chép lời mời Discord')
        )}</button>
      </div>
    </div>

    <div class="match-columns grid grid-cols-1 lg:grid-cols-12 gap-4 xl:gap-5 flex-1 min-h-0 lg:max-h-[860px]">
      <div class="lg:col-span-7 floating-glass rounded-[5px] flex flex-col min-h-[320px] lg:min-h-0 overflow-hidden">
        <!-- Quiet, uncluttered header bar: it wraps onto a second row rather than hide tools in a narrow window -->
        <div id="room-team-bar" class="shrink-0 px-3.5 py-2 border-b border-[#52a0f2]/20 bg-[#040b18]/50 flex flex-wrap items-center justify-between gap-x-2 gap-y-1.5">
          <div class="flex flex-wrap items-center gap-1">
            <select id="room-teams-sel" ${roomTeamDisabled ? 'disabled' : ''} class="inline-select h-7 w-auto min-w-[5.8rem] pl-2 text-xs font-semibold text-white shrink-0 cursor-pointer ${roomTeamDisabled ? 'opacity-45' : ''}">
              ${roomTeamOptions
                .map((n) => {
                  const lbl =
                    n === 0
                      ? t.ffa
                      : n === 2
                        ? t.teams2
                        : n === 3
                          ? t.teams3
                          : n === 4
                            ? t.teams4
                            : L(`${n} Teams`, `${n} 队`, `${n} Teams`, `${n} ทีม`, `${n} Đội`);
                  return `<option value="${n}" ${r.teamsCount === n ? 'selected' : ''}>${esc(lbl)}</option>`;
                })
                .join('')}
            </select>
            <span class="text-[#3f648d] text-xs shrink-0">·</span>
            <select id="room-max-sel" ${!isHost ? 'disabled' : ''} class="inline-select h-7 w-auto min-w-[4.8rem] pl-2 text-xs font-mono text-[#a8ccee] shrink-0 cursor-pointer ${!isHost ? 'opacity-45' : ''}">
              ${Array.from({ length: Math.max(1, roomMaxCap - 1) }, (_, i) => i + 2)
                .map((n) => `<option value="${n}" ${r.maxUsers === n ? 'selected' : ''}>${esc(t.maxN(n))}</option>`)
                .join('')}
            </select>
            ${r.closedSeats > 0 ? `<span class="ml-1 text-[11px] font-mono text-[#fbbf24] whitespace-nowrap shrink-0">${esc(tr().teamTools.closedSeatsBadge(r.closedSeats))}</span>` : ''}
            ${roomSharesBases ? `<span class="ml-1 text-[11px] font-mono text-[#5ef0a2] whitespace-nowrap shrink-0">${esc(t.sharedBases)}</span>` : ''}
            ${roomOverStartCap ? `<span class="ml-1 text-[11px] font-mono text-[#fbbf24] whitespace-nowrap shrink-0">${esc(t.tooManyStarts(startsNeeded, roomMapCap))}</span>` : ''}
          </div>
          ${
            isHost
              ? `<div class="flex flex-wrap items-center justify-end gap-x-0.5 gap-y-1 ml-auto">
                ${renderNameSizedSelectHtml(
                  'room-team-menu',
                  tr().teamTools.quickTeamSetup,
                  renderTeamMenuOptionsHtml(roomSeatViews, roomMode.must_ally, roomMode.class === 'Cooperative' ? 0 : 15, true)
                )}
                ${renderNameSizedSelectHtml('room-seat-menu', tr().teamTools.bulkSeatActions, renderSeatMenuOptionsHtml(roomSeatCounts))}
              </div>`
              : ''
          }
        </div>

        <div data-scroll-key="room-roster-scroll" class="flex-1 min-h-0 overflow-y-auto px-4 py-2.5 flex flex-col gap-2.5">
          ${groups
            .map((g) => {
              const avg = g.seats.length
                ? (g.seats.reduce((a, s) => a + (s.os ?? 16.67), 0) / g.seats.length).toFixed(1)
                : '—';
              const canJoin = g.idx >= 0 && (!mySeat || mySeat.team !== g.idx) && (Boolean(mySeat) || roomOpenSeats > 0);
              const canAddAiHere = isHost && roomOpenSeats > 0 && roomOnlineMode.allowsAi;
              const isDropTarget = g.idx >= 0 && r.teamsCount > 0;
              return `
              <section class="space-y-1 ${isDropTarget ? 'team-drop-zone' : ''}" ${isDropTarget ? `data-room-team-drop="${g.idx}"` : ''}>
                <div class="flex items-center justify-between pb-1 border-b border-[#52a0f2]/18">
                  <div class="flex items-baseline gap-2.5">
                    <span class="text-[11px] font-bold uppercase tracking-[0.12em] text-[#8bc2f5]">${esc(g.title)}</span>
                    <span class="text-[11px] font-mono text-[#6a90b8]">${g.seats.length}/${g.cap}</span>
                    ${g.seats.length > 0 ? `<span data-room-team-avg="${g.idx}" class="text-[11px] font-mono text-[#6a90b8]">${esc(t.avgOs)} ${avg}</span>` : ''}
                  </div>
                  <div class="flex items-center gap-1">
                    ${canJoin ? `<button data-join-team="${g.idx}" class="ghost-action h-6 px-2 text-xs font-medium text-[#7ec6ff] cursor-pointer">${esc(L('Join', '加入', 'Beitreten', 'เข้าร่วม', 'Vào đội'))}</button>` : ''}
                    ${canAddAiHere ? `<button data-add-ai="${g.idx < 0 ? 0 : g.idx}" class="ghost-action h-6 px-2 text-xs cursor-pointer">${esc(L('+ AI', '+ AI', '+ KI', '+ AI', '+ AI'))}</button>` : ''}
                  </div>
                </div>
                <div class="space-y-1 ${g.seats.length === 0 ? 'min-h-[24px]' : ''}">
                  ${g.seats
                    .map((seat) => {
                      const col = getColorByIndex(seat.colorIdx);
                      const aiDiff = seat.aiDifficulty ?? 1;
                      const isReady = !liveRoom || seat.isAi || seat.isHost || rm.readyMap[seat.name];
                      const canEditSeat = isHost || seat.isMe;
                      const canDrag = r.teamsCount > 0 && canEditSeat;
                      const safeSeatId = esc(seat.id);
                      const colorTitle = seat.colorRandom
                        ? L(
                            'Random color (left-click to pick, right-click to toggle)',
                            '随机颜色（左键选色，右键开关随机）',
                            'Zufällige Farbe (Linksklick zum Wählen, Rechtsklick zum Umschalten)',
                            'สุ่มสี (คลิกซ้ายเพื่อเลือกสี คลิกขวาเพื่อสลับสุ่ม)',
                            'Màu ngẫu nhiên (chuột trái chọn màu, chuột phải bật/tắt ngẫu nhiên)'
                          )
                        : `${getColorLabel(col)}${canEditSeat ? L(' (right-click for random)', '（右键随机）', ' (Rechtsklick für Zufall)', ' (คลิกขวาเพื่อสุ่ม)', ' (chuột phải để ngẫu nhiên)') : ''}`;
                      const seatBadge = !seat.isAi
                        ? resolvePlayerBadgeForDisplay(seat.name, seat.badge, liveRoom ? null : seat.os)
                        : null;
                      const badgeKey = seatBadge ? `${seatBadge}|${state.lang}` : '';
                      return `
                      <div data-room-seat-row="${safeSeatId}" class="roster-row group h-8 px-3 flex items-center justify-between gap-2.5 ${seat.isMe ? 'is-me' : ''}" style="--seat-color:${col.hex};" ${canDrag ? `data-room-drag-seat="${safeSeatId}"` : ''}>
                        <div class="flex items-center gap-2 min-w-0 flex-1">
                          ${canDrag ? `<span class="text-[#5e84ad]/60 group-hover:text-[#98c6f2] text-[11px] leading-none select-none shrink-0" aria-hidden="true">⋮⋮</span>` : ''}
                          <span data-room-seat-ready class="w-1.5 h-1.5 rounded-full shrink-0 ${isReady ? 'bg-[#36e388]' : 'bg-[#f59e0b]'}" title="${esc(isReady ? L('Ready', '已就绪', 'Bereit', 'พร้อม', 'Sẵn sàng') : L('Syncing', '同步中', 'Synchronisiert', 'กำลังซิงค์', 'Đang đồng bộ'))}"></span>
                          ${!seat.isAi ? `<span data-room-seat-badge data-badge-key="${esc(badgeKey)}" class="contents">${seatBadge ? renderRankBadgeSvg(seatBadge, 20, { lang: state.lang }) : ''}</span>` : ''}
                          ${
                            !seat.isAi
                              ? `<button type="button" data-room-player-card="${esc(seat.name)}" class="font-semibold text-[13.5px] text-[#f2f8ff] hover:text-[#9ad4ff] truncate text-left cursor-pointer transition-colors" title="${esc(
                                  seatBadge
                                    ? `${seat.name} · ${rankBadgeLabel(seatBadge, state.lang)}`
                                    : seat.name
                                )}">${esc(seat.name)}</button>`
                              : `<span class="font-semibold text-[13.5px] text-[#f2f8ff] truncate">${esc(seat.name)}</span>`
                          }
                          ${seat.isHost ? `<span class="text-[10px] font-mono uppercase tracking-wider text-[#72beff] shrink-0">${esc(t.hostBadge)}</span>` : ''}
                          ${seat.isAi ? `<span class="text-[10px] font-mono uppercase tracking-wider text-[#7a9ec4] shrink-0">${esc(L('AI', 'AI', 'KI', 'AI', 'AI'))}</span>` : ''}
                          ${!seat.isAi ? `<span data-room-seat-os class="font-mono text-xs text-[#6f96be] shrink-0 ${seat.os == null ? 'hidden' : ''}">${seat.os != null ? seat.os.toFixed(1) : ''}</span>` : ''}
                        </div>
                        <div class="flex items-center gap-1.5 shrink-0">
                          ${
                            seat.isAi
                              ? `<select data-room-ai-diff="${safeSeatId}" ${!isHost ? 'disabled' : ''} class="inline-select h-6 pl-1.5 text-xs text-[#9ec4e8] cursor-pointer ${!isHost ? 'opacity-50' : ''}">
                                  <option value="2" ${aiDiff === 2 ? 'selected' : ''}>${esc(tr().engineUi.diffEasy)}</option>
                                  <option value="1" ${aiDiff === 1 ? 'selected' : ''}>${esc(tr().engineUi.diffNormal)}</option>
                                  <option value="0" ${aiDiff === 0 ? 'selected' : ''}>${esc(tr().engineUi.diffBrutal)}</option>
                                </select>`
                              : ''
                          }
                          <span class="inline-flex items-center gap-1.5 shrink-0">
                            ${renderFlagSvg(resolveCountryFlagCode(seat.country), { width: 18, height: 12 })}
                            <select data-seat-country="${safeSeatId}" ${!canEditSeat ? 'disabled' : ''} class="inline-select h-6 pl-2 text-[13px] w-24 xl:w-28 cursor-pointer ${!canEditSeat ? 'opacity-55' : ''}">
                              ${COUNTRIES.map((c) => {
                                const banned = isCountryBannedInRoom(c);
                                const fl = resolveCountryFlagCode(c);
                                return `<option value="${c}"${fl ? ` data-flag="${fl}"` : ''} ${seat.country === c ? 'selected' : ''} ${banned ? 'disabled' : ''}>${esc(tr().countries[c] || c)}${banned ? ' ✕' : ''}</option>`;
                              }).join('')}
                            </select>
                          </span>
                          <button type="button" data-seat-color="${safeSeatId}" ${!canEditSeat ? 'disabled' : ''} class="color-picker-btn shrink-0 ${canEditSeat ? 'cursor-pointer' : 'opacity-60 cursor-default'}" title="${esc(colorTitle)}" aria-label="${esc(colorTitle)}" aria-haspopup="listbox" aria-expanded="false">
                            <span class="color-list-swatch shrink-0 ${seat.colorRandom ? 'is-random' : ''}" style="background:${seat.colorRandom ? 'rgba(15,32,60,0.85)' : col.hex};">${seat.colorRandom ? '?' : ''}</span>
                            <svg class="w-2 h-1.5 opacity-80 shrink-0" viewBox="0 0 8 5" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M1 1l3 3 3-3"/></svg>
                          </button>
                          ${
                            r.teamsCount > 0
                              ? `<select data-seat-team="${safeSeatId}" ${!canEditSeat ? 'disabled' : ''} class="inline-select h-6 pl-1.5 text-xs font-mono w-10 cursor-pointer text-[#8ab4de] ${!canEditSeat ? 'opacity-55' : ''}" title="${esc(t.teamTitle(seat.team + 1))}">
                                  ${Array.from({ length: r.teamsCount }, (_, tm) => `<option value="${tm}" ${seat.team === tm ? 'selected' : ''}>${String.fromCharCode(65 + tm)}</option>`).join('')}
                                </select>`
                              : ''
                          }
                          <select data-seat-start="${safeSeatId}" ${!canEditSeat ? 'disabled' : ''} class="inline-select h-6 pl-1.5 text-xs font-mono w-14 cursor-pointer text-[#a8ccee] ${!canEditSeat ? 'opacity-55' : ''}">
                            <option value="0" ${seat.start === 0 ? 'selected' : ''}>${esc(t.autoStart)}</option>
                            ${roomSpawns
                              .map((sp) => {
                                const others = (startOccupants[sp.n] || []).filter((o) => o.id !== seat.id);
                                const sharedWithHuman =
                                  !seat.isAi &&
                                  roomMode.shared_start_positions &&
                                  others.some((o) => !o.isAi);
                                return `<option value="${sp.n}" ${seat.start === sp.n ? 'selected' : ''}>#${sp.n}${sharedWithHuman ? '+' : ''}</option>`;
                              })
                              .join('')}
                          </select>
                          ${
                            isHost && seat.isAi
                              ? `<button data-remove-seat="${safeSeatId}" class="opacity-0 group-hover:opacity-80 hover:!opacity-100 text-[#7aa0ca] hover:text-[#ff6b6b] w-5 text-center cursor-pointer text-xs transition-opacity" title="${esc(L('Remove AI', '移除 AI', 'KI entfernen', 'ลบ AI', 'Xóa AI'))}">✕</button>`
                              : isHost && !seat.isMe && !seat.isAi
                                ? `<select data-room-host-action="${safeSeatId}" class="inline-select h-6 w-6 px-0 text-center text-sm leading-none text-[#8cb4de] hover:text-white cursor-pointer" style="background-image:none;padding-right:0;" title="${esc(L('Host seat actions', '房主操作', 'Host-Aktionen', 'คำสั่งจัดการที่นั่ง', 'Thao tác chủ phòng'))}">
                                    <option value="" selected disabled>⋯</option>
                                    ${canSpectate ? `<option value="spec">${esc(t.moveToSpec)}</option>` : ''}
                                    <option value="kick">${esc(t.kick)}</option>
                                    <option value="ban">${esc(t.kickBan5m)}</option>
                                  </select>`
                                : `<span class="w-5 shrink-0"></span>`
                          }
                        </div>
                      </div>
                    `;
                    })
                    .join('')}
                </div>
              </section>
            `;
            })
            .join('')}
        </div>

        <div class="shrink-0 px-4 py-2 border-t border-[#52a0f2]/18 bg-[#040b18]/40 flex flex-wrap items-center justify-between gap-2 text-xs">
          <div class="flex items-center gap-3 flex-wrap min-w-0">
            <div class="flex items-center gap-1.5 flex-wrap">
              <span class="uppercase font-semibold tracking-wider text-[#6e94bc] text-[11px]">${esc(t.spectators)}</span>
              ${
                r.spectators.length === 0
                  ? `<span class="text-[#55779c]">${esc(t.none)}</span>`
                  : r.spectators
                      .map((sp) => {
                        const spBadge = resolvePlayerBadgeForDisplay(sp.name, null, liveRoom ? null : sp.os);
                        const badgeKey = spBadge ? `${spBadge}|${state.lang}` : '';
                        const badgeHtml = `<span data-room-spec-badge="${esc(sp.name)}" data-badge-key="${esc(badgeKey)}" class="inline-flex items-center">${spBadge ? renderRankBadgeSvg(spBadge, 15, { lang: state.lang }) : ''}</span>`;
                        return isHost && roomOpenSeats > 0
                          ? `<span class="inline-flex items-center gap-1 text-[#c6dff6]">${badgeHtml}<button type="button" data-room-player-card="${esc(sp.name)}" class="hover:text-white cursor-pointer">${esc(sp.name)}</button><button type="button" data-seat-spec="${esc(sp.id)}" class="text-[10px] text-[#7ec6ff] hover:text-white cursor-pointer" title="${esc(L('Give seat', '安排入座', 'Platz geben', 'จัดให้นั่ง', 'Xếp vào ghế'))}">+</button></span>`
                          : `<span class="inline-flex items-center gap-1 text-[#c6dff6]">${badgeHtml}<button type="button" data-room-player-card="${esc(sp.name)}" class="hover:text-white cursor-pointer">${esc(sp.name)}</button></span>`;
                      })
                      .join('<span class="text-[#4a6c94]">·</span>')
              }
            </div>
            ${
              r.queue.length > 0
                ? `<div class="flex items-center gap-1.5 flex-wrap pl-2 border-l border-[#52a0f2]/20">
                    <span class="uppercase font-semibold tracking-wider text-[#7ec6ff] text-[11px]">${esc(t.queueLabel)}</span>
                    ${r.queue
                      .map((q, idx) => {
                        const qb = resolvePlayerBadgeForDisplay(q.name, null, liveRoom ? null : q.os);
                        const qbKey = qb ? `${qb}|${state.lang}` : '';
                        return `<span class="inline-flex items-center gap-1 font-mono text-[11px] text-[#bfe0ff]">#${idx + 1} <span data-room-queue-badge="${esc(q.name)}" data-badge-key="${esc(qbKey)}" class="inline-flex items-center">${qb ? renderRankBadgeSvg(qb, 14, { lang: state.lang }) : ''}</span>${esc(q.name)}</span>`;
                      })
                      .join('<span class="text-[#4a6c94]">·</span>')}
                  </div>`
                : ''
            }
          </div>
          <button id="room-spec-toggle" ${mySeat && !canSpectate ? 'disabled' : ''} class="ghost-action h-6 px-2.5 text-xs cursor-pointer ${mySeat && !canSpectate ? 'opacity-40 cursor-not-allowed' : ''}">${esc(
            mySeat
              ? t.moveToSpec
              : roomOpenSeats > 0
                ? t.takeOpenSeat
                : myInQueue
                  ? t.leaveQueue
                  : t.joinQueue
          )}</button>
        </div>
      </div>

      <div class="lg:col-span-5 floating-glass rounded-[5px] flex flex-col min-h-0 overflow-hidden">
        ${
          r.optionsTab !== 'rules'
            ? `
        <div data-scroll-key="room-options-scroll" class="flex-1 min-h-0 overflow-y-auto p-3.5 flex flex-col gap-3">
          <div class="space-y-1.5 shrink-0">
            <div class="flex items-center justify-between gap-2">
              <div class="min-w-0 flex items-baseline gap-2">
                <div class="text-sm font-bold text-white truncate" title="${esc(mText.name)}">${esc(mText.name)}</div>
                <span class="text-[11px] font-mono text-[#7ca4cc] shrink-0">${roomMapCap}P · ${esc(tr().theaters[roomMapTheater] || roomMapTheater)}</span>
              </div>
            </div>

            <div class="map-art-frame group/map relative aspect-[16/10] max-h-[clamp(150px,26vh,310px)] w-full flex items-center justify-center [container-type:size]">
            <div class="relative inline-flex items-center justify-center rounded-[4px] overflow-hidden border border-[#52a0f2]/25 shadow-[0_8px_22px_rgba(0,0,0,0.48)]">
              ${(() => {
                const animateFade = roomPreview.isLiveHd && roomPreview.src !== previewRuntime.lastRoomMapImgSrc;
                previewRuntime.lastRoomMapImgSrc = roomPreview.src;
                return `<img src="${esc(roomPreview.src)}" alt="${esc(mText.name)}" decoding="sync" class="block max-w-[100cqw] max-h-[100cqh] w-auto h-auto ${animateFade ? 'map-fade' : ''} ${roomPreview.isLoading ? 'opacity-65' : ''}" />`;
              })()}
              ${roomPreview.spawns.length > 16 ? `<button id="room-show-starts" class="large-map-toggle" aria-pressed="${state.showLargeMapStarts}">${esc(state.showLargeMapStarts ? tr().openLobbies.spawnsOn : tr().openLobbies.spawnsOff)}</button>` : ''}
              ${roomPreview.spawns
                .filter(sp => roomPreview.spawns.length <= 16 || state.showLargeMapStarts || startOccupants[sp.n]?.length)
                .map((sp) => {
                  const occs = startOccupants[sp.n] || [];
                  const primary = occs[0];
                  const shared = occs.length >= 2;
                  const pinLabel = shared ? `${sp.n}+` : String(sp.n);
                  const pinTitle = occs.length
                    ? `#${pinLabel} · ${occs.map((o) => o.name).join(' + ')}`
                    : `#${sp.n}`;
                  return renderRa2SpawnPinHtml({
                    n: sp.n,
                    label: pinLabel,
                    x: sp.x,
                    y: sp.y,
                    attr: `data-pick-start="${sp.n}"`,
                    title: pinTitle,
                    occ: primary
                      ? {
                          hex: getColorByIndex(primary.colorIdx).hex,
                          isSelf: occs.some((o) => o.isMe),
                          name: primary.name,
                        }
                      : null,
                  });
                })
                .join('')}
              <button id="room-expand-map" type="button" class="absolute bottom-2 right-2 w-7 h-7 rounded-[3px] bg-[#061224]/82 border border-[#5cb0ff]/40 text-[#cce6ff] hover:text-white text-xs flex items-center justify-center opacity-0 group-hover/map:opacity-100 transition-opacity cursor-pointer" title="${esc(tr().engineUi.expandHdBtn)}">⤢</button>
            </div>
            ${
              roomPreview.isLoading
                ? `<div class="absolute top-2 left-2 pointer-events-none"><span class="px-2 py-0.5 rounded-[2px] text-[10px] font-mono bg-[#061224]/88 border border-[#5cb0ff]/45 text-[#9ad0ff]">${esc(tr().engineUi.renderingHdPreview)}</span></div>`
                : ''
            }
          </div>
        </div>

        <div class="recessed-panel rounded-[4px] p-3 space-y-2.5">
          ${
            missingRoomMap
              ? `<div class="p-2.5 rounded-[3px] bg-[#2a1d06]/85 border border-[#f59e0b]/55 flex items-center justify-between gap-2 text-xs text-[#fde68a]">
                  <span>${esc(L('Missing room map locally — download to sync readiness', '本地缺少该房间地图，需下载后才能准备就绪', 'Raumkarte fehlt lokal — zum Bereitmachen herunterladen', 'ยังไม่มีแผนที่ของห้องนี้ในเครื่อง — กรุณาดาวน์โหลดเพื่อซิงค์ความพร้อม', 'Chưa có bản đồ phòng trên máy — hãy tải về để đồng bộ sẵn sàng'))}</span>
                  <button id="room-dl-map-btn" class="btn-amber h-7 px-3 rounded-[3px] font-bold uppercase cursor-pointer shrink-0">${esc(tr().library.download)}</button>
                </div>`
              : ''
          }
          <div class="grid grid-cols-1 sm:grid-cols-2 gap-x-4 gap-y-1.5 pb-2 border-b border-[#52a0f2]/15 text-xs">
            <label class="flex items-center justify-between gap-2 min-w-0 text-[#8cb4de]">
              <span class="truncate">${esc(t.credits)}</span>
              <select id="room-credits-sel" ${!isHost ? 'disabled' : ''} class="inline-select h-6 pl-1.5 text-xs font-mono text-white cursor-pointer shrink-0 ${!isHost ? 'opacity-50' : ''}">
                ${[5000, 10000, 15000, 20000, 30000, 50000, 100000].map((v) => `<option value="${v}" ${r.options.credits === v ? 'selected' : ''}>${v.toLocaleString()}</option>`).join('')}
              </select>
            </label>
            <label class="flex items-center justify-between gap-2 min-w-0 text-[#8cb4de]">
              <span class="truncate">${esc(tr().engineUi.unitsLabel)}</span>
              <select id="room-units-sel" ${!isHost ? 'disabled' : ''} class="inline-select h-6 pl-1.5 text-xs font-mono text-white cursor-pointer shrink-0 ${!isHost ? 'opacity-50' : ''}">
                ${[0, 5, 10, 15, 25].map((v) => `<option value="${v}" ${r.options.unitCount === v ? 'selected' : ''}>${v}</option>`).join('')}
              </select>
            </label>
            <label class="sm:col-span-2 flex items-center justify-between gap-2 min-w-0 text-[#8cb4de]">
              <span class="truncate">${esc(t.gameSpeed)}</span>
              <select id="room-speed-sel" ${!isHost || rm.isQuickMatch ? 'disabled' : ''} class="inline-select h-6 pl-1.5 text-xs text-white cursor-pointer shrink-0 disabled:opacity-60">
                ${speedCodes.map(speedCodeToLabel)
                  .map(
                    (v) =>
                      `<option value="${v}" ${r.options.speed === v ? 'selected' : ''}>${esc(
                        v === '60 FPS (Fast)' ? L('60 FPS (Fast)', '60 FPS（快速）', '60 FPS (Schnell)', '60 FPS (เร็ว)', '60 FPS (Nhanh)') : v
                      )}</option>`
                  )
                  .join('')}
              </select>
            </label>
          </div>
          <div class="grid grid-cols-1 sm:grid-cols-2 gap-x-4 gap-y-1.5 pt-0.5 text-xs">
            ${renderRoomSwitch('data-opt-toggle="shortGame"', t.optShortGame, r.options.shortGame, !isHost)}
            ${renderRoomSwitch('data-opt-toggle="superweapons"', t.optSuperweapons, r.options.superweapons, !isHost)}
            ${renderRoomSwitch('data-opt-toggle="mcvRepacks"', t.optMcvRepacks, r.options.mcvRepacks, !isHost)}
            ${renderRoomSwitch('data-opt-toggle="crates"', tr().engineUi.optCrates, r.options.crates, !isHost)}
            ${renderRoomSwitch('data-opt-toggle="buildOffAlly"', tr().engineUi.optBuildOffAlly, roomOnlineMode.allies_allowed && r.options.buildOffAlly, !isHost || !roomOnlineMode.allies_allowed)}
          </div>
        </div>
        </div>
          <div class="rule-strip">
            <div class="rule-tags">
              ${activeExtraRoomTags
                .slice(0, 4)
                .map(
                  (tag) =>
                    `<button type="button" data-room-open-more class="px-1.5 py-0.5 rounded-[2px] text-[10px] font-medium bg-[#143058]/80 border border-[#5cb0ff]/35 text-[#9ad2ff] hover:text-white hover:border-[#82c8ff]/65 cursor-pointer transition-colors">${esc(tag)}</button>`
                )
                .join('')}
              ${
                activeExtraRoomTags.length > 4
                  ? `<button type="button" data-room-open-more class="px-1.5 py-0.5 rounded-[2px] text-[10px] font-mono bg-[#143058]/80 border border-[#5cb0ff]/35 text-[#9ad2ff] hover:text-white cursor-pointer">+${activeExtraRoomTags.length - 4}</button>`
                  : ''
              }
            </div>
            <button id="room-more-options-btn" type="button" class="ghost-action h-6 px-2 text-[11px] font-medium text-[#8ab6e2] hover:text-white inline-flex items-center gap-1 cursor-pointer shrink-0 ml-auto">
              <span>${esc(L('More Options', '更多选项', 'Weitere Optionen', 'ตัวเลือกเพิ่มเติม', 'Tùy chọn thêm'))}</span>
              <span aria-hidden="true">›</span>
            </button>
          </div>
            `
            : `
        <div class="shrink-0 px-3.5 py-2 border-b border-[#52a0f2]/20 bg-[#040b18]/50 flex items-center justify-between gap-2">
          <button id="room-more-options-back" type="button" class="ghost-action h-7 px-2 -ml-1 text-xs font-semibold text-[#8bc6ff] hover:text-white inline-flex items-center gap-1 cursor-pointer shrink-0">
            <span aria-hidden="true">‹</span>
            <span>${esc(L('Back', '返回', 'Zurück', 'กลับ', 'Quay lại'))}</span>
          </button>
          <span class="text-xs font-bold uppercase tracking-[0.1em] text-white truncate">${esc(L('More Options', '更多选项', 'Weitere Optionen', 'ตัวเลือกเพิ่มเติม', 'Tùy chọn thêm'))}</span>
          ${isHost && !rm.isQuickMatch ? `<button id="room-reset-rules" class="mode-link" title="${esc(playText('restore'))}">↺ ${esc(playText('reset'))}</button>` : ''}
        </div>
        <div data-scroll-key="room-more-options-scroll" class="flex-1 min-h-0 overflow-y-auto p-3.5 space-y-3 text-xs">
          ${rm.isQuickMatch ? '' : `<p class="text-[#a8caec] text-[13px]">${esc(isHost ? playText('modeDefaults') : playText('guestRules'))}</p>`}
          ${
            missingRoomMap
              ? `<div class="p-2.5 rounded-[3px] bg-[#2a1d06]/85 border border-[#f59e0b]/55 flex items-center justify-between gap-2 text-xs text-[#fde68a]">
                  <span>${esc(L('Missing room map locally — download to sync readiness', '本地缺少该房间地图，需下载后才能准备就绪', 'Raumkarte fehlt lokal — zum Bereitmachen herunterladen', 'ยังไม่มีแผนที่ของห้องนี้ในเครื่อง — กรุณาดาวน์โหลดเพื่อซิงค์ความพร้อม', 'Chưa có bản đồ phòng trên máy — hãy tải về để đồng bộ sẵn sàng'))}</span>
                  <button id="room-dl-map-btn" class="btn-amber h-7 px-3 rounded-[3px] font-bold uppercase cursor-pointer shrink-0">${esc(tr().library.download)}</button>
                </div>`
              : ''
          }
          <div class="recessed-panel rounded-[3px] p-3 space-y-2">
            <div class="grid grid-cols-1 sm:grid-cols-2 gap-x-4 gap-y-2">
              <label class="flex items-center justify-between gap-2 min-w-0 text-[#98bce4]">
                <span class="truncate font-medium">${esc(tr().engineUi.gameModeLabel)}</span>
                <select id="room-mode-sel" ${!isHost ? 'disabled' : ''} class="game-select h-7 pl-2 rounded-[3px] text-xs font-semibold text-white cursor-pointer shrink-0 ${!isHost ? 'opacity-50' : ''}">
                  ${roomModeOptions.map((m) => `<option value="${m.id}" ${roomMode.id === m.id ? 'selected' : ''}>${esc(tr().gameModes[m.id] || m.label)}</option>`).join('')}
                </select>
              </label>
              <label class="flex items-center justify-between gap-2 min-w-0 text-[#98bce4]">
                <span class="truncate font-medium">${esc(tr().engineUi.techLabel)}</span>
                <select id="room-tech-sel" ${!isHost ? 'disabled' : ''} class="game-select h-7 pl-2 rounded-[3px] text-xs font-mono text-white cursor-pointer shrink-0 ${!isHost ? 'opacity-50' : ''}">
                  ${Array.from({ length: 10 }, (_, i) => i + 1)
                    .map((v) => `<option value="${v}" ${r.options.techLevel === v ? 'selected' : ''}>TL ${v}</option>`)
                    .join('')}
                </select>
              </label>
            </div>
          </div>

          <div class="recessed-panel rounded-[3px] p-3 space-y-1.5">
            <div class="text-[10px] font-bold uppercase tracking-[0.12em] text-[#7ca4cc]">${esc(t.bansHeading)}</div>
            <div class="grid grid-cols-1 sm:grid-cols-2 gap-x-4 gap-y-1">
              ${renderRoomSwitch('data-ban-toggle="yuri"', t.banNoYuri, r.options.bans.yuri, !isHost)}
              ${renderRoomSwitch('data-ban-toggle="france"', t.banNoFrance, r.options.bans.france, !isHost)}
              ${renderRoomSwitch('data-ban-toggle="spy"', t.banNoSpy, r.options.bans.spy, !isHost)}
              ${renderRoomSwitch('data-ban-toggle="stolenTech"', t.banNoStolenTech, r.options.bans.stolenTech, !isHost)}
            </div>
          </div>

          <div class="recessed-panel rounded-[3px] p-3 space-y-2">
            <div class="text-[10px] font-bold uppercase tracking-[0.12em] text-[#7ca4cc]">${esc(t.hostRulesHeading)}</div>
            <div class="grid grid-cols-1 sm:grid-cols-2 gap-x-4 gap-y-1.5">
              <label class="flex items-center justify-between gap-2 min-w-0 text-[#8cb4de]">
                <span class="truncate">${esc(t.superweaponLimit)}</span>
                <select id="room-sw-limit-sel" ${!isHost ? 'disabled' : ''} class="inline-select h-6 pl-1.5 text-xs font-mono text-white cursor-pointer shrink-0 ${!isHost ? 'opacity-50' : ''}">
                  <option value="0" ${r.options.superweaponLimit === 0 ? 'selected' : ''}>${esc(t.swLimitOff)}</option>
                  ${Array.from({ length: 19 }, (_, i) => i + 2)
                    .map((n) => `<option value="${n}" ${r.options.superweaponLimit === n ? 'selected' : ''}>${n}</option>`)
                    .join('')}
                </select>
              </label>
              <label class="flex items-center justify-between gap-2 min-w-0 text-[#8cb4de]">
                <span class="truncate">${esc(t.upgradeCrateLimit)}</span>
                <select id="room-crate-limit-sel" ${!isHost ? 'disabled' : ''} class="inline-select h-6 pl-1.5 text-xs font-mono text-white cursor-pointer shrink-0 ${!isHost ? 'opacity-50' : ''}">
                  <option value="0" ${r.options.upgradeCrateLimit === 0 ? 'selected' : ''}>${esc(t.upgradeCrateLimitOff)}</option>
                  ${(r.options.upgradeCrateLimit >= 2 &&
                  !(UPGRADE_CRATE_LIMIT_VALUES as readonly number[]).includes(r.options.upgradeCrateLimit)
                    ? [...UPGRADE_CRATE_LIMIT_VALUES, r.options.upgradeCrateLimit].sort((a, b) => a - b)
                    : UPGRADE_CRATE_LIMIT_VALUES
                  )
                    .map((n) => `<option value="${n}" ${r.options.upgradeCrateLimit === n ? 'selected' : ''}>${n}</option>`)
                    .join('')}
                </select>
              </label>
              <label class="sm:col-span-2 flex items-center justify-between gap-2 min-w-0 text-[#8cb4de]">
                <span class="truncate">${esc(t.watchingLabel)}</span>
                <select id="room-watching-sel" ${!isHost ? 'disabled' : ''} class="inline-select h-6 pl-1.5 text-xs text-white cursor-pointer shrink-0 ${!isHost ? 'opacity-50' : ''}">
                  <option value="live" ${r.watching === 'live' ? 'selected' : ''}>${esc(t.watchLive)}</option>
                  <option value="delayed" ${r.watching === 'delayed' ? 'selected' : ''}>${esc(t.watchDelayed)}</option>
                  <option value="off" ${r.watching === 'off' ? 'selected' : ''}>${esc(t.watchOff)}</option>
                </select>
              </label>
            </div>
            <div class="grid grid-cols-1 sm:grid-cols-2 gap-x-4 gap-y-1 pt-0.5">
              ${renderRoomSwitch('data-opt-toggle="terrainDeformation"', t.optTerrainDeform, r.options.terrainDeformation, !isHost)}
              ${renderRoomSwitch('data-opt-toggle="buildingQueue"', t.optBuildingQueue, r.options.buildingQueue, !isHost)}
              ${renderRoomSwitch('data-room-allow-spec="1"', t.allowSpectators, canSpectate, !isHost || !roomMode.observers_allowed)}
            </div>
          </div>

          <div class="recessed-panel rounded-[3px] p-3 space-y-1.5">
            <div class="text-[10px] font-bold uppercase tracking-[0.12em] text-[#7ca4cc]">${esc(L('Additional Rules', '附加规则', 'Zusätzliche Regeln', 'กฎเพิ่มเติม', 'Quy tắc bổ sung'))}</div>
            <div class="grid grid-cols-1 sm:grid-cols-2 gap-x-4 gap-y-1">
              ${renderRoomSwitch('data-opt-toggle="bases"', tr().engineUi.optBases, roomMode.requires_bases ? true : r.options.bases, !isHost || roomMode.requires_bases)}
              ${renderRoomSwitch('data-opt-toggle="bridgesDestroyable"', tr().engineUi.optBridgeDestroy, r.options.bridgesDestroyable, !isHost)}
              ${renderRoomSwitch('data-opt-toggle="fogOfWar"', tr().engineUi.optFogOfWar, r.options.fogOfWar, !isHost)}
              ${renderRoomSwitch('data-opt-toggle="multiEngineer"', tr().engineUi.optMultiEngineer, r.options.multiEngineer, !isHost)}
              ${renderRoomSwitch('data-opt-toggle="harvesterTruce"', tr().engineUi.optHarvesterTruce, r.options.harvesterTruce, !isHost)}
              ${renderRoomSwitch('data-opt-toggle="noHarvesterAutoAttack"', t.optNoHarv, r.options.noHarvesterAutoAttack, !isHost)}
              ${renderRoomSwitch('data-opt-toggle="allyChangeAllowed"', tr().engineUi.optAlliesAllowed, roomOnlineMode.allies_allowed && r.options.allyChangeAllowed, !isHost || !roomOnlineMode.allies_allowed)}
              ${renderRoomSwitch('data-opt-toggle="extraUpgradeCrates"', t.optExtraUpgradeCrates, r.options.extraUpgradeCrates, !isHost)}
            </div>
          </div>
        </div>
            `
        }
      </div>
    </div>

    <div id="room-footer-actions" class="shrink-0 mt-4 flex flex-wrap items-center gap-3">
      ${
        isHost
          ? `<button id="room-start-btn" ${rm.startPending ? 'disabled' : ''} class="btn-amber h-11 px-10 rounded-[3px] text-sm font-bold uppercase cursor-pointer ${rm.startPending ? 'opacity-65' : ''}">${esc(
              rm.startPending ? L('STARTING MATCH…', '正在启动中继对局…', 'MATCH WIRD GESTARTET…', 'กำลังเริ่มแมตช์…', 'ĐANG BẮT ĐẦU TRẬN…') : t.startMatch
            )}</button>
             <button id="room-change-map" type="button" class="btn-cobalt h-11 px-7 rounded-[3px] text-sm font-bold uppercase cursor-pointer">${esc(t.changeMap)}</button>`
          : roomProbeError
            ? `<button id="room-probe-retry-btn" title="${esc(roomProbeError)}" class="btn-amber h-11 px-6 rounded-[3px] text-xs font-bold uppercase tracking-wider cursor-pointer truncate">${esc(L("YOUR GAME CAN'T PLAY THIS ROOM · RETRY", '游戏无法进行此房间 · 重试', 'RAUM NICHT SPIELBAR · ERNEUT', 'เกมของคุณไม่สามารถเล่นห้องนี้ได้ · ลองใหม่', 'GAME KHÔNG THỂ CHƠI PHÒNG NÀY · THỬ LẠI'))}</button>`
            : `<span class="h-11 px-6 rounded-[3px] recessed-panel border border-[#36e388]/40 text-xs font-mono text-[#5ef0a2] inline-flex items-center truncate">${esc(L('SYNCED · WAITING FOR HOST', '已同步 · 等待房主开始比赛', 'SYNCHRONISIERT · WARTE AUF HOST', 'ซิงค์แล้ว · รอโฮสต์เริ่มเกม', 'ĐÃ ĐỒNG BỘ · CHỜ CHỦ PHÒNG'))}</span>`
      }
      <button id="room-leave-btn" class="btn-steel h-11 px-6 rounded-[3px] text-xs font-semibold uppercase tracking-wider cursor-pointer shrink-0">${esc(t.leaveLobby)}</button>
    </div>
  `
  );

  const roomMaxSel = document.getElementById('room-max-sel') as HTMLSelectElement | null;
  if (roomMaxSel) roomMaxSel.value = String(state.activeRoom.maxUsers);
  const roomSwLimitSel = document.getElementById('room-sw-limit-sel') as HTMLSelectElement | null;
  if (roomSwLimitSel) roomSwLimitSel.value = String(state.activeRoom.options.superweaponLimit);
  const roomCrateLimitSel = document.getElementById('room-crate-limit-sel') as HTMLSelectElement | null;
  if (roomCrateLimitSel) roomCrateLimitSel.value = String(state.activeRoom.options.upgradeCrateLimit);

  const rememberRules = () => {
    if (!isHost || rm.isQuickMatch) return;
    state.hostRules = roomPreferences(r.options);
    void persistConfig();
  };
  const syncAfterRoomEdit = (uploadMap = false) => {
    if (!liveRoom) return;
    if (rm.isHost) void ctx.publishHostOptions(uploadMap);
    else void ctx.sendGuestChoice(false);
  };

  wireTeamDragAndDrop(stage, 'data-room-drag-seat', 'data-room-team-drop', (seatId, targetTeam) => {
    const ar = state.activeRoom;
    if (ar.teamsCount <= 0 || targetTeam < 0 || targetTeam >= ar.teamsCount) return;
    const seat = ar.seats.find((s) => s.id === seatId);
    if (!seat || seat.team === targetTeam) return;
    if (liveRoom && !isHost && !seat.isMe) return;
    seat.team = targetTeam;
    ar.revision++;
    ctx.renderAll();
    syncAfterRoomEdit(false);
  });

  setStageDelegation(stage, {
    onContextMenu: (e, target) => {
      const colorBtn = target.closest<HTMLButtonElement>('[data-seat-color]');
      if (!colorBtn?.dataset.seatColor) return;
      e.preventDefault();
      const s = state.activeRoom.seats.find((x) => x.id === colorBtn.dataset.seatColor);
      if (s && (isHost || s.isMe)) {
        s.colorRandom = !s.colorRandom;
        state.activeRoom.revision++;
        ctx.renderAll();
        syncAfterRoomEdit(false);
      }
    },
    onChange: (_e, target) => {
      const sel = target as HTMLSelectElement;
      if (sel.id === 'room-mode-sel') {
        if (liveRoom && !isHost) return;
        setActiveRoomGameMode(Number(sel.value));
        ctx.renderAll();
        syncAfterRoomEdit(false);
        return;
      }
      if (sel.id === 'room-tech-sel') {
        if (liveRoom && !isHost) return;
        state.activeRoom.options.techLevel = Number(sel.value);
        rememberRules();
        state.activeRoom.revision++;
        ctx.renderAll();
        syncAfterRoomEdit(false);
        return;
      }
      if (sel.id === 'room-teams-sel') {
        if (liveRoom && !isHost) return;
        const c = Number(sel.value);
        state.activeRoom.teamsCount = c;
        if (c === 0) {
          state.activeRoom.gameModeId = 2;
          state.activeRoom.modeId = 2;
          state.activeRoom.mode = 'FFA';
          rm.localMapProbe = null;
          rm.localMapProbeModeId = null;
        } else {
          if (state.activeRoom.mode === 'FFA' || state.activeRoom.gameModeId === 2 || state.activeRoom.modeId === 2) {
            state.activeRoom.gameModeId = 1;
            state.activeRoom.modeId = 1;
            state.activeRoom.mode = 'Battle';
            rm.localMapProbe = null;
            rm.localMapProbeModeId = null;
          }
          state.activeRoom.seats.forEach((s, i) => {
            if (s.team < 0 || s.team >= c) s.team = i % c;
          });
        }
        state.activeRoom.revision++;
        ctx.renderAll();
        syncAfterRoomEdit(false);
        return;
      }
      if (sel.id === 'room-max-sel') {
        if (liveRoom && !isHost) return;
        const nextMax = Math.max(2, Math.min(roomMaxCap, Number(sel.value)));
        const humanCount = state.activeRoom.seats.filter((s) => !s.isAi).length;
        state.activeRoom.maxUsers = Math.max(nextMax, humanCount);
        if (state.activeRoom.seats.length > state.activeRoom.maxUsers) {
          const humans = state.activeRoom.seats.filter((s) => !s.isAi);
          const ais = state.activeRoom.seats
            .filter((s) => s.isAi)
            .slice(0, Math.max(0, state.activeRoom.maxUsers - humans.length));
          state.activeRoom.seats = [...humans, ...ais];
        }
        state.activeRoom.closedSeats = Math.min(
          state.activeRoom.closedSeats,
          Math.max(0, state.activeRoom.maxUsers - state.activeRoom.seats.length)
        );
        ctx.promoteRoomQueue();
        state.activeRoom.revision++;
        ctx.renderAll();
        if (liveRoom && rm.isHost) {
          void sendLobbyCommand('advertise', {
            channel: {
              kind: 41,
              max_users: state.activeRoom.maxUsers,
              users: rm.members.length || 1,
              tournament: 0,
              flags: 0,
              game_flags: 0,
              ping: 0,
              name: rm.channelName,
              ex_info: '25,0,0,0,0,',
            },
          }).catch(() => {});
        }
        syncAfterRoomEdit(false);
        return;
      }
      if (sel.id === 'room-team-menu') {
        const val = sel.value as TeamToolId | '';
        sel.value = '';
        if (val) ctx.applyRoomTeamTool(val);
        return;
      }
      if (sel.id === 'room-seat-menu') {
        const val = sel.value as SeatActionId | '';
        sel.value = '';
        if (val) ctx.applyRoomSeatAction(val);
        return;
      }
      if (sel.id === 'room-speed-sel') {
        if (!isHost || rm.isQuickMatch) return;
        state.activeRoom.options.speed = sel.value;
        rememberRules();
        state.activeRoom.revision++;
        ctx.renderAll();
        syncAfterRoomEdit(false);
        return;
      }
      if (sel.id === 'room-credits-sel') {
        if (liveRoom && !isHost) return;
        state.activeRoom.options.credits = Number(sel.value);
        rememberRules();
        state.activeRoom.revision++;
        ctx.renderAll();
        syncAfterRoomEdit(false);
        return;
      }
      if (sel.id === 'room-units-sel') {
        if (liveRoom && !isHost) return;
        state.activeRoom.options.unitCount = Number(sel.value);
        rememberRules();
        state.activeRoom.revision++;
        ctx.renderAll();
        syncAfterRoomEdit(false);
        return;
      }
      if (sel.id === 'room-sw-limit-sel') {
        if (liveRoom && !isHost) return;
        const v = Number(sel.value);
        state.activeRoom.options.superweaponLimit = v >= 2 && v <= 20 ? v : 0;
        rememberRules();
        state.activeRoom.revision++;
        ctx.renderAll();
        syncAfterRoomEdit(false);
        return;
      }
      if (sel.id === 'room-crate-limit-sel') {
        if (liveRoom && !isHost) return;
        state.activeRoom.options.upgradeCrateLimit = normalizeUpgradeCrateLimit(sel.value);
        rememberRules();
        state.activeRoom.revision++;
        ctx.renderAll();
        syncAfterRoomEdit(false);
        return;
      }
      if (sel.id === 'room-watching-sel') {
        if (liveRoom && !isHost) return;
        state.activeRoom.watching = sel.value;
        state.activeRoom.revision++;
        ctx.renderAll();
        syncAfterRoomEdit(false);
        return;
      }
      if (sel.dataset.roomAiDiff) {
        if (liveRoom && !isHost) return;
        const s = state.activeRoom.seats.find((x) => x.id === sel.dataset.roomAiDiff);
        if (s && s.isAi) {
          const v = Number(sel.value);
          s.aiDifficulty = v === 0 ? 0 : v === 2 ? 2 : 1;
          s.os = aiDifficultyToOs(s.aiDifficulty);
          state.activeRoom.revision++;
          ctx.renderAll();
          syncAfterRoomEdit(false);
        }
        return;
      }
      if (sel.dataset.roomHostAction) {
        const seatId = sel.dataset.roomHostAction;
        const act = sel.value;
        sel.value = '';
        if (!isHost || !seatId || !act) return;
        if (act === 'spec') ctx.moveSeatToSpectators(seatId);
        else if (act === 'kick') ctx.kickSeatFromRoom(seatId, false);
        else if (act === 'ban') ctx.kickSeatFromRoom(seatId, true);
        return;
      }
      if (sel.dataset.seatCountry) {
        const s = state.activeRoom.seats.find((x) => x.id === sel.dataset.seatCountry);
        if (s && (isHost || s.isMe) && !isCountryBannedInRoom(sel.value)) {
          s.country = sel.value;
          state.activeRoom.revision++;
          ctx.renderAll();
          syncAfterRoomEdit(false);
        }
        return;
      }
      if (sel.dataset.seatTeam) {
        const s = state.activeRoom.seats.find((x) => x.id === sel.dataset.seatTeam);
        const nextTeam = Number(sel.value);
        if (s && (isHost || s.isMe) && nextTeam >= 0 && nextTeam < state.activeRoom.teamsCount) {
          s.team = nextTeam;
          state.activeRoom.revision++;
          ctx.renderAll();
          syncAfterRoomEdit(false);
        }
        return;
      }
      if (sel.dataset.seatStart) {
        const s = state.activeRoom.seats.find((x) => x.id === sel.dataset.seatStart);
        if (s && (isHost || s.isMe)) {
          const nextStart = Number(sel.value);
          if (nextStart > 0) {
            if (s.isAi) {
              state.activeRoom.seats.forEach((other) => {
                if (other.id !== s.id && other.isAi && other.start === nextStart) other.start = 0;
              });
            } else if (!roomMode.shared_start_positions) {
              state.activeRoom.seats.forEach((other) => {
                if (other.id !== s.id && other.start === nextStart) other.start = 0;
              });
            }
          }
          s.start = nextStart;
          state.activeRoom.revision++;
          ctx.renderAll();
          syncAfterRoomEdit(false);
        }
      }
    },
    onClick: (_e, target) => {
      if (target.closest('#room-show-starts')) {
        state.showLargeMapStarts = !state.showLargeMapStarts;
        ctx.renderAll();
        return;
      }
      if (target.closest('#room-reset-rules') && isHost && !rm.isQuickMatch) {
        r.options = freshRoomOptions();
        rememberRules();
        r.revision++;
        ctx.renderAll();
        syncAfterRoomEdit(false);
        return;
      }
      if (target.closest('#room-dl-map-btn')) {
        if (rm.hostOptions) void ctx.syncGuestMapAndReady(rm.revision, rm.hostOptions);
        return;
      }
      if (target.closest('#room-probe-retry-btn')) {
        if (rm.hostOptions) void ctx.syncGuestMapAndReady(rm.revision, rm.hostOptions, true);
        return;
      }
      if (target.closest('#room-more-options-btn') || target.closest('[data-room-open-more]')) {
        if (state.activeRoom.optionsTab !== 'rules') {
          state.activeRoom.optionsTab = 'rules';
          ctx.renderAll();
        }
        return;
      }
      if (target.closest('#room-more-options-back')) {
        if (state.activeRoom.optionsTab !== 'options') {
          state.activeRoom.optionsTab = 'options';
          ctx.renderAll();
        }
        return;
      }
      if (target.closest('#room-resume-match-btn')) {
        if (state.engine.running) return;
        if (state.online.resumableMatch) {
          void ctx.triggerResumeOnlineMatch();
          return;
        }
        const mid = state.online.room.activeMatchId;
        if (!mid) return;
        void resumeLobbyMatch(mid).catch((err) => showToast(String(err), 'warning'));
        return;
      }
      if (target.closest('#room-copy-invite-btn')) {
        const inviteRoomName = liveRoom ? rm.channelName || r.name : r.name;
        const txt = buildDiscordRoomInviteText({
          roomName: inviteRoomName,
          mapName: mText.name,
          playersCount: liveRoom ? Math.max(rm.members.length, r.seats.length) : r.seats.length,
          maxPlayers: r.maxUsers,
          format: r.teamsCount > 0 ? `${Math.ceil(r.maxUsers / r.teamsCount)}v${Math.ceil(r.maxUsers / r.teamsCount)}` : 'FFA',
          modName: state.user.activeMod,
          lang: state.lang,
        });
        void copyTextToClipboard(txt).then((ok) => {
          showToast(
            ok
              ? L(
                  'Copied Discord room invite (vera20k://) ✓',
                  '已复制 Discord 房间邀请链接 (vera20k://) ✓',
                  'Discord-Raumeinladung (vera20k://) kopiert ✓',
                  'คัดลอกลิงก์เชิญเข้าห้องสำหรับ Discord (vera20k://) แล้ว ✓',
                  'Đã sao chép lời mời phòng Discord (vera20k://) ✓'
                )
              : L('Failed to copy invite', '复制邀请失败', 'Einladung konnte nicht kopiert werden', 'คัดลอกคำเชิญไม่สำเร็จ', 'Không thể sao chép lời mời'),
            ok ? 'success' : 'warning'
          );
        });
        return;
      }
      const specToggle = target.closest<HTMLButtonElement>('#room-spec-toggle');
      if (specToggle && !specToggle.disabled) {
        if (mySeat) {
          if (canSpectate) ctx.moveMeToSpectators();
        } else if (roomOpenSeats > 0) {
          ctx.joinTeam(0);
        } else {
          ctx.toggleRoomJoinQueue();
        }
        return;
      }
      if (target.closest('#room-expand-map')) {
        ctx.openMapLightbox(map.id, true);
        return;
      }
      const changeMapBtn = target.closest<HTMLButtonElement>('#room-change-map');
      if (changeMapBtn && !changeMapBtn.disabled) {
        ctx.openMapPickerModal();
        return;
      }
      const startBtn = target.closest<HTMLButtonElement>('#room-start-btn');
      if (startBtn && !startBtn.disabled) {
        if (liveRoom) void ctx.startOnlineRoomMatch();
        else {
          if (state.activeRoom.seats.length < 2) {
            showToast(
              L(
                'Need at least 2 playing participants (humans or AI) to start.',
                '至少需要 2 名参赛者（玩家或电脑）才能开始比赛',
                'Mindestens 2 Teilnehmer (Spieler oder KI) zum Starten erforderlich.',
                'ต้องมีผู้เข้าแข่งขันอย่างน้อย 2 ฝ่าย (ผู้เล่นหรือ AI) เพื่อเริ่มแมตช์',
                'Cần ít nhất 2 bên tham chiến (người chơi hoặc AI) để bắt đầu.'
              ),
              'warning'
            );
            return;
          }
          ctx.openLaunchMatchModal();
        }
        return;
      }
      if (target.closest('#room-leave-btn')) {
        ctx.leaveActiveRoom();
        return;
      }
      const seatSpecBtn = target.closest<HTMLButtonElement>('[data-seat-spec]');
      if (seatSpecBtn?.dataset.seatSpec) {
        if (isHost) ctx.giveSeatToSpectator(seatSpecBtn.dataset.seatSpec);
        return;
      }
      const joinTeamBtn = target.closest<HTMLButtonElement>('[data-join-team]');
      if (joinTeamBtn?.dataset.joinTeam !== undefined) {
        ctx.joinTeam(Number(joinTeamBtn.dataset.joinTeam));
        return;
      }
      const addAiBtn = target.closest<HTMLButtonElement>('[data-add-ai]');
      if (addAiBtn?.dataset.addAi !== undefined) {
        ctx.addAiToTeam(Number(addAiBtn.dataset.addAi));
        return;
      }
      const seatColorBtn = target.closest<HTMLButtonElement>('[data-seat-color]');
      if (seatColorBtn?.dataset.seatColor && !seatColorBtn.disabled) {
        const s = state.activeRoom.seats.find((x) => x.id === seatColorBtn.dataset.seatColor);
        if (s && (isHost || s.isMe)) {
          const palette = getRoomColorPalette();
          const usedByOthers = new Set(
            state.activeRoom.seats.filter((x) => x.id !== s.id && !x.colorRandom).map((x) => x.colorIdx)
          );
          openColorPickerMenu({
            anchor: seatColorBtn,
            colors: palette.map((c) => ({
              index: c.index,
              label: getColorLabel(c),
              hex: c.hex,
              usedByOther: usedByOthers.has(c.index),
            })),
            selectedIndex: s.colorIdx,
            isRandom: Boolean(s.colorRandom),
            allowRandom: true,
            randomLabel: tr().countries.Random || 'Random',
            extendedHeading: L('More Colors', '更多颜色', 'Weitere Farben', 'สีเพิ่มเติม', 'Thêm màu'),
            inUseLabel: L('In use', '已使用', 'Belegt', 'ถูกใช้แล้ว', 'Đang dùng'),
            onSelectColor: (pickedIndex) => {
              if (!s.colorRandom && s.colorIdx === pickedIndex) return;
              const wasRandom = Boolean(s.colorRandom);
              const prevColor = s.colorIdx;
              if (isHost && state.activeRoom.seats.length <= palette.length) {
                const otherAi = state.activeRoom.seats.find(
                  (x) => x.id !== s.id && x.isAi && !x.colorRandom && x.colorIdx === pickedIndex
                );
                if (otherAi) {
                  const usedAfterPick = new Set<number>([pickedIndex]);
                  for (const seat of state.activeRoom.seats) {
                    if (seat.id !== s.id && seat.id !== otherAi.id && !seat.colorRandom) {
                      usedAfterPick.add(seat.colorIdx);
                    }
                  }
                  if (!wasRandom && prevColor !== pickedIndex && !usedAfterPick.has(prevColor)) {
                    otherAi.colorIdx = prevColor;
                  } else {
                    const free = palette.find((c) => !usedAfterPick.has(c.index));
                    if (free) otherAi.colorIdx = free.index;
                  }
                }
              }
              s.colorIdx = pickedIndex;
              s.colorRandom = false;
              state.activeRoom.revision++;
              ctx.renderAll();
              syncAfterRoomEdit(false);
            },
            onSelectRandom: () => {
              if (s.colorRandom) return;
              s.colorRandom = true;
              state.activeRoom.revision++;
              ctx.renderAll();
              syncAfterRoomEdit(false);
            },
          });
        }
        return;
      }
      const playerCardBtn = target.closest<HTMLButtonElement>('[data-room-player-card]');
      if (playerCardBtn?.dataset.roomPlayerCard) {
        const targetName = playerCardBtn.dataset.roomPlayerCard;
        const selfName = state.online.connected && state.online.nickname ? state.online.nickname : state.user.name;
        if (selfName && targetName.toLowerCase() === selfName.toLowerCase()) {
          ctx.setTopSection('multiplayer', 'profile');
        } else {
          ctx.openPlayerCard(targetName);
        }
        return;
      }
      const banSeatBtn = target.closest<HTMLButtonElement>('[data-ban-seat]');
      if (banSeatBtn?.dataset.banSeat) {
        const s = state.activeRoom.seats.find((x) => x.id === banSeatBtn.dataset.banSeat);
        if (s && !s.isAi && liveRoom && isHost) {
          void sendLobbyCommand('kick', { name: s.name, keep_out: true })
            .then((ev) => {
              ctx.applyLobbyEvents(ev);
              showToast(
                L(
                  `Kicked ${s.name} (5-minute keep-out ban active)`,
                  `已将 ${s.name} 移出房间并禁止 5 分钟内重新加入`,
                  `${s.name} gekickt (5-Minuten-Sperre aktiv)`,
                  `เตะ ${s.name} ออกและแบนห้ามเข้าห้อง 5 นาทีแล้ว`,
                  `Đã đuổi ${s.name} (cấm vào lại trong 5 phút)`
                ),
                'info'
              );
            })
            .catch((err) => showToast(String(err), 'warning'));
        }
        return;
      }
      const removeSeatBtn = target.closest<HTMLButtonElement>('[data-remove-seat]');
      if (removeSeatBtn?.dataset.removeSeat) {
        ctx.removeSeat(removeSeatBtn.dataset.removeSeat);
        return;
      }
      const pickStartBtn = target.closest<HTMLButtonElement>('[data-pick-start]');
      if (pickStartBtn?.dataset.pickStart !== undefined) {
        ctx.pickMyStart(Number(pickStartBtn.dataset.pickStart));
        return;
      }
      const optToggleEl = target.closest<HTMLElement>('[data-opt-toggle]');
      if (optToggleEl?.dataset.optToggle) {
        if (liveRoom && !isHost) return;
        const k = optToggleEl.dataset.optToggle as keyof typeof state.activeRoom.options;
        if (k === 'bases' && roomMode.requires_bases) return;
        if ((k === 'buildOffAlly' || k === 'allyChangeAllowed') && !roomOnlineMode.allies_allowed) return;
        const cur = state.activeRoom.options[k];
        if (typeof cur === 'boolean') {
          (state.activeRoom.options[k] as boolean) = !cur;
          rememberRules();
          state.activeRoom.revision++;
          ctx.renderAll();
          syncAfterRoomEdit(false);
        }
        return;
      }
      const banToggleEl = target.closest<HTMLElement>('[data-ban-toggle]');
      if (banToggleEl?.dataset.banToggle) {
        if (liveRoom && !isHost) return;
        const k = banToggleEl.dataset.banToggle as keyof typeof state.activeRoom.options.bans;
        if (k in state.activeRoom.options.bans) {
          state.activeRoom.options.bans[k] = !state.activeRoom.options.bans[k];
          rememberRules();
          enforceRoomBansOnSeats();
          state.activeRoom.revision++;
          ctx.renderAll();
          syncAfterRoomEdit(false);
        }
        return;
      }
      if (target.closest('[data-room-allow-spec]')) {
        if ((liveRoom && !isHost) || !roomMode.observers_allowed) return;
        state.activeRoom.allowSpectators = !state.activeRoom.allowSpectators;
        state.activeRoom.revision++;
        ctx.renderAll();
        syncAfterRoomEdit(false);
      }
    },
  });
}
