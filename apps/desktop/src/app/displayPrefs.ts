import { useEffect, useRef } from "react";
import { loadLineHeight, saveLineHeight } from "./lineHeight.ts";
import { loadPref, savePref } from "./localPref.ts";
import { loadTimelineZoom, saveTimelineZoom } from "./timelineView.ts";
import { loadPartialRate, PARTIAL_RATES, savePartialRate } from "./typewriter.ts";
import { getUiPrefs, updateUiPrefs } from "./uiPrefs.ts";

/** 本文に話者名を表示するか（この PC の表示の好み）を保存するキー。 */
export const SHOW_SPEAKERS_KEY = "desktop-asr.showSpeakers";

/** 設定のファイルから表示の好みを取り込んだ知らせ（開いている画面が読み直す）。 */
const IMPORTED_EVENT = "desktop-asr.display-imported";

/** 設定のファイルに入れる表示の好み（集中モードは一時の状態なので入れない）。 */
export function exportDisplaySettings(): string {
  const { focusMode: _, ...ui } = getUiPrefs();
  return JSON.stringify({
    ui,
    lineHeight: loadLineHeight(),
    partialRate: loadPartialRate(),
    showSpeakers: loadPref(SHOW_SPEAKERS_KEY) !== "0",
    timelineZoom: loadTimelineZoom(),
  });
}

/** 取り込んだ表示の好みを使う。無い項目は今のまま、範囲の外の値は読み込むときの規則で直す。 */
export function importDisplaySettings(raw: string) {
  let v: Record<string, unknown>;
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object") return;
    v = parsed as Record<string, unknown>;
  } catch {
    return;
  }
  if (v.ui && typeof v.ui === "object") {
    updateUiPrefs({ ...v.ui, focusMode: getUiPrefs().focusMode });
  }
  if (typeof v.lineHeight === "number") saveLineHeight(v.lineHeight);
  if (PARTIAL_RATES.some((rate) => rate === v.partialRate)) savePartialRate(v.partialRate as number);
  if (typeof v.showSpeakers === "boolean") savePref(SHOW_SPEAKERS_KEY, v.showSpeakers ? "1" : "0");
  if (typeof v.timelineZoom === "number") saveTimelineZoom(v.timelineZoom);
  if (typeof window !== "undefined") window.dispatchEvent(new Event(IMPORTED_EVENT));
}

/** 表示の好みを取り込んだら `reload` を呼ぶ。 */
export function useDisplayImported(reload: () => void) {
  const latest = useRef(reload);
  latest.current = reload;
  useEffect(() => {
    const listener = () => latest.current();
    window.addEventListener(IMPORTED_EVENT, listener);
    return () => window.removeEventListener(IMPORTED_EVENT, listener);
  }, []);
}
