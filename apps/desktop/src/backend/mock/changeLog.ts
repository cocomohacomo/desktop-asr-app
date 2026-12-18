import type { ChangeRecordView, CoreEvent, SegmentView } from "@desktop-asr/contract";
import { getMockEditorName, mockRecordChanges } from "./settingsState.ts";

/** Mock の発話単位の変更履歴（コアの `history/changes.json` の代わり。保存はしない）。 */
export class MockChangeLog {
  private records: ChangeRecordView[] = [];

  /** 前後の発話を比べて、変わった発話を 1 件として足す。 */
  record(label: string, before: readonly SegmentView[], after: readonly SegmentView[]) {
    if (!mockRecordChanges()) return;
    const beforeById = new Map(before.map((s) => [s.id, s] as const));
    const afterById = new Map(after.map((s) => [s.id, s] as const));
    const segments: ChangeRecordView["segments"] = [];
    for (const s of before) {
      const next = afterById.get(s.id);
      if (next === s) continue;
      if (next && JSON.stringify(next) === JSON.stringify(s)) continue;
      segments.push({ segmentId: s.id, before: s.text, ...(next ? { after: next.text } : {}) });
    }
    for (const s of after) {
      if (!beforeById.has(s.id)) segments.push({ segmentId: s.id, after: s.text });
    }
    if (segments.length === 0) return;
    this.records.push({
      at: new Date().toISOString().replace(/\.\d+Z$/, "Z"),
      author: getMockEditorName(),
      label,
      segments,
      omitted: 0,
    });
  }

  event(segmentId: string | null): CoreEvent {
    const matching = this.records
      .filter((r) => segmentId === null || r.segments.some((s) => s.segmentId === segmentId))
      .reverse();
    return {
      type: "ChangeHistory",
      segmentId,
      records: matching.slice(0, 1000),
      total: matching.length,
      verified: true,
    };
  }
}
