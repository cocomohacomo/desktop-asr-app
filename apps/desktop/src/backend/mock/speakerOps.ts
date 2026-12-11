// 話者の作成・改名・統合の Mock（UX-05）。コアと同じ検証・拒否コードにそろえる。
import type {
  Command,
  CommandResult,
  DocumentView,
  SpeakerView,
} from "@desktop-asr/contract";
import type { EditMutators } from "./editOps.ts";
import { id } from "./scenarios.ts";

const MAX_NAME_CHARS = 64;

type SpeakerCommand = Extract<
  Command,
  { type: "CreateSpeaker" | "RenameSpeaker" | "MergeSpeakers" }
>;

function isSpeakerCommand(command: Command): command is SpeakerCommand {
  return (
    command.type === "CreateSpeaker" ||
    command.type === "RenameSpeaker" ||
    command.type === "MergeSpeakers"
  );
}

function invalid(message: string): CommandResult {
  return { status: "rejected", code: "InvalidSetting", message };
}

function unknown(message: string): CommandResult {
  return { status: "rejected", code: "UnknownItem", message };
}

function checkName(
  speakers: SpeakerView[],
  raw: string,
  except: string | null,
): string | CommandResult {
  const name = raw.trim();
  if (!name) return invalid("話者名を入力してください。");
  if ([...name].length > MAX_NAME_CHARS) {
    return invalid(`話者名は ${MAX_NAME_CHARS} 文字までです。`);
  }
  if (speakers.some((s) => s.id !== except && s.name === name)) {
    return invalid("同じ名前の話者がいます。別の名前にしてください。");
  }
  return name;
}

export function handleSpeakerCommand(
  command: Command,
  mutators: EditMutators,
): CommandResult | null {
  if (!isSpeakerCommand(command)) return null;
  const document = mutators.getDocument();
  if (mutators.getStatus().save.state === "saving") {
    return {
      status: "rejected",
      code: "Saving",
      message: "保存が終わるまで編集できません。",
    };
  }
  let next: DocumentView;
  let label: string;
  if (command.type === "CreateSpeaker") {
    const name = checkName(document.speakers, command.name, null);
    if (typeof name !== "string") return name;
    let serial = document.speakers.length + 1;
    let speakerId = id("speaker", serial);
    while (document.speakers.some((s) => s.id === speakerId)) {
      serial += 1;
      speakerId = id("speaker", serial);
    }
    next = {
      ...document,
      speakers: [...document.speakers, { id: speakerId, name }],
    };
    label = "話者の作成";
  } else if (command.type === "RenameSpeaker") {
    const target = document.speakers.find((s) => s.id === command.speakerId);
    if (!target) return unknown("話者が見つかりません。");
    const name = checkName(document.speakers, command.name, target.id);
    if (typeof name !== "string") return name;
    if (name === target.name) return { status: "accepted" };
    next = {
      ...document,
      speakers: document.speakers.map((s) =>
        s.id === target.id ? { ...s, name } : s,
      ),
    };
    label = "話者名の変更";
  } else {
    if (command.baseDocRevision !== document.docRevision) {
      return {
        status: "rejected",
        code: "StaleRevision",
        message: "文書が更新されています。最新の内容でやり直してください。",
      };
    }
    if (command.sourceId === command.targetId) {
      return invalid("同じ話者どうしは統合できません。");
    }
    if (!document.speakers.some((s) => s.id === command.sourceId)) {
      return unknown("統合元の話者が見つかりません。");
    }
    if (!document.speakers.some((s) => s.id === command.targetId)) {
      return unknown("統合先の話者が見つかりません。");
    }
    const touched = document.segments.filter((s) =>
      s.speakerSpans.some((span) => span.speakerId === command.sourceId),
    );
    if (touched.some((s) => s.locked)) {
      return {
        status: "rejected",
        code: "Locked",
        message: "再認識中のため操作できません。",
      };
    }
    next = {
      ...document,
      speakers: document.speakers.filter((s) => s.id !== command.sourceId),
      segments: document.segments.map((segment) =>
        segment.speakerSpans.some((s) => s.speakerId === command.sourceId)
          ? {
              ...segment,
              speakerSpans: segment.speakerSpans.map((span) =>
                span.speakerId === command.sourceId
                  ? { ...span, speakerId: command.targetId }
                  : span,
              ),
            }
          : segment,
      ),
    };
    label = "話者の統合";
  }
  mutators.pushHistory(label);
  next = { ...next, docRevision: document.docRevision + 1 };
  mutators.setDocument(next);
  mutators.markDirty();
  mutators.emitAll([
    { type: "DocumentSnapshot", document: structuredClone(next) },
    mutators.undoEvent(),
    { type: "StatusChanged", status: structuredClone(mutators.getStatus()) },
  ]);
  return { status: "accepted" };
}
