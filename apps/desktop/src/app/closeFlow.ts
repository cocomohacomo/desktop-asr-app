// 「保存して終了」: 録音を止め、最後の文字起こしと保存が終わるのを待ってから閉じる。
import type { Command, CommandResult, StatusView } from "@desktop-asr/contract";
import { saveFailedSince } from "./trimSave.ts";
import { recordingActive } from "./windowStatus.ts";

export type SaveThenCloseResult =
  | { ok: true }
  /** `message` が null なら利用者が保存先の選択をやめた（知らせは出さない）。 */
  | { ok: false; message: string | null };

export interface SaveThenCloseDeps {
  /** 今のコアの状態。 */
  status: () => StatusView | null;
  /** 状態が条件を満たすまで待つ（満たしていればすぐ返る）。 */
  waitFor: (predicate: (status: StatusView) => boolean) => Promise<StatusView>;
  run: (command: Command) => Promise<CommandResult>;
  /** 保存（保存先が無ければ場所を聞く。runSaveFlow）。 */
  save: () => Promise<CommandResult>;
  /** 最後の文字起こしを待つ上限（ミリ秒）。 */
  finishLimitMs?: number;
}

/** 文字起こしの仕上げを待つ上限。過ぎたら、そこまでを保存して閉じる（残りは次の起動で戻せる）。 */
const FINISH_LIMIT_MS = 60_000;

/**
 * 録音の最後の文字起こし・再認識が動いている。
 * 音声ファイル全体の文字起こし（`jobId` が入る）は長くかかり、続きから始められるので待たない。
 */
function finishingRecognition(status: StatusView): boolean {
  return (
    (status.asr.state === "running" || status.asr.state === "cancelling") && !status.asr.jobId
  );
}

export async function saveThenClose(deps: SaveThenCloseDeps): Promise<SaveThenCloseResult> {
  const now = deps.status();
  if (now && recordingActive(now.recording.state)) {
    if (now.recording.state !== "stopping") {
      const stopped = await deps.run({ type: "StopRecording" });
      if (stopped.status === "rejected") return { ok: false, message: stopped.message };
    }
    await deps.waitFor((s) => !recordingActive(s.recording.state));
  }
  let expired = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const limit = new Promise<void>((resolve) => {
    timer = setTimeout(() => {
      expired = true;
      resolve();
    }, deps.finishLimitMs ?? FINISH_LIMIT_MS);
  });
  try {
    for (;;) {
      // 先に保存すると、最後の発話が文書に入らず「未保存の編集」としてだけ残る。
      await Promise.race([
        deps.waitFor((s) => !finishingRecognition(s) && s.save.state !== "saving"),
        limit,
      ]);
      const before = deps.status();
      const saved = await deps.save();
      if (saved.status === "rejected") {
        return {
          ok: false,
          message: saved.code === "SaveLocationRequired" ? null : saved.message,
        };
      }
      const done = await deps.waitFor(
        (s) => s.save.state === "saved" || saveFailedSince(s, before),
      );
      if (done.save.state === "failed") {
        return {
          ok: false,
          message: "保存に失敗しました。保存先を確かめてから、もう一度試してください。",
        };
      }
      // 保存の後に再認識が始まっていたら、それも待って保存し直す。
      const after = deps.status();
      if (expired || !after || !finishingRecognition(after)) return { ok: true };
    }
  } finally {
    clearTimeout(timer);
  }
}

/** 打った文字を文書に入れるのを待つ上限。過ぎたら、入れられなかったものとして扱う。 */
const COMMIT_LIMIT_MS = 5_000;

/** `limitMs` までに終わらなければ false。 */
async function within(work: Promise<boolean>, limitMs: number): Promise<boolean> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const limit = new Promise<boolean>((resolve) => {
    timer = setTimeout(() => resolve(false), limitMs);
  });
  try {
    return await Promise.race([work, limit]);
  } finally {
    clearTimeout(timer);
  }
}

/**
 * 閉じる操作を受けたとき。打った文字を文書に入れられなければ、失わないよう閉じずに知らせる。
 * 続けてもう一度閉じようとしたら、失うことを示して確かめる（入れられないままでも終了はできるようにする）。
 */
export function closeRequestHandler(deps: {
  /** 打った文字を文書に入れる。断られたら false。 */
  commitDrafts: () => Promise<boolean>;
  blockers: () => string[];
  close: () => void;
  confirm: (reasons: string[]) => void;
  /** 閉じなかったことを知らせる。 */
  warn: (message: string) => void;
  /** 文書に入れるのを待つ上限（ミリ秒）。 */
  commitLimitMs?: number;
}): () => Promise<void> {
  let refused = false;
  let inFlight = false;
  return async () => {
    // 続けて届いた要求は、先のものにまとめる（上限があるので、閉じられないままにはならない）。
    if (inFlight) return;
    inFlight = true;
    try {
      let committed = false;
      try {
        committed = await within(deps.commitDrafts(), deps.commitLimitMs ?? COMMIT_LIMIT_MS);
      } catch (error) {
        console.error("閉じる前に入力を文書へ入れられません", error);
      }
      if (!committed && !refused) {
        refused = true;
        deps.warn(
          "入力中の文字を文書に入れられなかったため、終了をやめました。文字は画面に残っています。もう一度閉じると、入力を捨てて終了するかを確かめます。",
        );
        return;
      }
      refused = false;
      const reasons = deps.blockers();
      if (!committed) reasons.unshift("文書に入れられていない入力があります。終了すると失われます。");
      if (reasons.length === 0) deps.close();
      else deps.confirm(reasons);
    } finally {
      inFlight = false;
    }
  };
}
