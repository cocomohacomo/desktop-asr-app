import type { ChangeRecordView } from "@desktop-asr/contract";
import { csvCell } from "./csvSafety.ts";
import { graphemes } from "./textOffsets.ts";
import { tr } from "../i18n.ts";

/** 記録の日時（ISO 8601）を この PC の時刻で「2026/12/18 14:05:09」に。読めなければそのまま。 */
export function formatChangeTime(at: string): string {
  const d = new Date(at);
  if (Number.isNaN(d.getTime())) return at;
  const p = (n: number) => String(n).padStart(2, "0");
  return (
    `${d.getFullYear()}/${p(d.getMonth() + 1)}/${p(d.getDate())} ` +
    `${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`
  );
}

/**
 * 変更履歴を CSV に（1 行 = 1 記録の 1 発話）。Excel で文字化けしないよう BOM を付ける。
 * 列: 日時, 編集者, 操作, 発話ID, 変更前, 変更後。発話の追加は変更前、削除は変更後が空。
 */
export function toChangeCsv(records: readonly ChangeRecordView[]): string {
  const rows = [[tr("changeHistory.toChangeCsvRows"), tr("changeHistory.toChangeCsvRows2"), tr("common.actions"), tr("changeHistory.toChangeCsvRows3"), tr("changeHistory.toChangeCsvRows4"), tr("changeHistory.toChangeCsvRows5")]];
  for (const r of records) {
    const time = formatChangeTime(r.at);
    for (const s of r.segments) {
      rows.push([time, r.author, r.label, s.segmentId, s.before ?? "", s.after ?? ""]);
    }
    if (r.omitted > 0) {
      rows.push([time, r.author, r.label, "", tr("changeHistory.toChangeCsvPush", { omitted: r.omitted }), ""]);
    }
  }
  return "\uFEFF" + rows.map((row) => row.map(csvCell).join(",")).join("\r\n") + "\r\n";
}

/** 変更前後の共通の先頭・末尾を除いた中央（差分の強調に使う）。 */
export function diffMiddle(
  before: string,
  after: string,
): { prefix: string; removed: string; added: string; suffix: string } {
  // 本文の編集単位と同じ書記素で差分を切り、絵文字や結合文字を分断しない。
  const a = graphemes(before);
  const b = graphemes(after);
  let p = 0;
  while (p < a.length && p < b.length && a[p] === b[p]) p += 1;
  let s = 0;
  while (s < a.length - p && s < b.length - p && a[a.length - 1 - s] === b[b.length - 1 - s]) {
    s += 1;
  }
  return {
    prefix: a.slice(0, p).join(""),
    removed: a.slice(p, a.length - s).join(""),
    added: b.slice(p, b.length - s).join(""),
    suffix: a.slice(a.length - s).join(""),
  };
}
