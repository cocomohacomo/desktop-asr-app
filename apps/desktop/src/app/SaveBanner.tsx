import { t } from "../locales/index.ts";
import type { StatusView } from "@desktop-asr/contract";
import { useEffect, useRef, useState } from "react";
import { Button } from "../components/Button.tsx";
import transcriptStyles from "../components/Transcript.module.css";
import {
  SAVE_BANNER_TEXT,
  nextSaveBanner,
  type SaveBanner,
  type SaveSnapshot,
} from "./editorState.ts";
import { FADE_AFTER_MS } from "./noticeQueue.ts";
import styles from "./MainEditor.module.css";

/** 保存の状態が変わるたびに、本文の上に出す案内を決める。 */
export function useSaveBanner(status: StatusView | null) {
  const [saveBanner, setSaveBanner] = useState<SaveBanner | null>(null);
  const previousSave = useRef<SaveSnapshot | undefined>(undefined);
  const saveState = status?.save.state;
  const lastSavedAt = status?.save.lastSavedAt;
  useEffect(() => {
    if (saveState === undefined) return;
    // 失敗の理由は保存状態と同じ更新で届く（前回の失敗の通知と取り違えない, R-14）。
    const failureReason = status?.save.failure?.message ?? null;
    const next = { state: saveState, lastSavedAt };
    setSaveBanner((current) =>
      nextSaveBanner(
        current,
        previousSave.current,
        next,
        failureReason,
      ),
    );
    previousSave.current = next;
  }, [saveState, lastSavedAt, status?.save.failure?.message]);
  // 済んだ知らせは、ほかの知らせと同じ時間で消す。失敗は閉じるまで残す。
  useEffect(() => {
    if (saveBanner?.kind !== "saved") return undefined;
    const timer = window.setTimeout(() => setSaveBanner(null), FADE_AFTER_MS);
    return () => window.clearTimeout(timer);
  }, [saveBanner]);
  return { banner: saveBanner, close: () => setSaveBanner(null) };
}

/** 保存中の編集の一時停止と保存範囲・保存の結果（pen.dev APP-06）。 */
export function SaveBannerView({
  banner,
  onClose,
}: {
  banner: SaveBanner;
  onClose: () => void;
}) {
  if (banner.kind === "saving") {
    return (
      <div className={transcriptStyles.banner} role="status">
        <span className={transcriptStyles.bannerTitle}>
          {SAVE_BANNER_TEXT.savingLock}
        </span>
        <span>{SAVE_BANNER_TEXT.savingSnapshot}</span>
      </div>
    );
  }
  const failed = banner.kind === "failed";
  return (
    <div
      className={`${transcriptStyles.banner} ${
        failed ? transcriptStyles.bannerFailed : transcriptStyles.bannerSaved
      }`}
      role={failed ? "alert" : "status"}
    >
      <span className={transcriptStyles.bannerRow}>
        <span className={transcriptStyles.bannerTitle}>
          {failed
            ? `${SAVE_BANNER_TEXT.failedTitle}${banner.reason ? ` · ${banner.reason}` : ""}`
            : SAVE_BANNER_TEXT.savedTitle}
        </span>
        <span className={styles.bannerSpacer} />
        <Button onClick={onClose}>{t("common.close")}</Button>
      </span>
      <span>
        {failed ? SAVE_BANNER_TEXT.failedBody : SAVE_BANNER_TEXT.savedBody}
      </span>
    </div>
  );
}
