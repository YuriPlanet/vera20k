import type { ProbeCampaign } from '../backend/tauriBridge';
import { pickLang, type UiLang } from '../i18n/translations';

export type CampaignFaction = 'allied' | 'soviet' | 'yuri' | 'epsilon' | 'foehn' | 'neutral';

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
  fallbackArt: string;
  crestSvg: string;
}

export interface MissionFlavorMeta {
  isKnownRetail: boolean;
  locationEn: string;
  locationZh: string;
  locationDe: string;
  locationTh: string;
  locationVi: string;
  theater: 'Urban' | 'Desert' | 'Snow' | 'Lunar' | 'Temperate' | null;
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
        'linear-gradient(135deg, rgba(110, 18, 22, 0.88) 0%, rgba(40, 11, 20, 0.78) 52%, rgba(9, 14, 28, 0.92) 100%)',
      borderRgba: 'rgba(248, 113, 113, 0.45)',
      fallbackArt: '/assets/maps/snow.webp',
      crestSvg: `<svg width="26" height="26" viewBox="0 0 32 32" fill="none" aria-hidden="true" class="shrink-0"><circle cx="16" cy="16" r="14" fill="rgba(127,29,29,0.75)" stroke="#fca5a5" stroke-width="1.4"/><polygon points="16,5.5 18.9,12.1 26,12.8 20.6,17.5 22.2,24.5 16,20.8 9.8,24.5 11.4,17.5 6,12.8 13.1,12.1" fill="#fbbf24" stroke="#7c2d12" stroke-width="0.9" stroke-linejoin="round"/></svg>`,
    };
  }
  if (faction === 'yuri' || faction === 'epsilon') {
    const isEps = faction === 'epsilon';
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
        'linear-gradient(135deg, rgba(76, 29, 120, 0.88) 0%, rgba(34, 15, 58, 0.8) 52%, rgba(9, 14, 28, 0.92) 100%)',
      borderRgba: 'rgba(192, 132, 252, 0.48)',
      fallbackArt: '/assets/maps/desert.webp',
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
        'linear-gradient(135deg, rgba(13, 84, 86, 0.88) 0%, rgba(12, 42, 56, 0.82) 52%, rgba(7, 14, 28, 0.92) 100%)',
      borderRgba: 'rgba(45, 212, 191, 0.48)',
      fallbackArt: '/assets/maps/veralive.webp',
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
        'linear-gradient(135deg, rgba(24, 46, 86, 0.88) 0%, rgba(13, 24, 50, 0.82) 52%, rgba(7, 14, 28, 0.92) 100%)',
      borderRgba: 'rgba(147, 197, 253, 0.42)',
      fallbackArt: '/assets/maps/urban.webp',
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
      'linear-gradient(135deg, rgba(16, 62, 128, 0.88) 0%, rgba(10, 30, 68, 0.8) 52%, rgba(7, 14, 28, 0.92) 100%)',
    borderRgba: 'rgba(96, 184, 255, 0.48)',
    fallbackArt: '/assets/maps/urban.webp',
    crestSvg: `<svg width="26" height="26" viewBox="0 0 32 32" fill="none" aria-hidden="true" class="shrink-0"><circle cx="16" cy="16" r="14" fill="rgba(16,58,120,0.78)" stroke="#93c5fd" stroke-width="1.4"/><path d="M7 13.5 L16 9 L25 13.5 L21.5 16.5 L23.5 21 L16 18.2 L8.5 21 L10.5 16.5 Z" fill="#e0f2fe" stroke="#1e3a8a" stroke-width="0.9" stroke-linejoin="round"/><polygon points="16,12 18.5,16 16,23.5 13.5,16" fill="#60a5fa"/></svg>`,
  };
}

const YR_MISSION_FLAVOR: Record<string, MissionFlavorMeta> = {
  ALL01UMD: {
    isKnownRetail: true,
    locationEn: 'San Francisco, USA',
    locationZh: '美国 · 旧金山',
    locationDe: 'San Francisco, USA',
    locationTh: 'ซานฟรานซิสโก, สหรัฐอเมริกา',
    locationVi: 'San Francisco, Hoa Kỳ',
    theater: 'Urban',
    art: '/assets/maps/urban.webp',
    briefingEn:
      "Power up Einstein's Time Machine on Alcatraz Island and hold off Yuri's coastal assault before the Psychic Dominator activates.",
    briefingZh: '在恶魔岛为爱因斯坦的时间机器充能，在心灵控制器启动前击退尤里的海岸攻势。',
    briefingDe:
      'Versorge Einsteins Zeitmaschine auf Alcatraz mit Energie und halte Yuris Küstenangriff auf, bevor der Psychodominator aktiviert wird.',
    briefingTh:
      'จ่ายพลังงานให้เครื่องย้อนเวลาของไอน์สไตน์บนเกาะอัลคาทราซ และต้านการบุกชายฝั่งของยูริก่อนที่เครื่องสะกดจิตจะทำงาน',
    briefingVi:
      'Cấp điện cho Cỗ Máy Thời Gian của Einstein trên đảo Alcatraz và đẩy lùi cuộc đổ bộ của Yuri trước khi Thiết Bị Thống Trị Tâm Linh kích hoạt.',
  },
  ALL02UMD: {
    isKnownRetail: true,
    locationEn: 'Hollywood, USA',
    locationZh: '美国 · 好莱坞',
    locationDe: 'Hollywood, USA',
    locationTh: 'ฮอลลีวูด, สหรัฐอเมริกา',
    locationVi: 'Hollywood, Hoa Kỳ',
    theater: 'Urban',
    art: '/assets/maps/urban.webp',
    briefingEn:
      "Liberate Los Angeles from Yuri's Grinders and rally local resistance forces to reclaim the city.",
    briefingZh: '解放被尤里部队回收站占领的洛杉矶，集结当地抵抗力量夺回城市。',
    briefingDe:
      'Befreie Los Angeles von Yuris Fleischwölfen und sammle lokale Widerstandskräfte, um die Stadt zurückzuerobern.',
    briefingTh:
      'ปลดปล่อยลอสแอนเจลิสจากเครื่องบดของยูริ และรวบรวมกองกำลังต่อต้านในพื้นที่เพื่อยึดเมืองคืน',
    briefingVi:
      'Giải phóng Los Angeles khỏi các trạm nghiền của Yuri và tập hợp lực lượng kháng chiến địa phương giành lại thành phố.',
  },
  ALL03UMD: {
    isKnownRetail: true,
    locationEn: 'Seattle, USA',
    locationZh: '美国 · 西雅图',
    locationDe: 'Seattle, USA',
    locationTh: 'ซีแอตเทิล, สหรัฐอเมริกา',
    locationVi: 'Seattle, Hoa Kỳ',
    theater: 'Urban',
    art: '/assets/maps/urban.webp',
    briefingEn:
      "Protect Massivesoft headquarters and destroy Yuri's forward Psychic Beacon before he drains Allied funding.",
    briefingZh: '守卫巨软总部，在尤里榨干盟军资金前摧毁其前线心灵信标。',
    briefingDe:
      'Beschütze das Massivesoft-Hauptquartier und zerstöre Yuris Psychosignal, bevor er die Finanzen der Alliierten plündert.',
    briefingTh:
      'คุ้มกันสำนักงานใหญ่ Massivesoft และทำลายเสาสัญญาณจิตแนวหน้าของยูริก่อนที่งบประมาณสัมพันธมิตรจะถูกสูบหมด',
    briefingVi:
      'Bảo vệ trụ sở Massivesoft và phá hủy Trạm Phát Tâm Linh tiền phương của Yuri trước khi hắn rút cạn ngân quỹ Đồng Minh.',
  },
  ALL04DMD: {
    isKnownRetail: true,
    locationEn: 'Cairo, Egypt',
    locationZh: '埃及 · 开罗',
    locationDe: 'Kairo, Ägypten',
    locationTh: 'ไคโร, อียิปต์',
    locationVi: 'Cairo, Ai Cập',
    theater: 'Desert',
    art: '/assets/maps/desert.webp',
    briefingEn:
      "Rescue Professor Einstein from Yuri's desert compound near the Great Pyramids and neutralize the Psychic Amplifier.",
    briefingZh: '从金字塔附近的尤里沙漠基地救出爱因斯坦教授，并摧毁心灵增幅器。',
    briefingDe:
      'Rette Professor Einstein aus Yuris Wüstenkomplex nahe den Pyramiden und schalte den Psychoverstärker aus.',
    briefingTh:
      'ช่วยเหลือศาสตราจารย์ไอน์สไตน์จากฐานทะเลทรายของยูริใกล้กับมหาพีระมิด และทำลายเครื่องขยายพลังจิต',
    briefingVi:
      'Giải cứu Giáo sư Einstein khỏi căn cứ sa mạc của Yuri gần Đại Kim Tự Tháp và vô hiệu hóa Bộ Khuếch Đại Tâm Linh.',
  },
  ALL05UMD: {
    isKnownRetail: true,
    locationEn: 'Sydney, Australia',
    locationZh: '澳大利亚 · 悉尼',
    locationDe: 'Sydney, Australien',
    locationTh: 'ซิดนีย์, ออสเตรเลีย',
    locationVi: 'Sydney, Úc',
    theater: 'Urban',
    art: '/assets/maps/veralive.webp',
    briefingEn:
      "Infiltrate Yuri's cloning facility in Sydney Harbor and stop him from replacing Allied world leaders.",
    briefingZh: '渗透悉尼港的尤里克隆设施，阻止他用克隆体替换盟军各国领袖。',
    briefingDe:
      'Infiltriere Yuris Klonanlage im Hafen von Sydney und verhindere, dass er alliierte Staatschefs ersetzt.',
    briefingTh:
      'แทรกซึมศูนย์โคลนนิงของยูริที่อ่าวซิดนีย์ และหยุดแผนสับเปลี่ยนผู้นำโลกฝ่ายสัมพันธมิตร',
    briefingVi:
      'Xâm nhập cơ sở nhân bản của Yuri tại cảng Sydney và ngăn hắn đánh tráo các nhà lãnh đạo Đồng Minh.',
  },
  ALL06UMD: {
    isKnownRetail: true,
    locationEn: 'London, United Kingdom',
    locationZh: '英国 · 伦敦',
    locationDe: 'London, Großbritannien',
    locationTh: 'ลอนดอน, สหราชอาณาจักร',
    locationVi: 'London, Vương Quốc Anh',
    theater: 'Urban',
    art: '/assets/maps/urban.webp',
    briefingEn:
      'Defend Parliament House during the Allied-Soviet peace treaty signing while Yuri launches a massive surprise attack.',
    briefingZh: '在盟苏和平条约签署期间死守英国国会大厦，抵御尤里的大规模突袭。',
    briefingDe:
      'Verteidige das Parlament während der Unterzeichnung des alliiert-sowjetischen Friedensvertrags gegen Yuris Überraschungsangriff.',
    briefingTh:
      'ปกป้องอาคารรัฐสภาระหว่างพิธีลงนามสนธิสัญญาสันติภาพสัมพันธมิตร-โซเวียต จากการจู่โจมสายฟ้าแลบของยูริ',
    briefingVi:
      'Bảo vệ Tòa Quốc Hội trong lễ ký hiệp ước hòa bình Đồng Minh – Liên Xô trước cuộc tập kích quy mô lớn của Yuri.',
  },
  ALL07SMD: {
    isKnownRetail: true,
    locationEn: 'Tierra del Fuego, Antarctica',
    locationZh: '南极 · 火地岛',
    locationDe: 'Feuerland, Antarktis',
    locationTh: 'เตียร์ราเดลฟวยโก, แอนตาร์กติกา',
    locationVi: 'Tierra del Fuego, Nam Cực',
    theater: 'Snow',
    art: '/assets/maps/snow.webp',
    briefingEn:
      "Coordinate a joint Allied-Soviet assault across the frozen archipelago to destroy Yuri's final Psychic Dominator fortress.",
    briefingZh: '指挥盟军与苏军联合编队横渡冰封群岛，彻底摧毁尤里最后的心灵控制要塞。',
    briefingDe:
      'Koordiniere einen gemeinsamen alliiert-sowjetischen Angriff über das vereiste Archipel auf Yuris letzte Psychodominator-Festung.',
    briefingTh:
      'ประสานกองกำลังผสมสัมพันธมิตร-โซเวียตบุกข้ามหมู่เกาะน้ำแข็ง เพื่อทำลายป้อมปราการเครื่องสะกดจิตแห่งสุดท้ายของยูริ',
    briefingVi:
      'Chỉ huy liên quân Đồng Minh – Liên Xô vượt quần đảo băng giá để san phẳng pháo đài Thống Trị Tâm Linh cuối cùng của Yuri.',
  },
  SOV01UMD: {
    isKnownRetail: true,
    locationEn: 'San Francisco, USA',
    locationZh: '美国 · 旧金山',
    locationDe: 'San Francisco, USA',
    locationTh: 'ซานฟรานซิสโก, สหรัฐอเมริกา',
    locationVi: 'San Francisco, Hoa Kỳ',
    theater: 'Urban',
    art: '/assets/maps/urban.webp',
    briefingEn:
      "Capture the Allied Time Machine in San Francisco before Yuri's fleet locks down the bay and rewrites history.",
    briefingZh: '在尤里舰队封锁海湾并改写历史前，夺取旧金山的盟军时间机器。',
    briefingDe:
      'Erobere die alliierte Zeitmaschine in San Francisco, bevor Yuris Flotte die Bucht abriegelt und die Geschichte umschreibt.',
    briefingTh:
      'ยึดเครื่องย้อนเวลาของสัมพันธมิตรในซานฟรานซิสโก ก่อนที่กองเรือของยูริจะปิดล้อมอ่าวและเขียนประวัติศาสตร์ใหม่',
    briefingVi:
      'Chiếm Cỗ Máy Thời Gian của Đồng Minh tại San Francisco trước khi hạm đội Yuri phong tỏa vịnh và viết lại lịch sử.',
  },
  SOV02SMD: {
    isKnownRetail: true,
    locationEn: 'Black Forest, Germany',
    locationZh: '德国 · 黑森林',
    locationDe: 'Schwarzwald, Deutschland',
    locationTh: 'แบล็กฟอเรสต์, เยอรมนี',
    locationVi: 'Rừng Đen, Đức',
    theater: 'Snow',
    art: '/assets/maps/snow.webp',
    briefingEn:
      "Push through Allied Prism defenses in the Black Forest and eliminate Einstein's laboratory before the Chronosphere comes online.",
    briefingZh: '突破黑森林中的盟军光棱防线，在超时空传送仪上线前摧毁爱因斯坦实验室。',
    briefingDe:
      'Durchbrich die alliierten Prismaverteidigungen im Schwarzwald und zerstöre Einsteins Labor, bevor die Chronosphäre einsatzbereit ist.',
    briefingTh:
      'บุกทะลวงแนวป้องกันปริซึมของสัมพันธมิตรในป่าดำ และทำลายห้องทดลองของไอน์สไตน์ก่อนที่โครโนสเฟียร์จะพร้อมใช้งาน',
    briefingVi:
      'Đột phá tuyến phòng thủ Lăng Kính của Đồng Minh tại Rừng Đen và phá hủy phòng thí nghiệm của Einstein trước khi Chronosphere hoạt động.',
  },
  SOV03UMD: {
    isKnownRetail: true,
    locationEn: 'London, United Kingdom',
    locationZh: '英国 · 伦敦',
    locationDe: 'London, Großbritannien',
    locationTh: 'ลอนดอน, สหราชอาณาจักร',
    locationVi: 'London, Vương Quốc Anh',
    theater: 'Urban',
    art: '/assets/maps/urban.webp',
    briefingEn:
      "Break Yuri's Psychic Beacon controlling Allied forces in London and secure the Thames riverfront for the Soviet Union.",
    briefingZh: '摧毁控制伦敦盟军的心灵信标，为苏联夺取泰晤士河沿岸控制权。',
    briefingDe:
      'Zerstöre Yuris Psychosignal, das die alliierten Truppen in London kontrolliert, und sichere die Themse für die Sowjetunion.',
    briefingTh:
      'ทำลายเสาสัญญาณจิตของยูริที่ควบคุมกองทัพสัมพันธมิตรในลอนดอน และยึดแนวแม่น้ำเทมส์ให้สหภาพโซเวียต',
    briefingVi:
      'Phá hủy Trạm Phát Tâm Linh của Yuri đang khống chế quân Đồng Minh tại London và kiểm soát bờ sông Thames cho Liên Xô.',
  },
  SOV04DMD: {
    isKnownRetail: true,
    locationEn: 'Casablanca, Morocco',
    locationZh: '摩洛哥 · 卡萨布兰卡',
    locationDe: 'Casablanca, Marokko',
    locationTh: 'คาซาบลังกา, โมร็อกโก',
    locationVi: 'Casablanca, Ma-rốc',
    theater: 'Desert',
    art: '/assets/maps/desert.webp',
    briefingEn:
      "Locate Premier Romanov's downed aircraft in the North African desert and escort him safely to the Soviet evacuation airport.",
    briefingZh: '在北非沙漠搜寻罗曼诺夫总理的坠机残骸，并将其安全护送至苏军撤离机场。',
    briefingDe:
      'Finde Premier Romanovs abgestürztes Flugzeug in der nordafrikanischen Wüste und eskortiere ihn sicher zum sowjetischen Flughafen.',
    briefingTh:
      'ค้นหาเครื่องบินของนายกฯ โรมานอฟที่ตกในทะเลทรายแอฟริกาเหนือ และคุ้มกันท่านไปยังสนามบินอพยพโซเวียตอย่างปลอดภัย',
    briefingVi:
      'Tìm máy bay gặp nạn của Thủ tướng Romanov trên sa mạc Bắc Phi và hộ tống ông an toàn tới sân bay sơ tán của Liên Xô.',
  },
  SOV05UMD: {
    isKnownRetail: true,
    locationEn: 'Easter Island, Pacific',
    locationZh: '太平洋 · 复活节岛',
    locationDe: 'Osterinsel, Pazifik',
    locationTh: 'เกาะอีสเตอร์, แปซิฟิก',
    locationVi: 'Đảo Phục Sinh, Thái Bình Dương',
    theater: 'Temperate',
    art: '/assets/maps/veralive.webp',
    briefingEn:
      "Clear Yuri's submarine pens and coastal defenses across the Pacific archipelago to uncover his off-world escape plan.",
    briefingZh: '肃清太平洋群岛上的尤里潜艇基地与海岸防线，揭露他的太空逃亡计划。',
    briefingDe:
      'Räume Yuris U-Boot-Bunker und Küstenverteidigungen auf dem Pazifik-Archipel und decke seinen Fluchtplan ins All auf.',
    briefingTh:
      'กวาดล้างอู่เรือดำน้ำและแนวป้องกันชายฝั่งของยูริในหมู่เกาะแปซิฟิก เพื่อเปิดโปงแผนหลบหนีออกนอกโลก',
    briefingVi:
      'Quét sạch căn cứ tàu ngầm và phòng tuyến bờ biển của Yuri trên quần đảo Thái Bình Dương để vạch trần kế hoạch trốn thoát ra ngoài không gian.',
  },
  SOV06LMD: {
    isKnownRetail: true,
    locationEn: 'Sea of Tranquility, Moon',
    locationZh: '月球 · 静海',
    locationDe: 'Meer der Ruhe, Mond',
    locationTh: 'ทะเลแห่งความสงบ, ดวงจันทร์',
    locationVi: 'Biển Tĩnh Lặng, Mặt Trăng',
    theater: 'Lunar',
    art: '/assets/maps/snow.webp',
    briefingEn:
      "Deploy Soviet Cosmonauts onto the lunar surface and obliterate Yuri's hidden moon command base.",
    briefingZh: '将苏联宇航兵部署至月球表面，彻底摧毁尤里隐藏在月球的指挥基地。',
    briefingDe:
      'Lande sowjetische Kosmonauten auf der Mondoberfläche und vernichte Yuris verborgene Mond-Kommandobasis.',
    briefingTh:
      'ส่งนักบินอวกาศโซเวียตลงสู่พื้นผิวดวงจันทร์ และถล่มฐานบัญชาการลับบนดวงจันทร์ของยูริให้สิ้นซาก',
    briefingVi:
      'Đổ bộ Phi Hành Gia Liên Xô lên bề mặt Mặt Trăng và xóa sổ căn cứ chỉ huy bí mật của Yuri.',
  },
  SOV07TMD: {
    isKnownRetail: true,
    locationEn: 'Transylvania, Romania',
    locationZh: '罗马尼亚 · 特兰西瓦尼亚',
    locationDe: 'Transsilvanien, Rumänien',
    locationTh: 'ทรานซิลเวเนีย, โรมาเนีย',
    locationVi: 'Transylvania, Romania',
    theater: 'Temperate',
    art: '/assets/maps/veralive.webp',
    briefingEn:
      "Storm Yuri's ancestral fortress in Transylvania, shatter his Psychic Dominator, and bring an end to his empire.",
    briefingZh: '强攻尤里位于特兰西瓦尼亚的祖传堡垒，摧毁心灵控制器并终结他的帝国。',
    briefingDe:
      'Stürme Yuris Festung in Transsilvanien, zerstöre seinen Psychodominator und setze seinem Imperium ein Ende.',
    briefingTh:
      'บุกถล่มป้อมปราการบรรพบุรุษของยูริในทรานซิลเวเนีย ทำลายเครื่องสะกดจิต และปิดฉากจักรวรรดิของยูริ',
    briefingVi:
      'Tấn công pháo đài tổ tiên của Yuri tại Transylvania, đập tan Thiết Bị Thống Trị Tâm Linh và chấm dứt đế chế của hắn.',
  },
};

export function getMissionFlavor(scenario: string, fallbackArt = '/assets/maps/urban.webp'): MissionFlavorMeta {
  const baseName = scenario.trim().split(/[\\/]/).pop() || '';
  const key = baseName.toUpperCase().replace(/\.(MAP|YRM|MPR)$/i, '');
  if (YR_MISSION_FLAVOR[key]) return YR_MISSION_FLAVOR[key];
  // Only infer theater from 6th-char code when filename strictly follows YR retail `XXX##[UDSLT]MD` format
  if (/^[A-Z]{3}\d{2}[UDSLT]MD$/.test(key)) {
    const code = key[5];
    if (code === 'D') {
      return {
        isKnownRetail: false,
        locationEn: 'Desert Theater',
        locationZh: '沙漠战区',
        locationDe: 'Wüstengebiet',
        locationTh: 'สมรภูมิทะเลทราย',
        locationVi: 'Chiến trường Sa mạc',
        theater: 'Desert',
        art: '/assets/maps/desert.webp',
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
        locationEn: 'Arctic Theater',
        locationZh: '雪地战区',
        locationDe: 'Arktisgebiet',
        locationTh: 'สมรภูมิหิมะ',
        locationVi: 'Chiến trường Băng tuyết',
        theater: 'Snow',
        art: '/assets/maps/snow.webp',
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
        locationEn: 'Lunar Theater',
        locationZh: '月球战区',
        locationDe: 'Mondgebiet',
        locationTh: 'สมรภูมิดวงจันทร์',
        locationVi: 'Chiến trường Mặt Trăng',
        theater: 'Lunar',
        art: '/assets/maps/snow.webp',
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
        locationEn: 'Temperate Theater',
        locationZh: '温带战区',
        locationDe: 'Gemäßigte Zone',
        locationTh: 'สมรภูมิเขตอบอุ่น',
        locationVi: 'Chiến trường Ôn đới',
        theater: 'Temperate',
        art: '/assets/maps/veralive.webp',
        briefingEn: '',
        briefingZh: '',
        briefingDe: '',
        briefingTh: '',
        briefingVi: '',
      };
    }
    return {
      isKnownRetail: false,
      locationEn: 'Urban Theater',
      locationZh: '城市战区',
      locationDe: 'Stadtgebiet',
      locationTh: 'สมรภูมิเขตเมือง',
      locationVi: 'Chiến trường Đô thị',
      theater: 'Urban',
      art: '/assets/maps/urban.webp',
      briefingEn: '',
      briefingZh: '',
      briefingDe: '',
      briefingTh: '',
      briefingVi: '',
    };
  }
  return {
    isKnownRetail: false,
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

const KNOWN_GROUP_ALIASES: Record<string, string> = {
  allied: 'Allied',
  allies: 'Allied',
  soviet: 'Soviet',
  soviets: 'Soviet',
  yuri: 'Yuri',
  yuris: 'Yuri',
  epsilon: 'Epsilon',
  foehn: 'Foehn',
  'foehn origins': 'Foehn Origins',
  origins: 'Origins',
  'special ops': 'Special Ops',
  specops: 'Special Ops',
  'special operations': 'Special Ops',
  'covert ops': 'Covert Ops',
  challenge: 'Challenges',
  challenges: 'Challenges',
  coop: 'Co-op',
  'co-op': 'Co-op',
  tutorial: 'Tutorial',
  prologue: 'Prologue',
  epilogue: 'Epilogue',
  bonus: 'Bonus',
};

const CORE_FACTION_GROUPS = new Set(['Allied', 'Soviet', 'Yuri', 'Epsilon', 'Foehn']);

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
  const alias = KNOWN_GROUP_ALIASES[cleaned.toLowerCase()];
  if (alias) return alias;
  return cleaned
    .split(' ')
    .map((w) => (w.length > 0 ? w[0].toUpperCase() + w.slice(1).toLowerCase() : ''))
    .join(' ');
}

function extractFlatCampaignGroupLabel(c: ProbeCampaign): string {
  const title = (c.name || c.description || '').trim();
  if (title) {
    // Pattern 1: "<Track> <Number>:" or "<Track> <Number> -" (e.g. "Allied 08: WRONG SIDE", "Foehn Origins 01: ...")
    const numbered = title.match(/^([A-Za-z][A-Za-z\s&-]{1,22}?)\s+\d{1,3}[A-Za-z]?\s*(?:[:\-–]|$)/);
    if (numbered) {
      return normalizeFlatGroupLabel(numbered[1]);
    }
    // Pattern 2: Known track prefix followed by colon/dash (e.g. "Special Ops: Operation X", "Allied: Prologue")
    const prefixed = title.match(
      /^(Allied|Allies|Soviet|Soviets|Yuri|Epsilon|Foehn Origins|Foehn|Origins|Special Ops|SpecOps|Covert Ops|Challenges?|Co-?op|Tutorial|Prologue|Epilogue|Bonus)\s*[:\-–]/i
    );
    if (prefixed) {
      return normalizeFlatGroupLabel(prefixed[1]);
    }
    // Pattern 3: Non-ASCII / Chinese prefix before number or colon (e.g. "盟军 01：...", "焚风 02: ...")
    const cjk = title.match(/^([\u4e00-\u9fff]{2,8})\s*(?:\d{1,3}\s*)?[:：\-–]/);
    if (cjk) {
      return cjk[1];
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
        : rawLabel;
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
