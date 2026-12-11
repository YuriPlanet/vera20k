import { isTauriRuntime } from "../backend/tauriBridge";
import {
  ALLIED_RETAIL_SCENARIOS,
  MAX_PINNED_BADGES,
  SOVIET_RETAIL_SCENARIOS,
  TOTAL_RETAIL_CAMPAIGN_MISSIONS,
  achievementCategoryLabel,
  achievementDesc,
  achievementName,
  achievementTierLabel,
  formatAchievementProgressText,
  formatMasteryDuration,
  lookupCampaignScenarioMedal,
  renderAchievementBadgeSvg,
  renderMapMasteryPipsHtml,
  togglePinnedAchievement,
  type AchievementActionTarget,
  type AchievementCategory,
  type AchievementSummary,
  type EvaluatedAchievement,
} from "../features/achievementBadges";
import { LAUNCHER_RANK_TIERS, rankBadgeLabel, renderRankBadgeSvg } from "../features/rankBadges";
import { L, esc, isLiveOnline, state, tr } from "../state/store";
import { pickLongestLabel, showToast } from "../ui/dom";

export interface BadgesViewContext {
  renderAll: () => void;
  setTopSection: (section: string, preferredSub?: string) => void;
  setSubTab: (id: string) => void;
  ensureOnlineMapCatalog: (force?: boolean, silent?: boolean) => Promise<void>;
  getEvaluatedAchievements: () => { items: readonly EvaluatedAchievement[]; summary: AchievementSummary };
  openMasteredMapInLauncher: (key: string) => void;
}

export function renderBadgesCollection(stage: HTMLElement, ctx: BadgesViewContext): void {
  const {
    renderAll,
    setTopSection,
    setSubTab,
    ensureOnlineMapCatalog,
    getEvaluatedAchievements,
    openMasteredMapInLauncher,
  } = ctx;
  const prevGrid = document.getElementById('ach-grid-scroll');
  const prevScrollTop = prevGrid ? prevGrid.scrollTop : 0;

  const { items, summary } = getEvaluatedAchievements();
  const activeCat = state.achievements.category;
  const statusFilter = state.achievements.statusFilter;

  const filtered = items.filter((item) => {
    if (activeCat !== 'all' && item.def.category !== activeCat) return false;
    if (statusFilter === 'unlocked' && !item.unlocked) return false;
    if (statusFilter === 'locked' && item.unlocked) return false;
    return true;
  });

  const selected =
    items.find((i) => i.def.id === state.achievements.selectedId) ||
    filtered[0] ||
    items[0];
  if (selected && state.achievements.selectedId !== selected.def.id) {
    state.achievements.selectedId = selected.def.id;
  }

  const pinnedItems = state.achievements.record.pinnedIds
    .map((id) => items.find((i) => i.def.id === id && i.unlocked))
    .filter((i): i is EvaluatedAchievement => Boolean(i));

  const masteredMaps = Object.values(state.achievements.record.mapMastery)
    .filter((m) => m.wins > 0)
    .sort((a, b) => b.brutalWins - a.brutalWins || b.wins - a.wins || b.lastWonAt - a.lastWonAt);

  const categories: AchievementCategory[] = [
    'all',
    'skirmish',
    'campaign',
    'maps',
    'multiplayer',
    'archive',
  ];

  const tierPillClass = (tier: EvaluatedAchievement['def']['tier']): string => {
    if (tier === 'obsidian') {
      return 'bg-[#2a124a]/90 border-[#c084fc]/55 text-[#e9d5ff]';
    }
    if (tier === 'gold') {
      return 'bg-[#362407]/90 border-[#fbbf24]/60 text-[#fde68a]';
    }
    if (tier === 'silver') {
      return 'bg-[#102b4d]/90 border-[#7cc8ff]/55 text-[#d4ecff]';
    }
    return 'bg-[#2d1a0d]/90 border-[#d97706]/55 text-[#fdba74]';
  };

  const actionLabelForTarget = (target: AchievementActionTarget): string => {
    if (target === 'campaign') {
      return L('Open Campaign', '前往战役', 'Kampagne öffnen', 'เปิดแคมเปญ', 'Mở Chiến dịch');
    }
    if (target === 'maps_local') {
      return L('Browse Maps', '浏览地图库', 'Karten ansehen', 'ดูแผนที่', 'Xem Bản đồ');
    }
    if (target === 'maps_online') {
      return L('Online Map Library', '在线地图库', 'Online-Kartenbibliothek', 'คลังแผนที่ออนไลน์', 'Thư viện Bản đồ Trực tuyến');
    }
    if (target === 'multiplayer') {
      return L('Open Multiplayer', '前往多人大厅', 'Mehrspieler öffnen', 'เปิดผู้เล่นหลายคน', 'Mở Nhiều người chơi');
    }
    if (target === 'replays') {
      return L('Open Replays', '前往录像库', 'Replays öffnen', 'เปิดรีเพลย์', 'Mở Phát lại');
    }
    return L('Play Skirmish', '前往遭遇战', 'Gefecht spielen', 'เล่นศึกประลอง', 'Chơi Giao tranh');
  };

  const runActionTarget = (target: AchievementActionTarget): void => {
    if (target === 'campaign') {
      setTopSection('campaign', 'campaign');
    } else if (target === 'maps_local') {
      state.mapLibView = 'local';
      setSubTab('maps');
    } else if (target === 'maps_online') {
      state.mapLibView = 'online';
      setSubTab('maps');
      void ensureOnlineMapCatalog(false);
    } else if (target === 'multiplayer') {
      setTopSection('multiplayer', 'lobbies');
    } else if (target === 'replays') {
      setTopSection('replays', 'replays');
    } else {
      setTopSection('skirmish', 'skirmish');
    }
  };

  const formatUnlockDate = (ts: number | null): string => {
    if (!ts) return '';
    try {
      return new Date(ts).toLocaleDateString(state.lang === 'zh-CN' ? 'zh-CN' : state.lang, {
        year: 'numeric',
        month: 'short',
        day: 'numeric',
      });
    } catch {
      return '';
    }
  };

  const pinnedSlotsHtml = Array.from({ length: MAX_PINNED_BADGES }, (_, idx) => {
    const pinned = pinnedItems[idx];
    if (!pinned) {
      return `<div class="pinned-badge-slot empty h-9 px-2.5 rounded-[3px] inline-flex items-center gap-1.5 text-[11px] text-[#6d91b8]">
        <span class="font-mono opacity-65">+</span>
        <span>${esc(L('Empty Slot', '空展示位', 'Freier Platz', 'ช่องว่าง', 'Ô trống'))}</span>
      </div>`;
    }
    return `<div class="pinned-badge-slot h-9 rounded-[3px] inline-flex items-center overflow-hidden">
      <button type="button" data-ach-select="${esc(pinned.def.id)}" class="h-full pl-2 pr-1.5 inline-flex items-center gap-1.5 text-xs font-semibold text-[#eaf5ff] hover:text-white cursor-pointer">
        ${renderAchievementBadgeSvg(pinned.def, true, 22, { lang: state.lang })}
        <span class="max-w-[116px] truncate">${esc(achievementName(pinned.def, state.lang))}</span>
      </button>
      <button type="button" data-ach-unpin="${esc(pinned.def.id)}" class="h-full px-1.5 border-l border-[#52a0f2]/25 text-[11px] text-[#84aed8] hover:text-white hover:bg-[#52a0f2]/18 cursor-pointer" title="${esc(L('Unpin from Profile', '取消置顶', 'Vom Profil lösen', 'เลิกปักหมุด', 'Bỏ ghim'))}" aria-label="${esc(L('Unpin from Profile', '取消置顶', 'Vom Profil lösen', 'เลิกปักหมุด', 'Bỏ ghim'))}">✕</button>
    </div>`;
  }).join('');

  stage.innerHTML = `
    <div class="shrink-0 mb-3 flex flex-wrap items-end justify-between gap-3">
      <div>
        <h1 class="text-xl sm:text-2xl font-bold uppercase text-white title-glow leading-none">${esc(
          L('ACHIEVEMENT BADGES', '成就徽章典藏', 'ABZEICHEN & ERFOLGE', 'เหรียญตราความสำเร็จ', 'HUY HIỆU THÀNH TỰU')
        )}</h1>
        <p class="text-xs text-[#9ec4ea] mt-1">${esc(
          L(
            'Earn tactical medallions across Skirmish, Campaign, Maps, and VERA 20000 Online — pin up to 3 to your Profile',
            '在遭遇战、战役、地图精通与 VERA 20000 Online 中解锁战术勋章，可置顶最多 3 枚至指挥官档案',
            'Verdiene taktische Medaillen in Gefecht, Kampagne, Karten & VERA 20000 Online — pinne bis zu 3 ans Profil',
            'สะสมเหรียญตราจากศึกประลอง แคมเปญ แผนที่ และ VERA 20000 Online — ปักหมุดได้สูงสุด 3 เหรียญบนโปรไฟล์',
            'Nhận huy hiệu chiến thuật qua Giao tranh, Chiến dịch, Bản đồ & VERA 20000 Online — ghim tối đa 3 huy hiệu lên Hồ sơ'
          )
        )}</p>
      </div>
      <div class="flex items-center gap-2 shrink-0">
        <button id="ach-open-maps-btn" type="button" class="btn-steel h-8 px-3 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(
          L('Maps →', '前往地图库 →', 'Karten →', 'ไปที่แผนที่ →', 'Bản đồ →')
        )}</button>
        <button id="ach-open-profile-btn" type="button" class="btn-steel h-8 px-3 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(
          L('Profile →', '指挥官档案 →', 'Profil →', 'โปรไฟล์ →', 'Hồ sơ →')
        )}</button>
      </div>
    </div>

    <div class="flex-1 min-h-0 flex flex-col gap-3 lg:overflow-hidden lg:max-h-[860px]">
      <!-- Summary & Pinned Showcase Strip -->
      <section class="floating-glass rounded-[4px] px-4 py-3 flex flex-wrap items-center justify-between gap-3 shrink-0">
        <div class="flex flex-wrap items-center gap-4 min-w-0">
          <div class="min-w-[165px]">
            <div class="flex items-baseline justify-between gap-3">
              <span class="text-sm font-bold text-white font-mono">${summary.unlocked} / ${summary.total}</span>
              <span class="text-xs font-mono text-[#7cc8ff]">${summary.pct}%</span>
            </div>
            <div class="mt-1 h-1.5 w-44 sm:w-52 rounded-full bg-[#050e1e] border border-[#52a0f2]/30 overflow-hidden">
              <div class="h-full rounded-full bg-gradient-to-r from-[#1d6ee0] via-[#4fb3ff] to-[#fde68a] transition-all duration-300" style="width:${summary.pct}%"></div>
            </div>
          </div>
          <div class="hidden md:flex items-center gap-2 text-[11px] font-mono">
            <span class="px-2 py-0.5 rounded-[2px] border ${tierPillClass('bronze')}">${esc(achievementTierLabel('bronze', state.lang))} ${summary.byTier.bronze.unlocked}/${summary.byTier.bronze.total}</span>
            <span class="px-2 py-0.5 rounded-[2px] border ${tierPillClass('silver')}">${esc(achievementTierLabel('silver', state.lang))} ${summary.byTier.silver.unlocked}/${summary.byTier.silver.total}</span>
            <span class="px-2 py-0.5 rounded-[2px] border ${tierPillClass('gold')}">${esc(achievementTierLabel('gold', state.lang))} ${summary.byTier.gold.unlocked}/${summary.byTier.gold.total}</span>
            <span class="px-2 py-0.5 rounded-[2px] border ${tierPillClass('obsidian')}">${esc(achievementTierLabel('obsidian', state.lang))} ${summary.byTier.obsidian.unlocked}/${summary.byTier.obsidian.total}</span>
          </div>
        </div>

        <div id="ach-pinned-strip" class="flex flex-wrap items-center gap-2">
          <span class="text-[11px] font-semibold uppercase tracking-wider text-[#84aed8]">${esc(
            L(
              `Profile Showcase (${pinnedItems.length}/${MAX_PINNED_BADGES})`,
              `档案展示 (${pinnedItems.length}/${MAX_PINNED_BADGES})`,
              `Profil-Schaukasten (${pinnedItems.length}/${MAX_PINNED_BADGES})`,
              `โชว์เคสโปรไฟล์ (${pinnedItems.length}/${MAX_PINNED_BADGES})`,
              `Trưng bày Hồ sơ (${pinnedItems.length}/${MAX_PINNED_BADGES})`
            )
          )}</span>
          ${pinnedSlotsHtml}
        </div>
      </section>

      <!-- Main Split: Medallion Wall + Inspector & Map Mastery Ledger -->
      <div class="grid grid-cols-1 lg:grid-cols-12 gap-3.5 flex-1 min-h-0">
        <!-- Left 8-col Medallion Wall -->
        <section class="lg:col-span-8 floating-glass rounded-[4px] flex flex-col min-h-[340px] lg:min-h-0 overflow-hidden">
          <div class="px-3.5 py-2.5 border-b border-[#52a0f2]/20 flex flex-wrap items-center justify-between gap-2 shrink-0">
            <div class="flex flex-wrap items-center gap-1.5">
              ${categories
                .map((cat) => {
                  const isAct = activeCat === cat;
                  const countText =
                    cat === 'all'
                      ? `${summary.unlocked}/${summary.total}`
                      : `${summary.byCategory[cat].unlocked}/${summary.byCategory[cat].total}`;
                  return `<button type="button" data-ach-cat="${cat}" class="h-7 px-2.5 rounded-[2px] text-xs font-semibold cursor-pointer inline-flex items-center gap-1.5 ${
                    isAct ? 'btn-cobalt' : 'btn-steel'
                  }" aria-pressed="${isAct}">
                    <span>${esc(achievementCategoryLabel(cat, state.lang))}</span>
                    <span class="font-mono text-[10px] opacity-80">${countText}</span>
                  </button>`;
                })
                .join('')}
            </div>
            <div class="inline-flex items-center gap-1 shrink-0">
              ${(
                [
                  { id: 'all', label: L('All', '全部', 'Alle', 'ทั้งหมด', 'Tất cả') },
                  { id: 'unlocked', label: L('Unlocked', '已解锁', 'Frei', 'ปลดล็อก', 'Đã mở') },
                  { id: 'locked', label: L('Locked', '未解锁', 'Offen', 'ล็อกอยู่', 'Chưa mở') },
                ] as const
              )
                .map((f) => {
                  const isAct = statusFilter === f.id;
                  return `<button type="button" data-ach-status="${f.id}" class="h-7 px-2 rounded-[2px] text-[11px] font-semibold cursor-pointer ${
                    isAct ? 'btn-amber' : 'btn-steel'
                  }" aria-pressed="${isAct}">${esc(f.label)}</button>`;
                })
                .join('')}
            </div>
          </div>

          <div id="ach-grid-scroll" class="flex-1 min-h-0 overflow-y-auto p-3.5">
            ${
              filtered.length === 0
                ? `<div class="h-full min-h-[200px] flex flex-col items-center justify-center text-center gap-2 text-xs text-[#8cb4de]">
                    <div>${esc(
                      L(
                        'No badges match the active filter.',
                        '当前筛选条件下没有匹配的成就徽章。',
                        'Keine Abzeichen entsprechen dem aktiven Filter.',
                        'ไม่พบเหรียญตราที่ตรงกับตัวกรองปัจจุบัน',
                        'Không có huy hiệu nào khớp bộ lọc đang chọn.'
                      )
                    )}</div>
                    <button id="ach-reset-filters-btn" type="button" class="btn-steel h-7 px-3 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(
                      L('Show All Badges', '显示全部徽章', 'Alle Abzeichen zeigen', 'แสดงเหรียญตราทั้งหมด', 'Hiện tất cả Huy hiệu')
                    )}</button>
                  </div>`
                : `<div class="grid grid-cols-2 sm:grid-cols-3 xl:grid-cols-4 gap-2.5">
                    ${filtered
                      .map((item) => {
                        const isSel = selected && item.def.id === selected.def.id;
                        return `
                          <button type="button" data-ach-select="${esc(item.def.id)}" aria-pressed="${Boolean(isSel)}" class="achievement-card tier-${item.def.tier} ${
                            item.unlocked ? 'unlocked' : 'locked'
                          } ${isSel ? 'selected' : ''} rounded-[4px] p-3 flex flex-col items-center text-center gap-1.5 cursor-pointer relative">
                            <span class="absolute top-1.5 left-1.5 px-1 py-px rounded-[2px] border text-[9px] font-mono font-bold uppercase leading-tight ${tierPillClass(item.def.tier)}">${esc(
                              achievementTierLabel(item.def.tier, state.lang)
                            )}</span>
                            ${
                              item.pinned
                                ? `<span class="absolute top-1.5 right-1.5 text-[11px] text-[#fbbf24]" aria-hidden="true" title="${esc(L('Pinned to Profile', '已置顶至档案', 'Ans Profil angepinnt', 'ปักหมุดบนโปรไฟล์แล้ว', 'Đã ghim lên Hồ sơ'))}">★</span>`
                                : item.unlocked
                                  ? `<span class="absolute top-1.5 right-1.5 text-[11px] text-[#5ef0a2]" aria-hidden="true">✓</span>`
                                  : ''
                            }
                            <div class="mt-2.5">${renderAchievementBadgeSvg(item.def, item.unlocked, 48, { lang: state.lang })}</div>
                            <div class="text-xs font-semibold leading-tight line-clamp-1 ${
                              item.unlocked ? 'text-white' : 'text-[#9ab8da]'
                            }">${esc(achievementName(item.def, state.lang))}</div>
                            ${
                              item.unlocked
                                ? `<div class="text-[10px] font-mono text-[#5ef0a2]">${esc(
                                    L('UNLOCKED ✓', '已解锁 ✓', 'FREIGESCHALTET ✓', 'ปลดล็อกแล้ว ✓', 'ĐÃ MỞ KHÓA ✓')
                                  )}</div>`
                                : `<div class="w-full space-y-1">
                                    <div class="h-1 w-full rounded-full bg-[#050e1e] overflow-hidden border border-[#52a0f2]/20">
                                      <div class="h-full bg-[#52a0f2]" style="width:${item.progressPct}%"></div>
                                    </div>
                                    <div class="text-[10px] font-mono text-[#84b2e0]">${esc(formatAchievementProgressText(item))}</div>
                                  </div>`
                            }
                          </button>
                        `;
                      })
                      .join('')}
                  </div>`
            }
          </div>
        </section>

        <!-- Right 4-col Inspector + Campaign Medals + Map Mastery Ledger -->
        <aside class="lg:col-span-4 floating-glass rounded-[4px] p-4 flex flex-col gap-3.5 min-h-[320px] lg:min-h-0 overflow-y-auto">
          ${
            selected
              ? `<div id="ach-inspector" class="space-y-3">
                  <div class="flex items-start gap-3">
                    <div class="${selected.unlocked ? 'achievement-badge-hero' : 'opacity-70'} shrink-0">
                      ${renderAchievementBadgeSvg(selected.def, selected.unlocked, 64, { lang: state.lang })}
                    </div>
                    <div class="min-w-0 flex-1 space-y-1">
                      <div class="flex flex-wrap items-center gap-1.5">
                        <span class="px-1.5 py-0.5 rounded-[2px] border text-[10px] font-mono font-bold uppercase ${tierPillClass(selected.def.tier)}">${esc(
                          achievementTierLabel(selected.def.tier, state.lang)
                        )}</span>
                        <span class="px-1.5 py-0.5 rounded-[2px] bg-[#0a1c36]/85 border border-[#52a0f2]/25 text-[10px] font-mono uppercase text-[#9cc6ee]">${esc(
                          achievementCategoryLabel(selected.def.category, state.lang)
                        )}</span>
                      </div>
                      <h2 class="text-base font-bold text-white leading-tight">${esc(achievementName(selected.def, state.lang))}</h2>
                      <p class="text-xs text-[#9ec4ea] leading-relaxed">${esc(achievementDesc(selected.def, state.lang))}</p>
                    </div>
                  </div>

                  <div class="recessed-panel rounded-[3px] p-2.5 space-y-1.5">
                    <div class="flex items-center justify-between gap-2 text-xs">
                      <span class="font-mono ${selected.unlocked ? 'text-[#5ef0a2] font-semibold' : 'text-[#9cc6ee]'}">${esc(
                        selected.unlocked
                          ? L('UNLOCKED ✓', '已解锁 ✓', 'FREIGESCHALTET ✓', 'ปลดล็อกแล้ว ✓', 'ĐÃ MỞ KHÓA ✓')
                          : L('IN PROGRESS', '进行中', 'IN ARBEIT', 'กำลังดำเนินการ', 'ĐANG TIẾN HÀNH')
                      )}</span>
                      <span class="font-mono text-[#cbe6ff]">${esc(formatAchievementProgressText(selected))}</span>
                    </div>
                    <div class="h-1.5 w-full rounded-full bg-[#040c1a] border border-[#52a0f2]/25 overflow-hidden">
                      <div class="h-full rounded-full ${
                        selected.unlocked
                          ? 'bg-gradient-to-r from-[#22c55e] to-[#6ee7b7]'
                          : 'bg-gradient-to-r from-[#1d6ee0] to-[#62c2ff]'
                      }" style="width:${selected.progressPct}%"></div>
                    </div>
                    ${
                      selected.unlocked && selected.unlockedAt
                        ? `<div class="text-[11px] text-[#7ca6d2]">${esc(
                            L(
                              `Earned ${formatUnlockDate(selected.unlockedAt)}`,
                              `解锁日期：${formatUnlockDate(selected.unlockedAt)}`,
                              `Erhalten am ${formatUnlockDate(selected.unlockedAt)}`,
                              `ได้รับเมื่อ ${formatUnlockDate(selected.unlockedAt)}`,
                              `Đạt được ngày ${formatUnlockDate(selected.unlockedAt)}`
                            )
                          )}</div>`
                        : ''
                    }
                  </div>

                  <div class="flex flex-wrap items-center gap-2">
                    ${(() => {
                      const pinnedLbl = L('★ Pinned (Unpin)', '★ 已置顶（取消）', '★ Angepinnt (Lösen)', '★ ปักหมุดแล้ว (เลิก)', '★ Đã ghim (Bỏ ghim)');
                      const pinLbl = L('Pin to Profile', '置顶到档案', 'Ans Profil pinnen', 'ปักหมุดบนโปรไฟล์', 'Ghim lên Hồ sơ');
                      const lockLbl = L('Unlock to Pin', '解锁后可置顶', 'Zum Pinnen freischalten', 'ปลดล็อกเพื่อปักหมุด', 'Mở khóa để ghim');
                      const pinSizeLbl = pickLongestLabel(pinnedLbl, pinLbl, lockLbl);
                      const activePinLbl = selected.pinned ? pinnedLbl : selected.unlocked ? pinLbl : lockLbl;
                      return `<button id="ach-pin-toggle-btn" type="button" ${!selected.unlocked ? 'disabled' : ''} aria-pressed="${selected.pinned}" data-size-label="${esc(pinSizeLbl)}" class="h-8 px-3 rounded-[2px] text-xs font-semibold uppercase whitespace-nowrap shrink-0 flex-1 min-w-[130px] stable-label-btn ${
                        selected.pinned
                          ? 'btn-amber cursor-pointer'
                          : selected.unlocked
                            ? 'btn-cobalt cursor-pointer'
                            : 'btn-steel opacity-45 cursor-not-allowed'
                      }"><span>${esc(activePinLbl)}</span></button>`;
                    })()}
                    <button id="ach-action-btn" type="button" data-action-target="${selected.def.actionTarget}" class="btn-steel h-8 px-3 rounded-[2px] text-xs font-semibold uppercase whitespace-nowrap shrink-0 cursor-pointer">${esc(
                      actionLabelForTarget(selected.def.actionTarget)
                    )}</button>
                  </div>
                </div>`
              : ''
          }

          <!-- Unified Campaign Medals Summary -->
          <div class="pt-3 border-t border-[#52a0f2]/20 space-y-2">
            <div class="flex items-center justify-between gap-2">
              <span class="text-[11px] font-bold uppercase tracking-wider text-[#9cc6ee]">${esc(
                L('Campaign Medals', '战役勋章进度', 'Kampagnen-Medaillen', 'เหรียญแคมเปญ', 'Huy chương Chiến dịch')
              )}</span>
              <button id="ach-open-campaign-btn" type="button" class="text-[11px] text-[#7ec6ff] hover:text-white cursor-pointer">${esc(
                L('Campaign →', '前往战役 →', 'Kampagne →', 'แคมเปญ →', 'Chiến dịch →')
              )}</button>
            </div>
            <div class="grid grid-cols-3 gap-1.5 text-center">
              <div class="recessed-panel rounded-[3px] px-2 py-1.5">
                <div class="text-[10px] uppercase text-[#7ca6d2]">${esc(L('Allied', '盟军', 'Alliierte', 'สัมพันธมิตร', 'Đồng Minh'))}</div>
                <div class="font-mono text-xs font-bold text-[#7cc8ff] mt-0.5">${summary.alliedCampaignClears} / 7</div>
              </div>
              <div class="recessed-panel rounded-[3px] px-2 py-1.5">
                <div class="text-[10px] uppercase text-[#7ca6d2]">${esc(L('Soviet', '苏军', 'Sowjets', 'โซเวียต', 'Xô Viết'))}</div>
                <div class="font-mono text-xs font-bold text-[#fca5a5] mt-0.5">${summary.sovietCampaignClears} / 7</div>
              </div>
              <div class="recessed-panel rounded-[3px] px-2 py-1.5">
                <div class="text-[10px] uppercase text-[#7ca6d2]">${esc(L('Brutal ★', '冷酷金星', 'Brutal ★', 'โหดเหี้ยม ★', 'Tàn khốc ★'))}</div>
                <div class="font-mono text-xs font-bold text-[#fde68a] mt-0.5">${summary.campaignBrutalCount}</div>
              </div>
            </div>
          </div>

          <!-- Map Mastery Ledger (Cross-Linked to Collection Maps) -->
          <div id="ach-map-mastery-list" class="pt-3 border-t border-[#52a0f2]/20 space-y-2 flex-1 min-h-0 flex flex-col">
            <div class="flex items-center justify-between gap-2">
              <span class="text-[11px] font-bold uppercase tracking-wider text-[#9cc6ee]">${esc(
                L(
                  `Map Mastery (${summary.masteredMapsCount})`,
                  `地图精通 (${summary.masteredMapsCount})`,
                  `Karten-Meisterschaft (${summary.masteredMapsCount})`,
                  `ความเชี่ยวชาญแผนที่ (${summary.masteredMapsCount})`,
                  `Tinh thông Bản đồ (${summary.masteredMapsCount})`
                )
              )}</span>
              <button id="ach-mastery-maps-btn" type="button" class="text-[11px] text-[#7ec6ff] hover:text-white cursor-pointer">${esc(
                L('All Maps →', '全部地图 →', 'Alle Karten →', 'แผนที่ทั้งหมด →', 'Tất cả bản đồ →')
              )}</button>
            </div>
            ${
              masteredMaps.length === 0
                ? `<div class="recessed-panel rounded-[3px] p-3 text-xs text-[#8cb4de] space-y-2">
                    <p class="leading-relaxed">${esc(
                      L(
                        'Win Skirmish matches to stamp Mastery Stars and Chrono Blitz pips directly onto your Collection map cards.',
                        '赢得遭遇战后，对应地图卡片将自动点亮精通星标与闪电突袭徽记。',
                        'Gewinne Gefechte, um Meisterschaftssterne & Chrono-Blitz-Abzeichen direkt auf deinen Karten anzuzeigen.',
                        'ชนะศึกประลองเพื่อประทับดาวความเชี่ยวชาญและสัญลักษณ์สายฟ้าแลบบนการ์ดแผนที่ในคอลเลกชัน',
                        'Thắng trận Giao tranh để khắc Sao Tinh thông & biểu tượng Đột kích ngay trên thẻ bản đồ.'
                      )
                    )}</p>
                    <button id="ach-empty-skirmish-btn" type="button" class="btn-cobalt h-7 px-3 rounded-[2px] text-[11px] font-semibold uppercase cursor-pointer">${esc(
                      L('Play Skirmish', '开始遭遇战', 'Gefecht starten', 'เริ่มศึกประลอง', 'Chơi Giao tranh')
                    )}</button>
                  </div>`
                : `<div class="space-y-1.5">
                    ${masteredMaps
                      .slice(0, 8)
                      .map(
                        (m) => `
                      <div class="recessed-panel rounded-[3px] px-2.5 py-2 flex items-center justify-between gap-2 text-xs">
                        <div class="min-w-0 flex-1">
                          <div class="flex items-center gap-1.5 min-w-0">
                            <span class="font-semibold text-white truncate" title="${esc(m.displayName)}">${esc(m.displayName)}</span>
                            ${renderMapMasteryPipsHtml(m, state.lang)}
                          </div>
                          <div class="text-[10px] font-mono text-[#7ca6d2] mt-0.5">
                            ${esc(
                              L(
                                `${m.wins} ${m.wins === 1 ? 'win' : 'wins'}${m.bestWinSec ? ` · Best ${formatMasteryDuration(m.bestWinSec)}` : ''}`,
                                `${m.wins} 胜${m.bestWinSec ? ` · 最快 ${formatMasteryDuration(m.bestWinSec)}` : ''}`,
                                `${m.wins} ${m.wins === 1 ? 'Sieg' : 'Siege'}${m.bestWinSec ? ` · Best ${formatMasteryDuration(m.bestWinSec)}` : ''}`,
                                `ชนะ ${m.wins} ครั้ง${m.bestWinSec ? ` · เร็วสุด ${formatMasteryDuration(m.bestWinSec)}` : ''}`,
                                `${m.wins} thắng${m.bestWinSec ? ` · Nhanh nhất ${formatMasteryDuration(m.bestWinSec)}` : ''}`
                              )
                            )}
                          </div>
                        </div>
                        <button type="button" data-ach-play-map="${esc(m.key)}" class="btn-steel h-6 px-2 rounded-[2px] text-[11px] font-semibold uppercase cursor-pointer shrink-0">${esc(
                          L('Play', '游玩', 'Spielen', 'เล่น', 'Chơi')
                        )}</button>
                      </div>`
                      )
                      .join('')}
                    ${
                      masteredMaps.length > 8
                        ? `<div class="text-[11px] font-mono text-[#7ca6d2] text-center pt-0.5">+${masteredMaps.length - 8} ${esc(
                            L('more mastered maps', '张更多精通地图', 'weitere gemeisterte Karten', 'แผนที่เพิ่มเติม', 'bản đồ tinh thông khác')
                          )}</div>`
                        : ''
                    }
                  </div>`
            }
          </div>
        </aside>
      </div>
    </div>
  `;

  const gridScroll = document.getElementById('ach-grid-scroll');
  if (gridScroll && prevScrollTop > 0) {
    gridScroll.scrollTop = prevScrollTop;
  }

  document.getElementById('ach-open-maps-btn')?.addEventListener('click', () => setSubTab('maps'));
  document.getElementById('ach-mastery-maps-btn')?.addEventListener('click', () => setSubTab('maps'));
  document.getElementById('ach-open-profile-btn')?.addEventListener('click', () => {
    setTopSection('multiplayer', 'profile');
  });
  document.getElementById('ach-open-campaign-btn')?.addEventListener('click', () => {
    setTopSection('campaign', 'campaign');
  });
  document.getElementById('ach-empty-skirmish-btn')?.addEventListener('click', () => {
    setTopSection('skirmish', 'skirmish');
  });
  document.getElementById('ach-reset-filters-btn')?.addEventListener('click', () => {
    state.achievements.category = 'all';
    state.achievements.statusFilter = 'all';
    renderAll();
  });

  stage.querySelectorAll<HTMLButtonElement>('[data-ach-cat]').forEach((btn) => {
    btn.onclick = () => {
      state.achievements.category = (btn.dataset.achCat as AchievementCategory) || 'all';
      renderAll();
    };
  });

  stage.querySelectorAll<HTMLButtonElement>('[data-ach-status]').forEach((btn) => {
    btn.onclick = () => {
      state.achievements.statusFilter =
        (btn.dataset.achStatus as 'all' | 'unlocked' | 'locked') || 'all';
      renderAll();
    };
  });

  stage.querySelectorAll<HTMLButtonElement>('[data-ach-select]').forEach((btn) => {
    btn.onclick = () => {
      if (btn.dataset.achSelect) {
        state.achievements.selectedId = btn.dataset.achSelect;
        renderAll();
      }
    };
  });

  const unlockedIdSet = new Set(items.filter((i) => i.unlocked).map((i) => i.def.id));
  const shouldPersistPinForBadge = (badgeId: string): boolean => {
    const match = items.find((i) => i.def.id === badgeId);
    if (!match) return false;
    return isLiveOnline() || match.def.category !== 'multiplayer';
  };

  stage.querySelectorAll<HTMLButtonElement>('[data-ach-unpin]').forEach((btn) => {
    btn.onclick = () => {
      const id = btn.dataset.achUnpin;
      if (!id) return;
      const res = togglePinnedAchievement(state.achievements.record, id, true, unlockedIdSet, {
        persist: shouldPersistPinForBadge(id),
      });
      state.achievements.record = res.record;
      renderAll();
    };
  });

  document.getElementById('ach-pin-toggle-btn')?.addEventListener('click', () => {
    if (!selected) return;
    const res = togglePinnedAchievement(
      state.achievements.record,
      selected.def.id,
      selected.unlocked,
      unlockedIdSet,
      { persist: shouldPersistPinForBadge(selected.def.id) }
    );
    state.achievements.record = res.record;
    if (res.status === 'full') {
      showToast(
        L(
          `Profile Showcase is full (${MAX_PINNED_BADGES}/${MAX_PINNED_BADGES}) — unpin a badge first.`,
          `档案展示位已满（${MAX_PINNED_BADGES}/${MAX_PINNED_BADGES}），请先取消一枚已置顶徽章。`,
          `Profil-Schaukasten ist voll (${MAX_PINNED_BADGES}/${MAX_PINNED_BADGES}) — löse zuerst ein Abzeichen.`,
          `ช่องโชว์เคสโปรไฟล์เต็มแล้ว (${MAX_PINNED_BADGES}/${MAX_PINNED_BADGES}) — กรุณาเลิกปักหมุดเหรียญเดิมก่อน`,
          `Ô trưng bày Hồ sơ đã đầy (${MAX_PINNED_BADGES}/${MAX_PINNED_BADGES}) — hãy bỏ ghim một huy hiệu trước.`
        ),
        'info'
      );
      return;
    }
    renderAll();
  });

  document.getElementById('ach-action-btn')?.addEventListener('click', (ev) => {
    const target = (ev.currentTarget as HTMLButtonElement).dataset
      .actionTarget as AchievementActionTarget | undefined;
    if (target) runActionTarget(target);
  });

  stage.querySelectorAll<HTMLButtonElement>('[data-ach-play-map]').forEach((btn) => {
    btn.onclick = () => {
      if (btn.dataset.achPlayMap) openMasteredMapInLauncher(btn.dataset.achPlayMap);
    };
  });
}

