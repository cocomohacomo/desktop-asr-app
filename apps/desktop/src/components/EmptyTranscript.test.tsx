import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { EmptyTranscript } from "./EmptyTranscript.tsx";

const show = (props: Partial<Parameters<typeof EmptyTranscript>[0]>) =>
  renderToStaticMarkup(
    <EmptyTranscript
      hasAudio={false}
      startBlocked={undefined}
      recognitionDisabledReason={undefined}
      source="マイクの音"
      onRecord={() => {}}
      onReserve={() => {}}
      onImport={() => {}}
      onRecognize={() => {}}
      {...props}
    />,
  );
const titles = (html: string) => [...html.matchAll(/<strong>(.*?)<\/strong>/g)].map((m) => m[1]);

describe("EmptyTranscript", () => {
  it("空の文書では録音・予約・読み込み、音声だけの文書では文字起こしのカードを出す", () => {
    expect(titles(show({}))).toEqual([
      "録音を開始する", "録音を予約する", "動画・音声ファイルを読み込む",
    ]);
    expect(titles(show({ hasAudio: true }))).toEqual(["文字起こしを始める"]);
    expect(show({}) + show({ hasAudio: true })).not.toContain("disabled");
  });
  it("始められないときは押せず、理由を出す", () => {
    expect(show({ startBlocked: "保存中です" }).match(/disabled=""/g)).toHaveLength(3);
    const html = show({ hasAudio: true, recognitionDisabledReason: "認識中です" });
    expect(html).toContain("disabled");
    expect(html).toContain('title="認識中です"');
  });
});
