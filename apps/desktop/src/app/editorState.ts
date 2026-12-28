/**
 * 本文ペインの状態表示（pen.dev APP-01〜06 のフッター・見出し・保存の案内）。
 * コアの状態（録音・保存・再認識のロック・再生）と、画面だけが持つ編集中の状態から決める。
 */
export interface EditorStateInput {
  saving: boolean;
  recording: boolean;
  /** 再認識のロックが 1 つ以上ある。 */
  locked: boolean;
  /** まだ文書に入れていない入力がある。 */
  editing: boolean;
  playing: boolean;
}

/** フッターの状態文（優先度の高い状態だけを出す）。 */
export function editorStateLabel(state: EditorStateInput): string {
  if (state.saving) return "保存中は本文を編集できません";
  if (state.recording) return "録音中 · 確定済みの本文は編集できます";
  if (state.locked) return "対象区間をロック中 · 対象外は編集・再生できます";
  if (state.editing) {
    return `${state.playing ? "再生中" : "再生停止中"} · 編集中`;
  }
  return state.playing ? "再生中 · 本文は編集できます" : "再生停止中";
}

/** 本文ペインの見出し。 */
export function transcriptTitle(saving: boolean): string {
  return saving ? "文字起こし · 保存中は編集不可" : "文字起こし";
}

export type SaveBanner =
  | { kind: "saving" }
  | { kind: "saved" }
  | { kind: "failed"; reason: string | null };

export interface SaveSnapshot {
  state?: string;
  lastSavedAt?: string;
}

/**
 * 保存の案内。保存中は編集の一時停止と保存範囲を、保存が終わったら結果を出す
 * （保存できた知らせは時間が過ぎたら消し、失敗は閉じるか次の保存まで残す）。保存中の状態は同じ描画の間に結果へ変わることが
 * あるので、結果は「失敗に変わった」「保存日時が進んだ」で判定する。
 */
export function nextSaveBanner(
  current: SaveBanner | null,
  previous: SaveSnapshot | undefined,
  next: SaveSnapshot,
  failureReason: string | null,
): SaveBanner | null {
  if (next.state === "saving") return { kind: "saving" };
  if (next.state === "failed") {
    // 理由は保存状態と同じ更新で届く（R-14）。同じ失敗の再通知では、閉じたバナーを出し直さない。
    const same =
      previous?.state === "failed" &&
      (current === null ||
        (current.kind === "failed" && current.reason === failureReason));
    return same ? current : { kind: "failed", reason: failureReason };
  }
  if (
    previous !== undefined &&
    next.lastSavedAt !== undefined &&
    next.lastSavedAt !== previous.lastSavedAt
  ) {
    return { kind: "saved" };
  }
  return current?.kind === "saving" ? null : current;
}

export const SAVE_BANNER_TEXT = {
  savingLock: "保存中 · 本文と音声区間の編集は一時停止",
  savingSnapshot:
    "保存開始時点までを保存します。以後の録音・認識結果は保存後に反映します。",
  savedTitle: "開始時点まで保存しました",
  savedBody:
    "保存開始後に届いた録音・認識結果は現在の文書に反映され、次の保存対象になります。",
  failedTitle: "保存できませんでした",
  failedBody:
    "直前の .vdoc は変更されていません。原因を確かめて再試行してください。",
} as const;
