/** Keep a native range input and the painted part of its track in sync. */
export function syncRangeFill(input: HTMLInputElement): void {
  const min = Number(input.min || 0);
  const max = Number(input.max || 100);
  const fraction = max > min ? (Number(input.value) - min) / (max - min) : 0;
  input.style.setProperty('--pos', Math.max(0, Math.min(1, fraction)) * 100 + '%');
}
