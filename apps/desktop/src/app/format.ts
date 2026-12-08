// 時刻・長さの表示（デザインの書式）。

/** サンプル位置 → `00:01:01.200`（時:分:秒.ミリ秒）。 */
export function formatClock(samples: number, rate: number): string {
  const totalMs = Math.max(0, Math.round((samples / rate) * 1000));
  const ms = totalMs % 1000;
  const totalS = Math.floor(totalMs / 1000);
  const h = Math.floor(totalS / 3600);
  const m = Math.floor((totalS % 3600) / 60);
  const s = totalS % 60;
  return `${pad(h)}:${pad(m)}:${pad(s)}.${String(ms).padStart(3, "0")}`;
}

/** サンプル位置 → `01:16`（分:秒。1 時間以上は `1:01:16`）。 */
export function formatShort(samples: number, rate: number): string {
  const totalS = Math.max(0, Math.floor(samples / rate));
  const h = Math.floor(totalS / 3600);
  const m = Math.floor((totalS % 3600) / 60);
  const s = totalS % 60;
  return h > 0 ? `${h}:${pad(m)}:${pad(s)}` : `${pad(m)}:${pad(s)}`;
}

/** 長さ → `02:12.000`（分:秒.ミリ秒。1 時間以上は時も）。 */
export function formatDuration(samples: number, rate: number): string {
  const totalMs = Math.max(0, Math.round((samples / rate) * 1000));
  const ms = totalMs % 1000;
  const totalS = Math.floor(totalMs / 1000);
  const h = Math.floor(totalS / 3600);
  const m = Math.floor((totalS % 3600) / 60);
  const s = totalS % 60;
  const head = h > 0 ? `${h}:${pad(m)}` : pad(m);
  return `${head}:${pad(s)}.${String(ms).padStart(3, "0")}`;
}

/** ISO 8601（UTC）→ 端末の時刻で `2026/12/05 07:46`。 */
export function formatDateTime(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return iso;
  return `${date.getFullYear()}/${pad(date.getMonth() + 1)}/${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

function pad(n: number): string {
  return String(n).padStart(2, "0");
}
