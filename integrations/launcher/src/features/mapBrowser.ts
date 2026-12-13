import choices from '../../../../data/commanders-choice.json';
import type { LocalMapEntry, OnlineCatalogMap } from '../backend/tauriBridge';
import type { UiLang } from '../i18n/types';

type MeasuredMap = { dimensions?: [number, number] | null };
const localNames = new Map(choices.map(c => [stem(c.file), c.players]));
const digests = new Map(choices.map(c => [c.sha256, c.players]));

function stem(file: string) {
  return file.replace(/\.(map|yrm|mpr)$/i, '').toLowerCase();
}

// A local filename is only a browsing hint. Never use it to authorize a download or a room.
export function isChoice(m: LocalMapEntry | Pick<OnlineCatalogMap, 'sha256' | 'players'>) {
  return 'sha256' in m ? digests.get(m.sha256) === m.players : localNames.get(stem(m.filename)) === m.maxPlayers;
}

export function mapArea(m: MeasuredMap) {
  return m.dimensions ? m.dimensions[0] * m.dimensions[1] : 0;
}

export function sizeMatches(m: MeasuredMap, size: string) {
  if (size === 'all') return true;
  const area = mapArea(m);
  return area > 0 && size === (area < 6400 ? 'small' : area < 12100 ? 'medium' : area < 25600 ? 'large' : 'huge');
}

export function capacityMatches(players: number, filter: string) {
  return filter === 'all' || (filter.endsWith('+') ? players >= parseInt(filter, 10) : players === Number(filter));
}

export function mapDimensions(m: MeasuredMap) {
  return m.dimensions ? ' · ' + m.dimensions.join('×') : '';
}

export const capacities = ['all', '120', '60+', '30+', '16+', '9+', '8', '7', '6', '5', '4', '3', '2'];

export function generatedMap(m: LocalMapEntry) {
  return m.source === 'generated' || /[\\/]Random Maps[\\/]/i.test(m.path);
}

export function readView(key: string) {
  try { return window.localStorage.getItem('vera-map-view-' + key); }
  catch { return null; }
}

export function rememberView(key: string, value: string) {
  try { window.localStorage.setItem('vera-map-view-' + key, value); }
  catch { /* The picker also works without persistent storage. */ }
}

export const mapWords: Record<UiLang, string[]> = {
  "en": ["Commander’s Choice", "All Maps", "My Random Maps", "Map size", "Players", "Huge", "Large", "Medium", "Small", "Favorites"],
  "de": ["Kommandantenwahl", "Alle Karten", "Eigene Zufallskarten", "Größe", "Spieler", "Riesig", "Groß", "Mittel", "Klein", "Favoriten"],
  "zh-CN": ["指挥官精选", "全部地图", "我的随机地图", "地图大小", "玩家人数", "巨大", "大", "中型", "小", "收藏"],
  "zh-TW": ["指揮官精選", "全部地圖", "我的隨機地圖", "地圖大小", "玩家人數", "巨大", "大", "中型", "小", "收藏"],
  "ko": ["사령관 추천", "모든 지도", "내 무작위 지도", "지도 크기", "인원", "거대", "크게", "중간", "작게", "즐겨찾기"],
  "ru": ["Выбор командира", "Все карты", "Мои случайные карты", "Размер", "Игроки", "Огромная", "Большое", "Средняя", "Малое", "Избранное"],
  "tr": ["Komutanın Seçimi", "Tüm haritalar", "Rastgele haritalarım", "Boyut", "Oyuncu", "Devasa", "Büyük", "Orta", "Küçük", "Favoriler"],
  "sv": ["Befälhavarens val", "Alla kartor", "Mina slumpkartor", "Storlek", "Spelare", "Enorm", "Stort", "Medel", "Litet", "Favoriter"],
  "ar": ["اختيار القائد", "كل الخرائط", "خرائطي العشوائية", "الحجم", "اللاعبون", "ضخمة", "كبير", "متوسطة", "صغير", "المفضلة"],
  "pt-BR": ["Escolha do comandante", "Todos os mapas", "Meus mapas aleatórios", "Tamanho", "Jogadores", "Enorme", "Grande", "Médio", "Pequeno", "Favoritos"],
  "es": ["Selección del comandante", "Todos los mapas", "Mis mapas aleatorios", "Tamaño", "Jugadores", "Enorme", "Grande", "Mediano", "Pequeño", "Favoritos"],
  "th": ["แผนที่แนะนำโดยผู้บัญชาการ", "ทุกแผนที่", "แผนที่สุ่มของฉัน", "ขนาด", "ผู้เล่น", "ใหญ่มาก", "ใหญ่", "กลาง", "เล็ก", "รายการโปรด"],
  "vi": ["Chỉ huy đề xuất", "Tất cả bản đồ", "Bản đồ ngẫu nhiên của tôi", "Cỡ bản đồ", "Người chơi", "Cực Lớn", "Lớn", "Vừa", "Nhỏ", "Yêu Thích"],
};

export function filterSelect(
  lang: UiLang, id: string, kind: 'size' | 'capacity', selected = 'all'
) {
  const words = mapWords[lang];
  const sizes = ['all', 'huge', 'large', 'medium', 'small'];
  const options = kind === 'size' ? sizes : capacities;
  const label = words[kind === 'size' ? 3 : 4];
  return `<select id="${id}" aria-label="${label}" class="sc-input h-7 px-2 rounded-[2px] text-xs">
    ${options.map((v, i) => `<option value="${v}" ${v === selected ? 'selected' : ''}>${i === 0 ? label : kind === 'size' ? words[i+4] : v + 'P'}</option>`).join('')}
  </select>`;
}
