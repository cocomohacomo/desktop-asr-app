import { tr } from "../i18n.ts";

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
  if (state.saving) return tr("editorState.editorStateLabel");
  if (state.recording) return tr("editorState.editorStateLabel2");
  if (state.locked) return tr("editorState.editorStateLabel3");
  if (state.editing) {
    return tr("editorState.editorStateLabel6", { value: state.playing ? tr("editorState.editorStateLabel4") : tr("editorState.editorStateLabel5") });
  }
  return state.playing ? tr("editorState.editorStateLabel7") : tr("editorState.editorStateLabel5");
}

/** 本文ペインの見出し。 */
export function transcriptTitle(saving: boolean): string {
  return saving ? tr("editorState.transcriptTitle") : tr("common.transcription");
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
  savingLock: tr("editorState.saveBannerTextSavingLock"),
  savingSnapshot:
    tr("editorState.saveBannerTextSavingSnapshot"),
  savedTitle: tr("editorState.saveBannerTextSavedTitle"),
  savedBody:
    tr("editorState.saveBannerTextSavedBody"),
  failedTitle: tr("editorState.saveBannerTextFailedTitle"),
  failedBody:
    tr("editorState.saveBannerTextFailedBody"),
} as const;
