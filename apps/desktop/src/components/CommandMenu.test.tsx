// 右クリック・Ctrl+Space のメニューの並び。
import type { DocumentView } from "@desktop-asr/contract";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { CommandMenu } from "./CommandMenu.tsx";

const nothing = () => {};

/** メニューに出る文字を、並びの順に返す。 */
function names(speakers: number, current: string | null, ranged = false): string[] {
  const document = {
    audio: { sampleRate: 16_000, totalSamples: 16_000 },
    speakers: Array.from({ length: speakers }, (_, i) => ({ id: `s${i + 1}`, name: `人${i + 1}` })),
    segments: [{ id: "a", text: "本文", chunkIds: ["c"], suggestions: [], locked: null, reviewed: false }],
  } as unknown as DocumentView;
  const html = renderToStaticMarkup(
    <CommandMenu
      document={document}
      segmentIds={["a"]}
      currentSpeaker={current}
      readOnly={false}
      playing={false}
      loopMode="off"
      showSpeakers
      voiceprintBlocker={null}
      keys={{ playback: "", rename: "", speaker: () => undefined }}
      ranged={ranged}
      onAssign={nothing}
      onCreate={nothing}
      onRename={nothing}
      onManageSpeakers={nothing}
      onToggleShowSpeakers={nothing}
      onTogglePlayback={nothing}
      onVoiceprint={nothing}
      onMerge={nothing}
      onEdit={nothing}
      onReRecognize={nothing}
      onReRecognizeChunks={nothing}
      onCopyWithSpeakers={nothing}
      onToggleProofread={nothing}
      onApplySuggestion={nothing}
      onDismissSuggestion={nothing}
      {...(ranged ? { onReRecognizeSelection: nothing } : {})}
    />,
  );
  return [...html.matchAll(/<button[^>]*?(data-active="true")?[^>]*>(.*?)<\/button>/g)].map((m) =>
    m[2]!.replace(/<[^>]+>/g, ""),
  );
}

describe("CommandMenu", () => {
  it("話者と再認識を先に、切り取り・コピー・貼り付けは最後に並べる", () => {
    const shown = names(2, "s1");
    expect(shown.slice(0, 4)).toEqual(["人1", "人2", "未割当", "このセグメントを再認識"]);
    expect(shown.slice(-4)).toEqual(["切り取り", "コピー", "貼り付け", "すべて選択"]);
  });

  it("文字を選んでいれば、選んだ文字の再認識が先頭", () => {
    const shown = names(2, "s1", true);
    expect(shown[0]).toContain("再認識");
    expect(shown[2]).toBe("人1");
    expect(shown).not.toContain("このセグメントを再認識");
  });

  it("話者が多ければ 6 人までにし、今の話者は後ろでも出す", () => {
    const shown = names(9, "s8");
    expect(shown.filter((name) => name.startsWith("人"))).toEqual(["人1", "人2", "人3", "人4", "人5", "人6", "人8"]);
    expect(shown).toContain("ほかの話者▶");
  });
});
