import { pickLang, type UiLang } from '../i18n/translations';

export interface CommanderAvatar {
  id: string;
  labelEn: string;
  labelZh: string;
  labelDe: string;
  labelTh: string;
  labelVi: string;
  src: string;
}

export const DEFAULT_AVATAR_ID = 'vanguard';

export const COMMANDER_AVATARS: readonly CommanderAvatar[] = [
  { id: 'vanguard', labelEn: 'Vanguard', labelZh: '先锋卫士', labelDe: 'Vorhut', labelTh: 'หน่วยแนวหน้า', labelVi: 'Đội Tiên Phong', src: '/assets/avatar.jpg' },
  { id: 'chrono-trooper', labelEn: 'Chrono Trooper', labelZh: '超时空兵', labelDe: 'Chrono-Legionär', labelTh: 'ทหารโครโน', labelVi: 'Chiến Binh Thời Không', src: '/assets/avatars/chrono-trooper.jpg' },
  { id: 'jetpack-ace', labelEn: 'Jetpack Ace', labelZh: '火箭飞行兵', labelDe: 'Raketentruppler', labelTh: 'พลร็อกเก็ตติดปีก', labelVi: 'Lính Tên Lửa', src: '/assets/avatars/jetpack-ace.jpg' },
  { id: 'prism-specialist', labelEn: 'Prism Specialist', labelZh: '光棱专员', labelDe: 'Prisma-Spezialist', labelTh: 'ผู้เชี่ยวชาญพริซึม', labelVi: 'Chuyên Gia Lăng Kính', src: '/assets/avatars/prism-specialist.jpg' },
  { id: 'fighter-ace', labelEn: 'Fighter Ace', labelZh: '王牌飞行员', labelDe: 'Fliegerass', labelTh: 'นักบินเสืออากาศ', labelVi: 'Phi Công Át Chủ Bài', src: '/assets/avatars/fighter-ace.jpg' },
  { id: 'combat-engineer', labelEn: 'Combat Engineer', labelZh: '战地工程师', labelDe: 'Kampfingenieur', labelTh: 'วิศวกรสนามรบ', labelVi: 'Kỹ Sư Chiến Trường', src: '/assets/avatars/combat-engineer.jpg' },
  { id: 'heavy-tank', labelEn: 'Heavy Twin-Tank', labelZh: '重型双管坦克', labelDe: 'Schwerer Zwillingspanzer', labelTh: 'รถถังหนักปืนคู่', labelVi: 'Xe Tăng Hạng Nặng Hai Nòng', src: '/assets/avatars/heavy-tank.jpg' },
  { id: 'armored-airship', labelEn: 'Armored Airship', labelZh: '装甲飞艇', labelDe: 'Gepanzertes Luftschiff', labelTh: 'เรือเหาะหุ้มเกราะ', labelVi: 'Khinh Khí Cầu Bọc Thép', src: '/assets/avatars/armored-airship.jpg' },
  { id: 'prism-tank', labelEn: 'Prism Tank', labelZh: '光棱坦克', labelDe: 'Prismapanzer', labelTh: 'รถถังพริซึม', labelVi: 'Xe Tăng Lăng Kính', src: '/assets/avatars/prism-tank.jpg' },
  { id: 'strike-fighter', labelEn: 'Strike Fighter', labelZh: '突击战机', labelDe: 'Kampfjet', labelTh: 'เครื่องบินรบจู่โจม', labelVi: 'Tiêm Kích Xung Kích', src: '/assets/avatars/strike-fighter.jpg' },
  { id: 'tesla-coil', labelEn: 'Tesla Coil', labelZh: '磁暴线圈', labelDe: 'Teslaspule', labelTh: 'เสาเทสลา', labelVi: 'Tháp Điện Từ Tesla', src: '/assets/avatars/tesla-coil.jpg' },
  { id: 'k9-shepherd', labelEn: 'K9 Shepherd', labelZh: '战术警犬', labelDe: 'Kampfhund', labelTh: 'สุนัขจู่โจม K9', labelVi: 'Chó Nghiệp Vụ K9', src: '/assets/avatars/k9-shepherd.jpg' },
  { id: 'war-bear', labelEn: 'War Bear', labelZh: '装甲战熊', labelDe: 'Kriegsbär', labelTh: 'หมีสงครามหุ้มเกราะ', labelVi: 'Gấu Chiến Giáp Sắt', src: '/assets/avatars/war-bear.jpg' },
  { id: 'sonar-dolphin', labelEn: 'Sonar Dolphin', labelZh: '声呐海豚', labelDe: 'Sonardelfin', labelTh: 'โลมาโซนาร์', labelVi: 'Cá Heo Siêu Âm', src: '/assets/avatars/sonar-dolphin.jpg' },
  // RA2 & Yuri's Revenge war-commander & specialist portraits
  { id: 'tanya', labelEn: 'Tanya', labelZh: '谭雅', labelDe: 'Tanya', labelTh: 'ทันย่า', labelVi: 'Tanya', src: '/assets/avatars/tanya.jpg' },
  { id: 'red-commissar', labelEn: 'Red Commissar', labelZh: '赤色政委', labelDe: 'Rote Kommissarin', labelTh: 'ผู้ตรวจการแดง', labelVi: 'Chính Ủy Đỏ', src: '/assets/avatars/red-commissar.jpg' },
  { id: 'desolator', labelEn: 'Desolator', labelZh: '辐射工兵', labelDe: 'Verwüster', labelTh: 'พลกัมมันตรังสี', labelVi: 'Lính Phóng Xạ', src: '/assets/avatars/desolator.jpg' },
  { id: 'psi-adept', labelEn: 'Psi Adept', labelZh: '心灵使徒', labelDe: 'Psi-Adept', labelTh: 'ผู้ฝึกพลังจิต', labelVi: 'Sứ Đồ Tâm Linh', src: '/assets/avatars/psi-adept.jpg' },
  { id: 'psi-enforcer', labelEn: 'Psi Enforcer', labelZh: '心灵铁卫', labelDe: 'Psi-Vollstrecker', labelTh: 'ผู้พิทักษ์พลังจิต', labelVi: 'Thiết Vệ Tâm Linh', src: '/assets/avatars/psi-enforcer.jpg' },
  { id: 'yuri-virus', labelEn: 'Virus', labelZh: '病毒狙击手', labelDe: 'Virus', labelTh: 'พลซุ่มยิงไวรัส', labelVi: 'Xạ Thủ Độc Tố', src: '/assets/avatars/yuri-virus.jpg' },
  { id: 'yuri-prime', labelEn: 'Yuri Prime', labelZh: '尤里X', labelDe: 'Yuri Prime', labelTh: 'ยูริ ไพรม์', labelVi: 'Yuri Prime', src: '/assets/avatars/yuri-prime.jpg' },
] as const;

const AVATAR_BY_ID = new Map<string, CommanderAvatar>(COMMANDER_AVATARS.map((a) => [a.id, a]));
const STORAGE_KEY = 'vera20k.avatarId';

export function normalizeAvatarId(raw?: string | null): string {
  const key = (raw || '').trim().toLowerCase();
  return AVATAR_BY_ID.has(key) ? key : DEFAULT_AVATAR_ID;
}

export function resolveAvatar(avatarId?: string | null): CommanderAvatar {
  return AVATAR_BY_ID.get(normalizeAvatarId(avatarId)) || COMMANDER_AVATARS[0];
}

export function resolveAvatarUrl(avatarId?: string | null): string {
  return resolveAvatar(avatarId).src;
}

export function avatarLabel(avatar: CommanderAvatar, lang: UiLang): string {
  return pickLang(lang, avatar.labelEn, avatar.labelZh, avatar.labelDe, avatar.labelTh, avatar.labelVi);
}

export function loadLocalPreviewAvatarId(): string | null {
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    return raw ? normalizeAvatarId(raw) : null;
  } catch {
    return null;
  }
}

export function saveLocalPreviewAvatarId(avatarId: string): void {
  try {
    window.localStorage.setItem(STORAGE_KEY, normalizeAvatarId(avatarId));
  } catch {
    // Ignore storage quota / disabled storage errors in headless tests.
  }
}
