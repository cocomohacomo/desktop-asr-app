import type { DocumentView } from "@desktop-asr/contract";
import { useEffect } from "react";
import { trimSummary } from "../app/trim.ts";
import { codeUnitFromGrapheme } from "../app/textOffsets.ts";
import { Button } from "./Button.tsx";
import styles from "./AsrJobsBar.module.css";
import { highlightRegistry, matchRange } from "./FindBar.tsx";

/** 保存すると消える本文を薄くする（本文の DOM の中身は変えない）。 */
function useTrimmedText(document: DocumentView) {
  const { segments, trim } = document;
  useEffect(() => {
    if (!trim) return;
    const byId = new Map(segments.map((s) => [s.id, s] as const));
    const whole: Element[] = [];
    const parts: Range[] = [];
    for (const { segmentId, start, end } of trim.discarded) {
      const segment = byId.get(segmentId);
      if (!segment) continue;
      const from = codeUnitFromGrapheme(segment.text, start);
      const to = codeUnitFromGrapheme(segment.text, end);
      if (from === 0 && to >= segment.text.length) {
        whole.push(
          ...window.document.querySelectorAll(`[data-segment="${CSS.escape(segmentId)}"]`),
        );
      } else {
        const range = matchRange({ segmentId, from, to });
        if (range) parts.push(range);
      }
    }
    for (const el of whole) el.setAttribute("data-trimmed", "");
    const registry = highlightRegistry();
    registry?.highlights.set("trimmed", new registry.Highlight(...parts));
    return () => {
      for (const el of whole) el.removeAttribute("data-trimmed");
      registry?.highlights.delete("trimmed");
    };
  }, [segments, trim]);
}

/** 保存していない切り取りの案内。切り取っていないときは出さない。 */
export function TrimBar({
  document,
  disabled,
  onCancel,
}: {
  document: DocumentView;
  disabled: boolean;
  onCancel: () => void;
}) {
  useTrimmedText(document);
  const summary = trimSummary(document);
  if (!summary) return null;
  return (
    <section className={`${styles.bar} ${styles.warn} ${styles.bottom}`} aria-label="音声の前後の切り取り">
      <p className={styles.text}>
        {summary}を切り取ります。保存すると、その音声と薄く表示した本文を廃棄します。保存するまでは元に戻せます。
      </p>
      <Button disabled={disabled} onClick={onCancel}>
        切り取りをやめる
      </Button>
    </section>
  );
}
