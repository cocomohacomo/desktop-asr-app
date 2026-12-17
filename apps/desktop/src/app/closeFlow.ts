// 「保存して終了」: 録音を止め、保存が終わる（SaveStatus が saved に戻る）のを待ってから閉じる。
import type { Command, CommandResult, StatusView } from "@desktop-asr/contract";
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
  const saved = await deps.save();
  if (saved.status === "rejected") {
    return {
      ok: false,
      message: saved.code === "SaveLocationRequired" ? null : saved.message,
    };
  }
  const done = await deps.waitFor(
    (s) => s.save.state === "saved" || s.save.state === "failed",
  );
  if (done.save.state === "failed") {
    return { ok: false, message: "保存に失敗しました。保存先を確かめてから、もう一度試してください。" };
  }
  return { ok: true };
}
