import type { ChangeRecordView, DocumentView } from "@desktop-asr/contract";
import type { RefObject } from "react";
import type { Backend } from "../backend/index.ts";
import type { ExportChoice } from "../components/ExportDialog.tsx";
import { toChangeCsv } from "./changeHistory.ts";
import { downloadBytes } from "./download.ts";
import { metadataRows } from "./projectMetadata.ts";
import {
  EXPORT_FORMATS,
  buildExport,
  clipboardText,
  speakerBlocks,
  toSpeakerText,
  isAudioFormat,
} from "./transcriptExport.ts";
import { getUiPrefs } from "./uiPrefs.ts";
import type { DocumentSession } from "./useDocumentSession.ts";
import { tr } from "../i18n.ts";

/** 書き出し先を選ぶ（書き込める Backend のとき）。 */
export type AskExportPath = (
  suggested: string,
  filter: { label: string; extensions: readonly string[] },
) => Promise<string | null>;

const speakerNames = (doc: DocumentView) =>
  new Map(doc.speakers.map((s) => [s.id, s.name] as const));

/** 書き出しとコピー。描画ごとに作り直す。 */
export function exportCommands({
  backend,
  session,
  askExportPath,
  latestDocument,
  commitDrafts,
}: {
  backend: Pick<Backend, "writeFile">;
  session: Pick<DocumentSession, "project" | "run" | "notify">;
  askExportPath: AskExportPath | undefined;
  latestDocument: RefObject<DocumentView | null>;
  /** 打っている途中の文字を文書へ入れる。 */
  commitDrafts: () => Promise<boolean>;
}) {
  /** 保存先を選んで書く（書けない Backend はブラウザのダウンロード）。 */
  const writeOut = async (
    what: string,
    fileName: string,
    data: Uint8Array,
    file: { label: string; ext: string; mime: string },
  ) => {
    if (backend.writeFile && askExportPath) {
      const path = await askExportPath(fileName, { label: file.label, extensions: [file.ext] });
      if (!path) return;
      try {
        await backend.writeFile(path, data);
        session.notify(tr("exportCommands.writeOutNotify", { what, path }));
      } catch {
        session.notify(tr("exportCommands.writeOutNotify2"), "error");
      }
      return;
    }
    downloadBytes(fileName, data, file.mime);
    session.notify(tr("exportCommands.writeOutNotify3", { what, fileName }));
  };

  const exportHistoryCsv = (records: ChangeRecordView[]) => {
    const title = (session.project?.name ?? tr("common.untitled")).replace(/\.vdoc$/i, "");
    const data = new TextEncoder().encode(toChangeCsv(records));
    return writeOut(tr("common.changeHistory"), tr("exportCommands.exportHistoryCsvWriteOut", { title }), data, {
      label: "CSV",
      ext: "csv",
      mime: "text/csv",
    });
  };

  /** 文字起こしを形式に直して書き出す。 */
  const exportTranscript = async ({ format, options, info }: ExportChoice) => {
    const doc = await currentDocument();
    if (!doc) return;
    const meta = EXPORT_FORMATS.find((f) => f.format === format)!;
    const title = session.project?.name ?? tr("common.untitled");
    const fileName = `${title.replace(/\.vdoc$/i, "")}.${meta.ext}`;
    if (isAudioFormat(format)) {
      // 音声はコアが原本から書く（別スレッド。終わると知らせが届く）。
      const path = await askExportPath?.(fileName, { label: meta.label, extensions: [meta.ext] });
      if (path) void session.run({ type: "ExportAudio", path, format });
      return;
    }
    const data = buildExport(format, {
      title,
      segments: doc.segments,
      names: speakerNames(doc),
      rate: doc.audio?.sampleRate ?? 16_000,
      options,
      info: info ? metadataRows(session.project?.metadata) : [],
      subtitle: getUiPrefs().subtitle,
    });
    await writeOut(meta.label, fileName, data, meta);
  };

  const copyText = (text: string, copied: string) => {
    void navigator.clipboard?.writeText(text).then(
      () => session.notify(copied),
      () => session.notify(tr("exportCommands.copyTextNotify"), "error"),
    );
  };

  /** 打っている途中の文字も含めた、いまの文書。入れられなければ、古い文のまま出さずに知らせる。 */
  const currentDocument = async () => {
    if (!(await commitDrafts())) {
      session.notify(tr("exportCommands.draftsPending"), "warning");
      return null;
    }
    return latestDocument.current;
  };

  const copyAll = async () => {
    const doc = await currentDocument();
    if (!doc) return;
    const rate = doc.audio?.sampleRate ?? 16_000;
    copyText(
      clipboardText(doc.segments, speakerNames(doc), rate, getUiPrefs().copy),
      tr("exportCommands.copyAllCopyText", { count: doc.segments.length }),
    );
  };

  /** 発話を「話者: 本文」でコピーする。 */
  const copyWithSpeakers = async (segmentIds: readonly string[]) => {
    const doc = await currentDocument();
    if (!doc) return;
    const wanted = new Set(segmentIds);
    const segments = doc.segments.filter((s) => wanted.has(s.id));
    const rate = doc.audio?.sampleRate ?? 16_000;
    copyText(
      toSpeakerText(speakerBlocks(segments, speakerNames(doc)), rate, {
        speakers: true,
        timestamps: false,
        blankLine: getUiPrefs().copy.paragraphGap,
      }),
      tr("exportCommands.copyWithSpeakersCopyText"),
    );
  };

  /** 話者名を付けずに、文字だけをコピーする。 */
  const copySegments = async (segmentIds: readonly string[]) => {
    const doc = await currentDocument();
    if (!doc) return;
    const wanted = new Set(segmentIds);
    const segments = doc.segments.filter((s) => wanted.has(s.id));
    copyText(
      toSpeakerText(speakerBlocks(segments, speakerNames(doc)), doc.audio?.sampleRate ?? 16_000, {
        speakers: false,
        timestamps: false,
        blankLine: getUiPrefs().copy.paragraphGap,
      }),
      tr("exportCommands.copySegments"),
    );
  };

  return { exportHistoryCsv, exportTranscript, copyAll, copyWithSpeakers, copySegments };
}
