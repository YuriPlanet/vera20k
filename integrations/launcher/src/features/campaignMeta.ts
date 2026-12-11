import type { ProbeCampaign } from '../backend/tauriBridge';
import { pickLang, type UiLang } from '../i18n/translations';

export type CampaignFaction = 'allied' | 'soviet' | 'yuri' | 'epsilon' | 'foehn' | 'neutral';

export type CampaignTheater = 'Urban' | 'Desert' | 'Snow' | 'Lunar' | 'Temperate';

export const CAMPAIGN_FACTION_BANNERS: Readonly<Record<CampaignFaction, string>> = {
  allied: '/assets/campaign/factions/allied.webp',
  soviet: '/assets/campaign/factions/soviet.webp',
  yuri: '/assets/campaign/factions/yuri.webp',
  epsilon: '/assets/campaign/factions/epsilon.webp',
  foehn: '/assets/campaign/factions/foehn.webp',
  neutral: '/assets/campaign/factions/neutral.webp',
};

export const CAMPAIGN_THEATER_BACKDROPS: Readonly<Record<CampaignTheater, string>> = {
  Urban: '/assets/campaign/theaters/urban.webp',
  Desert: '/assets/campaign/theaters/desert.webp',
  Snow: '/assets/campaign/theaters/snow.webp',
  Lunar: '/assets/campaign/theaters/lunar.webp',
  Temperate: '/assets/campaign/theaters/temperate.webp',
};

export const CAMPAIGN_MISSION_ART: Readonly<Record<string, string>> = {
  ALL01UMD: '/assets/campaign/missions/all01umd.webp',
  ALL02UMD: '/assets/campaign/missions/all02umd.webp',
  ALL03UMD: '/assets/campaign/missions/all03umd.webp',
  ALL05UMD: '/assets/campaign/missions/all05umd.webp',
  ALL06UMD: '/assets/campaign/missions/all06umd.webp',
  ALL07SMD: '/assets/campaign/missions/all07smd.webp',
  SOV01UMD: '/assets/campaign/missions/sov01umd.webp',
  SOV02SMD: '/assets/campaign/missions/sov02smd.webp',
  SOV03UMD: '/assets/campaign/missions/sov03umd.webp',
  SOV04DMD: '/assets/campaign/missions/sov04dmd.webp',
  SOV05UMD: '/assets/campaign/missions/sov05umd.webp',
  SOV07TMD: '/assets/campaign/missions/sov07tmd.webp',
};

/** Neutral orbital bottom-left scrim so theater backdrops keep true color fidelity while titles stay high-contrast. */
export const CAMPAIGN_THEATER_SCRIM_CSS =
  'linear-gradient(96deg, rgba(4, 10, 22, 0.84) 0%, rgba(5, 12, 26, 0.34) 44%, rgba(5, 12, 26, 0.04) 100%), linear-gradient(180deg, rgba(4, 10, 22, 0.24) 0%, rgba(4, 10, 22, 0.02) 45%, rgba(4, 10, 22, 0.84) 100%)';

export interface CampaignFactionStyle {
  faction: CampaignFaction;
  badgeEn: string;
  badgeZh: string;
  badgeDe: string;
  badgeTh: string;
  badgeVi: string;
  accentHex: string;
  glowRgba: string;
  gradientCss: string;
  borderRgba: string;
  bannerArt: string;
  fallbackArt: string;
  crestSvg: string;
}

export interface MissionFlavorMeta {
  isKnownRetail: boolean;
  nameEn: string;
  nameZh: string;
  nameDe: string;
  nameTh: string;
  nameVi: string;
  locationEn: string;
  locationZh: string;
  locationDe: string;
  locationTh: string;
  locationVi: string;
  theater: CampaignTheater | null;
  art: string;
  briefingEn: string;
  briefingZh: string;
  briefingDe: string;
  briefingTh: string;
  briefingVi: string;
}

export interface CampaignUiMission {
  scenario: string;
  name: string;
  briefing: string;
  sourceCampaignId: string;
}

export interface CampaignUiGroup {
  id: string;
  label: string;
  faction: CampaignFaction;
  isRetailCanonical: boolean;
  isGroupedFlatList: boolean;
  missions: CampaignUiMission[];
}

const CAMPAIGN_MEDALS_STORAGE_KEY = 'vera20k.campaignMedals.v1';

/**
 * Highest cleared difficulty per scenario key (upper-case scenario filename):
 * `0` = Easy (Bronze), `1` = Normal (Silver), `2` = Brutal (Gold).
 */
export type CampaignMedalsMap = Record<string, 0 | 1 | 2>;

export function detectCampaignFaction(
  campaignId: string,
  scenario?: string,
  label?: string
): CampaignFaction {
  const combined = `${campaignId || ''} ${scenario || ''} ${label || ''}`.toUpperCase();
  if (/\bFOEHN\b|\bFOE[\d_]|焚风/.test(combined)) return 'foehn';
  if (/\bEPSILON\b|\bEPS[\d_]|厄普西隆/.test(combined)) return 'epsilon';
  if (/\bYURI'?S?\b|\bYUR[\d_]|\bPSI(?:CORPS|[\d_])|尤里/.test(combined)) return 'yuri';
  if (/\bSOVIETS?\b|\bSOV[\d_]|苏军|苏联/.test(combined)) return 'soviet';
  if (/\bALLIED\b|\bALLIES\b|\bALL[\d_]|盟军/.test(combined)) return 'allied';
  return 'neutral';
}

export function getCampaignFactionStyle(
  faction: CampaignFaction,
  customBadge?: string
): CampaignFactionStyle {
  if (faction === 'soviet') {
    return {
      faction: 'soviet',
      badgeEn: 'SOVIET CAMPAIGN',
      badgeZh: '苏军战役',
      badgeDe: 'SOWJET-KAMPAGNE',
      badgeTh: 'แคมเปญโซเวียต',
      badgeVi: 'CHIẾN DỊCH XÔ VIẾT',
      accentHex: '#f87171',
      glowRgba: 'rgba(239, 68, 68, 0.32)',
      gradientCss:
        'linear-gradient(96deg, rgba(28, 8, 14, 0.86) 0%, rgba(68, 14, 20, 0.44) 44%, rgba(110, 18, 22, 0.12) 100%), linear-gradient(180deg, rgba(12, 6, 12, 0.34) 0%, rgba(12, 6, 12, 0.04) 46%, rgba(8, 10, 22, 0.84) 100%)',
      borderRgba: 'rgba(248, 113, 113, 0.45)',
      bannerArt: CAMPAIGN_FACTION_BANNERS.soviet,
      fallbackArt: CAMPAIGN_FACTION_BANNERS.soviet,
      crestSvg: `<svg width="26" height="26" viewBox="0 0 32 32" fill="none" aria-hidden="true" class="shrink-0"><circle cx="16" cy="16" r="14" fill="rgba(127,29,29,0.75)" stroke="#fca5a5" stroke-width="1.4"/><polygon points="16,5.5 18.9,12.1 26,12.8 20.6,17.5 22.2,24.5 16,20.8 9.8,24.5 11.4,17.5 6,12.8 13.1,12.1" fill="#fbbf24" stroke="#7c2d12" stroke-width="0.9" stroke-linejoin="round"/></svg>`,
    };
  }
  if (faction === 'yuri' || faction === 'epsilon') {
    const isEps = faction === 'epsilon';
    const bannerArt = isEps ? CAMPAIGN_FACTION_BANNERS.epsilon : CAMPAIGN_FACTION_BANNERS.yuri;
    return {
      faction,
      badgeEn: isEps ? 'EPSILON CAMPAIGN' : 'YURI CAMPAIGN',
      badgeZh: isEps ? '厄普西隆战役' : '尤里战役',
      badgeDe: isEps ? 'EPSILON-KAMPAGNE' : 'YURI-KAMPAGNE',
      badgeTh: isEps ? 'แคมเปญเอปซิลอน' : 'แคมเปญยูริ',
      badgeVi: isEps ? 'CHIẾN DỊCH EPSILON' : 'CHIẾN DỊCH YURI',
      accentHex: '#c084fc',
      glowRgba: 'rgba(168, 85, 247, 0.34)',
      gradientCss:
        'linear-gradient(96deg, rgba(20, 8, 38, 0.86) 0%, rgba(52, 18, 86, 0.44) 44%, rgba(76, 29, 120, 0.12) 100%), linear-gradient(180deg, rgba(10, 6, 24, 0.34) 0%, rgba(10, 6, 24, 0.04) 46%, rgba(8, 10, 24, 0.84) 100%)',
      borderRgba: 'rgba(192, 132, 252, 0.48)',
      bannerArt,
      fallbackArt: bannerArt,
      crestSvg: `<svg width="26" height="26" viewBox="0 0 32 32" fill="none" aria-hidden="true" class="shrink-0"><circle cx="16" cy="16" r="14" fill="rgba(76,29,149,0.75)" stroke="#d8b4fe" stroke-width="1.4"/><path d="M16 7 C11 11 11 16.5 16 19.5 C21 16.5 21 11 16 7 Z" fill="#e9d5ff"/><circle cx="16" cy="13.8" r="2.2" fill="#581c87"/><path d="M10.5 22.5 Q16 18.8 21.5 22.5" stroke="#c084fc" stroke-width="1.8" stroke-linecap="round"/></svg>`,
    };
  }
  if (faction === 'foehn') {
    return {
      faction: 'foehn',
      badgeEn: 'FOEHN CAMPAIGN',
      badgeZh: '焚风战役',
      badgeDe: 'FOEHN-KAMPAGNE',
      badgeTh: 'แคมเปญเฟิน',
      badgeVi: 'CHIẾN DỊCH FOEHN',
      accentHex: '#2dd4bf',
      glowRgba: 'rgba(45, 212, 191, 0.32)',
      gradientCss:
        'linear-gradient(96deg, rgba(6, 24, 34, 0.86) 0%, rgba(12, 58, 66, 0.44) 44%, rgba(13, 84, 86, 0.12) 100%), linear-gradient(180deg, rgba(5, 14, 24, 0.34) 0%, rgba(5, 14, 24, 0.04) 46%, rgba(7, 14, 28, 0.84) 100%)',
      borderRgba: 'rgba(45, 212, 191, 0.48)',
      bannerArt: CAMPAIGN_FACTION_BANNERS.foehn,
      fallbackArt: CAMPAIGN_FACTION_BANNERS.foehn,
      crestSvg: `<svg width="26" height="26" viewBox="0 0 32 32" fill="none" aria-hidden="true" class="shrink-0"><circle cx="16" cy="16" r="14" fill="rgba(15,72,78,0.78)" stroke="#5eead4" stroke-width="1.4"/><path d="M8 20 C10 12 16 8 24 9 C19 12 17 15 16 23 C14 19 11 19 8 20 Z" fill="#99f6e4" stroke="#115e59" stroke-width="0.9" stroke-linejoin="round"/><circle cx="16" cy="14" r="2" fill="#0f766e"/></svg>`,
    };
  }
  if (faction === 'neutral') {
    const cleanBadge = (customBadge || '').trim();
    return {
      faction: 'neutral',
      badgeEn: cleanBadge ? cleanBadge.toUpperCase() : 'OPERATIONS',
      badgeZh: cleanBadge || '特别行动',
      badgeDe: cleanBadge ? cleanBadge.toUpperCase() : 'OPERATIONEN',
      badgeTh: cleanBadge || 'ปฏิบัติการพิเศษ',
      badgeVi: cleanBadge ? cleanBadge.toUpperCase() : 'CHIẾN DỊCH ĐẶC BIỆT',
      accentHex: '#93c5fd',
      glowRgba: 'rgba(96, 165, 250, 0.28)',
      gradientCss:
        'linear-gradient(96deg, rgba(8, 16, 36, 0.86) 0%, rgba(18, 36, 70, 0.44) 44%, rgba(24, 46, 86, 0.12) 100%), linear-gradient(180deg, rgba(6, 12, 26, 0.34) 0%, rgba(6, 12, 26, 0.04) 46%, rgba(7, 14, 28, 0.84) 100%)',
      borderRgba: 'rgba(147, 197, 253, 0.42)',
      bannerArt: CAMPAIGN_FACTION_BANNERS.neutral,
      fallbackArt: CAMPAIGN_FACTION_BANNERS.neutral,
      crestSvg: `<svg width="26" height="26" viewBox="0 0 32 32" fill="none" aria-hidden="true" class="shrink-0"><circle cx="16" cy="16" r="14" fill="rgba(22,42,78,0.78)" stroke="#93c5fd" stroke-width="1.4"/><polygon points="16,6 19,13 26,16 19,19 16,26 13,19 6,16 13,13" fill="#dbeafe" stroke="#1e3a8a" stroke-width="0.9" stroke-linejoin="round"/></svg>`,
    };
  }
  return {
    faction: 'allied',
    badgeEn: 'ALLIED CAMPAIGN',
    badgeZh: '盟军战役',
    badgeDe: 'ALLIIERTE KAMPAGNE',
    badgeTh: 'แคมเปญสัมพันธมิตร',
    badgeVi: 'CHIẾN DỊCH ĐỒNG MINH',
    accentHex: '#60b8ff',
    glowRgba: 'rgba(56, 162, 255, 0.32)',
    gradientCss:
      'linear-gradient(96deg, rgba(6, 18, 42, 0.86) 0%, rgba(12, 42, 92, 0.44) 44%, rgba(16, 62, 128, 0.12) 100%), linear-gradient(180deg, rgba(5, 12, 26, 0.34) 0%, rgba(5, 12, 26, 0.04) 46%, rgba(7, 14, 28, 0.84) 100%)',
    borderRgba: 'rgba(96, 184, 255, 0.48)',
    bannerArt: CAMPAIGN_FACTION_BANNERS.allied,
    fallbackArt: CAMPAIGN_FACTION_BANNERS.allied,
    crestSvg: `<svg width="26" height="26" viewBox="0 0 32 32" fill="none" aria-hidden="true" class="shrink-0"><circle cx="16" cy="16" r="14" fill="rgba(16,58,120,0.78)" stroke="#93c5fd" stroke-width="1.4"/><path d="M7 13.5 L16 9 L25 13.5 L21.5 16.5 L23.5 21 L16 18.2 L8.5 21 L10.5 16.5 Z" fill="#e0f2fe" stroke="#1e3a8a" stroke-width="0.9" stroke-linejoin="round"/><polygon points="16,12 18.5,16 16,23.5 13.5,16" fill="#60a5fa"/></svg>`,
  };
}

const YR_MISSION_FLAVOR: Record<string, MissionFlavorMeta> = {
  ALL01UMD: {
    isKnownRetail: true,
    nameEn: 'Operation: Time Lapse',
    nameZh: '行动：时间流逝',
    nameDe: 'Operation: Zeitraffer',
    nameTh: 'ปฏิบัติการ: เวลาที่หายไป',
    nameVi: 'Chiến dịch: Time Lapse (Dấu Mốc Thời Gian)',
    locationEn: 'San Francisco, USA',
    locationZh: '美国 · 旧金山',
    locationDe: 'San Francisco, USA',
    locationTh: 'ซานฟรานซิสโก, สหรัฐอเมริกา',
    locationVi: 'San Francisco, Hoa Kỳ',
    theater: 'Urban',
    art: CAMPAIGN_MISSION_ART.ALL01UMD,
    briefingEn:
      "Power up Einstein's Time Machine on Alcatraz Island and hold off Yuri's coastal assault before the Psychic Dominator activates.",
    briefingZh:
      '尤里让恶魔岛上的心灵控制器重新启动只是时间问题。我们唯一的机会，就是用爱因斯坦教授的时间机器回到过去，在尤里建成遍布全球的心灵控制器网络之前阻止他。\n\n目标 1：占领发电厂，为时间机器供电\n目标 2：保卫时间机器\n目标 3：摧毁恶魔岛上的心灵控制器',
    briefingDe:
      'Versorge Einsteins Zeitmaschine auf Alcatraz mit Energie und halte Yuris Küstenangriff auf, bevor der Psychodominator aktiviert wird.',
    briefingTh:
      'จ่ายพลังงานให้เครื่องย้อนเวลาของไอน์สไตน์บนเกาะอัลคาทราซ และต้านการบุกชายฝั่งของยูริก่อนที่เครื่องสะกดจิตจะทำงาน',
    briefingVi:
      'Chỉ còn là vấn đề thời gian trước khi Yuri đưa Máy Thống Trị Tâm Linh ở Alcatraz trở lại hoạt động. Cơ hội duy nhất của chúng ta là sử dụng Cỗ Máy Thời Gian của Giáo sư Einstein để đưa chúng ta quay ngược thời gian và ngăn chặn Yuri trước khi hắn ta có thể hoàn thành mạng lưới Thống Trị Tâm Linh trên toàn thế giới của mình.\n\nMục tiêu 1: Chiếm lấy các nhà máy điện để cung cấp năng lượng cho Cỗ Máy Thời Gian\nMục tiêu 2: Bảo vệ Cỗ Máy Thời Gian\nMục tiêu 3: Phá hủy Máy Thống Trị Tâm Linh trên Alcatraz',
  },
  ALL02UMD: {
    isKnownRetail: true,
    nameEn: 'Operation: Hollywood and Vain',
    nameZh: '行动：好莱坞美梦',
    nameDe: 'Operation: Hollywood',
    nameTh: 'ปฏิบัติการ: ฮอลลีวูดและความไร้สาระ',
    nameVi: 'Chiến dịch: Hollywood and Vain (Hollywood và Hư Vô)',
    locationEn: 'Hollywood, USA',
    locationZh: '美国 · 好莱坞',
    locationDe: 'Hollywood, USA',
    locationTh: 'ฮอลลีวูด, สหรัฐอเมริกา',
    locationVi: 'Hollywood, Hoa Kỳ',
    theater: 'Urban',
    art: CAMPAIGN_MISSION_ART.ALL02UMD,
    briefingEn:
      "Liberate Los Angeles from Yuri's Grinders and rally local resistance forces to reclaim the city.",
    briefingZh:
      '尤里控制了洛杉矶的民众，正把平民送进部队回收站，为他的心灵控制器计划筹集资金。只要摧毁这些部队回收站，尤里就会失去一大资金来源。\n\n目标 1：摧毁城中所有部队回收站\n目标 2：摧毁所有尤里建筑\n\n提示：并非所有平民都已被精神控制，其中一些人甚至能在接下来的战斗中助我们一臂之力',
    briefingDe:
      'Befreie Los Angeles von Yuris Fleischwölfen und sammle lokale Widerstandskräfte, um die Stadt zurückzuerobern.',
    briefingTh:
      'ปลดปล่อยลอสแอนเจลิสจากเครื่องบดของยูริ และรวบรวมกองกำลังต่อต้านในพื้นที่เพื่อยึดเมืองคืน',
    briefingVi:
      'Yuri đã kiểm soát tâm trí dân số của Los Angeles và đang đưa dân thường vào Máy Nghiền để tài trợ cho dự án Máy Thống Trị Tâm Linh. Nếu chúng ta có thể loại bỏ Máy Nghiền, Yuri sẽ mất một nguồn kinh phí đáng kể.\n\nMục tiêu 1: Tiêu diệt tất cả các Máy Nghiền trong thành phố\nMục tiêu 2: Phá hủy tất cả các công trình của Yuri\n\nGợi ý: Không phải tất cả thường dân đều bị kiểm soát tâm trí. Một số người trong số họ thậm chí có thể giúp chúng ta trong trận chiến sắp tới',
  },
  ALL03UMD: {
    isKnownRetail: true,
    nameEn: 'Operation: Power Play',
    nameZh: '行动：权力游戏',
    nameDe: 'Operation: Machtspiel',
    nameTh: 'ปฏิบัติการ: เกมแห่งอำนาจ',
    nameVi: 'Chiến dịch: Power Play (Trò Chơi Quyền Lực)',
    locationEn: 'Seattle, USA',
    locationZh: '美国 · 西雅图',
    locationDe: 'Seattle, USA',
    locationTh: 'ซีแอตเทิล, สหรัฐอเมริกา',
    locationVi: 'Seattle, Hoa Kỳ',
    theater: 'Urban',
    art: CAMPAIGN_MISSION_ART.ALL03UMD,
    briefingEn:
      "Protect Massivesoft headquarters and destroy Yuri's forward Psychic Beacon before he drains Allied funding.",
    briefingZh:
      '我们摧毁了尤里的主要资金来源，这个疯子决定采取更直接的手段。尤里在西雅图建了一座核弹发射井，借此向巨软公司勒索资金和技术。我们必须把这座城市和巨软公司从尤里的核威胁中解救出来。\n\n目标 1：摧毁尤里的核弹发射井\n目标 2：解放巨软公司园区',
    briefingDe:
      'Beschütze das Massivesoft-Hauptquartier und zerstöre Yuris Psychosignal, bevor er die Finanzen der Alliierten plündert.',
    briefingTh:
      'คุ้มกันสำนักงานใหญ่ Massivesoft และทำลายเสาสัญญาณจิตแนวหน้าของยูริก่อนที่งบประมาณสัมพันธมิตรจะถูกสูบหมด',
    briefingVi:
      'Hiện tại chúng tôi đã phá hủy thành công nguồn thu nhập chính của Yuri, kẻ điên này đã quyết định thực hiện một cách tiếp cận trực tiếp hơn. Yuri đã thiết lập Hầm Tên Lửa Hạt Nhân ở Seattle và đang sử dụng nó để moi tiền và chuyên môn kỹ thuật của tập đoàn MassiveSoft. Chúng ta phải cứu thành phố và MassiveSoft khỏi mối đe dọa hạt nhân của Yuri.\n\nMục tiêu 1: Phá hủy Hầm Tên Lửa Hạt Nhân của Yuri\nMục tiêu 2: Giải phóng khuôn viên MassiveSoft',
  },
  ALL04DMD: {
    isKnownRetail: true,
    nameEn: 'Operation: Tomb Raided',
    nameZh: '行动：古墓遭劫',
    nameDe: 'Operation: Grabräuber',
    nameTh: 'ปฏิบัติการ: สุสานที่ถูกบุก',
    nameVi: 'Chiến dịch: Tomb Raided (Đột Kích Lăng Mộ)',
    locationEn: 'Cairo, Egypt',
    locationZh: '埃及 · 开罗',
    locationDe: 'Kairo, Ägypten',
    locationTh: 'ไคโร, อียิปต์',
    locationVi: 'Cairo, Ai Cập',
    theater: 'Desert',
    art: CAMPAIGN_THEATER_BACKDROPS.Desert,
    briefingEn:
      "Rescue Professor Einstein from Yuri's desert compound near the Great Pyramids and neutralize the Psychic Amplifier.",
    briefingZh:
      '尤里抓走了爱因斯坦，企图加快完成他的心灵控制器技术。我们必须立即救出爱因斯坦，然后把尤里的部队全部清除出埃及。\n\n目标 1：摧毁大金字塔周围的生化反应炉，救出爱因斯坦。\n目标 2：摧毁尤里的基地。',
    briefingDe:
      'Rette Professor Einstein aus Yuris Wüstenkomplex nahe den Pyramiden und schalte den Psychoverstärker aus.',
    briefingTh:
      'ช่วยเหลือศาสตราจารย์ไอน์สไตน์จากฐานทะเลทรายของยูริใกล้กับมหาพีระมิด และทำลายเครื่องขยายพลังจิต',
    briefingVi:
      'Yuri đã bắt được Einstein trong một nỗ lực để xúc tiến việc hoàn thành Công nghệ Thống Trị Tâm Linh của hắn. Chúng ta bắt buộc phải giải cứu Einstein ngay lập tức và sau đó loại bỏ tất cả các lực lượng Yuri khỏi Ai Cập\n\nMục tiêu 1: Phá hủy Lò Sinh Học xung quanh Đại Kim Tự Tháp để giải cứu Einstein.\nMục tiêu 2: Phá hủy căn cứ của Yuri.',
  },
  ALL05UMD: {
    isKnownRetail: true,
    nameEn: 'Operation: Clones Down Under',
    nameZh: '行动：南半球克隆人',
    nameDe: 'Operation: Klone in Down Under',
    nameTh: 'ปฏิบัติการ: โคลนแดนจิงโจ้',
    nameVi: 'Chiến dịch: Clones Down Under (Bản Sao Hạ Bệ)',
    locationEn: 'Sydney, Australia',
    locationZh: '澳大利亚 · 悉尼',
    locationDe: 'Sydney, Australien',
    locationTh: 'ซิดนีย์, ออสเตรเลีย',
    locationVi: 'Sydney, Úc',
    theater: 'Urban',
    art: CAMPAIGN_MISSION_ART.ALL05UMD,
    briefingEn:
      "Infiltrate Yuri's cloning facility in Sydney Harbor and stop him from replacing Allied world leaders.",
    briefingZh:
      '尤里在澳大利亚悉尼建立了复制设施。据信他打算复制世界各国领导人。我们必须不惜一切代价终结这项行动。\n\n目标 1：找到并摧毁尤里的复制中心。\n目标 2：消灭尤里的残余部队。',
    briefingDe:
      'Infiltriere Yuris Klonanlage im Hafen von Sydney und verhindere, dass er alliierte Staatschefs ersetzt.',
    briefingTh:
      'แทรกซึมศูนย์โคลนนิงของยูริที่อ่าวซิดนีย์ และหยุดแผนสับเปลี่ยนผู้นำโลกฝ่ายสัมพันธมิตร',
    briefingVi:
      'Yuri đã thành lập cơ sở nhân bản ở Sydney, Australia. Người ta tin rằng hắn ta có kế hoạch nhân bản các nhà lãnh đạo thế giới. Chúng ta phải chấm dứt hoạt động này bằng bất cứ giá nào.\n\nMục tiêu 1: Tìm và phá hủy Lò Nhân Bản của Yuri.\nMục tiêu 2: Tiêu diệt lực lượng còn lại của Yuri.',
  },
  ALL06UMD: {
    isKnownRetail: true,
    nameEn: 'Operation: Trick or Treaty',
    nameZh: '行动：不给条约就捣蛋',
    nameDe: 'Operation: Friedensvertrag',
    nameTh: 'ปฏิบัติการ: สนธิสัญญาหรือกลลวง',
    nameVi: 'Chiến dịch: Trick or Treaty (Trò Lừa hoặc Hiệp Ước)',
    locationEn: 'London, United Kingdom',
    locationZh: '英国 · 伦敦',
    locationDe: 'London, Großbritannien',
    locationTh: 'ลอนดอน, สหราชอาณาจักร',
    locationVi: 'London, Vương Quốc Anh',
    theater: 'Urban',
    art: CAMPAIGN_MISSION_ART.ALL06UMD,
    briefingEn:
      'Defend Parliament House during the Allied-Soviet peace treaty signing while Yuri launches a massive surprise attack.',
    briefingZh:
      '复制世界领导人的计划失败后，尤里打算直接抓走真正的领导人。在英国伦敦的议会大厦保护好他们……然后再收拾尤里。\n\n目标 1：保卫议会大厦免遭攻击。\n目标 2：摧毁尤里的基地。',
    briefingDe:
      'Verteidige das Parlament während der Unterzeichnung des alliiert-sowjetischen Friedensvertrags gegen Yuris Überraschungsangriff.',
    briefingTh:
      'ปกป้องอาคารรัฐสภาระหว่างพิธีลงนามสนธิสัญญาสันติภาพสัมพันธมิตร-โซเวียต จากการจู่โจมสายฟ้าแลบของยูริ',
    briefingVi:
      'Thất bại trong việc nhân bản các nhà lãnh đạo thế giới, Yuri lên kế hoạch bắt giữ những người thật. Bảo vệ họ tại Nhà Quốc hội ở London, Anh...sau đó đối phó với Yuri.\n\nMục tiêu 1: Bảo vệ Quốc hội khỏi bị tấn công.\nMục tiêu 2: Phá hủy căn cứ của Yuri.',
  },
  ALL07SMD: {
    isKnownRetail: true,
    nameEn: 'Operation: Brain Dead',
    nameZh: '行动：脑死亡',
    nameDe: 'Operation: Hirntot',
    nameTh: 'ปฏิบัติการ: สมองตาย',
    nameVi: 'Chiến dịch: Brain Dead (Chết Não)',
    locationEn: 'Tierra del Fuego, Antarctica',
    locationZh: '南极 · 火地岛',
    locationDe: 'Feuerland, Antarktis',
    locationTh: 'เตียร์ราเดลฟวยโก, แอนตาร์กติกา',
    locationVi: 'Tierra del Fuego, Nam Cực',
    theater: 'Snow',
    art: CAMPAIGN_MISSION_ART.ALL07SMD,
    briefingEn:
      "Coordinate a joint Allied-Soviet assault across the frozen archipelago to destroy Yuri's final Psychic Dominator fortress.",
    briefingZh:
      '快结束了，指挥官。尤里的阴谋已经破产。不过，他在南极洲据点的某处还有最后一座心灵控制器。让火地岛上废弃的苏军基地恢复运转，建造雷达，以便我们精确定位尤里的位置。然后集结盟军与苏军的联合力量，彻底粉碎尤里的计划。\n\n目标 1：建造苏军雷达\n目标 2：摧毁南极洲的心灵控制器\n目标 3：消灭所有尤里部队',
    briefingDe:
      'Koordiniere einen gemeinsamen alliiert-sowjetischen Angriff über das vereiste Archipel auf Yuris letzte Psychodominator-Festung.',
    briefingTh:
      'ประสานกองกำลังผสมสัมพันธมิตร-โซเวียตบุกข้ามหมู่เกาะน้ำแข็ง เพื่อทำลายป้อมปราการเครื่องสะกดจิตแห่งสุดท้ายของยูริ',
    briefingVi:
      'Chiến tranh sắp kết thúc, thưa chỉ huy. Âm mưu của Yuri giờ chỉ còn là đống đổ nát. Tuy nhiên, hắn ta vẫn còn một Máy Thống Trị Tâm Linh cuối cùng nằm đâu đó trong thành trì của hắn ta ở Nam Cực. Đưa Căn cứ Xô Viết bị bỏ hoang trên Tierra del Fuego trở lại hoạt động và xây dựng một Tháp Ra Đa để chúng tôi có thể xác định chính xác vị trí của Yuri. Sau đó, với sức mạnh tổng hợp của các lực lượng quân Đồng minh và Xô Viết, chấm dứt kế hoạch của Yuri một lần và mãi mãi.\n\nMục tiêu 1: Xây dựng một Tháp Ra Đa của Xô Viết.\nMục tiêu 2: Phá hủy Máy Thống Trị Tâm Linh ở Nam Cực.\nMục tiêu 3: Tiêu diệt tất cả lực lượng Yuri.',
  },
  SOV01UMD: {
    isKnownRetail: true,
    nameEn: 'Operation: Time Shift',
    nameZh: '行动：时空转移',
    nameDe: 'Operation: Zeitverschiebung',
    nameTh: 'ปฏิบัติการ: การเลื่อนเวลา',
    nameVi: 'Chiến dịch: Time Shift (Thay Đổi Thời Gian)',
    locationEn: 'San Francisco, USA',
    locationZh: '美国 · 旧金山',
    locationDe: 'San Francisco, USA',
    locationTh: 'ซานฟรานซิสโก, สหรัฐอเมริกา',
    locationVi: 'San Francisco, Hoa Kỳ',
    theater: 'Urban',
    art: CAMPAIGN_MISSION_ART.SOV01UMD,
    briefingEn:
      "Capture the Allied Time Machine in San Francisco before Yuri's fleet locks down the bay and rewrites history.",
    briefingZh:
      '世界已成一片废墟。尤里即将无人可挡地统治世界。唯有盟军一项回到过去的大胆计划，还能阻止尤里称霸全球。但尤里的背叛必须由苏联人亲手清算，而不是盟军。我们必须夺取时间机器，亲自回到过去。\n\n目标 1：摧毁盟军海军和巨炮。\n目标 2：摧毁时间机器周围的机枪碉堡，将其占领。\n目标 3：占领 4 座发电厂，为时间机器供电。\n目标 4：接管苏军基地，用它摧毁心灵控制器。',
    briefingDe:
      'Erobere die alliierte Zeitmaschine in San Francisco, bevor Yuris Flotte die Bucht abriegelt und die Geschichte umschreibt.',
    briefingTh:
      'ยึดเครื่องย้อนเวลาของสัมพันธมิตรในซานฟรานซิสโก ก่อนที่กองเรือของยูริจะปิดล้อมอ่าวและเขียนประวัติศาสตร์ใหม่',
    briefingVi:
      'Thế giới đang bị hủy hoại. Yuri đã tự tin cai trị mà không bị thách thức. Chỉ có một kế hoạch táo bạo của quân Đồng Minh là du hành ngược thời gian về thời điểm đứng giữa Yuri và sự thống trị hoàn toàn. Nhưng Yuri phải trả giá cho sự phản bội của mình dưới tay Xô Viết chứ không phải là quân Đồng Minh. Chúng ta phải nắm bắt Cỗ Máy Thời Gian và du hành trở lại quá khứ.\n\nMục tiêu 1: Tiêu diệt Hải quân Đồng Minh và Đại Pháo.\nMục tiêu 2: Phá hủy Lô Cốt xung quanh Cỗ Máy Thời Gian để chiếm lấy nó.\nMục tiêu 3: Chiếm lấy 4 Nhà Máy Điện để cung cấp năng lượng cho Cỗ Máy Thời Gian.\nMục tiêu 4: Kiểm soát Căn cứ Xô Viết và sử dụng nó để phá hủy Máy Thống Trị Tâm Linh.',
  },
  SOV02SMD: {
    isKnownRetail: true,
    nameEn: 'Operation: Deja Vu',
    nameZh: '行动：似曾相识',
    nameDe: 'Operation: Déjà-vu',
    nameTh: 'ปฏิบัติการ: เดจาวู',
    nameVi: 'Chiến dịch: Deja Vu',
    locationEn: 'Black Forest, Germany',
    locationZh: '德国 · 黑森林',
    locationDe: 'Schwarzwald, Deutschland',
    locationTh: 'แบล็กฟอเรสต์, เยอรมนี',
    locationVi: 'Rừng Đen, Đức',
    theater: 'Snow',
    art: CAMPAIGN_MISSION_ART.SOV02SMD,
    briefingEn:
      "Push through Allied Prism defenses in the Black Forest and eliminate Einstein's laboratory before the Chronosphere comes online.",
    briefingZh:
      '上一次，我们在黑森林这里吃了败仗，最终在爱因斯坦超时空传送仪的帮助下被盟军击败。这一次，我们绝不能失败。摧毁爱因斯坦实验室和超时空传送仪，确保苏联赢得对盟军的战争。\n\n目标 1：摧毁守卫德国边境的前哨站。\n目标 2：摧毁爱因斯坦实验室和超时空传送仪。',
    briefingDe:
      'Durchbrich die alliierten Prismaverteidigungen im Schwarzwald und zerstöre Einsteins Labor, bevor die Chronosphäre einsatzbereit ist.',
    briefingTh:
      'บุกทะลวงแนวป้องกันปริซึมของสัมพันธมิตรในป่าดำ และทำลายห้องทดลองของไอน์สไตน์ก่อนที่โครโนสเฟียร์จะพร้อมใช้งาน',
    briefingVi:
      'Chúng tôi đã thua trận Rừng Đen lần đầu tiên và đã bị quân Đồng minh đánh bại với sự trợ giúp từ Cỗ Máy Thời Không của Einstein. Lần này, chúng ta không được thất bại. Phá hủy Khu Nghiên Cứu của Einstein và Cỗ Máy Thời Không để đảm bảo chiến thắng của Xô Viết trong cuộc chiến chống lại quân Đồng minh của chúng ta.\n\nMục tiêu 1: Tiêu diệt các tiền đồn bảo vệ biên giới Đức.\nMục tiêu 2: Phá hủy Khu Nghiên Cứu của Einstein và Cỗ Máy Thời Không.',
  },
  SOV03UMD: {
    isKnownRetail: true,
    nameEn: 'Operation: Brain Wash',
    nameZh: '行动：洗脑',
    nameDe: 'Operation: Gehirnwäsche',
    nameTh: 'ปฏิบัติการ: ล้างสมอง',
    nameVi: 'Chiến dịch: Brain Wash (Tẩy Não)',
    locationEn: 'London, United Kingdom',
    locationZh: '英国 · 伦敦',
    locationDe: 'London, Großbritannien',
    locationTh: 'ลอนดอน, สหราชอาณาจักร',
    locationVi: 'London, Vương Quốc Anh',
    theater: 'Urban',
    art: CAMPAIGN_MISSION_ART.SOV03UMD,
    briefingEn:
      "Break Yuri's Psychic Beacon controlling Allied forces in London and secure the Thames riverfront for the Soviet Union.",
    briefingZh:
      '盟军在英国伦敦发现了一座心灵控制器。尤里控制了盟军突击部队，让他们协助保卫即将完工的心灵控制器。解放盟军，与他们联手击败尤里……但要当心，心灵控制器随时可能启动。\n\n目标 1：摧毁心灵信标。\n目标 2：摧毁心灵控制器。\n目标 3：歼灭尤里的残部。',
    briefingDe:
      'Zerstöre Yuris Psychosignal, das die alliierten Truppen in London kontrolliert, und sichere die Themse für die Sowjetunion.',
    briefingTh:
      'ทำลายเสาสัญญาณจิตของยูริที่ควบคุมกองทัพสัมพันธมิตรในลอนดอน และยึดแนวแม่น้ำเทมส์ให้สหภาพโซเวียต',
    briefingVi:
      'Quân Đồng minh đã phát hiện ra Máy Thống Trị Tâm Linh ở Luân Đôn, Anh. Yuri đã nắm quyền kiểm soát lực lượng chủ lực của quân Đồng Minh để hỗ trợ bảo vệ Máy Thống Trị sắp hoàn thiện của mình. Giải phóng quân Đồng minh và hợp lực với họ để đánh bại Yuri...nhưng hãy cẩn thận, Máy Thống Trị có thể hoạt động bất cứ lúc nào.\n\nMục tiêu 1: Phá hủy Máy Thâu Tóm Tâm Linh.\nMục tiêu 2: Phá hủy Máy Thống Trị Tâm Linh.\nMục tiêu 3: Kết liễu lực lượng của Yuri.',
  },
  SOV04DMD: {
    isKnownRetail: true,
    nameEn: 'Operation: Romanov on the Run',
    nameZh: '行动：逃亡的洛马诺夫',
    nameDe: 'Operation: Romanov auf der Flucht',
    nameTh: 'ปฏิบัติการ: โรมานอฟหนี',
    nameVi: 'Chiến dịch: Romanov on the Run (Cuộc Trốn Thoát Của Romanov)',
    locationEn: 'Casablanca, Morocco',
    locationZh: '摩洛哥 · 卡萨布兰卡',
    locationDe: 'Casablanca, Marokko',
    locationTh: 'คาซาบลังกา, โมร็อกโก',
    locationVi: 'Casablanca, Ma-rốc',
    theater: 'Desert',
    art: CAMPAIGN_MISSION_ART.SOV04DMD,
    briefingEn:
      "Locate Premier Romanov's downed aircraft in the North African desert and escort him safely to the Soviet evacuation airport.",
    briefingZh:
      '洛马诺夫总理的座机被尤里部队击落。我们必须找到总理，护送他前往机场接受营救。尤里在机场周围布下了坚固防线，必须先将其清除，才能确保总理安全获救。\n\n目标 1：找到洛马诺夫总理并保护他。\n目标 2：摧毁守卫机场的尤里基地。\n目标 3：机场安全后，护送洛马诺夫前往机场。',
    briefingDe:
      'Finde Premier Romanovs abgestürztes Flugzeug in der nordafrikanischen Wüste und eskortiere ihn sicher zum sowjetischen Flughafen.',
    briefingTh:
      'ค้นหาเครื่องบินของนายกฯ โรมานอฟที่ตกในทะเลทรายแอฟริกาเหนือ และคุ้มกันท่านไปยังสนามบินอพยพโซเวียตอย่างปลอดภัย',
    briefingVi:
      'Máy bay của Thủ Tướng Romanov đã bị bắn hạ bởi lực lượng của Yuri. Chúng tôi phải xác định vị trí của Thủ tướng và đưa ông ấy đến sân bay để có thể được giải cứu. Yuri đã xây dựng một hàng phòng thủ chắc chắn xung quanh sân bay mà chúng tôi cần phải loại bỏ trước khi giải cứu Thủ tướng an toàn.\n\nMục tiêu 1: Xác định vị trí của Thủ tướng Romanov và bảo vệ ông ấy.\nMục tiêu 2: Phá hủy căn cứ của Yuri canh gác sân bay.\nMục tiêu 3: Đưa Romanov đến sân bay khi đã an toàn.',
  },
  SOV05UMD: {
    isKnownRetail: true,
    nameEn: 'Operation: Escape Velocity',
    nameZh: '行动：逃逸速度',
    nameDe: 'Operation: Fluchtgeschwindigkeit',
    nameTh: 'ปฏิบัติการ: ความเร็วหลุดพ้น',
    nameVi: 'Chiến dịch: Escape Velocity (Vận Tốc Thoát Hiểm)',
    locationEn: 'Easter Island, Pacific',
    locationZh: '太平洋 · 复活节岛',
    locationDe: 'Osterinsel, Pazifik',
    locationTh: 'เกาะอีสเตอร์, แปซิฟิก',
    locationVi: 'Đảo Phục Sinh, Thái Bình Dương',
    theater: 'Temperate',
    art: CAMPAIGN_MISSION_ART.SOV05UMD,
    briefingEn:
      "Clear Yuri's submarine pens and coastal defenses across the Pacific archipelago to uncover his off-world escape plan.",
    briefingZh:
      '我们在太平洋上一座未标注在地图上的岛屿发现了尤里的秘密潜艇基地。必须消除尤里雷鸣潜艇的威胁！\n\n目标 1：选择登陆区并建立基地。\n目标 2：找到并摧毁尤里的潜艇船坞。\n目标 3：歼灭尤里的所有残余部队。',
    briefingDe:
      'Räume Yuris U-Boot-Bunker und Küstenverteidigungen auf dem Pazifik-Archipel und decke seinen Fluchtplan ins All auf.',
    briefingTh:
      'กวาดล้างอู่เรือดำน้ำและแนวป้องกันชายฝั่งของยูริในหมู่เกาะแปซิฟิก เพื่อเปิดโปงแผนหลบหนีออกนอกโลก',
    briefingVi:
      'Chúng tôi đã khám phá ra Căn Cứ Hải Quân bí mật của Yuri trên một hòn đảo chưa được khám phá ở Thái Bình Dương. Mối đe dọa từ Tàu Ngầm Boomer của Yuri phải được hóa giải!\n\nMục tiêu 1: Chọn bãi đáp và xây dựng căn cứ.\nMục tiêu 2: Xác định vị trí và phá hủy Bến Tàu Ngầm Yuri.\nMục tiêu 3: Kết liễu tất cả lực lượng Yuri còn lại.',
  },
  SOV06LMD: {
    isKnownRetail: true,
    nameEn: 'Operation: To The Moon',
    nameZh: '行动：登月',
    nameDe: 'Operation: Zum Mond',
    nameTh: 'ปฏิบัติการ: สู่ดวงจันทร์',
    nameVi: 'Chiến dịch: To the Moon (Lên Mặt Trăng)',
    locationEn: 'Sea of Tranquility, Moon',
    locationZh: '月球 · 静海',
    locationDe: 'Meer der Ruhe, Mond',
    locationTh: 'ทะเลแห่งความสงบ, ดวงจันทร์',
    locationVi: 'Biển Tĩnh Lặng, Mặt Trăng',
    theater: 'Lunar',
    art: CAMPAIGN_THEATER_BACKDROPS.Lunar,
    briefingEn:
      "Deploy Soviet Cosmonauts onto the lunar surface and obliterate Yuri's hidden moon command base.",
    briefingZh:
      '尤里打算在地球上发动心灵控制器波后，把自己送上月球。我们必须在月球上建立基地，组建一支足以摧毁尤里月球基地及其月球指挥中心的攻击部队。\n\n目标 1：找到建立基地的地点。\n目标 2：找到并摧毁尤里的月球指挥中心。\n目标 3：摧毁尤里的残余基地。',
    briefingDe:
      'Lande sowjetische Kosmonauten auf der Mondoberfläche und vernichte Yuris verborgene Mond-Kommandobasis.',
    briefingTh:
      'ส่งนักบินอวกาศโซเวียตลงสู่พื้นผิวดวงจันทร์ และถล่มฐานบัญชาการลับบนดวงจันทร์ของยูริให้สิ้นซาก',
    briefingVi:
      'Yuri dự định phóng lên Mặt Trăng sau khi bắt đầu làn sóng Máy Thống Trị Tâm Linh trên Trái Đất. Chúng ta cần lắp đặt một căn cứ trên Mặt Trăng để có thể xây dựng một lực lượng tấn công có khả năng phá hủy các căn cứ trên Mặt Trăng của Yuri và Trung Tâm Chỉ Huy Mặt Trăng của hắn.\n\nMục tiêu 1: Tìm vị trí để xây dựng căn cứ.\nMục tiêu 2: Xác định vị trí và phá hủy Trung Tâm Chỉ Huy Mặt Trăng của Yuri.\nMục tiêu 3: Phá hủy căn cứ còn lại của Yuri.',
  },
  SOV07TMD: {
    isKnownRetail: true,
    nameEn: 'Operation: Head Games',
    nameZh: '行动：心理游戏',
    nameDe: 'Operation: Gedankenspiele',
    nameTh: 'ปฏิบัติการ: เกมล้างสมอง',
    nameVi: 'Chiến dịch: Head Games (Trò Chơi Trí Não)',
    locationEn: 'Transylvania, Romania',
    locationZh: '罗马尼亚 · 特兰西瓦尼亚',
    locationDe: 'Transsilvanien, Rumänien',
    locationTh: 'ทรานซิลเวเนีย, โรมาเนีย',
    locationVi: 'Transylvania, Romania',
    theater: 'Temperate',
    art: CAMPAIGN_MISSION_ART.SOV07TMD,
    briefingEn:
      "Storm Yuri's ancestral fortress in Transylvania, shatter his Psychic Dominator, and bring an end to his empire.",
    briefingZh:
      '为了躲避你的猛攻，尤里退回了他在特兰西瓦尼亚的祖宅。我们绝不能给他喘息之机，否则他只会重整旗鼓，卷土重来，再次威胁我们所有人。现在就彻底消灭尤里！\n\n目标 1：摧毁尤里要塞。',
    briefingDe:
      'Stürme Yuris Festung in Transsilvanien, zerstöre seinen Psychodominator und setze seinem Imperium ein Ende.',
    briefingTh:
      'บุกถล่มป้อมปราการบรรพบุรุษของยูริในทรานซิลเวเนีย ทำลายเครื่องสะกดจิต และปิดฉากจักรวรรดิของยูริ',
    briefingVi:
      'Với hy vọng trốn khỏi sự tấn công dữ dội của anh, Yuri đã rút lui về quê hương của tổ tiên mình ở Transylvania. Chúng tôi không thể cho phép hắn ta có bất kỳ thời gian nghỉ ngơi nào hoặc hắn ta sẽ tập hợp lực lượng của mình và quay lại một lần nữa để đe dọa tất cả chúng ta. Loại bỏ Yuri ngay bây giờ và mãi mãi!\n\nMục tiêu 1: Phá hủy Pháo đài của Yuri.',
  },
};

const RETAIL_SCENARIO_ALIASES: Record<string, string> = {
  SOV04UMD: 'SOV04DMD',
};

export function getMissionFlavor(
  scenario: string,
  fallbackArt: string = CAMPAIGN_THEATER_BACKDROPS.Urban
): MissionFlavorMeta {
  const baseName = scenario.trim().split(/[\\/]/).pop() || '';
  const rawKey = baseName.toUpperCase().replace(/\.(MAP|YRM|MPR)$/i, '');
  const key = RETAIL_SCENARIO_ALIASES[rawKey] || rawKey;
  if (YR_MISSION_FLAVOR[key]) return YR_MISSION_FLAVOR[key];
  // Only infer theater from 6th-char code when filename strictly follows YR retail `XXX##[UDSLT]MD` format
  if (/^[A-Z]{3}\d{2}[UDSLT]MD$/.test(key)) {
    const code = key[5];
    if (code === 'D') {
      return {
        isKnownRetail: false,
        nameEn: '',
        nameZh: '',
        nameDe: '',
        nameTh: '',
        nameVi: '',
        locationEn: 'Desert Theater',
        locationZh: '沙漠战区',
        locationDe: 'Wüstengebiet',
        locationTh: 'สมรภูมิทะเลทราย',
        locationVi: 'Chiến trường Sa mạc',
        theater: 'Desert',
        art: CAMPAIGN_THEATER_BACKDROPS.Desert,
        briefingEn: '',
        briefingZh: '',
        briefingDe: '',
        briefingTh: '',
        briefingVi: '',
      };
    }
    if (code === 'S') {
      return {
        isKnownRetail: false,
        nameEn: '',
        nameZh: '',
        nameDe: '',
        nameTh: '',
        nameVi: '',
        locationEn: 'Arctic Theater',
        locationZh: '雪地战区',
        locationDe: 'Arktisgebiet',
        locationTh: 'สมรภูมิหิมะ',
        locationVi: 'Chiến trường Băng tuyết',
        theater: 'Snow',
        art: CAMPAIGN_THEATER_BACKDROPS.Snow,
        briefingEn: '',
        briefingZh: '',
        briefingDe: '',
        briefingTh: '',
        briefingVi: '',
      };
    }
    if (code === 'L') {
      return {
        isKnownRetail: false,
        nameEn: '',
        nameZh: '',
        nameDe: '',
        nameTh: '',
        nameVi: '',
        locationEn: 'Lunar Theater',
        locationZh: '月球战区',
        locationDe: 'Mondgebiet',
        locationTh: 'สมรภูมิดวงจันทร์',
        locationVi: 'Chiến trường Mặt Trăng',
        theater: 'Lunar',
        art: CAMPAIGN_THEATER_BACKDROPS.Lunar,
        briefingEn: '',
        briefingZh: '',
        briefingDe: '',
        briefingTh: '',
        briefingVi: '',
      };
    }
    if (code === 'T') {
      return {
        isKnownRetail: false,
        nameEn: '',
        nameZh: '',
        nameDe: '',
        nameTh: '',
        nameVi: '',
        locationEn: 'Temperate Theater',
        locationZh: '温带战区',
        locationDe: 'Gemäßigte Zone',
        locationTh: 'สมรภูมิเขตอบอุ่น',
        locationVi: 'Chiến trường Ôn đới',
        theater: 'Temperate',
        art: CAMPAIGN_THEATER_BACKDROPS.Temperate,
        briefingEn: '',
        briefingZh: '',
        briefingDe: '',
        briefingTh: '',
        briefingVi: '',
      };
    }
    return {
      isKnownRetail: false,
      nameEn: '',
      nameZh: '',
      nameDe: '',
      nameTh: '',
      nameVi: '',
      locationEn: 'Urban Theater',
      locationZh: '城市战区',
      locationDe: 'Stadtgebiet',
      locationTh: 'สมรภูมิเขตเมือง',
      locationVi: 'Chiến trường Đô thị',
      theater: 'Urban',
      art: CAMPAIGN_THEATER_BACKDROPS.Urban,
      briefingEn: '',
      briefingZh: '',
      briefingDe: '',
      briefingTh: '',
      briefingVi: '',
    };
  }
  return {
    isKnownRetail: false,
    nameEn: '',
    nameZh: '',
    nameDe: '',
    nameTh: '',
    nameVi: '',
    locationEn: '',
    locationZh: '',
    locationDe: '',
    locationTh: '',
    locationVi: '',
    theater: null,
    art: fallbackArt,
    briefingEn: '',
    briefingZh: '',
    briefingDe: '',
    briefingTh: '',
    briefingVi: '',
  };
}

const HAS_CJK_RE = /[\u4e00-\u9fff]/;
const HAS_CYRILLIC_RE = /[\u0400-\u04ff]/;
const HAS_HANGUL_RE = /[\uac00-\ud7af\u1100-\u11ff\u3130-\u318f]/;
const HAS_ARABIC_RE = /[\u0600-\u06ff]/;
const HAS_THAI_RE = /[\u0e00-\u0e7f]/;
// Vietnamese-distinctive letters (`ă đ ơ ư`) and stacked/hook/dot-below tone vowels,
// deliberately excluding pan-European accents (`é`, `à`, `ô`, etc.) such as German `Déjà-vu`.
const HAS_VI_DIACRITICS_RE =
  /[ăĂđĐơƠưƯảẢãÃạẠằẰắẮẳẲẵẴặẶầẦấẤẩẨẫẪậẬẻẺẽẼẹẸềỀếẾểỂễỄệỆỉỈĩĨịỊỏỎõÕọỌồỒốỐổỔỗỖộỘờỜớỚởỞỡỠợỢủỦũŨụỤừỪứỨửỬữỮựỰỳỲỷỶỹỸỵỴ]/;

function normalizeMissionTitleForMatch(text: string): string {
  return text
    .trim()
    .toLowerCase()
    .replace(/^operation\s*[:：\-–]\s*/i, '')
    .replace(/[^a-z0-9]+/g, ' ')
    .trim();
}

function textAlreadyMatchesTargetScript(text: string, lang: UiLang): boolean {
  if (!text) return false;
  if (lang === 'zh-CN' || lang === 'zh-TW') return HAS_CJK_RE.test(text);
  if (lang === 'ru') return HAS_CYRILLIC_RE.test(text);
  if (lang === 'ko') return HAS_HANGUL_RE.test(text);
  if (lang === 'ar') return HAS_ARABIC_RE.test(text);
  if (lang === 'th') return HAS_THAI_RE.test(text);
  if (lang === 'vi') return HAS_VI_DIACRITICS_RE.test(text);
  return false;
}

function normalizeLocalizedTitleForMatch(title: string): string {
  return title
    .trim()
    .toLowerCase()
    .replace(/^(?:operation|行动|行動|ปฏิบัติการ|chiến dịch)\s*[:：\-–]\s*/i, '')
    .replace(/[\s:：\-–_'".,!?！？]+/g, ' ')
    .trim();
}

function isRetailMissionTitleMatch(
  rawName: string,
  scenario: string,
  flavor: MissionFlavorMeta,
  allowEmpty: boolean
): boolean {
  if (!flavor.isKnownRetail) return false;
  const trimmed = rawName.trim();
  if (!trimmed) return allowEmpty;
  if (trimmed.toUpperCase() === scenario.trim().toUpperCase()) return true;
  const normAscii = normalizeMissionTitleForMatch(trimmed);
  if (normAscii) {
    if (normAscii === normalizeMissionTitleForMatch(flavor.nameEn)) return true;
    if (flavor.nameDe && normAscii === normalizeMissionTitleForMatch(flavor.nameDe)) return true;
  }
  const normAny = normalizeLocalizedTitleForMatch(trimmed);
  if (!normAny) return false;
  const retailNames = [flavor.nameEn, flavor.nameZh, flavor.nameDe, flavor.nameTh, flavor.nameVi];
  return retailNames.some((candidate) => candidate && normalizeLocalizedTitleForMatch(candidate) === normAny);
}

/**
 * Resolves a campaign mission's display title:
 * - Live `--probe --lang <tag>` / localized CSF strings pass through verbatim.
 * - On older engines (returning English retail strings) or offline preview, known
 *   retail YR missions use their localized title while non-retail mods stay untouched.
 */
export function resolveLocalizedMissionName(
  mission: { scenario: string; name?: string | null },
  flavor: MissionFlavorMeta,
  lang: UiLang
): string {
  const rawName = (mission.name || '').trim();
  if (!flavor.isKnownRetail) {
    return rawName || flavor.nameEn || mission.scenario;
  }
  if (lang === 'en') {
    if (isRetailMissionTitleMatch(rawName, mission.scenario, flavor, true)) {
      return flavor.nameEn || rawName || mission.scenario;
    }
    return rawName || flavor.nameEn || mission.scenario;
  }
  if (textAlreadyMatchesTargetScript(rawName, lang)) {
    return rawName;
  }
  if (isRetailMissionTitleMatch(rawName, mission.scenario, flavor, true)) {
    const localized = pickLang(
      lang,
      flavor.nameEn,
      flavor.nameZh,
      flavor.nameDe,
      flavor.nameTh,
      flavor.nameVi
    );
    if (localized) return localized;
  }
  return rawName || mission.scenario;
}

/**
 * Resolves a campaign mission's briefing text:
 * - Preserves live localized briefings from `vera20k --probe --lang <tag>` or localized CSFs.
 * - Falls back to the full localized retail briefing + objectives when an older engine or
 *   offline preview supplies an English or mismatched-language retail briefing for a known
 *   retail YR mission.
 * - Never overwrites custom mod missions or non-retail scenarios.
 */
export function resolveLocalizedMissionBriefing(
  mission: { scenario: string; name?: string | null; briefing?: string | null },
  flavor: MissionFlavorMeta,
  lang: UiLang,
  fallbackHint: string
): string {
  const rawBriefing = (mission.briefing || '').trim();
  const localizedBriefing = pickLang(
    lang,
    flavor.briefingEn,
    flavor.briefingZh,
    flavor.briefingDe,
    flavor.briefingTh,
    flavor.briefingVi
  );
  if (!flavor.isKnownRetail) {
    return rawBriefing || localizedBriefing || fallbackHint;
  }
  if (!rawBriefing) {
    if (localizedBriefing && isRetailMissionTitleMatch(mission.name || '', mission.scenario, flavor, true)) {
      return localizedBriefing;
    }
    return fallbackHint;
  }
  const hasNonLatinScript = (text: string): boolean =>
    HAS_CJK_RE.test(text) ||
    HAS_CYRILLIC_RE.test(text) ||
    HAS_HANGUL_RE.test(text) ||
    HAS_ARABIC_RE.test(text) ||
    HAS_THAI_RE.test(text);

  if (lang === 'en') {
    const isNonEnglishRetail =
      hasNonLatinScript(rawBriefing) ||
      HAS_VI_DIACRITICS_RE.test(rawBriefing) ||
      /\b(?:Ziel|Mục\s+tiêu)\s+1\s*:/i.test(rawBriefing);
    if (
      isNonEnglishRetail &&
      localizedBriefing &&
      isRetailMissionTitleMatch(mission.name || '', mission.scenario, flavor, false)
    ) {
      return localizedBriefing;
    }
    return rawBriefing;
  }
  if (textAlreadyMatchesTargetScript(rawBriefing, lang)) {
    return rawBriefing;
  }
  // If this UI language does not carry its own offline retail briefing copy
  // (pickLang fell back to English), never overwrite a non-empty live localized
  // retail briefing from `--probe --lang <tag>` or a localized CSF.
  if (localizedBriefing === flavor.briefingEn) {
    return rawBriefing;
  }
  if (
    localizedBriefing &&
    isRetailMissionTitleMatch(mission.name || '', mission.scenario, flavor, false)
  ) {
    // For German (Latin script), preserve genuine German retail CSF briefings (`Ziel 1: ...`)
    // and replace non-empty briefings that are English or another non-German retail language.
    if (lang === 'de') {
      const isEnglishOrForeignRetail =
        (/\bObjective\s+1\s*:/i.test(rawBriefing) && !/\bZiel\s+1\s*:/i.test(rawBriefing)) ||
        hasNonLatinScript(rawBriefing) ||
        HAS_VI_DIACRITICS_RE.test(rawBriefing);
      if (isEnglishOrForeignRetail) {
        return localizedBriefing;
      }
      return rawBriefing;
    }
    return localizedBriefing;
  }
  return rawBriefing || localizedBriefing || fallbackHint;
}

const KNOWN_GROUP_ALIASES: Record<string, string> = {
  allied: 'Allied',
  allies: 'Allied',
  盟军: 'Allied',
  alliierte: 'Allied',
  สัมพันธมิตร: 'Allied',
  'đồng minh': 'Allied',
  soviet: 'Soviet',
  soviets: 'Soviet',
  苏军: 'Soviet',
  苏联: 'Soviet',
  sowjets: 'Soviet',
  โซเวียต: 'Soviet',
  'xô viết': 'Soviet',
  yuri: 'Yuri',
  yuris: 'Yuri',
  尤里: 'Yuri',
  ยูริ: 'Yuri',
  epsilon: 'Epsilon',
  厄普西隆: 'Epsilon',
  เอปซิลอน: 'Epsilon',
  foehn: 'Foehn',
  焚风: 'Foehn',
  เฟิน: 'Foehn',
  'foehn origins': 'Foehn Origins',
  焚风起源: 'Foehn Origins',
  'foehn-ursprünge': 'Foehn Origins',
  ปฐมบทเฟิน: 'Foehn Origins',
  'khởi nguồn foehn': 'Foehn Origins',
  origins: 'Origins',
  起源: 'Origins',
  ursprünge: 'Origins',
  ปฐมบท: 'Origins',
  'khởi nguồn': 'Origins',
  'special ops': 'Special Ops',
  specops: 'Special Ops',
  'special operations': 'Special Ops',
  特别行动: 'Special Ops',
  spezialeinsätze: 'Special Ops',
  ปฏิบัติการพิเศษ: 'Special Ops',
  'đặc nhiệm': 'Special Ops',
  'covert ops': 'Covert Ops',
  隐秘行动: 'Covert Ops',
  geheimeinsätze: 'Covert Ops',
  ปฏิบัติการลับ: 'Covert Ops',
  'điệp vụ bí mật': 'Covert Ops',
  challenge: 'Challenges',
  challenges: 'Challenges',
  挑战: 'Challenges',
  挑战任务: 'Challenges',
  herausforderungen: 'Challenges',
  ภารกิจท้าทาย: 'Challenges',
  'thử thách': 'Challenges',
  coop: 'Co-op',
  'co-op': 'Co-op',
  合作: 'Co-op',
  合作任务: 'Co-op',
  koop: 'Co-op',
  ภารกิจร่วมมือ: 'Co-op',
  'hợp tác': 'Co-op',
  tutorial: 'Tutorial',
  教学: 'Tutorial',
  教学训练: 'Tutorial',
  training: 'Tutorial',
  ฝึกซ้อม: 'Tutorial',
  'huấn luyện': 'Tutorial',
  prologue: 'Prologue',
  序幕: 'Prologue',
  prolog: 'Prologue',
  บทนำ: 'Prologue',
  'mở đầu': 'Prologue',
  epilogue: 'Epilogue',
  尾声: 'Epilogue',
  epilog: 'Epilogue',
  บทส่งท้าย: 'Epilogue',
  'hồi kết': 'Epilogue',
  bonus: 'Bonus',
  附加任务: 'Bonus',
  โบนัส: 'Bonus',
  'bổ sung': 'Bonus',
};

const CORE_FACTION_GROUPS = new Set(['Allied', 'Soviet', 'Yuri', 'Epsilon', 'Foehn']);

const FLAT_GROUP_LOCALIZED_LABELS: Record<
  string,
  { zh: string; de: string; th: string; vi: string }
> = {
  Allied: { zh: '盟军', de: 'Alliierte', th: 'สัมพันธมิตร', vi: 'Đồng Minh' },
  Soviet: { zh: '苏军', de: 'Sowjets', th: 'โซเวียต', vi: 'Xô Viết' },
  Yuri: { zh: '尤里', de: 'Yuri', th: 'ยูริ', vi: 'Yuri' },
  Epsilon: { zh: '厄普西隆', de: 'Epsilon', th: 'เอปซิลอน', vi: 'Epsilon' },
  Foehn: { zh: '焚风', de: 'Foehn', th: 'เฟิน', vi: 'Foehn' },
  'Foehn Origins': { zh: '焚风起源', de: 'Foehn-Ursprünge', th: 'ปฐมบทเฟิน', vi: 'Khởi nguồn Foehn' },
  Origins: { zh: '起源', de: 'Ursprünge', th: 'ปฐมบท', vi: 'Khởi nguồn' },
  'Special Ops': { zh: '特别行动', de: 'Spezialeinsätze', th: 'ปฏิบัติการพิเศษ', vi: 'Đặc nhiệm' },
  'Covert Ops': { zh: '隐秘行动', de: 'Geheimeinsätze', th: 'ปฏิบัติการลับ', vi: 'Điệp vụ bí mật' },
  Challenges: { zh: '挑战任务', de: 'Herausforderungen', th: 'ภารกิจท้าทาย', vi: 'Thử thách' },
  'Co-op': { zh: '合作任务', de: 'Koop', th: 'ภารกิจร่วมมือ', vi: 'Hợp tác' },
  Tutorial: { zh: '教学训练', de: 'Training', th: 'ฝึกซ้อม', vi: 'Huấn luyện' },
  Prologue: { zh: '序幕', de: 'Prolog', th: 'บทนำ', vi: 'Mở đầu' },
  Epilogue: { zh: '尾声', de: 'Epilog', th: 'บทส่งท้าย', vi: 'Hồi kết' },
  Bonus: { zh: '附加任务', de: 'Bonus', th: 'โบนัส', vi: 'Bổ sung' },
};

function localizeFlatGroupLabel(rawLabel: string, lang: UiLang): string {
  if (!Object.prototype.hasOwnProperty.call(FLAT_GROUP_LOCALIZED_LABELS, rawLabel)) {
    return rawLabel;
  }
  const entry = FLAT_GROUP_LOCALIZED_LABELS[rawLabel];
  return pickLang(lang, rawLabel, entry.zh, entry.de, entry.th, entry.vi);
}

const NEUTRAL_GROUP_LABELS = new Set([
  'Special Ops',
  'Covert Ops',
  'Challenges',
  'Co-op',
  'Tutorial',
  'Prologue',
  'Epilogue',
  'Bonus',
  'Other',
]);

function normalizeFlatGroupLabel(rawPrefix: string): string {
  const cleaned = rawPrefix.replace(/\s+/g, ' ').trim();
  const key = cleaned.toLowerCase();
  if (Object.prototype.hasOwnProperty.call(KNOWN_GROUP_ALIASES, key)) {
    return KNOWN_GROUP_ALIASES[key];
  }
  return cleaned
    .split(' ')
    .map((w) => (w.length > 0 ? w[0].toUpperCase() + w.slice(1).toLowerCase() : ''))
    .join(' ');
}

const KNOWN_GROUP_ALIAS_KEYS_DESC = Object.keys(KNOWN_GROUP_ALIASES).sort(
  (a, b) => b.length - a.length
);

function extractFlatCampaignGroupLabel(c: ProbeCampaign): string {
  const title = (c.name || c.description || '').trim();
  if (title) {
    // Pattern 1: "<Track> <Number>:" or "<Track> <Number> -" (Unicode letters, e.g. "Allied 08: ...", "Spezialeinsätze 02: ...", "สัมพันธมิตร 01: ...", "盟军 01A：...")
    const numbered = title.match(/^([\p{L}][\p{L}\s&-]{1,28}?)\s+\d{1,3}[A-Za-z]?\s*(?:[:：\-–]|$)/u);
    if (numbered) {
      return normalizeFlatGroupLabel(numbered[1]);
    }
    // Pattern 2: Any known localized track alias followed by optional number and colon/dash (e.g. "Special Ops: ...", "Alliierte: ...", "Đặc nhiệm: ...", "特别行动：...")
    const titleLow = title.toLowerCase();
    for (const aliasKey of KNOWN_GROUP_ALIAS_KEYS_DESC) {
      if (titleLow.startsWith(aliasKey)) {
        const rest = title.slice(aliasKey.length);
        if (/^(?:\s*\d{1,3}[A-Za-z]?)?\s*[:：\-–]/.test(rest)) {
          return KNOWN_GROUP_ALIASES[aliasKey];
        }
      }
    }
    // Pattern 3: Non-ASCII / Chinese prefix before optional number/suffix or colon (e.g. "盟军 01A：...", "焚风 02: ...")
    const cjk = title.match(/^([\u4e00-\u9fff]{2,8})\s*(?:\d{1,3}[A-Za-z]?\s*)?[:：\-–]/);
    if (cjk) {
      return normalizeFlatGroupLabel(cjk[1]);
    }
  }
  const combined = `${c.id || ''} ${c.scenario || ''}`.toUpperCase();
  if (/\bFOE/.test(combined)) return 'Foehn';
  if (/\bEPS/.test(combined)) return 'Epsilon';
  if (/\bYUR/.test(combined)) return 'Yuri';
  if (/\bSOV/.test(combined)) return 'Soviet';
  if (/\bALL/.test(combined)) return 'Allied';
  return 'Other';
}

/**
 * Filters `vera20k --probe` campaigns to primary (non-`debug_only`) tracks while
 * repairing a truncated retail `ALL1`/`SOV1` chain from the probe's own
 * `ALL02..`/`SOV02..` `debug_only` follow-up entries (for instance when a loose
 * override on mission 1 carries `EndOfGame=yes` and cuts off `MAPSELMD` chaining).
 * Verifies both the primary track and each appended follow-up scenario are known
 * retail missions for that faction so `BATTLEMD.INI` mods stay untouched.
 */
export function normalizeProbeCampaigns(raw: readonly ProbeCampaign[]): ProbeCampaign[] {
  if (raw.length === 0) return [];
  const primary = raw.filter((c) => !c.debug_only);
  if (primary.length === 0) return [...raw];
  const debugEntries = raw.filter((c) => c.debug_only);
  if (debugEntries.length === 0) return primary;

  const isKnownRetailForPrefix = (scenario: string, prefix: 'ALL' | 'SOV'): boolean => {
    const baseName = scenario.trim().split(/[\\/]/).pop() || '';
    const key = baseName.toUpperCase().replace(/\.(MAP|YRM|MPR)$/i, '');
    if (!key.startsWith(prefix)) return false;
    return getMissionFlavor(scenario).isKnownRetail;
  };

  return primary.map((camp) => {
    const cidUp = camp.id.trim().toUpperCase();
    const prefix: 'ALL' | 'SOV' | null = cidUp === 'ALL1' ? 'ALL' : cidUp === 'SOV1' ? 'SOV' : null;
    if (!prefix) return camp;

    const baseMissions =
      camp.missions && camp.missions.length > 0
        ? [...camp.missions]
        : normalizeCampaignScenarioKey(camp.scenario)
          ? [{ scenario: camp.scenario, name: camp.name || camp.description || camp.scenario, briefing: '' }]
          : [];
    const leadScenario = baseMissions[0]?.scenario || camp.scenario;
    if (!leadScenario || !isKnownRetailForPrefix(leadScenario, prefix)) {
      return camp;
    }

    const pattern = new RegExp(`^${prefix}(\\d{2})$`);
    const followUps = debugEntries
      .map((entry) => {
        const match = entry.id.trim().toUpperCase().match(pattern);
        if (!match) return null;
        const order = Number(match[1]);
        return order >= 2 ? { order, entry } : null;
      })
      .filter((x): x is { order: number; entry: ProbeCampaign } => x !== null)
      .sort((a, b) => a.order - b.order);

    if (followUps.length === 0) return camp;

    const seen = new Set(baseMissions.map((m) => normalizeCampaignScenarioKey(m.scenario)));
    let added = false;

    for (const { entry } of followUps) {
      const entryMissions =
        entry.missions && entry.missions.length > 0
          ? entry.missions
          : normalizeCampaignScenarioKey(entry.scenario)
            ? [{ scenario: entry.scenario, name: entry.name || entry.description || entry.scenario, briefing: '' }]
            : [];
      for (const m of entryMissions) {
        const key = normalizeCampaignScenarioKey(m.scenario);
        if (!key || seen.has(key) || !isKnownRetailForPrefix(m.scenario, prefix)) continue;
        seen.add(key);
        baseMissions.push(m);
        added = true;
      }
    }

    return added ? { ...camp, missions: baseMissions } : camp;
  });
}

/**
 * Organizes `--probe` campaigns for the Campaign UI:
 * - Multi-mission campaigns (like Retail YR's Allied/Soviet 7-mission chains) keep their native campaign tabs.
 * - Flat single-mission mod catalogs (like Mental Omega's 70+ CNCNet `client_campaigns()` rows) are
 *   automatically grouped by faction/track (`Allied`, `Soviet`, `Epsilon`, `Foehn`, `Special Ops`, ...)
 *   so the header stays clean and all missions browse cleanly in the left panel.
 */
export function buildCampaignUiGroups(
  campaigns: readonly ProbeCampaign[],
  opts: { alliedTag: string; sovietTag: string; lang: UiLang }
): CampaignUiGroup[] {
  if (campaigns.length === 0) return [];
  const singleMissionCount = campaigns.filter((c) => (c.missions?.length || 1) <= 1).length;
  const isFlatCatalog =
    campaigns.length > 4 && singleMissionCount >= Math.ceil(campaigns.length * 0.6);

  if (!isFlatCatalog) {
    return campaigns.map((c) => {
      const cidUp = c.id.trim().toUpperCase();
      const isRetailCanonical = cidUp === 'ALL1' || cidUp === 'SOV1';
      const faction = detectCampaignFaction(c.id, c.scenario, c.name || c.description);
      const label =
        cidUp === 'ALL1'
          ? opts.alliedTag
          : cidUp === 'SOV1'
            ? opts.sovietTag
            : c.description?.trim() || c.name.trim() || c.id;
      const rawMissions =
        c.missions && c.missions.length > 0
          ? c.missions
          : [{ scenario: c.scenario, name: c.name || c.description || c.scenario, briefing: '' }];
      return {
        id: c.id,
        label,
        faction,
        isRetailCanonical,
        isGroupedFlatList: false,
        missions: rawMissions.map((m) => ({
          scenario: m.scenario,
          name: m.name.trim() || m.scenario,
          briefing: m.briefing || '',
          sourceCampaignId: c.id,
        })),
      };
    });
  }

  const buckets = new Map<string, CampaignUiMission[]>();
  for (const c of campaigns) {
    const groupLabel = extractFlatCampaignGroupLabel(c);
    let list = buckets.get(groupLabel);
    if (!list) {
      list = [];
      buckets.set(groupLabel, list);
    }
    const rawMissions =
      c.missions && c.missions.length > 0
        ? c.missions
        : [{ scenario: c.scenario, name: c.name || c.description || c.scenario, briefing: '' }];
    for (const m of rawMissions) {
      list.push({
        scenario: m.scenario,
        name: m.name.trim() || c.name.trim() || m.scenario,
        briefing: m.briefing || '',
        sourceCampaignId: c.id,
      });
    }
  }

  // Compact rare single-mission non-core groups into 'Other' when there are many groups
  if (buckets.size > 6) {
    const compacted = new Map<string, CampaignUiMission[]>();
    const otherBucket: CampaignUiMission[] = [];
    for (const [label, list] of buckets.entries()) {
      if (label === 'Other' || (list.length === 1 && !CORE_FACTION_GROUPS.has(label))) {
        otherBucket.push(...list);
      } else {
        compacted.set(label, list);
      }
    }
    if (otherBucket.length > 0) {
      compacted.set('Other', otherBucket);
    }
    buckets.clear();
    for (const [k, v] of compacted.entries()) buckets.set(k, v);
  }

  const groups: CampaignUiGroup[] = [];
  const usedIds = new Set<string>();
  for (const [rawLabel, missions] of buckets.entries()) {
    const displayLabel =
      rawLabel === 'Other'
        ? buckets.size === 1
          ? pickLang(opts.lang, 'All Missions', '全部任务', 'Alle Missionen', 'ทุกภารกิจ', 'Tất cả nhiệm vụ')
          : pickLang(opts.lang, 'Other', '其他行动', 'Sonstige', 'อื่น ๆ', 'Khác')
        : localizeFlatGroupLabel(rawLabel, opts.lang);
    const slug =
      rawLabel
        .toLowerCase()
        .replace(/[^a-z0-9\u4e00-\u9fff]+/g, '-')
        .replace(/^-|-$/g, '') || 'other';
    let id = `group:${slug}`;
    if (usedIds.has(id)) {
      let suffix = 2;
      while (usedIds.has(`${id}-${suffix}`)) suffix += 1;
      id = `${id}-${suffix}`;
    }
    usedIds.add(id);
    const faction = NEUTRAL_GROUP_LABELS.has(rawLabel)
      ? 'neutral'
      : detectCampaignFaction(rawLabel, missions[0]?.scenario, rawLabel);
    groups.push({
      id,
      label: displayLabel,
      faction,
      isRetailCanonical: false,
      isGroupedFlatList: true,
      missions,
    });
  }
  return groups;
}

export function normalizeCampaignScenarioKey(scenario: string): string {
  return scenario.trim().toUpperCase();
}

export function loadCampaignMedals(): CampaignMedalsMap {
  try {
    const raw = window.localStorage.getItem(CAMPAIGN_MEDALS_STORAGE_KEY);
    if (!raw) return {};
    const parsed = JSON.parse(raw);
    if (!parsed || typeof parsed !== 'object') return {};
    const out: CampaignMedalsMap = {};
    for (const [k, v] of Object.entries(parsed as Record<string, unknown>)) {
      if (v === 0 || v === 1 || v === 2) {
        out[normalizeCampaignScenarioKey(k)] = v;
      }
    }
    return out;
  } catch {
    return {};
  }
}

export function saveCampaignMedal(
  current: CampaignMedalsMap,
  scenario: string,
  difficulty: number
): CampaignMedalsMap {
  const key = normalizeCampaignScenarioKey(scenario);
  if (!key) return current;
  const clamped = (difficulty >= 2 ? 2 : difficulty <= 0 ? 0 : 1) as 0 | 1 | 2;
  const prev = current[key];
  if (prev !== undefined && prev >= clamped) return current;
  const next: CampaignMedalsMap = { ...current, [key]: clamped };
  try {
    window.localStorage.setItem(CAMPAIGN_MEDALS_STORAGE_KEY, JSON.stringify(next));
  } catch {
    // ignore storage errors in restricted contexts
  }
  return next;
}

export function renderCampaignMedalBadgeHtml(
  difficulty: 0 | 1 | 2 | undefined,
  lang: UiLang
): string {
  if (difficulty === undefined) return '';
  if (difficulty === 2) {
    const label = pickLang(lang, 'Brutal', '冷酷通关', 'Brutal', 'โหดเหี้ยม', 'Tàn khốc');
    return `<span class="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-[2px] text-[10px] font-mono font-bold uppercase bg-[#3b2806]/90 border border-[#fbbf24]/65 text-[#fde68a]" title="${label}">★ ${label}</span>`;
  }
  if (difficulty === 1) {
    const label = pickLang(lang, 'Normal', '中等通关', 'Mittel', 'ปกติ', 'Bình thường');
    return `<span class="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-[2px] text-[10px] font-mono font-semibold uppercase bg-[#162a42]/90 border border-[#93c5fd]/55 text-[#dbeafe]" title="${label}">★ ${label}</span>`;
  }
  const label = pickLang(lang, 'Easy', '简单通关', 'Leicht', 'ง่าย', 'Dễ');
  return `<span class="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-[2px] text-[10px] font-mono font-semibold uppercase bg-[#2c1c12]/90 border border-[#d97706]/55 text-[#fdba74]" title="${label}">★ ${label}</span>`;
}
