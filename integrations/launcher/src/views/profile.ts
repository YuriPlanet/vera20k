import { playText } from '../features/playText';
import { isTauriRuntime } from "../backend/tauriBridge";
import {
  ALLIED_RETAIL_SCENARIOS,
  PROFILE_SHOWCASE_BADGE_COUNT,
  SOVIET_RETAIL_SCENARIOS,
  TOTAL_RETAIL_CAMPAIGN_MISSIONS,
  achievementCategoryLabel,
  achievementDesc,
  achievementName,
  achievementTierLabel,
  formatAchievementProgressText,
  formatMasteryDuration,
  lookupCampaignScenarioMedal,
  normalizeMapNameKey,
  normalizeMapPathKey,
  renderAchievementBadgeSvg,
  renderMapMasteryPipsHtml,
  selectProfileShowcaseBadges,
  type AchievementSummary,
  type EvaluatedAchievement,
} from "../features/achievementBadges";
import { COMMANDER_AVATARS, avatarLabel, resolveAvatar } from "../features/avatars";
import {
  buildCampaignUiGroups,
  getCampaignFactionStyle,
  getMissionFlavor,
  normalizeCampaignScenarioKey,
} from "../features/campaignMeta";
import {
  LAUNCHER_RANK_TIERS,
  computeRankProgress,
  launcherTierFromBadge,
  launcherTierFromOs,
  rankBadgeLabel,
  renderRankBadgeSvg,
  resolveRankBadge,
} from "../features/rankBadges";
import { currentAvatarUrl, persistConfig } from "../state/persistence";
import { L, esc, isLiveOnline, mapText, state, tr } from "../state/store";
import { pickLongestLabel, rankChevronSvg, showToast } from "../ui/dom";
import {
  getProbeCampaigns,
  lobbyHostLabel,
  localizeGameModeLabel,
  lookupLadderEntry,
  setSkirmishMapPath,
} from "../ui/rosterAndLobbyFormat";

export function openMasteredMapInLauncher(key: string, setTopSection: (section: string, preferredSub?: string) => void): void {
  const mastery = state.achievements.record.mapMastery[key];
  if (!mastery) return;
  const aliasSet = new Set(mastery.aliases);
  const localMatch = state.localMaps.find((lm) => {
    const k1 = normalizeMapPathKey(lm.path);
    const k2 = normalizeMapPathKey(lm.filename);
    const k3 = normalizeMapNameKey(lm.name);
    return (k1 && aliasSet.has(k1)) || (k2 && aliasSet.has(k2)) || (k3 && aliasSet.has(k3));
  });
  if (localMatch) {
    setSkirmishMapPath(localMatch.path);
    setTopSection('skirmish', 'skirmish');
  } else {
    state.librarySearch = mastery.displayName;
    state.mapLibView = isTauriRuntime() || (state.online.catalog?.maps.length ?? 0) > 0 ? 'online' : 'featured';
    setTopSection('library', 'maps');
  }
}

import type { OnlineAuthTab } from './modals/authAndPlayerModals';

export interface ProfileViewContext {
  renderAll: () => void;
  renderChrome: () => void;
  setTopSection: (section: string, preferredSub?: string) => void;
  setSubTab: (id: string) => void;
  ensureMyProfileLoaded: (force?: boolean) => Promise<void>;
  getEvaluatedAchievements: () => { items: readonly EvaluatedAchievement[]; summary: AchievementSummary };
  openOnlineAuthModal: (tab?: OnlineAuthTab, prefill?: string) => void;
  performSignOut: () => Promise<void>;
  selectUserAvatar: (avatarId: string) => void;
}

export function renderProfile(stage: HTMLElement, ctx: ProfileViewContext): void {
  const {
    renderAll,
    renderChrome,
    setTopSection,
    setSubTab,
    ensureMyProfileLoaded,
    getEvaluatedAchievements,
    openOnlineAuthModal,
    performSignOut,
    selectUserAvatar,
  } = ctx;
  const ou = tr().onlineUi;
  const live = isLiveOnline();
  const connected = state.online.connected;
  const isGuestLive = live && connected && state.user.isGuest;
  const prof = live && connected && !isGuestLive ? state.online.myProfile : null;
  const displayName = live && connected && state.online.nickname ? state.online.nickname : state.user.name;
  const selfLadder = live && connected && !isGuestLive && state.online.nickname ? lookupLadderEntry(state.online.nickname) : null;

  const hasLiveBadge = Boolean(
    live &&
      connected &&
      !isGuestLive &&
      (prof?.badge != null || prof?.os != null || Boolean(selfLadder?.badge) || Boolean(state.user.badge))
  );
  const hasCurrentRank = !live || hasLiveBadge;
  const effectiveOs: number | null = live
    ? connected && !isGuestLive
      ? prof?.os ?? (selfLadder && (selfLadder.os > 0 || selfLadder.rank > 0) ? selfLadder.os : state.user.rank > 0 ? state.user.os : null)
      : null
    : state.user.os;
  const effectiveWins = live
    ? connected && !isGuestLive
      ? prof?.wins ?? selfLadder?.wins ?? state.user.wins
      : 0
    : state.user.wins;
  const effectiveLosses = live
    ? connected && !isGuestLive
      ? prof?.losses ?? selfLadder?.losses ?? state.user.losses
      : 0
    : state.user.losses;
  const totalGames = effectiveWins + effectiveLosses;

  const currentTier = !live
    ? effectiveOs != null
      ? launcherTierFromOs(effectiveOs)
      : launcherTierFromBadge(state.user.badge)
    : hasLiveBadge
      ? effectiveOs != null
        ? launcherTierFromOs(effectiveOs)
        : prof?.badge != null
          ? launcherTierFromBadge(prof.badge)
          : launcherTierFromBadge(selfLadder?.badge || state.user.badge)
      : LAUNCHER_RANK_TIERS[0];
  const currentBadge = currentTier.badge;
  const activeAvatar = resolveAvatar(state.user.avatarId);

  const recentGames =
    prof?.games?.slice(0, 4) ||
    (!live
      ? [
          { map: mapText('heck').name, mode: '4v4 Team', won: true, os: 34.8, change: 1.4, ended: 0, season: 4, sides: 2, size: 8, teams: [] },
          { map: mapText('tourofegypt').name, mode: '2v2 Skirmish', won: true, os: 33.4, change: 1.1, ended: 0, season: 4, sides: 2, size: 4, teams: [] },
          { map: mapText('tourneyb').name, mode: '1v1 Quick Match', won: false, os: 32.3, change: -0.9, ended: 0, season: 4, sides: 2, size: 2, teams: [] },
          { map: mapText('bayofpigs').name, mode: '3v3 Team', won: true, os: 33.2, change: 1.6, ended: 0, season: 4, sides: 2, size: 6, teams: [] },
        ]
      : []);

  const pastSeasons = prof?.seasons?.slice(0, 4) || [];
  const statusPillHtml = live
    ? connected
      ? isGuestLive
        ? `<span class="px-2 py-0.5 rounded-[2px] text-[11px] font-mono bg-[#2a1f0b]/85 border border-[#f59e0b]/45 text-[#fcd34d]">${esc(L('GUEST', '访客', 'GAST', 'ผู้เยี่ยมชม', 'KHÁCH'))}</span>`
        : `<span class="px-2 py-0.5 rounded-[2px] text-[11px] font-mono bg-[#0b2a1c]/85 border border-[#36e388]/45 text-[#5ef0a2]">${esc(L('ONLINE', '在线', 'ONLINE', 'ออนไลน์', 'TRỰC TUYẾN'))}</span>`
      : ''
    : `<span class="px-2 py-0.5 rounded-[2px] text-[11px] font-mono bg-[#0d274c]/85 border border-[#5cb6ff]/45 text-[#8fd0ff]">${esc(L('PREVIEW', '预览', 'VORSCHAU', 'ตัวอย่าง', 'XEM TRƯỚC'))}</span>`;

  const { items: profileAchievements, summary: profileAchSummary } = getEvaluatedAchievements();
  const showcaseProfileBadges = selectProfileShowcaseBadges(
    profileAchievements,
    state.achievements.record.pinnedIds,
    PROFILE_SHOWCASE_BADGE_COUNT
  );
  const campaignClears = profileAchSummary.alliedCampaignClears + profileAchSummary.sovietCampaignClears;
  const skirmishWins = state.achievements.record.skirmishWins;
  const masteredMapsCount = profileAchSummary.masteredMapsCount;
  const topMasteredMaps = Object.values(state.achievements.record.mapMastery)
    .filter((m) => m.wins > 0)
    .sort((a, b) => b.brutalWins - a.brutalWins || b.wins - a.wins || b.lastWonAt - a.lastWonAt)
    .slice(0, 4);

  const alliedStyle = getCampaignFactionStyle('allied');
  const sovietStyle = getCampaignFactionStyle('soviet');
  const difficultyLabel = (diff: 0 | 1 | 2 | undefined): string => {
    if (diff === 2) return L('Brutal', '冷酷', 'Brutal', 'โหดเหี้ยม', 'Tàn khốc');
    if (diff === 1) return L('Normal', '中等', 'Mittel', 'ปกติ', 'Bình thường');
    if (diff === 0) return L('Easy', '简单', 'Leicht', 'ง่าย', 'Dễ');
    return L('Not cleared', '未通关', 'Nicht abgeschlossen', 'ยังไม่ผ่าน', 'Chưa hoàn thành');
  };
  const renderCampaignMissionPips = (
    scenarios: readonly string[],
    faction: 'allied' | 'soviet'
  ): string =>
    scenarios
      .map((sc, idx) => {
        const medal = lookupCampaignScenarioMedal(state.campaign.medals, sc);
        const flavor = getMissionFlavor(sc);
        const missionTitle = L(
          flavor.nameEn,
          flavor.nameZh,
          flavor.nameDe,
          flavor.nameTh,
          flavor.nameVi
        );
        const tip = `#${idx + 1} ${missionTitle} · ${difficultyLabel(medal)}`;
        const cls =
          medal === 2
            ? 'bg-[#3b2806]/88 border-[#fbbf24]/70 text-[#fde68a]'
            : medal === 1
              ? faction === 'allied'
                ? 'bg-[#103666]/88 border-[#60b8ff]/65 text-[#e6f4ff]'
                : 'bg-[#4a141c]/88 border-[#f87171]/65 text-[#ffe4e6]'
              : medal === 0
                ? 'bg-[#2c1c12]/82 border-[#d97706]/55 text-[#fdba74]'
                : 'bg-[#061224]/72 border-[#52a0f2]/20 text-[#5c7fa6] hover:border-[#52a0f2]/45 hover:text-[#9cc6ee]';
        return `<button type="button" data-prof-open-campaign="${esc(sc)}" data-prof-open-faction="${faction}" title="${esc(tip)}" aria-label="${esc(tip)}" class="h-8 rounded-[3px] border font-mono text-xs font-semibold flex items-center justify-center transition cursor-pointer ${cls}">${
          medal === 2 ? '★' : idx + 1
        }</button>`;
      })
      .join('');

  const signOutButton = `
    <button id="prof-signout-btn" type="button" class="btn-steel inline-flex items-center gap-1.5 h-8 px-3 rounded-[2px] text-xs font-semibold uppercase whitespace-nowrap cursor-pointer">
      <svg aria-hidden="true" width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
        <path d="M10 4H5a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h5M9 12h12m-5-5 5 5-5 5"/>
      </svg>
      ${esc(ou.signOutBtn)}
    </button>`;
  const headerActionsHtml = live
    ? connected
      ? `<div class="flex flex-wrap items-center gap-2">
          ${
            !isGuestLive
              ? (() => {
                  const refreshingLbl = L('Refreshing…', '刷新中…', 'Aktualisiert…', 'กำลังรีเฟรช…', 'Đang làm mới…');
                  const idleLbl = tr().engineUi.refreshBtn;
                  const sizeLbl = pickLongestLabel(idleLbl, refreshingLbl);
                  return `<button id="prof-refresh-btn" type="button" data-size-label="${esc(sizeLbl)}" class="btn-steel h-8 px-3 rounded-[2px] text-xs font-semibold uppercase cursor-pointer stable-label-btn" ${state.online.myProfileLoading ? 'disabled' : ''}><span>${esc(
                    state.online.myProfileLoading ? refreshingLbl : idleLbl
                  )}</span></button>`;
                })()
              : ''
          }
          <button id="prof-account-btn" type="button" class="btn-steel h-8 px-3 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(
            playText('account')
          )}</button>
          ${signOutButton}
        </div>`
      : `<div class="flex items-center gap-2">
          <button id="prof-account-btn" type="button" class="btn-steel h-8 px-3 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(
            playText('account')
          )}</button>
          <button id="prof-signin-btn" type="button" class="btn-amber h-8 px-4 rounded-[2px] text-xs font-bold uppercase cursor-pointer">${esc(ou.signInBtn)}</button>
        </div>`
    : isTauriRuntime() ? signOutButton : '';

  const onlineConnLabel =
    live && connected
      ? `<span class="text-[#4a6f98]">·</span><span class="font-mono text-[#7ca4ce]">${esc(
          `${state.online.streamMode === 'ws' ? ou.connectedWs : ou.connectedPoll} · ${lobbyHostLabel()}`
        )}</span>`
      : '';

  const identityRankPrefix = hasCurrentRank
    ? `<span class="font-semibold text-[#9ad4ff]">${esc(rankBadgeLabel(currentBadge, state.lang))}</span><span class="text-[#4a6f98]">·</span>`
    : live && connected
      ? `<span class="text-[#7fa8d4]">${esc(L('Unranked', '未定级', 'Ungewertet', 'ยังไม่มีอันดับ', 'Chưa xếp hạng'))}</span><span class="text-[#4a6f98]">·</span>`
      : '';

  const nameSyncTooltip = L(
    'Click to rename — synced to config.toml [profile] name and offline skirmish seat',
    '点击修改昵称 — 同步到 config.toml [profile] name 与单机遭遇战席位',
    'Zum Umbenennen klicken — wird mit config.toml [profile] name und dem Offline-Gefechtssitz synchronisiert',
    'คลิกเพื่อเปลี่ยนชื่อ — ซิงก์กับ config.toml [profile] name และที่นั่งศึกประลองออฟไลน์',
    'Nhấp để đổi tên — đồng bộ với config.toml [profile] name và vị trí Giao tranh ngoại tuyến'
  );

  const nameDisplayWidthCh = (val: string) =>
    Math.max(7, Math.min(24, [...val].reduce((n, ch) => n + (ch.charCodeAt(0) > 255 ? 2 : 1), 0) + 2));

  const activeEl = document.activeElement;
  const liveNameDraft =
    !(live && connected) && activeEl instanceof HTMLInputElement && activeEl.id === 'prof-player-name'
      ? activeEl.value
      : null;
  const shownNameInputValue = liveNameDraft ?? displayName;

  const showMasteredMapsInActivity =
    !state.online.myProfileLoading && recentGames.length === 0 && topMasteredMaps.length > 0;

  stage.innerHTML = `
    <div class="shrink-0 mb-3 flex flex-wrap items-center justify-between gap-3 profile-content w-full mx-auto">
      <h1 class="text-xl sm:text-2xl font-bold uppercase text-white title-glow leading-none">${esc(L('COMMANDER PROFILE', '指挥官档案', 'KOMMANDANTENPROFIL', 'โปรไฟล์ผู้บัญชาการ', 'HỒ SƠ CHỈ HUY'))}</h1>
      ${headerActionsHtml}
    </div>

    <div class="min-h-0 overflow-y-auto flex flex-col gap-3 profile-content w-full mx-auto pr-0.5">
      <!-- Commander Hero -->
      <section class="floating-glass rounded-[4px] p-3.5 space-y-2.5 shrink-0">
        <div class="flex flex-wrap items-center justify-between gap-4">
          <div class="flex items-center gap-3.5 min-w-0">
            <button id="prof-avatar-toggle" type="button" class="portrait-frame w-[60px] h-[60px] rounded-[4px] overflow-hidden relative group cursor-pointer shrink-0" title="${esc(L('Click to switch commander portrait', '点击更换指挥官头像', 'Klicken, um das Kommandantenporträt zu wechseln', 'คลิกเพื่อเปลี่ยนภาพประจำตัวผู้บัญชาการ', 'Nhấp để đổi ảnh đại diện chỉ huy'))}">
              <img src="${esc(currentAvatarUrl())}" alt="${esc(displayName)}" class="w-full h-full object-cover group-hover:brightness-110 transition" />
              <span class="absolute inset-x-0 bottom-0 py-0.5 text-[10px] font-semibold uppercase tracking-wide bg-[#040c1a]/82 text-[#bfe2ff] opacity-0 group-hover:opacity-100 transition-opacity text-center">${esc(L('Edit', '换头像', 'Ändern', 'เปลี่ยน', 'Đổi'))}</span>
            </button>
            ${hasCurrentRank ? `<div class="shrink-0">${renderRankBadgeSvg(currentBadge, 44, { lang: state.lang, className: 'rank-badge-hero', title: rankBadgeLabel(currentBadge, state.lang) })}</div>` : ''}
            <div class="min-w-0">
              <div class="flex flex-wrap items-center gap-2">
                ${
                  live && connected
                    ? `<span class="text-lg sm:text-xl font-bold text-white tracking-wide truncate">${esc(displayName)}</span>`
                    : `<input id="prof-player-name" type="text" value="${esc(shownNameInputValue)}" maxlength="32" style="width:${nameDisplayWidthCh(shownNameInputValue)}ch" aria-label="${esc(L('Commander Name', '指挥官昵称', 'Kommandantenname', 'ชื่อผู้บัญชาการ', 'Tên chỉ huy'))}" title="${esc(nameSyncTooltip)}" placeholder="${esc(L('Commander Name', '指挥官昵称', 'Kommandantenname', 'ชื่อผู้บัญชาการ', 'Tên chỉ huy'))}" class="bg-transparent border border-transparent hover:border-[#52a0f2]/35 focus:bg-[#061326]/90 focus:border-[#5cb6ff]/70 rounded-[3px] px-1.5 -ml-1.5 py-0.5 text-lg sm:text-xl font-bold text-white tracking-wide outline-none transition max-w-full" />`
                }
                ${statusPillHtml}
              </div>
              <div class="flex flex-wrap items-center gap-2 mt-0.5 text-xs">
                ${identityRankPrefix}
                <button id="prof-avatar-link" type="button" class="text-[#7ec6ff] hover:text-white underline-offset-2 hover:underline cursor-pointer">${esc(
                  L(
                    `Portrait: ${avatarLabel(activeAvatar, state.lang)}`,
                    `头像：${avatarLabel(activeAvatar, state.lang)}`,
                    `Porträt: ${avatarLabel(activeAvatar, state.lang)}`,
                    `ภาพประจำตัว: ${avatarLabel(activeAvatar, state.lang)}`,
                    `Ảnh đại diện: ${avatarLabel(activeAvatar, state.lang)}`
                  )
                )}</button>
                ${onlineConnLabel}
              </div>
            </div>
          </div>

          <!-- Personal Progress Counters (Campaign / Badges / Skirmish / Maps) -->
          <div class="flex items-stretch divide-x divide-[#52a0f2]/25 shrink-0">
            <button id="prof-kpi-campaign" type="button" class="px-3 first:pl-0 py-0.5 text-center min-w-[74px] cursor-pointer group" title="${esc(L('Open Campaign', '前往战役', 'Kampagne öffnen', 'เปิดแคมเปญ', 'Mở Chiến dịch'))}">
              <div class="text-[10px] font-semibold uppercase tracking-wider text-[#7ca4ce] group-hover:text-[#bfe2ff] transition">${esc(L('CAMPAIGN', '战役', 'KAMPAGNE', 'แคมเปญ', 'CHIẾN DỊCH'))}</div>
              <div class="font-mono text-base font-bold text-white mt-0.5">${campaignClears}<span class="text-xs font-normal text-[#6e94bc]">/${TOTAL_RETAIL_CAMPAIGN_MISSIONS}</span></div>
            </button>
            <button id="prof-kpi-badges" type="button" class="px-3 py-0.5 text-center min-w-[74px] cursor-pointer group" title="${esc(L('Open Badges', '查看全部徽章', 'Abzeichen öffnen', 'เปิดเหรียญตรา', 'Mở Huy hiệu'))}">
              <div class="text-[10px] font-semibold uppercase tracking-wider text-[#7ca4ce] group-hover:text-[#bfe2ff] transition">${esc(L('BADGES', '成就徽章', 'ABZEICHEN', 'เหรียญตรา', 'HUY HIỆU'))}</div>
              <div class="font-mono text-base font-bold text-[#7cc8ff] mt-0.5">${profileAchSummary.unlocked}<span class="text-xs font-normal text-[#6e94bc]">/${profileAchSummary.total}</span></div>
            </button>
            <button id="prof-kpi-skirmish" type="button" class="px-3 py-0.5 text-center min-w-[70px] cursor-pointer group" title="${esc(L('Play Skirmish', '前往遭遇战', 'Gefecht spielen', 'เล่นศึกประลอง', 'Chơi Giao tranh'))}">
              <div class="text-[10px] font-semibold uppercase tracking-wider text-[#7ca4ce] group-hover:text-[#bfe2ff] transition">${esc(L('SKIRMISH', '遭遇战', 'GEFECHT', 'ศึกประลอง', 'GIAO TRANH'))}</div>
              <div class="font-mono text-base font-bold text-white mt-0.5">${skirmishWins}</div>
            </button>
            <button id="prof-kpi-maps" type="button" class="px-3 last:pr-0 py-0.5 text-center min-w-[66px] cursor-pointer group" title="${esc(L('Browse Maps', '浏览地图库', 'Karten ansehen', 'ดูแผนที่', 'Xem Bản đồ'))}">
              <div class="text-[10px] font-semibold uppercase tracking-wider text-[#7ca4ce] group-hover:text-[#bfe2ff] transition">${esc(L('MAPS', '精通地图', 'KARTEN', 'แผนที่', 'BẢN ĐỒ'))}</div>
              <div class="font-mono text-base font-bold text-[#d8ecff] mt-0.5">${masteredMapsCount}</div>
            </button>
          </div>
        </div>

        <!-- Inline Portrait Picker Drawer (collapsible) -->
        ${
          state.online.profileAvatarPickerOpen
            ? `<div id="prof-avatar-picker" class="recessed-panel rounded-[3px] p-3 space-y-2 border border-[#5cb6ff]/35">
                <div class="flex items-center justify-between gap-2 text-xs">
                  <div class="flex items-center gap-2 min-w-0">
                    <span class="font-semibold text-[#8cb6e4] uppercase tracking-wider text-[11px]">${esc(L('Commander Portrait', '指挥官头像', 'Kommandantenporträt', 'ภาพประจำตัวผู้บัญชาการ', 'Ảnh đại diện chỉ huy'))}</span>
                    <span id="prof-avatar-name" class="text-[#d6ebff] font-medium truncate">${esc(avatarLabel(activeAvatar, state.lang))}</span>
                  </div>
                  <button id="prof-avatar-close" type="button" class="text-[#82a8d4] hover:text-white cursor-pointer text-xs shrink-0">${esc(L('Done', '收起', 'Fertig', 'เสร็จสิ้น', 'Xong'))}</button>
                </div>
                <div class="grid grid-cols-7 sm:grid-cols-14 gap-1.5" role="radiogroup" aria-label="${esc(L('Choose Commander Portrait', '选择指挥官头像', 'Kommandantenporträt wählen', 'เลือกภาพประจำตัวผู้บัญชาการ', 'Chọn ảnh đại diện chỉ huy'))}">
                  ${COMMANDER_AVATARS.map((av) => {
                    const isSel = av.id === activeAvatar.id;
                    const lbl = avatarLabel(av, state.lang);
                    return `<button type="button" data-profile-avatar="${esc(av.id)}" role="radio" aria-checked="${isSel ? 'true' : 'false'}" title="${esc(lbl)}" aria-label="${esc(lbl)}" class="avatar-tile cursor-pointer ${isSel ? 'active' : ''}"><img src="${esc(av.src)}" alt="${esc(lbl)}" loading="lazy" /></button>`;
                  }).join('')}
                </div>
              </div>`
            : ''
        }
      </section>

      <!-- Accomplishments Showcase (6 Visual Medallions) -->
      <section id="prof-pinned-badges" class="floating-glass rounded-[4px] p-3.5 space-y-2.5 shrink-0">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="flex flex-wrap items-center gap-2 min-w-0">
            <h2 class="text-xs font-bold uppercase tracking-widest text-white">${esc(L('Accomplishments', '荣誉与成就', 'Errungenschaften', 'ความสำเร็จ', 'Thành Tựu'))}</h2>
            <span class="font-mono text-[11px] text-[#7cc2ff] shrink-0">${profileAchSummary.unlocked} / ${profileAchSummary.total}</span>
          </div>
          <button id="prof-open-badges-btn" type="button" class="text-xs text-[#7ec6ff] hover:text-white cursor-pointer shrink-0">${esc(
            L('All Badges →', '全部徽章 →', 'Alle Abzeichen →', 'เหรียญตราทั้งหมด →', 'Tất cả Huy hiệu →')
          )}</button>
        </div>

        <div class="grid grid-cols-3 sm:grid-cols-6 gap-2.5">
          ${showcaseProfileBadges
            .map((item) => {
              const name = achievementName(item.def, state.lang);
              const desc = achievementDesc(item.def, state.lang);
              const subText = item.unlocked
                ? achievementCategoryLabel(item.def.category, state.lang)
                : formatAchievementProgressText(item);
              const tooltip = `${name} · ${achievementTierLabel(item.def.tier, state.lang)} — ${desc}`;
              return `
                <button type="button" data-prof-open-badge="${esc(item.def.id)}" title="${esc(tooltip)}" class="achievement-card tier-${item.def.tier} ${
                  item.unlocked ? 'unlocked' : 'locked'
                } rounded-[4px] px-2 py-2 flex flex-col items-center text-center gap-1 cursor-pointer relative overflow-hidden min-w-0">
                  ${
                    item.pinned
                      ? `<span class="absolute top-1.5 right-1.5 text-[10px] leading-none text-[#fbbf24]" aria-hidden="true">★</span>`
                      : item.unlocked
                        ? `<span class="absolute top-1.5 right-1.5 text-[10px] leading-none text-[#5ef0a2]" aria-hidden="true">✓</span>`
                        : ''
                  }
                  ${renderAchievementBadgeSvg(item.def, item.unlocked, 32, { lang: state.lang })}
                  <span class="badge-name text-xs font-medium leading-tight w-full ${
                    item.unlocked ? 'text-[#eef6ff]' : 'text-[#b4ceea]'
                  }">${esc(name)}</span>
                  <span class="text-[10px] font-mono leading-tight truncate w-full ${
                    item.unlocked ? 'text-[#88b8e6]' : 'text-[#88b0d8]'
                  }">${esc(subText)}</span>
                  ${
                    !item.unlocked && item.progressPct > 0
                      ? `<span class="absolute inset-x-0 bottom-0 h-[2px] bg-[#050e1e]/80" aria-hidden="true"><span class="block h-full bg-[#52a0f2]" style="width:${item.progressPct}%"></span></span>`
                      : ''
                  }
                </button>
              `;
            })
            .join('')}
        </div>
      </section>

      <!-- Lower Split: Campaign Progress (Allied & Soviet 14 Missions) + Recent Matches / Mastered Maps -->
      <div class="grid grid-cols-1 md:grid-cols-2 gap-3 shrink-0">
        <!-- Campaign Progress -->
        <section id="prof-campaign-progress" class="floating-glass rounded-[4px] p-3.5 space-y-3 flex flex-col justify-between">
          <div class="flex items-center justify-between gap-2">
            <div class="flex items-center gap-2 min-w-0">
              <h2 class="text-xs font-bold uppercase tracking-widest text-white">${esc(L('Campaign', '战役进度', 'Kampagne', 'แคมเปญ', 'Chiến Dịch'))}</h2>
              <span class="font-mono text-[11px] text-[#7cc2ff] shrink-0">${campaignClears} / ${TOTAL_RETAIL_CAMPAIGN_MISSIONS}</span>
            </div>
            <button id="prof-open-campaign-btn" type="button" class="text-xs text-[#7ec6ff] hover:text-white cursor-pointer shrink-0">${esc(
              L('Campaign →', '前往战役 →', 'Kampagne →', 'ไปที่แคมเปญ →', 'Chiến dịch →')
            )}</button>
          </div>

          <div class="space-y-2.5">
            <div class="relative overflow-hidden rounded-[3px] border p-2.5 space-y-2" style="border-color:${alliedStyle.borderRgba};">
              <img src="${esc(alliedStyle.bannerArt)}" alt="" class="absolute inset-0 w-full h-full object-cover opacity-50 pointer-events-none select-none" />
              <div class="absolute inset-0 pointer-events-none" style="background:linear-gradient(96deg, rgba(5,14,32,0.92) 0%, rgba(7,22,48,0.72) 55%, rgba(10,32,68,0.52) 100%);"></div>
              <div class="relative space-y-1.5">
                <div class="flex items-center justify-between gap-2 text-xs">
                  <span class="inline-flex items-center gap-2 font-semibold text-[#cbe6ff]">
                    <span class="w-5 h-5 inline-flex items-center justify-center [&>svg]:w-5 [&>svg]:h-5">${alliedStyle.crestSvg}</span>
                    <span>${esc(L('Allied', '盟军战役', 'Alliierte', 'สัมพันธมิตร', 'Đồng Minh'))}</span>
                  </span>
                  <span class="font-mono text-[11px] text-[#7cc2ff]">${profileAchSummary.alliedCampaignClears} / ${ALLIED_RETAIL_SCENARIOS.length}</span>
                </div>
                <div class="grid grid-cols-7 gap-1.5">
                  ${renderCampaignMissionPips(ALLIED_RETAIL_SCENARIOS, 'allied')}
                </div>
              </div>
            </div>

            <div class="relative overflow-hidden rounded-[3px] border p-2.5 space-y-2" style="border-color:${sovietStyle.borderRgba};">
              <img src="${esc(sovietStyle.bannerArt)}" alt="" class="absolute inset-0 w-full h-full object-cover opacity-50 pointer-events-none select-none" />
              <div class="absolute inset-0 pointer-events-none" style="background:linear-gradient(96deg, rgba(24,7,12,0.92) 0%, rgba(44,11,18,0.72) 55%, rgba(68,16,22,0.52) 100%);"></div>
              <div class="relative space-y-1.5">
                <div class="flex items-center justify-between gap-2 text-xs">
                  <span class="inline-flex items-center gap-2 font-semibold text-[#fecaca]">
                    <span class="w-5 h-5 inline-flex items-center justify-center [&>svg]:w-5 [&>svg]:h-5">${sovietStyle.crestSvg}</span>
                    <span>${esc(L('Soviet', '苏军战役', 'Sowjets', 'โซเวียต', 'Xô Viết'))}</span>
                  </span>
                  <span class="font-mono text-[11px] text-[#fca5a5]">${profileAchSummary.sovietCampaignClears} / ${SOVIET_RETAIL_SCENARIOS.length}</span>
                </div>
                <div class="grid grid-cols-7 gap-1.5">
                  ${renderCampaignMissionPips(SOVIET_RETAIL_SCENARIOS, 'soviet')}
                </div>
              </div>
            </div>
          </div>
        </section>

        <!-- Recent Matches / Mastered Maps (No OS clutter) -->
        <section id="prof-recent-activity" class="floating-glass rounded-[4px] p-3.5 space-y-2.5 flex flex-col">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div class="flex items-center gap-2 min-w-0">
              <h2 class="text-xs font-bold uppercase tracking-widest text-white">${esc(
                showMasteredMapsInActivity
                  ? L('Mastered Maps', '精通地图', 'Gemeisterte Karten', 'แผนที่เชี่ยวชาญ', 'Bản Đồ Tinh Thông')
                  : L('Recent Matches', '近期对局', 'Letzte Partien', 'แมตช์ล่าสุด', 'Trận Gần Đây')
              )}</h2>
              ${
                showMasteredMapsInActivity
                  ? `<span class="font-mono text-[11px] text-[#7cc2ff] shrink-0">${masteredMapsCount}</span>`
                  : totalGames > 0 || !live
                    ? `<span class="font-mono text-[11px] text-[#84aed8] shrink-0">${esc(
                        L(
                          `${effectiveWins}W – ${effectiveLosses}L`,
                          `${effectiveWins} 胜 – ${effectiveLosses} 负`,
                          `${effectiveWins}S – ${effectiveLosses}N`,
                          `ชนะ ${effectiveWins} – แพ้ ${effectiveLosses}`,
                          `${effectiveWins}T – ${effectiveLosses}B`
                        )
                      )}</span>`
                    : ''
              }
            </div>
            <button id="prof-open-lb-btn" type="button" class="text-xs text-[#7ec6ff] hover:text-white cursor-pointer shrink-0">${esc(L('Leaderboard →', '查看天梯榜 →', 'Rangliste →', 'ตารางอันดับ →', 'Bảng xếp hạng →'))}</button>
          </div>

          ${
            state.online.myProfileLoading
              ? `<div class="py-3 text-xs font-mono text-[#84b0dc]">${esc(L('Loading profile from VERA 20000 Online…', '正在从 VERA 20000 Online 加载档案…', 'Lade Profil von VERA 20000 Online…', 'กำลังโหลดโปรไฟล์จาก VERA 20000 Online…', 'Đang tải hồ sơ từ VERA 20000 Online…'))}</div>`
              : recentGames.length > 0
                ? `<div class="space-y-1.5">
                    ${recentGames
                      .map(
                        (g) => `
                      <div class="recessed-panel rounded-[3px] px-3 py-1.5 flex items-center justify-between gap-2 text-xs">
                        <div class="flex items-center gap-2 min-w-0">
                          <span class="font-medium text-[#e4f2ff] truncate">${esc(g.map || localizeGameModeLabel(g.mode))}</span>
                          <span class="text-[11px] text-[#7ca4ce] shrink-0">${esc(localizeGameModeLabel(g.mode))}</span>
                        </div>
                        <span class="font-mono text-[11px] font-bold shrink-0 ${g.won ? 'text-[#5ef0a2]' : 'text-[#f87171]'}">${esc(g.won ? L('WIN', '胜', 'SIEG', 'ชนะ', 'THẮNG') : L('LOSS', '负', 'NIED.', 'แพ้', 'THUA'))}</span>
                      </div>
                    `
                      )
                      .join('')}
                  </div>`
                : topMasteredMaps.length > 0
                  ? `<div class="space-y-1.5">
                      ${topMasteredMaps
                        .map(
                          (m) => `
                        <div class="recessed-panel rounded-[3px] px-3 py-1.5 flex items-center justify-between gap-2 text-xs">
                          <div class="min-w-0 flex items-center gap-2">
                            <span class="font-medium text-[#e4f2ff] truncate">${esc(m.displayName)}</span>
                            <span class="font-mono text-[11px] text-[#84aed8] shrink-0">${esc(L(`${m.wins}W`, `${m.wins} 胜`, `${m.wins}S`, `ชนะ ${m.wins}`, `${m.wins}T`))}${m.brutalWins > 0 ? ' ★' : ''}${m.fastWins > 0 ? ' ⚡' : ''}</span>
                          </div>
                          <button type="button" data-prof-play-map="${esc(m.key)}" class="btn-steel h-6 px-2 rounded-[2px] text-[11px] font-semibold uppercase cursor-pointer shrink-0">${esc(
                            L('Play', '游玩', 'Spielen', 'เล่น', 'Chơi')
                          )}</button>
                        </div>
                      `
                        )
                        .join('')}
                    </div>`
                  : live && !connected
                    ? `<div class="py-2 text-xs text-[#8cb4de] leading-relaxed">${esc(
                        L(
                          'Sign in to sync online matches, or win Skirmish games to track your favorite maps here.',
                          '登录 VERA 20000 Online 同步近期线上对局，或游玩单机遭遇战记录你的精通地图。',
                          'Melde dich an, um Online-Partien zu synchronisieren, oder gewinne Gefechte, um deine Lieblingskarten hier zu verfolgen.',
                          'เข้าสู่ระบบเพื่อซิงก์ประวัติแมตช์ออนไลน์ หรือชนะศึกประลองเพื่อบันทึกแผนที่โปรดที่นี่',
                          'Đăng nhập để đồng bộ trận trực tuyến, hoặc thắng Giao tranh để lưu bản đồ yêu thích tại đây.'
                        )
                      )}</div>`
                    : `<div class="py-2 flex flex-wrap items-center justify-between gap-2 text-xs text-[#8cb4de]">
                        <span>${esc(
                          isGuestLive
                            ? L('Guest sessions are unranked.', '访客会话不记录线上对局。', 'Gastsitzungen sind ungewertet.', 'เซสชันผู้เยี่ยมชมไม่บันทึกประวัติออนไลน์', 'Phiên khách không lưu lịch sử trực tuyến.')
                            : L('No online matches recorded yet.', '尚无线下或线上对局记录。', 'Noch keine Online-Partien aufgezeichnet.', 'ยังไม่มีประวัติแมตช์ออนไลน์', 'Chưa có trận trực tuyến nào.')
                        )}</span>
                        <button id="prof-empty-qm" type="button" class="btn-cobalt h-7 px-3 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(tr().subNav.quickmatch)}</button>
                      </div>`
          }

          ${
            pastSeasons.length > 0
              ? `<div class="pt-2 mt-auto border-t border-[#52a0f2]/18 flex flex-wrap items-center gap-2 text-xs">
                  <span class="text-[11px] font-semibold uppercase tracking-wider text-[#84aed8] shrink-0">${esc(L('Past Seasons', '历史赛季', 'Frühere Saisons', 'ซีซันที่ผ่านมา', 'Các mùa trước'))}</span>
                  ${pastSeasons
                    .map((s) => {
                      const sb = (Number.isFinite(s.os) ? launcherTierFromOs(s.os) : launcherTierFromBadge(s.badge)).badge;
                      return `
                        <div class="recessed-panel rounded-[3px] px-2.5 py-1 inline-flex items-center gap-1.5 text-xs">
                          ${renderRankBadgeSvg(sb, 16, { lang: state.lang })}
                          <span class="font-semibold text-white">S${s.season}</span>
                          <span class="font-mono text-[#7cc8ff]">#${s.rank}/${s.total}</span>
                        </div>
                      `;
                    })
                    .join('')}
                </div>`
              : ''
          }
        </section>
      </div>
    </div>
  `;

  document.getElementById('prof-refresh-btn')?.addEventListener('click', () => {
    void ensureMyProfileLoaded(true);
  });
  document.getElementById('prof-signin-btn')?.addEventListener('click', () => openOnlineAuthModal());
  const profAccountBtn = document.getElementById('prof-account-btn') as HTMLButtonElement | null;
  profAccountBtn?.addEventListener('click', async () => {
    if (profAccountBtn.disabled) return;
    profAccountBtn.disabled = true;
    try {
      if (isTauriRuntime()) {
        await persistConfig();
      }
      openOnlineAuthModal('manage');
    } finally {
      profAccountBtn.disabled = false;
    }
  });
  const profSignOutBtn = document.getElementById('prof-signout-btn') as HTMLButtonElement | null;
  profSignOutBtn?.addEventListener('click', async () => {
    if (profSignOutBtn.disabled) return;
    profSignOutBtn.disabled = true;
    try {
      if (live) {
        await persistConfig();
      }
      await performSignOut();
    } finally {
      profSignOutBtn.disabled = false;
    }
  });
  const profNameInput = document.getElementById('prof-player-name') as HTMLInputElement | null;
  if (profNameInput) {
    const commitName = () => {
      if (live && connected) return;
      const nm = profNameInput.value.trim().slice(0, 32);
      if (nm && nm !== state.user.name) {
        state.user.name = nm;
        const humanSeat = state.skirmish.seats.find((seat) => !seat.isAi);
        if (humanSeat) humanSeat.name = nm;
        const avatarImg = document.querySelector<HTMLImageElement>('#prof-avatar-toggle img');
        if (avatarImg) avatarImg.alt = nm;
        void persistConfig();
        renderChrome();
      }
      profNameInput.value = state.user.name;
      profNameInput.style.width = `${nameDisplayWidthCh(state.user.name)}ch`;
    };
    profNameInput.addEventListener('input', () => {
      profNameInput.style.width = `${nameDisplayWidthCh(profNameInput.value)}ch`;
    });
    profNameInput.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') {
        profNameInput.blur();
      } else if (e.key === 'Escape') {
        profNameInput.value = state.user.name;
        profNameInput.style.width = `${nameDisplayWidthCh(state.user.name)}ch`;
        profNameInput.blur();
      }
    });
    profNameInput.addEventListener('change', commitName);
    profNameInput.addEventListener('blur', commitName);
  }
  const openAllBadges = () => {
    state.achievements.category = 'all';
    state.achievements.statusFilter = 'all';
    setTopSection('library', 'badges');
  };
  const openCampaignMission = (scenarioStem?: string, faction?: 'allied' | 'soviet'): void => {
    state.campaign.search = '';
    if (scenarioStem) {
      const targetStem = scenarioStem.trim().toUpperCase();
      const ct = tr().campaign;
      const groups = buildCampaignUiGroups(getProbeCampaigns(), {
        alliedTag: ct.alliedTag,
        sovietTag: ct.sovietTag,
        lang: state.lang,
      });
      const stripStem = (s: string) =>
        normalizeCampaignScenarioKey(s).replace(/\.(MAP|YRM|MPR|MMX)$/i, '');
      let matchedGroup = groups.find((g) => g.missions.some((m) => stripStem(m.scenario) === targetStem));
      let matchedMission = matchedGroup?.missions.find((m) => stripStem(m.scenario) === targetStem);
      if (!matchedGroup && faction) {
        matchedGroup = groups.find((g) => g.faction === faction);
        matchedMission = matchedGroup?.missions[0];
      }
      if (matchedGroup) {
        state.campaign.selectedCampaignId = matchedGroup.id;
        if (matchedMission) {
          state.campaign.selectedScenario = matchedMission.scenario;
        }
      }
    }
    setTopSection('campaign', 'campaign');
  };
  document.getElementById('prof-kpi-campaign')?.addEventListener('click', () => openCampaignMission());
  document.getElementById('prof-kpi-badges')?.addEventListener('click', openAllBadges);
  document.getElementById('prof-kpi-skirmish')?.addEventListener('click', () => setTopSection('skirmish', 'skirmish'));
  document.getElementById('prof-kpi-maps')?.addEventListener('click', () => setTopSection('library', 'maps'));
  document.getElementById('prof-open-campaign-btn')?.addEventListener('click', () => openCampaignMission());
  stage.querySelectorAll<HTMLButtonElement>('[data-prof-open-campaign]').forEach((btn) => {
    btn.onclick = () => {
      const fac = btn.dataset.profOpenFaction === 'soviet' ? 'soviet' : btn.dataset.profOpenFaction === 'allied' ? 'allied' : undefined;
      openCampaignMission(btn.dataset.profOpenCampaign, fac);
    };
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-prof-play-map]').forEach((btn) => {
    btn.onclick = () => {
      if (btn.dataset.profPlayMap) openMasteredMapInLauncher(btn.dataset.profPlayMap, setTopSection);
    };
  });
  document.getElementById('prof-open-lb-btn')?.addEventListener('click', () => setSubTab('leaderboard'));
  document.getElementById('prof-empty-qm')?.addEventListener('click', () => setSubTab('quickmatch'));
  document.getElementById('prof-open-badges-btn')?.addEventListener('click', openAllBadges);
  stage.querySelectorAll<HTMLButtonElement>('[data-prof-open-badge]').forEach((btn) => {
    btn.onclick = () => {
      state.achievements.category = 'all';
      state.achievements.statusFilter = 'all';
      if (btn.dataset.profOpenBadge) {
        state.achievements.selectedId = btn.dataset.profOpenBadge;
      }
      setTopSection('library', 'badges');
    };
  });

  const toggleAvatarPicker = () => {
    state.online.profileAvatarPickerOpen = !state.online.profileAvatarPickerOpen;
    renderAll();
  };
  document.getElementById('prof-avatar-toggle')?.addEventListener('click', toggleAvatarPicker);
  document.getElementById('prof-avatar-link')?.addEventListener('click', toggleAvatarPicker);
  document.getElementById('prof-avatar-close')?.addEventListener('click', () => {
    state.online.profileAvatarPickerOpen = false;
    renderAll();
  });

  const profAvatarNameEl = document.getElementById('prof-avatar-name');
  stage.querySelectorAll<HTMLButtonElement>('[data-profile-avatar]').forEach((btn) => {
    const id = btn.dataset.profileAvatar!;
    const av = resolveAvatar(id);
    btn.addEventListener('mouseenter', () => {
      if (profAvatarNameEl) profAvatarNameEl.textContent = avatarLabel(av, state.lang);
    });
    btn.addEventListener('mouseleave', () => {
      if (profAvatarNameEl) profAvatarNameEl.textContent = avatarLabel(resolveAvatar(state.user.avatarId), state.lang);
    });
    btn.onclick = () => {
      selectUserAvatar(id);
    };
  });
}

