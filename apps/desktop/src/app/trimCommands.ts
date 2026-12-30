import { t } from "../locales/index.ts";
import type { CommandResult, DocumentView, SampleSpan } from "@desktop-asr/contract";
import type { RefObject } from "react";
import type { Backend } from "../backend/index.ts";
import type { TrimAction } from "../components/CommandMenu.tsx";
import type { TranscriptApi } from "../components/Transcript.tsx";
import { locateText } from "./caretTime.ts";
import { movedSpan, trimTarget } from "./trim.ts";
import type { DocumentSession } from "./useDocumentSession.ts";

/** 音声の前後の切り取りの操作（タイムライン・メニュー・キー）。 */
export function trimCommands({
  backend,
  session,
  blocked,
  latestDocument,
  textApi,
  commitDrafts,
}: {
  backend: Backend;
  session: Pick<DocumentSession, "run" | "notify">;
  /** いま切り取れない理由。 */
  blocked: string | null;
  latestDocument: RefObject<DocumentView | null>;
  textApi: RefObject<TranscriptApi | null>;
  /** 打っている途中の文字を文書へ入れる。 */
  commitDrafts: () => Promise<boolean>;
}) {
  /** 残す範囲を決める。null は切り取りをやめる。 */
  const trimTo = async (keep: SampleSpan | null): Promise<CommandResult | null> =>
    (await commitDrafts()) ? session.run({ type: "TrimAudio", keep }) : null;

  /** 本文のカーソルの位置で前後を切り取る。 */
  const runTrim = async (action: TrimAction) => {
    if (blocked) return session.notify(blocked);
    if (action === "cancelTrim") {
      if (latestDocument.current?.trim) await trimTo(null);
      else session.notify(t("trimCommands.nothingTrimmed"));
      return;
    }
    if (!(await commitDrafts())) return;
    const caret = await textApi.current?.caretPosition();
    const at = caret ? await locateText(backend, caret) : null;
    const document = latestDocument.current;
    if (!document || at === null) {
      session.notify(t("trimCommands.noPosition"));
      return;
    }
    const span = movedSpan(document, action === "trimBefore" ? "start" : "end", at);
    if (span) await trimTo(trimTarget(document, span));
  };
  return { trimTo, runTrim };
}
