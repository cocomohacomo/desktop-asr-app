import type { Command, CommandResult, DocumentView, SegmentView } from "@desktop-asr/contract";
import type { SelectionRecognition } from "../app/bodyEditing.ts";
import type { exportCommands } from "../app/exportCommands.ts";
import { speakerKey, type Bindings } from "../app/keyboardShortcuts.ts";
import { segmentSpeakerKey, type Paragraph } from "../app/paragraphs.ts";
import { segmentCommands } from "../app/segmentCommands.ts";
import { primarySpeakerLabel } from "../app/speakerText.ts";
import type { DocumentSession } from "../app/useDocumentSession.ts";
import type { usePlaybackCommands } from "../app/usePlaybackCommands.ts";
import { voiceprintEnrollBlocker } from "../app/voiceprintEligibility.ts";
import { CaretMenu } from "./CaretMenu.tsx";
import { CommandMenu, type BodyEditAction, type TrimAction } from "./CommandMenu.tsx";
import { tr } from "../i18n.ts";

/** 発話たちの話者（そろっていれば その id、未割当は null、ばらばらなら "mixed"）。 */
function currentSpeakerOf(segments: readonly SegmentView[]) {
  const keys = new Set(segments.map((s) => segmentSpeakerKey(s)));
  return keys.size === 1 ? [...keys][0]! : "mixed";
}

/** キャレットの位置のコマンドメニュー（Ctrl+Space）を、編集画面の操作につなぐ。 */
export function EditorCommandMenu({
  document,
  at,
  session,
  bindings,
  paragraphs,
  activeSegmentId,
  locked,
  showSpeakers,
  playback,
  exporting,
  onClose,
  onReRecognizeSelection,
  onEdit,
  onLeave,
  runOnText,
  onToggleProofread,
  onEditNote,
  onShowHistory,
  onAssign,
  onCreate,
  onRename,
  onManageSpeakers,
  onToggleShowSpeakers,
  onVoiceprint,
  onMerge,
  onExport,
  trimBlocked,
  onTrim,
}: {
  document: DocumentView;
  /** 出す位置と、対象の発話。 */
  at: { x: number; y: number; segmentIds: string[]; ranged: boolean; pointer: boolean };
  session: Pick<DocumentSession, "run" | "recognitionLocks">;
  bindings: Bindings;
  paragraphs: readonly Paragraph[];
  activeSegmentId: string | null;
  /** 読み取り専用・保存中で編集できない。 */
  locked: boolean;
  showSpeakers: boolean;
  playback: ReturnType<typeof usePlaybackCommands>;
  exporting: ReturnType<typeof exportCommands>;
  /** 閉じて本文の選択に戻す。 */
  onClose: () => void;
  /** 閉じて、選んでいた範囲を認識し直す。 */
  onReRecognizeSelection: (mode: SelectionRecognition) => void;
  /** 閉じて、元の選択・キャレットで本文を編集する。 */
  onEdit: (action: BodyEditAction) => void;
  /** 閉じて、本文に戻らずに別の画面へ進む。 */
  onLeave: () => void;
  runOnText: (command: Extract<Command, { baseDocRevision: number }>) => Promise<CommandResult>;
  onToggleProofread: (segmentIds: string[]) => void;
  onEditNote: (segmentId: string) => void;
  /** 変更履歴を開く（null なら全体）。 */
  onShowHistory: (segmentId: string | null) => void;
  onAssign: (segmentIds: string[], speakerId: string | null) => void;
  onCreate: (segmentIds: string[], name: string) => void;
  onRename: (segmentId: string) => void;
  onManageSpeakers: () => void;
  onToggleShowSpeakers: () => void;
  onVoiceprint: (segmentId: string, displayName: string) => void;
  onMerge: (segmentIds: string[]) => void;
  onExport: () => void;
  /** 音声の前後を切り取れない理由。 */
  trimBlocked: string | null;
  onTrim: (action: TrimAction) => void;
}) {
  const ids = at.segmentIds;
  const commands = segmentCommands({
    document,
    segmentIds: ids,
    readOnly: locked,
    session,
    paragraphs,
    exporting,
  });
  const { targets, cancelReRecognition } = commands;
  const single = targets.length === 1 ? targets[0]! : null;
  const rate = document.audio?.sampleRate ?? 16_000;
  const names = new Map(document.speakers.map((s) => [s.id, s.name] as const));
  const current = currentSpeakerOf(targets);
  const currentName =
    current === "mixed"
      ? tr("editorCommandMenu.currentName")
      : current === null
        ? tr("common.unassigned")
        : (names.get(current) ?? tr("common.unassigned"));
  return (
    <CaretMenu
      x={at.x}
      y={at.y}
      label={
        targets.length === 0
          ? tr("editorCommandMenu.label")
          : `${targets.length > 1 ? tr("editorCommandMenu.label2", { count: targets.length }) : tr("editorCommandMenu.label3")} · ${currentName}`
      }
      onClose={onClose}
    >
      <CommandMenu
        document={document}
        segmentIds={ids}
        currentSpeaker={current}
        readOnly={locked}
        playing={playback.playing}
        loopMode={playback.loopMode}
        showSpeakers={showSpeakers}
        voiceprintBlocker={
          single
            ? voiceprintEnrollBlocker(single, rate, Boolean(document.audio), locked)
            : tr("editorCommandMenu.voiceprintBlocker")
        }
        keys={{
          playback: bindings.togglePlayback[0] ?? "",
          rename: bindings.renameSpeaker[0] ?? "",
          proofread: bindings.toggleProofread[0] ?? "",
          note: bindings.editNote[0] ?? "",
          copyAll: bindings.copyAll[0] ?? "",
          recognizeAsChunk: bindings.recognizeAsChunk[0],
          reRecognize: bindings.reRecognizeSelection[0] ?? "",
          speaker: (no) => speakerKey(bindings, no),
          manage: bindings.manageSpeakers[0],
          showSpeakers: bindings.toggleSpeakerNames[0],
          voiceprint: bindings.enrollVoiceprint[0],
          reRecognizeSegments: bindings.reRecognizeSegments[0],
          reRecognizeChunks: bindings.reRecognizeChunks[0],
          history: bindings.changeHistory[0],
          historyAll: bindings.changeHistoryAll[0],
          copySpeakers: bindings.copyWithSpeakers[0],
          export: bindings.exportText[0],
          cancel: bindings.cancelReRecognition[0],
          merge: bindings.mergeSegments[0],
          breakParagraph: bindings.breakParagraph[0],
          splitSpeaker: bindings.splitSpeaker[0],
          trimBefore: bindings.trimBefore[0],
          trimAfter: bindings.trimAfter[0],
          cancelTrim: bindings.cancelTrim[0],
        }}
        onToggleProofread={() => {
          onClose();
          onToggleProofread([...ids]);
        }}
        onEditNote={() => {
          onLeave();
          const id = ids[0] ?? activeSegmentId;
          if (id) onEditNote(id);
        }}
        onShowHistory={() => {
          onLeave();
          const id = ids[0] ?? activeSegmentId;
          if (id) onShowHistory(id);
        }}
        onShowAllHistory={() => {
          onLeave();
          onShowHistory(null);
        }}
        onAssign={(speakerId) => {
          onAssign(ids, speakerId);
          onClose();
        }}
        onCreate={(name) => {
          onCreate(ids, name);
          onClose();
        }}
        onRename={() => {
          onLeave();
          const id = ids[0] ?? activeSegmentId;
          if (id) onRename(id);
        }}
        onManageSpeakers={() => {
          onLeave();
          onManageSpeakers();
        }}
        onToggleShowSpeakers={() => {
          onToggleShowSpeakers();
          onClose();
        }}
        onTogglePlayback={() => {
          onClose();
          playback.togglePlay(ids[0] ?? activeSegmentId);
        }}
        onVoiceprint={() => {
          if (!single) return;
          const name = primarySpeakerLabel(single, names);
          onLeave();
          onVoiceprint(single.id, name === tr("common.unassigned") ? tr("editorCommandMenu.onVoiceprint") : name);
        }}
        onMerge={() => {
          onLeave();
          onMerge([...ids]);
        }}
        ranged={at.ranged}
        pointer={at.pointer}
        onEdit={onEdit}
        {...(at.ranged ? { onReRecognizeSelection } : {})}
        onReRecognize={() => {
          onClose();
          commands.reRecognize();
        }}
        onCopyWithSpeakers={(scope) => {
          onClose();
          if (scope === "all") void exporting.copyAll();
          else commands.copyWithSpeakers();
        }}
        {...(document.audio
          ? { trim: { blocked: trimBlocked, active: Boolean(document.trim), run: onTrim } }
          : {})}
        onExport={() => {
          onClose();
          onExport();
        }}
        onReRecognizeChunks={() => {
          onClose();
          commands.reRecognizeChunks();
        }}
        onCancelReRecognition={
          cancelReRecognition &&
          (() => {
            onClose();
            cancelReRecognition();
          })
        }
        onApplySuggestion={(segmentId, suggestionId) => {
          onClose();
          void runOnText({
            type: "ApplySuggestion",
            baseDocRevision: document.docRevision,
            segmentId,
            suggestionId,
          });
        }}
        onDismissSuggestion={(segmentId, suggestionId) => {
          void session.run({ type: "DismissSuggestion", segmentId, suggestionId });
        }}
      />
    </CaretMenu>
  );
}
