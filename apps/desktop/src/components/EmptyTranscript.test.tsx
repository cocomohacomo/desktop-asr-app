import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { EmptyTranscript } from "./EmptyTranscript.tsx";

const show = (props: Partial<Parameters<typeof EmptyTranscript>[0]>) =>
  renderToStaticMarkup(
    <EmptyTranscript
      hasAudio={false}
      recordDisabled={false}
      recognitionDisabledReason={undefined}
      onRecord={() => {}}
      onRecognize={() => {}}
      {...props}
    />,
  );

describe("EmptyTranscript", () => {
  it("音声が無ければ録音、あれば文字起こしのボタンを出す", () => {
    expect(show({})).toContain("録音を始める</button>");
    expect(show({ hasAudio: true })).toContain("文字起こしを始める</button>");
    expect(show({}) + show({ hasAudio: true })).not.toContain("disabled");
  });
  it("始められないときは押せない", () => {
    expect(show({ recordDisabled: true })).toContain("disabled");
    const html = show({ hasAudio: true, recognitionDisabledReason: "認識中です" });
    expect(html).toContain("disabled");
    expect(html).toContain('title="認識中です"');
  });
});
