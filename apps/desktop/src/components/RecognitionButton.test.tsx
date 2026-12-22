import type { AsrStatus } from "@desktop-asr/contract";
import { describe, expect, it, vi } from "vitest";

import { RecognitionButton } from "./RecognitionButton.tsx";

const idle: AsrStatus = { state: "idle", progress: { kind: "none" }, resumable: false };
const running: AsrStatus = {
  ...idle,
  state: "running",
  progress: { kind: "indeterminate" },
};

function show(asr: AsrStatus, disabledReason?: string) {
  const onCommand = vi.fn();
  // フックを使わない部品なので、呼び出して渡すボタンの中身を見る。
  const button = RecognitionButton({
    asr,
    disabledReason,
    startKeys: "Ctrl+Shift+R",
    onCommand,
  }).props;
  return { onCommand, button };
}

describe("RecognitionButton", () => {
  it("文字起こし中は停止ボタンになり、その Job を止める", () => {
    const { onCommand, button } = show({ ...running, jobId: "job-1" }, "認識中です");
    expect(button.label).toMatch(/^文字起こしを停止する/);
    button.onClick();
    expect(onCommand).toHaveBeenCalledExactlyOnceWith({ type: "CancelJob", jobId: "job-1" });
  });

  it("停止している間は二度押せない", () => {
    const { button } = show({ ...running, state: "cancelling", jobId: "job-1" });
    expect(button.disabled).toBe(true);
    expect(button.label).toBe("文字起こしを停止しています");
  });

  it("録音中の認識・再認識では停止ボタンにしない", () => {
    const { button } = show(running, "認識中です");
    expect(button.disabled).toBe(true);
    expect(button.label).toBe("認識中です");
  });

  it("途中で止めた文書では続きから始めることを示す", () => {
    const { onCommand, button } = show({ ...idle, resumable: true });
    expect(button.label).toBe("続きから文字起こし（Ctrl+Shift+R）");
    button.onClick();
    expect(onCommand).toHaveBeenCalledExactlyOnceWith({ type: "StartRecognition" });
  });
});
