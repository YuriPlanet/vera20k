import { describe, expect, it } from 'vitest';
import {
  LAUNCHER_RANK_TIERS,
  RANK_BADGES,
  badgeFromIndex,
  badgeFromOs,
  badgeFromWolPoints,
  badgeIndexFromOs,
  computeLauncherRankProgress,
  computeRankProgress,
  launcherTierFromBadge,
  launcherTierFromOs,
  launcherTierThresholdLabel,
  rankBadgeLabel,
  rankBadgeThresholdLabel,
  renderRankBadgeSvg,
  resolveRankBadge,
} from '../features/rankBadges';

describe('canonical VERA20k / Yuri\'s Revenge rank badges', () => {
  it('defines the exact 10 gamemd/wol_lobby.rs ranks in ascending order without Captain', () => {
    expect(RANK_BADGES).toHaveLength(10);
    expect(RANK_BADGES.map((b) => b.nameEn)).toEqual([
      'Private',
      'Corporal',
      'Sergeant',
      'Lieutenant',
      'Major',
      'Colonel',
      'Brigadier General',
      'General',
      'Five-Star General',
      'Commander in Chief',
    ]);
    expect(RANK_BADGES.map((b) => b.pcx)).toEqual([
      'private.pcx',
      'corporal.pcx',
      'sergeant.pcx',
      'lieutena.pcx',
      'major.pcx',
      'colonel.pcx',
      'briggenr.pcx',
      'general.pcx',
      'stargen.pcx',
      'comchief.pcx',
    ]);
    expect(RANK_BADGES.map((b) => b.nameZh)).toEqual([
      '列兵',
      '下士',
      '中士',
      '中尉',
      '少校',
      '上校',
      '准将',
      '上将',
      '五星上将',
      '总司令',
    ]);
    expect(RANK_BADGES.map((b) => b.nameDe)).toEqual([
      'Rekrut',
      'Gefreiter',
      'Feldwebel',
      'Leutnant',
      'Major',
      'Oberst',
      'Brigadegeneral',
      'General',
      'Fünf-Sterne-General',
      'Oberbefehlshaber',
    ]);
    expect(RANK_BADGES.map((b) => b.nameTh)).toEqual([
      'พลทหาร',
      'สิบโท',
      'สิบเอก',
      'ร้อยโท',
      'พันตรี',
      'พันเอก',
      'พลจัตวา',
      'พลเอก',
      'นายพลห้าดาว',
      'ผู้บัญชาการสูงสุด',
    ]);
    expect(RANK_BADGES.map((b) => b.nameVi)).toEqual([
      'Binh Nhì',
      'Hạ Sĩ',
      'Trung Sĩ',
      'Trung Úy',
      'Thiếu Tá',
      'Đại Tá',
      'Chuẩn Tướng',
      'Tướng',
      'Thống Tướng',
      'Tổng Tư Lệnh',
    ]);
  });

  it('maps WOL high_scores points strictly according to gamemd 0x00783B80 thresholds', () => {
    expect(badgeFromWolPoints(0).index).toBe(0);
    expect(badgeFromWolPoints(31).index).toBe(0);
    expect(badgeFromWolPoints(32).index).toBe(1);
    expect(badgeFromWolPoints(60).index).toBe(1);
    expect(badgeFromWolPoints(61).index).toBe(2);
    expect(badgeFromWolPoints(80).index).toBe(2);
    expect(badgeFromWolPoints(81).index).toBe(3);
    expect(badgeFromWolPoints(150).index).toBe(3);
    expect(badgeFromWolPoints(151).index).toBe(4);
    expect(badgeFromWolPoints(250).index).toBe(4);
    expect(badgeFromWolPoints(251).index).toBe(5); // Pre-season VERA20k Colonel default
    expect(badgeFromWolPoints(500).index).toBe(5);
    expect(badgeFromWolPoints(501).index).toBe(6);
    expect(badgeFromWolPoints(1000).index).toBe(6);
    expect(badgeFromWolPoints(1001).index).toBe(7);
    expect(badgeFromWolPoints(1500).index).toBe(7);
    expect(badgeFromWolPoints(1501).index).toBe(8);
    expect(badgeFromWolPoints(2000).index).toBe(8);
    expect(badgeFromWolPoints(2001).index).toBe(9);
    expect(badgeFromWolPoints(9999).index).toBe(9);
  });

  it('maps OpenSkill rating and Season #1 according to lobby-protocol.md', () => {
    expect(badgeIndexFromOs(0)).toBe(0);
    expect(badgeIndexFromOs(17.99)).toBe(0);
    expect(badgeIndexFromOs(18.0)).toBe(1);
    expect(badgeIndexFromOs(21.99)).toBe(1);
    expect(badgeIndexFromOs(22.0)).toBe(2);
    expect(badgeIndexFromOs(26.0)).toBe(3);
    expect(badgeIndexFromOs(30.0)).toBe(4);
    expect(badgeIndexFromOs(34.0)).toBe(5);
    expect(badgeIndexFromOs(38.0)).toBe(6);
    expect(badgeIndexFromOs(42.0)).toBe(7);
    expect(badgeIndexFromOs(45.99, 1)).toBe(7); // Rank #1 below OS 46 is NOT Commander in Chief
    expect(badgeIndexFromOs(46.0, 2)).toBe(8);
    expect(badgeIndexFromOs(52.3, 2)).toBe(8);
    expect(badgeIndexFromOs(46.0, 1)).toBe(9);
    expect(badgeFromOs(34.8, 12).nameEn).toBe('Colonel');
  });

  it('normalizes indices, names, short aliases, PCX files, and legacy Captain safely', () => {
    expect(badgeFromIndex(-5).index).toBe(0);
    expect(badgeFromIndex(99).index).toBe(9);
    expect(resolveRankBadge(6).nameEn).toBe('Brigadier General');
    expect(resolveRankBadge('Brigadier').index).toBe(6);
    expect(resolveRankBadge('Commander-in-Chief').index).toBe(9);
    expect(resolveRankBadge('comchief.pcx').index).toBe(9);
    expect(resolveRankBadge('五星上将').index).toBe(8);
    expect(resolveRankBadge('Oberst').index).toBe(5);
    expect(resolveRankBadge('Fünf-Sterne-General').index).toBe(8);
    expect(resolveRankBadge('Oberbefehlshaber').index).toBe(9);
    expect(resolveRankBadge('ผู้บัญชาการสูงสุด').index).toBe(9);
    expect(resolveRankBadge('Tổng Tư Lệnh').index).toBe(9);
    // Verify all 10 Thai and all 10 Vietnamese rank labels resolve back to their exact tier index
    for (const badge of RANK_BADGES) {
      expect(resolveRankBadge(badge.nameTh).index).toBe(badge.index);
      expect(resolveRankBadge(badge.nameVi).index).toBe(badge.index);
    }
    expect(resolveRankBadge('Captain').index).toBe(3);
    expect(resolveRankBadge(null).index).toBe(0);
    expect(rankBadgeLabel(9, 'en')).toBe('Commander in Chief');
    expect(rankBadgeLabel(9, 'de')).toBe('Oberbefehlshaber');
    expect(rankBadgeLabel(9, 'zh-CN')).toBe('总司令');
    expect(rankBadgeLabel(9, 'th')).toBe('ผู้บัญชาการสูงสุด');
    expect(rankBadgeLabel(9, 'vi')).toBe('Tổng Tư Lệnh');
    expect(rankBadgeThresholdLabel(RANK_BADGES[9], 'en')).toContain('Rank #1');
    expect(rankBadgeThresholdLabel(RANK_BADGES[9], 'de')).toContain('Rang #1');
    expect(rankBadgeThresholdLabel(RANK_BADGES[9], 'th')).toContain('อันดับ #1');
    expect(rankBadgeThresholdLabel(RANK_BADGES[9], 'vi')).toContain('Hạng #1');
  });

  it('computes accurate next-rank progression and peak rank saturation', () => {
    const mid = computeRankProgress(24.0, 'Sergeant', 50);
    expect(mid.current.index).toBe(2);
    expect(mid.next?.index).toBe(3);
    expect(mid.progressPct).toBe(50);
    expect(mid.osNeeded).toBeCloseTo(2.0, 5);
    expect(mid.isTopRank).toBe(false);
    expect(mid.summaryTh).toContain(RANK_BADGES[3].nameTh);
    expect(mid.summaryVi).toContain(RANK_BADGES[3].nameVi);

    const fiveStar = computeRankProgress(47.2, 8, 2);
    expect(fiveStar.next?.index).toBe(9);
    expect(fiveStar.isTopRank).toBe(false);
    expect(fiveStar.summaryEn).toContain('Rank #1');
    expect(fiveStar.summaryDe).toContain('Rang #1');
    expect(fiveStar.summaryDe).toContain('Oberbefehlshaber');
    expect(fiveStar.summaryTh).toContain('อันดับ #1');
    expect(fiveStar.summaryTh).toContain('ผู้บัญชาการสูงสุด');
    expect(fiveStar.summaryVi).toContain('Hạng #1');
    expect(fiveStar.summaryVi).toContain('Tổng Tư Lệnh');

    const top = computeRankProgress(49.5, 9, 1);
    expect(top.next).toBeNull();
    expect(top.progressPct).toBe(100);
    expect(top.isTopRank).toBe(true);
    expect(top.summaryDe).toContain('Oberbefehlshaber');
    expect(top.summaryTh).toContain('ผู้บัญชาการสูงสุด');
    expect(top.summaryVi).toContain('Tổng Tư Lệnh');
  });

  it('renders crisp HD SVG markup for all 10 ranks with unique gradient IDs and escaped titles', () => {
    const seenIds = new Set<string>();
    for (const badge of RANK_BADGES) {
      const svgA = renderRankBadgeSvg(badge.index, 24, { lang: 'en' });
      const svgB = renderRankBadgeSvg(badge.index, 24, { lang: 'zh-CN' });
      const svgC = renderRankBadgeSvg(badge.index, 24, { lang: 'de' });
      expect(svgA).toContain(`data-rank-badge="${badge.index}"`);
      expect(svgA).toContain(`width="24" height="24"`);
      expect(svgA).toContain(`<title>${badge.nameEn}</title>`);
      expect(svgB).toContain(`<title>${badge.nameZh}</title>`);
      expect(svgC).toContain(`<title>${badge.nameDe}</title>`);

      const idMatchA = svgA.match(/id="rb-clip-(\d+)"/);
      const idMatchB = svgB.match(/id="rb-clip-(\d+)"/);
      expect(idMatchA).not.toBeNull();
      expect(idMatchB).not.toBeNull();
      expect(idMatchA![1]).not.toBe(idMatchB![1]);
      expect(seenIds.has(idMatchA![1])).toBe(false);
      seenIds.add(idMatchA![1]);
      seenIds.add(idMatchB![1]);
    }

    const escaped = renderRankBadgeSvg(5, 20, { title: 'Colonel <script>"&' });
    expect(escaped).not.toContain('<script>');
    expect(escaped).toContain('Colonel &lt;script&gt;&quot;&amp;');
  });

  it('defines the streamlined 6-tier launcher profile ladder evenly spaced across 18–46 OS while keeping 0..9 protocol indices compatible', () => {
    expect(LAUNCHER_RANK_TIERS).toHaveLength(6);
    expect(LAUNCHER_RANK_TIERS.map((t) => t.badge.nameEn)).toEqual([
      'Private',
      'Sergeant',
      'Lieutenant',
      'Colonel',
      'General',
      'Five-Star General',
    ]);
    expect(LAUNCHER_RANK_TIERS.map((t) => t.badgeId)).toEqual([0, 2, 3, 5, 7, 8]);
    expect(LAUNCHER_RANK_TIERS.map((t) => t.minOs)).toEqual([null, 18, 25, 32, 39, 46]);
    expect(LAUNCHER_RANK_TIERS.map((t) => launcherTierThresholdLabel(t))).toEqual([
      'OS < 18',
      'OS 18+',
      'OS 25+',
      'OS 32+',
      'OS 39+',
      'OS 46+',
    ]);

    expect(launcherTierFromOs(17.99).tier).toBe(0);
    expect(launcherTierFromOs(18.0).tier).toBe(1);
    expect(launcherTierFromOs(24.99).tier).toBe(1);
    expect(launcherTierFromOs(25.0).tier).toBe(2);
    expect(launcherTierFromOs(32.0).tier).toBe(3);
    expect(launcherTierFromOs(39.0).tier).toBe(4);
    expect(launcherTierFromOs(46.0).tier).toBe(5);

    // Protocol 0..9 badges fold cleanly onto the 6 profile tiers
    expect([0, 1, 2, 3, 4, 5, 6, 7, 8, 9].map((i) => launcherTierFromBadge(i).tier)).toEqual([
      0, 1, 1, 2, 2, 3, 3, 4, 5, 5,
    ]);

    const mid = computeLauncherRankProgress(35.5);
    expect(mid.current.badge.nameEn).toBe('Colonel');
    expect(mid.next?.badge.nameEn).toBe('General');
    expect(mid.progressPct).toBe(50);
    expect(mid.osNeeded).toBeCloseTo(3.5, 5);
    expect(mid.isTopRank).toBe(false);

    const peak = computeLauncherRankProgress(48.2);
    expect(peak.current.badge.nameEn).toBe('Five-Star General');
    expect(peak.next).toBeNull();
    expect(peak.progressPct).toBe(100);
    expect(peak.isTopRank).toBe(true);
  });
});
