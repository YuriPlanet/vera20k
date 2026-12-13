import type { EngineExitEvent, LocalReplayEntry } from '../backend/tauriBridge';
import { I18N, pickLang, type UiLang } from '../i18n/translations';
import {
  achievementName,
  achievementTierLabel,
  renderAchievementBadgeSvg,
  type EvaluatedAchievement,
} from './achievementBadges';

export interface LastLaunchMeta {
  mode: 'skirmish' | 'campaign';
  expectedRulesDigest?: string | null;
  mapPath?: string;
  mapName?: string;
  modFolder: string | null;
  campaignScenario?: string;
  campaignDifficulty?: number;
  gameSpeed?: number;
  offlineCheats?: boolean;
  enemyAiCount?: number;
  enemyBrutalCount?: number;
  superweapons?: boolean;
  startedEpochMs: number;
}

export interface PostMatchContext {
  lang: UiLang;
  isTauri: boolean;
  veraBin: string | null;
  veraDataDir: string | null;
  versionStr: string | null;
  rulesDigest: string | null;
  openModal: (html: string) => HTMLElement;
  closeModal: () => void;
  showToast: (msg: string, tone?: 'info' | 'success' | 'warning') => void;
  onWatchReplay: (replayPath: string) => void;
  onRematch: (meta: LastLaunchMeta) => void;
  onOpenFolder: (path: string, createDir?: boolean) => Promise<void>;
  onExportDiagZip: (ev: EngineExitEvent) => Promise<{ zipPath: string; fileCount: number; sizeBytes: number } | null>;
  onOpenBadges?: (badgeId?: string) => void;
}

function esc(s: string): string {
  return String(s)
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

function formatDuration(secs: number): string {
  if (!Number.isFinite(secs) || secs <= 0) return '—';
  const total = Math.round(secs);
  const mins = Math.floor(total / 60);
  const rem = total % 60;
  return mins > 0 ? `${mins}m ${String(rem).padStart(2, '0')}s` : `${rem}s`;
}

export function openPostMatchModal(
  ev: EngineExitEvent,
  meta: LastLaunchMeta | null,
  latestReplay: LocalReplayEntry | null,
  ctx: PostMatchContext,
  unlockedBadges: readonly EvaluatedAchievement[] = []
): void {
  const L = <T>(en: T, zhStr: T, de: T, th?: T, vi?: T): T => pickLang(ctx.lang, en, zhStr, de, th, vi);
  const isWin = ev.result === 'won';
  const isLoss = ev.result === 'lost';
  const isDraw = ev.result === 'draw';

  const badgeLabel = isWin
    ? L('VICTORY', '胜利 · VICTORY', 'SIEG', 'ชนะ · VICTORY', 'CHIẾN THẮNG')
    : isLoss
      ? L('DEFEAT', '失利 · DEFEAT', 'NIEDERLAGE', 'แพ้ · DEFEAT', 'THẤT BẠI')
      : isDraw
        ? L('DRAW', '平局 · DRAW', 'UNENTSCHIEDEN', 'เสมอ · DRAW', 'HÒA')
        : L('MATCH ENDED', '对局结束', 'MATCH BEENDET', 'จบแมตช์', 'KẾT THÚC TRẬN');

  const headerAccent = isWin
    ? 'border-[#36e388]/45 bg-[#082217]/90 text-[#6ee7b7]'
    : isLoss
      ? 'border-[#f87171]/40 bg-[#200b11]/90 text-[#fca5a5]'
      : 'border-[#52a0f2]/40 bg-[#08162c]/90 text-[#9ed0ff]';

  const mapTitle = meta?.mapName || meta?.campaignScenario || ev.label;
  const modLabel =
    meta?.modFolder ||
    L("Retail Yuri's Revenge", '官方原版尤里的复仇', 'Original Yuris Rache', "Yuri's Revenge ต้นฉบับ", "Yuri's Revenge Gốc");
  const durationLabel = formatDuration(ev.durationSeconds);

  const root = ctx.openModal(`
    <div class="glass-modal rounded-[4px] w-[min(94vw,560px)] max-h-[88vh] flex flex-col overflow-hidden">
      <div class="shrink-0 px-5 py-4 border-b ${headerAccent} flex items-center justify-between gap-3">
        <div>
          <div class="text-base font-bold uppercase tracking-[0.16em]">${esc(badgeLabel)}</div>
          <div class="text-xs font-mono opacity-85 mt-0.5">${esc(ev.label)}</div>
        </div>
        <button id="pm-close" class="opacity-75 hover:opacity-100 hover:text-white cursor-pointer">✕</button>
      </div>

      <div class="p-5 space-y-4 text-xs overflow-y-auto min-h-0">
        <div class="grid grid-cols-2 gap-2.5">
          <div class="recessed-panel rounded-[2px] p-3">
            <div class="text-[11px] uppercase text-[#7ca6d2]">${esc(L('Duration', '对局时长', 'Dauer', 'ระยะเวลา', 'Thời lượng'))}</div>
            <div class="text-sm font-mono font-bold text-white mt-0.5">${esc(durationLabel)}</div>
          </div>
          <div class="recessed-panel rounded-[2px] p-3">
            <div class="text-[11px] uppercase text-[#7ca6d2]">${esc(L('Frames', '仿真帧数', 'Frames', 'จำนวนเฟรม', 'Số khung hình'))}</div>
            <div class="text-sm font-mono font-bold text-white mt-0.5">${ev.frames > 0 ? ev.frames.toLocaleString() : '—'}</div>
          </div>
          <div class="recessed-panel rounded-[2px] p-3">
            <div class="text-[11px] uppercase text-[#7ca6d2]">${esc(L('Map / Mission', '地图 / 关卡', 'Karte / Mission', 'แผนที่ / ภารกิจ', 'Bản đồ / Nhiệm vụ'))}</div>
            <div class="text-xs font-semibold text-white truncate mt-0.5" title="${esc(mapTitle)}">${esc(mapTitle)}</div>
          </div>
          <div class="recessed-panel rounded-[2px] p-3">
            <div class="text-[11px] uppercase text-[#7ca6d2]">${esc(L('Mod Profile', '模组环境', 'Mod-Profil', 'โปรไฟล์ม็อด', 'Cấu hình Mod'))}</div>
            <div class="text-xs font-semibold text-[#9fd0ff] truncate mt-0.5" title="${esc(modLabel)}">${esc(modLabel)}</div>
          </div>
        </div>

        ${
          unlockedBadges.length > 0
            ? `<div class="recessed-panel rounded-[2px] px-3 py-2.5 border border-[#fbbf24]/50 bg-[#1c1507]/75 space-y-2">
                <div class="flex items-center justify-between gap-2">
                  <span class="text-[11px] text-[#fde68a] font-bold uppercase tracking-wider">★ ${esc(
                    unlockedBadges.length === 1
                      ? L('Achievement Badge Unlocked', '解锁成就徽章', 'Abzeichen freigeschaltet', 'ปลดล็อกเหรียญตราแล้ว', 'Đã Mở Khóa Huy Hiệu')
                      : L(
                          `${unlockedBadges.length} Achievement Badges Unlocked`,
                          `解锁 ${unlockedBadges.length} 枚成就徽章`,
                          `${unlockedBadges.length} Abzeichen freigeschaltet`,
                          `ปลดล็อกเหรียญตรา ${unlockedBadges.length} รายการ`,
                          `Đã mở khóa ${unlockedBadges.length} Huy hiệu`
                        )
                  )}</span>
                  ${
                    ctx.onOpenBadges
                      ? `<button id="pm-view-badges" type="button" class="text-[11px] font-semibold text-[#fcd34d] hover:text-white cursor-pointer">${esc(
                          L('Collection →', '前往典藏 →', 'Sammlung →', 'ไปที่คอลเลกชัน →', 'Bộ sưu tập →')
                        )}</button>`
                      : ''
                  }
                </div>
                <div class="flex flex-wrap gap-2">
                  ${unlockedBadges
                    .slice(0, 4)
                    .map(
                      (b) => `
                    <div class="inline-flex items-center gap-2 px-2 py-1 rounded-[2px] bg-[#081529]/85 border border-[#fbbf24]/35">
                      ${renderAchievementBadgeSvg(b.def, true, 26, { lang: ctx.lang })}
                      <div class="leading-tight">
                        <div class="text-xs font-semibold text-white">${esc(achievementName(b.def, ctx.lang))}</div>
                        <div class="text-[10px] font-mono uppercase text-[#fcd34d]">${esc(achievementTierLabel(b.def.tier, ctx.lang))}</div>
                      </div>
                    </div>`
                    )
                    .join('')}
                  ${
                    unlockedBadges.length > 4
                      ? `<div class="inline-flex items-center px-2.5 py-1 rounded-[2px] bg-[#081529]/85 border border-[#fbbf24]/35 text-[11px] font-mono font-semibold text-[#fde68a]">+${unlockedBadges.length - 4} ${esc(
                          L('more', '项更多', 'weitere', 'เพิ่มเติม', 'nữa')
                        )}</div>`
                      : ''
                  }
                </div>
              </div>`
            : ''
        }

        ${
          latestReplay
            ? `<div class="recessed-panel rounded-[2px] px-3 py-2.5 flex items-center justify-between gap-2 border border-[#36e388]/30">
                <div class="min-w-0">
                  <div class="text-[11px] text-[#5ef0a2] font-semibold uppercase">${esc(L('Latest Replay Ready', '已检测到本局最新录像', 'Neuestes Replay bereit', 'รีเพลย์ล่าสุดพร้อมแล้ว', 'Bản phát lại mới nhất sẵn sàng'))}</div>
                  <div class="font-mono text-[11px] text-[#b8d8f8] truncate mt-0.5">${esc(latestReplay.filename)}</div>
                </div>
                <button id="pm-watch-replay" class="btn-cobalt h-7 px-3 rounded-[2px] font-bold uppercase cursor-pointer shrink-0">${esc(
                  L('Watch Replay', '回放录像', 'Replay ansehen', 'ดูรีเพลย์', 'Xem phát lại')
                )}</button>
              </div>`
            : ''
        }

        <div class="flex flex-wrap items-center justify-between gap-2 pt-2 border-t border-[#52a0f2]/25">
          <div class="flex items-center gap-2">
            ${
              meta
                ? `<button id="pm-rematch" class="btn-amber h-8 px-4 rounded-[2px] font-bold uppercase cursor-pointer">${esc(
                    L('Play Again', '再来一局', 'Nochmal spielen', 'เล่นอีกครั้ง', 'Chơi lại')
                  )}</button>`
                : ''
            }
            ${
              ctx.isTauri && ev.runDir
                ? `<button id="pm-open-dir" class="btn-steel h-8 px-3 rounded-[2px] cursor-pointer">${esc(
                    L('Open Run Folder', '打开运行目录', 'Ordner öffnen', 'เปิดโฟลเดอร์การทำงาน', 'Mở thư mục chạy')
                  )}</button>`
                : ''
            }
          </div>
          <button id="pm-ok" class="btn-steel h-8 px-4 rounded-[2px] uppercase font-semibold cursor-pointer">${esc(
            L('Close', '关闭', 'Schließen', 'ปิด', 'Đóng')
          )}</button>
        </div>
      </div>
    </div>
  `);

  root.querySelector('#pm-close')?.addEventListener('click', ctx.closeModal);
  root.querySelector('#pm-ok')?.addEventListener('click', ctx.closeModal);
  root.querySelector('#pm-watch-replay')?.addEventListener('click', () => {
    if (!latestReplay) return;
    ctx.closeModal();
    ctx.onWatchReplay(latestReplay.path);
  });
  root.querySelector('#pm-rematch')?.addEventListener('click', () => {
    if (!meta) return;
    ctx.closeModal();
    ctx.onRematch(meta);
  });
  root.querySelector('#pm-open-dir')?.addEventListener('click', () => {
    void ctx.onOpenFolder(ev.runDir, false);
  });
  root.querySelector('#pm-view-badges')?.addEventListener('click', () => {
    ctx.closeModal();
    ctx.onOpenBadges?.(unlockedBadges[0]?.def.id);
  });
}

export function openEnhancedExitDiagModal(
  ev: EngineExitEvent,
  ctx: PostMatchContext,
  skirmishRefresh?: Promise<boolean>
): void {
  const eu = I18N[ctx.lang].engineUi;
  const exitLabel = skirmishRefresh ? ev.label
    : `${ev.label} · exit ${ev.exitCode}${ev.failure ? ` · ${ev.failure}` : ''}`;
  const L = <T>(en: T, zhStr: T, de: T, th?: T, vi?: T): T => pickLang(ctx.lang, en, zhStr, de, th, vi);
  const changedFiles = ev.rulesParts?.files?.filter((f) => f.changed) || [];

  const diagText = [
    `VERA20k Diagnostics Report`,
    `Label: ${ev.label}`,
    `Mode: ${ev.mode} | Exit Code: ${ev.exitCode} | Result: ${ev.result}${ev.failure ? ` (${ev.failure})` : ''}`,
    `Engine Version: ${ctx.versionStr || 'unknown'}`,
    `Rules Digest: ${ctx.rulesDigest || 'unknown'}`,
    `Run Dir: ${ev.runDir}`,
    `Reason: ${ev.reason || `Process exited with code ${ev.exitCode}`}`,
    changedFiles.length > 0
      ? `Changed Rules:\n${changedFiles.map((f) => `  - ${f.name} (${f.source})`).join('\n')}`
      : '',
    ev.logTail ? `\n--- Log Tail ---\n${ev.logTail}` : '',
  ]
    .filter(Boolean)
    .join('\n');

  const root = ctx.openModal(`
    <div class="glass-modal rounded-[4px] w-[min(94vw,780px)] max-h-[88vh] flex flex-col overflow-hidden">
      <div class="px-5 py-3.5 border-b border-[#f87171]/35 bg-[#1a0a10]/85 flex items-center justify-between">
        <div>
          <h2 class="font-bold text-sm uppercase tracking-wider text-[#fecaca]">${esc(
            skirmishRefresh ? eu.skirmishRulesMismatch : eu.exitDiagTitle
          )}</h2>
          <p class="text-xs font-mono text-[#fca5a5] mt-0.5">${esc(exitLabel)}</p>
        </div>
        <button id="diag-close" class="text-[#fca5a5] hover:text-white cursor-pointer">✕</button>
      </div>
      <div class="p-5 space-y-3.5 overflow-y-auto text-xs">
        ${skirmishRefresh ? `
          <p id="diag-rules-status" role="status" class="text-sm text-white">${esc(eu.skirmishRulesRefreshing)}</p>
          <details class="space-y-3.5">
            <summary class="cursor-pointer text-[#94bce6]">${esc(eu.exitDiagTitle)}</summary>` : ''}
        <div class="recessed-panel rounded-[2px] p-3">
          <div class="text-[#94bce6] uppercase font-semibold mb-1">${esc(L('Engine Exit Reason', '引擎返回原因', 'Engine-Beendigungsgrund', 'สาเหตุการปิดของเอนจิน', 'Nguyên nhân thoát Engine'))}</div>
          <div class="font-mono text-white break-words">${esc(ev.reason || `Process exited with code ${ev.exitCode}`)}</div>
        </div>
        ${
          changedFiles.length > 0
            ? `<div class="recessed-panel rounded-[2px] p-3 space-y-1.5">
                <div class="text-[#fbbf24] uppercase font-semibold">${esc(L('Modified Rules Files', '规则文件变动 (rules_parts)', 'Geänderte Regeldateien', 'ไฟล์กฎที่ถูกแก้ไข', 'Các tệp luật đã sửa đổi'))}</div>
                ${changedFiles
                  .map(
                    (f) =>
                      `<div class="font-mono text-[#fde68a]">${esc(f.name)} (${esc(f.source)})${
                        f.sections?.length ? ` — ${esc(f.sections.slice(0, 8).join(', '))}` : ''
                      }</div>`
                  )
                  .join('')}
              </div>`
            : ''
        }
        ${
          ev.logTail
            ? `<div>
                <div class="text-[#94bce6] uppercase font-semibold mb-1">${esc(L('Latest Engine Log Tail', '最新引擎日志', 'Aktuelles Engine-Protokoll', 'บันทึกการทำงานเอนจินล่าสุด', 'Nhật ký Engine gần nhất'))}</div>
                <pre class="p-3 rounded-[2px] bg-[#030812]/90 border border-[#52a0f2]/30 font-mono text-[11px] text-[#b4d6f8] overflow-x-auto max-h-60 leading-relaxed select-text">${esc(ev.logTail)}</pre>
              </div>`
            : ''
        }
        ${skirmishRefresh ? '</details>' : ''}
        <div id="diag-export-result" class="hidden recessed-panel rounded-[2px] px-3 py-2 text-[11px] text-[#6ee7b7] flex items-center justify-between gap-2"></div>
        <div class="flex flex-wrap items-center justify-between gap-2 pt-2 border-t border-[#52a0f2]/25">
          <div class="flex flex-wrap items-center gap-2">
            <button id="diag-copy" class="btn-steel h-8 px-3 rounded-[2px] font-semibold cursor-pointer">${esc(
              L('Copy Diagnostics', '复制诊断文本', 'Diagnose kopieren', 'คัดลอกข้อมูลวินิจฉัย', 'Sao chép chẩn đoán')
            )}</button>
            ${
              ctx.isTauri
                ? `<button id="diag-export-zip" class="btn-cobalt h-8 px-3.5 rounded-[2px] font-semibold cursor-pointer">${esc(
                    L('Export Diagnostics (.zip)', '导出诊断包 (.zip)', 'Diagnose exportieren (.zip)', 'ส่งออกข้อมูลวินิจฉัย (.zip)', 'Xuất gói chẩn đoán (.zip)')
                  )}</button>`
                : ''
            }
            ${
              ctx.isTauri && (ev.runDir || ctx.veraDataDir)
                ? `<button id="diag-open-dir" class="btn-steel h-8 px-3 rounded-[2px] cursor-pointer">${esc(
                    L('Open Logs Folder', '打开日志目录', 'Log-Ordner öffnen', 'เปิดโฟลเดอร์บันทึก', 'Mở thư mục nhật ký')
                  )}</button>`
                : ''
            }
          </div>
          <button id="diag-ok" class="btn-steel h-8 px-5 rounded-[2px] uppercase font-semibold cursor-pointer">${esc(
            L('Close', '关闭', 'Schließen', 'ปิด', 'Đóng')
          )}</button>
        </div>
      </div>
    </div>
  `);

  const status = root.querySelector('#diag-rules-status');
  if (status && skirmishRefresh) {
    void skirmishRefresh.then((ready) => {
      status.textContent = ready ? eu.skirmishRulesRefreshed : eu.skirmishRulesRefreshFailed;
    });
  }
  root.querySelector('#diag-close')?.addEventListener('click', ctx.closeModal);
  root.querySelector('#diag-ok')?.addEventListener('click', ctx.closeModal);

  root.querySelector('#diag-copy')?.addEventListener('click', async () => {
    const copiedMsg = L(
      'Copied diagnostics report to clipboard',
      '已复制诊断报告到剪贴板',
      'Diagnosebericht in die Zwischenablage kopiert',
      'คัดลอกรายงานวินิจฉัยไปยังคลิปบอร์ดแล้ว',
      'Đã sao chép báo cáo chẩn đoán vào bộ nhớ tạm'
    );
    try {
      await navigator.clipboard.writeText(diagText);
      ctx.showToast(copiedMsg, 'success');
    } catch {
      const ta = document.createElement('textarea');
      ta.value = diagText;
      document.body.appendChild(ta);
      ta.select();
      document.execCommand('copy');
      ta.remove();
      ctx.showToast(copiedMsg, 'success');
    }
  });

  root.querySelector('#diag-open-dir')?.addEventListener('click', () => {
    const target = ev.runDir || ctx.veraDataDir;
    if (target) void ctx.onOpenFolder(target, false);
  });

  root.querySelector('#diag-export-zip')?.addEventListener('click', async () => {
    const btn = root.querySelector('#diag-export-zip') as HTMLButtonElement | null;
    if (btn) btn.disabled = true;
    try {
      const res = await ctx.onExportDiagZip(ev);
      if (res) {
        ctx.showToast(
          L(
            `Diagnostics ZIP saved (${res.fileCount} files)`,
            `诊断包已保存 (${res.fileCount} 个文件)`,
            `Diagnose-ZIP gespeichert (${res.fileCount} Dateien)`,
            `บันทึกไฟล์ ZIP วินิจฉัยแล้ว (${res.fileCount} ไฟล์)`,
            `Đã lưu gói ZIP chẩn đoán (${res.fileCount} tệp)`
          ),
          'success'
        );
        const box = root.querySelector('#diag-export-result') as HTMLElement | null;
        if (box) {
          box.classList.remove('hidden');
          box.innerHTML = `
            <span class="font-mono truncate">${esc(res.zipPath)}</span>
            <button id="diag-reveal-zip" class="btn-steel h-6 px-2.5 rounded-[2px] text-[11px] shrink-0 cursor-pointer">${esc(
              L('Reveal', '在文件夹中显示', 'Im Ordner zeigen', 'แสดงในโฟลเดอร์', 'Hiện trong thư mục')
            )}</button>
          `;
          box.querySelector('#diag-reveal-zip')?.addEventListener('click', () => {
            void ctx.onOpenFolder(res.zipPath, false);
          });
        }
      }
    } catch (err) {
      ctx.showToast(String(err), 'warning');
    } finally {
      if (btn) btn.disabled = false;
    }
  });
}
