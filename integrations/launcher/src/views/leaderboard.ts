import type { LobbyLeaderboardResponse } from '../backend/tauriBridge';
import { playText } from '../features/playText';
import { rankBadgeLabel, renderRankBadgeSvg } from '../features/rankBadges';
import { currentAvatarUrl } from '../state/persistence';
import { L, esc, isLiveOnline, state, tr } from '../state/store';
import { rankChevronSvg, setStageDelegation, showToast } from '../ui/dom';
import { badgeNameFromIndex, lobbyHostLabel } from '../ui/rosterAndLobbyFormat';
import type { OnlineAuthTab } from './modals/authAndPlayerModals';

export interface LeaderboardViewContext {
  renderAll: () => void;
  loadLeaderboard: (season: number | null) => Promise<boolean | undefined>;
  setSubTab: (id: string) => void;
  openOnlineAuthModal: (tab?: OnlineAuthTab, prefill?: string) => void;
  openPlayerCard: (name: string) => void;
}

function emptyLeaderboard(board: LobbyLeaderboardResponse | null | undefined, reset: string): string {
  const { leaderboard: t, onlineUi } = tr();
  let title: string;
  let hint = '';
  if (board === undefined) title = t.loading;
  else if (!board || !Array.isArray(board.players)) title = t.unavailable;
  else if (board.season === null) title = onlineUi.noActiveSeason;
  else if (board.players.length) {
    title = L('No matching commanders', '未找到匹配的指挥官', 'Keine passenden Kommandanten', 'ไม่พบผู้บัญชาการที่ตรงกัน', 'Không tìm thấy chỉ huy phù hợp');
  } else if (board.season === board.running) {
    title = t.seasonLive(board.season);
    hint = t.firstMatch;
  } else title = t.emptyArchive;

  return `<div role="status" class="h-full flex flex-col items-center justify-center text-center gap-3 p-8 text-xs text-[#92b8e2]">
    <div class="text-sm font-semibold text-white">${esc(title)}</div>
    ${hint ? `<p class="max-w-md">${esc(hint)}</p>` : ''}
    ${reset}
  </div>`;
}

function formatLeaderboardStatsSummary(): string {
  const ou = tr().onlineUi;
  if (state.online.connected && !state.user.isGuest && state.user.rank > 0) {
    return `OS ${state.user.os.toFixed(2)} · ${state.user.wins}–${state.user.losses}`;
  }
  if (state.online.stats) {
    return `${ou.games24h(state.online.stats.games24h)} · ${state.online.stats.gamesTotal.toLocaleString()} ${L('total', '总计', 'gesamt', 'รวม', 'tổng')}`;
  }
  return lobbyHostLabel();
}

export function patchLeaderboardStatsDom(stage: HTMLElement): void {
  const el = stage.querySelector<HTMLElement>('[data-lb-stats-summary]');
  if (el) el.textContent = formatLeaderboardStatsSummary();
}

export function renderLeaderboard(stage: HTMLElement, ctx: LeaderboardViewContext): void {
  const t = tr().leaderboard;
  const ou = tr().onlineUi;
  const q = state.leaderboardSearch.trim().toLowerCase();
  const reset = `<button id="lb-clear-search" class="btn-steel mode-presets">${esc(playText('clearFilters'))}</button>`;

  if (isLiveOnline()) {
    const lb = state.online.leaderboard;
    const rawPlayers = Array.isArray(lb?.players) ? lb.players : [];
    const players = rawPlayers
      .filter((p) => !q || p.name.toLowerCase().includes(q))
      .sort((a, b) => a.rank - b.rank);
    const headingTitle =
      lb?.season != null
        ? L(
            `SEASON ${lb.season} LEADERBOARD`,
            `第 ${lb.season} 赛季天梯排行榜`,
            `SAISON-${lb.season}-RANGLISTE`,
            `ตารางอันดับซีซัน ${lb.season}`,
            `BẢNG XẾP HẠNG MÙA ${lb.season}`
          )
        : t.title;
    const seasonLabel =
      lb?.season != null
        ? L(
            `Season ${lb.season} · ${lb.total} ranked commanders`,
            `第 ${lb.season} 赛季 · ${lb.total} 名排位指挥官`,
            `Saison ${lb.season} · ${lb.total} gewertete Kommandanten`,
            `ซีซัน ${lb.season} · ผู้บัญชาการจัดอันดับ ${lb.total} คน`,
            `Mùa ${lb.season} · ${lb.total} chỉ huy xếp hạng`
          )
        : '';

    stage.innerHTML = `
      <div class="shrink-0 mb-3 flex flex-wrap items-end justify-between gap-3">
        <div>
          <h1 class="text-xl sm:text-2xl font-bold uppercase text-white title-glow leading-none">${esc(headingTitle)}</h1>
          <p class="text-xs text-[#9ec4ea] mt-1">${esc([seasonLabel, lobbyHostLabel()].filter(Boolean).join(' · '))}</p>
        </div>
        <div class="flex items-center gap-2">
          ${
            lb && lb.seasons && lb.seasons.length > 0
              ? `<select id="lb-season-select" class="sc-input h-8 px-2.5 rounded-[2px] text-xs cursor-pointer">
                  <option value="" ${state.online.selectedSeason == null ? 'selected' : ''}>${esc(L('Current Season', '当前赛季', 'Aktuelle Saison', 'ซีซันปัจจุบัน', 'Mùa hiện tại'))}</option>
                  ${lb.seasons
                    .map(
                      (s) =>
                        `<option value="${s.number}" ${state.online.selectedSeason === s.number ? 'selected' : ''}>${esc(
                          L(`Season ${s.number}`, `第 ${s.number} 赛季`, `Saison ${s.number}`, `ซีซัน ${s.number}`, `Mùa ${s.number}`)
                        )}</option>`
                    )
                    .join('')}
                </select>`
              : ''
          }
          <button id="lb-refresh-btn" class="btn-steel h-8 px-3 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(tr().engineUi.refreshBtn)}</button>
          <input type="search" id="lb-search" value="${esc(state.leaderboardSearch)}" placeholder="${esc(t.searchPlaceholder)}" class="sc-input h-8 px-3 rounded-[2px] text-xs w-48 backdrop-blur-md" />
        </div>
      </div>
      <div class="floating-glass rounded-[4px] flex-1 min-h-[340px] lg:min-h-0 lg:max-h-[860px] flex flex-col overflow-hidden">
        <div class="shrink-0 p-3.5 border-b border-[#52a0f2]/30 bg-[#08172e]/65 flex flex-wrap items-center justify-between gap-4">
          <div class="flex items-center gap-3">
            <button id="lb-self-avatar-btn" type="button" class="portrait-frame w-12 h-12 rounded-[2px] overflow-hidden cursor-pointer hover:brightness-110 transition" title="${esc(L('Change Commander Portrait', '更换指挥官头像', 'Kommandantenporträt ändern', 'เปลี่ยนรูปโปรไฟล์ผู้บัญชาการ', 'Đổi chân dung Chỉ huy'))}"><img src="${esc(currentAvatarUrl())}" alt="" class="w-full h-full object-cover" /></button>
            ${
              state.online.connected && !state.user.isGuest && state.user.badge
                ? renderRankBadgeSvg(state.user.badge, 30, { lang: state.lang })
                : ''
            }
            <div>
              <div class="flex items-center gap-2">
                <span class="font-bold text-white text-sm">${esc(state.online.nickname || state.user.name)}</span>
                ${
                  state.online.connected && !state.user.isGuest && state.user.rank > 0
                    ? `<span class="px-1.5 py-0.5 rounded-[2px] bg-[#1b4a8a] border border-[#62b8ff]/50 text-xs font-mono text-white">#${state.user.rank}</span>`
                    : ''
                }
                <span class="text-xs text-[#96c0ec]">${esc(
                  state.online.connected
                    ? state.user.isGuest
                      ? L('Guest Session', '访客会话', 'Gastsitzung', 'เซสชันผู้เยี่ยมชม', 'Phiên khách')
                      : state.user.badge
                        ? rankBadgeLabel(state.user.badge, state.lang)
                        : L('Unranked', '未定级', 'Ungewertet', 'ไม่จัดอันดับ', 'Không xếp hạng')
                    : ou.offlineLabel
                )}</span>
              </div>
              <div data-lb-stats-summary class="text-xs font-mono text-[#84c2f8] mt-0.5">
                ${esc(formatLeaderboardStatsSummary())}
              </div>
            </div>
          </div>
          <div class="flex items-center gap-2">
            <button id="lb-open-profile-btn" type="button" class="btn-steel h-8 px-3 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(tr().subNav.profile)}</button>
            ${
              !state.online.connected
                ? `<button id="lb-signin-btn" class="btn-amber h-8 px-4 rounded-[2px] text-xs font-bold uppercase cursor-pointer">${esc(ou.signInBtn)}</button>`
                : ''
            }
          </div>
        </div>
        <div class="grid grid-cols-12 gap-2 px-4 py-2 text-xs font-semibold uppercase tracking-wider text-[#98c2ee] border-b border-[#52a0f2]/25 bg-[#061122]/60">
          <div class="col-span-1">${esc(t.colRank)}</div><div class="col-span-5">${esc(t.colCommander)}</div><div class="col-span-2 text-right">${esc(t.colOs)}</div><div class="col-span-2 text-right">${esc(t.colWl)}</div><div class="col-span-2 text-right">${esc(t.colWinPct)}</div>
        </div>
        <div class="flex-1 min-h-0 overflow-y-auto">
          ${
            players.length === 0
              ? emptyLeaderboard(lb, q ? reset : '')
              : players
                  .map((p) => {
                    const total = p.wins + p.losses;
                    const wr = total > 0 ? Math.round((p.wins / total) * 100) : 0;
                    const badge = badgeNameFromIndex(p.badge, p.rank, p.os);
                    return `
                    <div data-player-card="${esc(p.name)}" class="lobby-row grid grid-cols-12 gap-2 px-4 py-2.5 items-center text-xs cursor-pointer">
                      <div class="col-span-1 font-mono text-[#96bce6]">#${p.rank}</div>
                      <div class="col-span-5 flex items-center gap-2">${rankChevronSvg(badge, 20)}<span class="player-name font-semibold text-white text-sm truncate" title="${esc(p.name)}">${esc(p.name)}</span><span class="text-[#84a8d0]">${esc(rankBadgeLabel(badge, state.lang))}</span></div>
                      <div class="col-span-2 text-right font-mono font-bold text-[#80c8ff]">${p.os.toFixed(2)}</div>
                      <div class="col-span-2 text-right font-mono text-[#a6c6ec]">${p.wins}–${p.losses}</div>
                      <div class="col-span-2 text-right font-mono ${wr >= 60 ? 'text-[#5ef0a2]' : 'text-[#d8ecff]'}">${wr}%</div>
                    </div>
                  `;
                  })
                  .join('')
          }
        </div>
      </div>
    `;
  } else {
    const players = state.onlinePlayers
      .filter((p) => !q || p.name.toLowerCase().includes(q))
      .sort((a, b) => a.rank - b.rank);
    const trend = [18.2, 19.1, 18.8, 20.4, 21.2, 20.9, 22.1, 23.0, 22.4, 23.8, 24.3, 23.9, 24.8];
    const pts = trend.map((v, i) => `${((i / (trend.length - 1)) * 240 + 8).toFixed(1)},${(50 - ((v - 17) / 9) * 40).toFixed(1)}`).join(' ');

    stage.innerHTML = `
      <div class="shrink-0 mb-3 flex flex-wrap items-center justify-between gap-3">
        <h1 class="text-xl sm:text-2xl font-bold uppercase text-white title-glow leading-none">${esc(t.title)}</h1>
        <input type="search" id="lb-search" value="${esc(state.leaderboardSearch)}" placeholder="${esc(t.searchPlaceholder)}" class="sc-input h-8 px-3 rounded-[2px] text-xs w-52 backdrop-blur-md" />
      </div>
      <div class="floating-glass rounded-[4px] flex-1 min-h-[340px] lg:min-h-0 lg:max-h-[860px] flex flex-col overflow-hidden">
        <div class="shrink-0 p-3.5 border-b border-[#52a0f2]/30 bg-[#08172e]/65 flex flex-wrap items-center justify-between gap-4">
          <div class="flex items-center gap-3">
            <button id="lb-self-avatar-btn" type="button" class="portrait-frame w-12 h-12 rounded-[2px] overflow-hidden cursor-pointer hover:brightness-110 transition" title="${esc(L('Change Commander Portrait', '更换指挥官头像', 'Kommandantenporträt ändern', 'เปลี่ยนรูปโปรไฟล์ผู้บัญชาการ', 'Đổi chân dung Chỉ huy'))}"><img src="${esc(currentAvatarUrl())}" alt="" class="w-full h-full object-cover" /></button>
            ${renderRankBadgeSvg(state.user.badge, 30, { lang: state.lang })}
            <div>
              <div class="flex items-center gap-2">
                <span class="font-bold text-white text-sm">${esc(state.user.name)}</span>
                <span class="px-1.5 py-0.5 rounded-[2px] bg-[#1b4a8a] border border-[#62b8ff]/50 text-xs font-mono text-white">#${state.user.rank}</span>
                <span class="text-xs text-[#96c0ec]">${esc(rankBadgeLabel(state.user.badge, state.lang))}</span>
              </div>
              <div class="text-xs font-mono text-[#84c2f8] mt-0.5">OS ${state.user.os.toFixed(2)} · ${state.user.wins}–${state.user.losses}</div>
            </div>
          </div>
          <div class="flex items-center gap-3">
            <div class="text-right text-xs"><div class="text-[#8cb2dc]">${esc(t.trend)}</div><div class="font-mono text-[#5ef0a2]">+6.60 OS</div></div>
            <svg width="256" height="56" viewBox="0 0 256 56">
              <polyline points="${pts}" fill="none" stroke="#5cc0ff" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" />
              <circle cx="248" cy="${(50 - ((24.8 - 17) / 9) * 40).toFixed(1)}" r="3.5" fill="#8cd8ff" />
            </svg>
            <button id="lb-open-profile-btn" type="button" class="btn-steel h-8 px-3 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(tr().subNav.profile)}</button>
          </div>
        </div>
        <div class="grid grid-cols-12 gap-2 px-4 py-2 text-xs font-semibold uppercase tracking-wider text-[#98c2ee] border-b border-[#52a0f2]/25 bg-[#061122]/60">
          <div class="col-span-1">${esc(t.colRank)}</div><div class="col-span-5">${esc(t.colCommander)}</div><div class="col-span-2 text-right">${esc(t.colOs)}</div><div class="col-span-2 text-right">${esc(t.colWl)}</div><div class="col-span-2 text-right">${esc(t.colWinPct)}</div>
        </div>
        <div class="flex-1 min-h-0 overflow-y-auto">
          ${players.length ? '' : `<div class="filter-empty">${esc(playText('noResults'))} ${reset}</div>`}
          ${players
            .map((p) => {
              const wr = Math.round((p.wins / (p.wins + p.losses)) * 100);
              return `
              <div data-player-card="${esc(p.name)}" class="lobby-row grid grid-cols-12 gap-2 px-4 py-2.5 items-center text-xs cursor-pointer">
                <div class="col-span-1 font-mono text-[#96bce6]">#${p.rank}</div>
                <div class="col-span-5 flex items-center gap-2">${rankChevronSvg(p.badge, 20)}<span class="player-name font-semibold text-white text-sm truncate" title="${esc(p.name)}">${esc(p.name)}</span><span class="text-[#84a8d0]">${esc(rankBadgeLabel(p.badge, state.lang))}</span></div>
                <div class="col-span-2 text-right font-mono font-bold text-[#80c8ff]">${p.os.toFixed(2)}</div>
                <div class="col-span-2 text-right font-mono text-[#a6c6ec]">${p.wins}–${p.losses}</div>
                <div class="col-span-2 text-right font-mono ${wr >= 60 ? 'text-[#5ef0a2]' : 'text-[#d8ecff]'}">${wr}%</div>
              </div>
            `;
            })
            .join('')}
        </div>
      </div>
    `;
  }

  async function reload(season: number | null, notify: boolean): Promise<void> {
    const loaded = await ctx.loadLeaderboard(season);
    if (loaded === undefined) return;
    ctx.renderAll();
    if (!loaded) showToast(tr().leaderboard.unavailable, 'warning');
    else if (notify) {
      showToast(
        L('Leaderboard refreshed', '天梯排行榜已刷新', 'Rangliste aktualisiert', 'รีเฟรชอันดับผู้นำแล้ว', 'Đã làm mới bảng xếp hạng'),
        'success'
      );
    }
  }

  setStageDelegation(stage, {
    onClick: (_e, target) => {
      if (target.closest('#lb-clear-search')) {
        state.leaderboardSearch = '';
        ctx.renderAll();
        return;
      }
      if (target.closest('#lb-refresh-btn')) {
        void reload(state.online.selectedSeason, true);
        return;
      }
      if (target.closest('#lb-signin-btn')) {
        ctx.openOnlineAuthModal();
        return;
      }
      if (target.closest('#lb-open-profile-btn')) {
        ctx.setSubTab('profile');
        return;
      }
      if (target.closest('#lb-self-avatar-btn')) {
        state.online.profileAvatarPickerOpen = true;
        ctx.setSubTab('profile');
        return;
      }
      const row = target.closest<HTMLElement>('[data-player-card]');
      if (row?.dataset.playerCard) {
        ctx.openPlayerCard(row.dataset.playerCard);
      }
    },
    onChange: (_e, target) => {
      if (target.id === 'lb-season-select') {
        const val = (target as HTMLSelectElement).value;
        void reload(val ? Number(val) : null, false);
      }
    },
    onInput: (_e, target) => {
      if (target.id === 'lb-search') {
        state.leaderboardSearch = (target as HTMLInputElement).value;
        ctx.renderAll();
      }
    },
  });
}
