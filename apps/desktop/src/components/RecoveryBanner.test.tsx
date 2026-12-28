import type { RecoveryView } from "@desktop-asr/contract";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { RecoveryBanner } from "./RecoveryBanner.tsx";

const linked: RecoveryView = {
  id: "edit-0",
  kind: "recordingWithEdits",
  path: "/data/recordings/recording-1.jrn",
  createdAt: "2026-12-26T10:11:35Z",
  sampleRate: 16_000,
  channels: 2,
  frames: 16_000 * 65,
  discardedBytes: 0,
  problem: null,
};

const render = (recoveries: RecoveryView[]) =>
  renderToStaticMarkup(
    <RecoveryBanner
      recoveries={recoveries}
      onApply={() => {}}
      onDefer={() => {}}
      onDelete={() => {}}
    />,
  );

describe("RecoveryBanner", () => {
  it("同じ録音の音声と文字は 1 件で、1 回の操作で開ける", () => {
    const html = render([linked]);
    expect(html.match(/<li/g)).toHaveLength(1);
    expect(html).toContain("録音と文字 · 有効長 1:05");
    expect(html.match(/復旧して開く/g)).toHaveLength(1);
    expect(html).not.toContain("編集を戻す");
  });

  it("片方だけのときは今までの表示のまま", () => {
    const html = render([
      { ...linked, id: "rec-0", kind: "recording" },
      { ...linked, kind: "edits", sampleRate: 0, channels: 0, frames: 0 },
    ]);
    expect(html).toContain("録音 · 有効長 1:05");
    expect(html).toContain("未保存の編集 · 新規相当（保存先なし）");
    expect(html).toContain("編集を戻す");
  });
});
