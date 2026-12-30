import { describe, expect, it } from "vitest";
import {
  buildExport,
  clipboardText,
  clock,
  splitCue,
  splitInto,
  wrapLines,
  crc32,
  speakerBlocks,
  toCsv,
  toMarkdown,
  escapeMarkdown,
  toSpeakerText,
  toSrt,
  toVtt,
} from "./transcriptExport.ts";
import { parseUiPrefs } from "./uiPrefs.ts";

const R = 16_000;
const names = new Map([
  ["a", "佐藤"],
  ["b", "鈴木"],
]);
const seg = (id: string, text: string, start: number, end: number, spans: [number, number, string | null][]) => ({
  id,
  text,
  start: start * R,
  end: end * R,
  speakerSpans: spans.map(([from, to, speakerId]) => ({ from, to, speakerId })),
});
const segments = [
  seg("1", "こんにちは。", 0, 2, [[0, 6, "a"]]),
  seg("2", "よろしく。", 2, 3.5, [[0, 5, "a"]]),
  seg("3", "はい、お願いします。", 4, 6, [[0, 3, "b"], [3, 10, "a"]]),
];

describe("transcriptExport", () => {
  it("同じ話者の発話をまとめ、話者が変わると分ける", () => {
    const blocks = speakerBlocks(segments, names);
    expect(blocks.map((b) => [b.speaker, b.text])).toEqual([
      ["佐藤", "こんにちは。よろしく。"],
      ["鈴木", "はい、"],
      ["佐藤", "お願いします。"],
    ]);
  });

  it("範囲選択の中だけを話者つきで写す", () => {
    const blocks = speakerBlocks(segments, names, {
      start: { segmentId: "2", offset: 2 },
      end: { segmentId: "3", offset: 2 },
    });
    expect(toSpeakerText(blocks, R)).toBe("佐藤: しく。\n鈴木: はい");
  });

  it("時刻つきのテキスト", () => {
    const text = toSpeakerText(speakerBlocks(segments.slice(0, 1), names), R, {
      speakers: true,
      timestamps: true,
    });
    expect(text).toBe("[00:00:00] 佐藤: こんにちは。");
  });

  it("字幕と CSV の時刻の形", () => {
    expect(clock(3723.5 * R, R, ",")).toBe("01:02:03,500");
    expect(toSrt(segments.slice(0, 1), names, R)).toBe(
      "1\n00:00:00,000 --> 00:00:02,000\n佐藤: こんにちは。\n",
    );
    expect(toVtt(segments.slice(1, 2), names, R)).toContain("00:00:02.000 --> 00:00:03.500\n佐藤: よろしく。");
    const csv = toCsv(segments.slice(2), names, R);
    expect(csv.startsWith("\uFEFF開始,終了,話者,本文\r\n")).toBe(true);
    expect(csv).toContain("00:00:04.000,00:00:06.000,鈴木,はい、");
  });

  it("Word は ZIP（PK）で、本文の XML を含む", () => {
    const bytes = buildExport("docx", {
      title: "会議",
      segments,
      names,
      rate: R,
      options: { speakers: true, timestamps: false },
    });
    expect([bytes[0], bytes[1]]).toEqual([0x50, 0x4b]);
    const text = new TextDecoder().decode(bytes);
    expect(text).toContain("word/document.xml");
    expect(text).toContain("こんにちは。よろしく。");
  });

  it("CSV の本文が数式として実行されないよう文字列化する", () => {
    const malicious = [seg("x", '=HYPERLINK("https://example.invalid")', 0, 1, [[0, 30, null]])];
    const csv = toCsv(malicious, names, R);
    expect(csv).toContain("'=HYPERLINK");
  });

  it("CRC32 は標準の値", () => {
    expect(crc32(new TextEncoder().encode("123456789"))).toBe(0xcbf43926);
  });
});

describe("全文コピーと字幕の分け方", () => {
  const marked = [
    { ...segments[0]!, heading: "開会" },
    { ...segments[1]!, note: "固有名詞を確認" },
    segments[2]!,
  ];
  it("設定に合わせて話者・時刻・見出し・メモを入れる", () => {
    const full = clipboardText(marked, names, R, {
      speaker: true,
      time: "range",
      joinSpeaker: true,
      paragraphGap: true,
      notes: true,
    });
    expect(full).toContain("■開会");
    expect(full).toContain("※固有名詞を確認");
    expect(full).toContain("佐藤");
    const plain = clipboardText(marked, names, R, {
      speaker: false,
      time: "none",
      joinSpeaker: true,
      paragraphGap: false,
      notes: false,
    });
    expect(plain).not.toContain("佐藤");
    expect(plain).not.toContain("■");
    expect(plain).not.toContain("※");
    expect(plain).toContain("こんにちは。");
  });

  it("句読点の後ろを優先して分け、1 行の文字数で折り返す", () => {
    expect(splitInto("今日は晴れです。明日は雨でしょう。", 2)).toEqual(["今日は晴れです。", "明日は雨でしょう。"]);
    expect(wrapLines("あいうえお", 10)).toEqual(["あいうえお"]);
    expect(wrapLines("あいうえおかきくけこさしすせそ", 5)).toHaveLength(3);
  });

  it("長い字幕は文字数・秒数で分け、時間は文字数で按分する", () => {
    const cues = splitCue(
      { start: 0, end: 12 * R, speaker: null, text: "一二三四五六七八九十、一二三四五六七八九十。" },
      R,
      { maxChars: 11, maxLines: 1, maxSeconds: 6 },
    );
    expect(cues).toHaveLength(2);
    expect(cues[0]!.end).toBe(cues[1]!.start);
    expect(cues[1]!.end).toBe(12 * R);
    const bySeconds = splitCue({ start: 0, end: 13 * R, speaker: "佐藤", text: "短い発話です" }, R, {
      maxChars: 0,
      maxLines: 2,
      maxSeconds: 6,
    });
    expect(bySeconds).toHaveLength(3);
    expect(bySeconds[0]!.text.startsWith("佐藤: ")).toBe(true);
  });
});

describe("Markdown の書き出し", () => {
  it("題・見出し・話者・時刻・メモを Markdown にし、記号は文字のまま残す", () => {
    const md = toMarkdown(
      "定例会議",
      [
        { speaker: "佐藤", text: "# 議題は *3 件* です", start: 16_000, end: 32_000, heading: "冒頭", headingNote: "時間を確認" },
        { speaker: "田中", text: "1. 予算", start: 32_000, end: 48_000, notes: ["要確認"] },
      ],
      16_000,
      { speakers: true, timestamps: true },
    );
    expect(md).toBe(
      [
        "# 定例会議",
        "## ■冒頭:時間を確認",
        "\\[00:00:01\\] **佐藤**: \\# 議題は \\*3 件\\* です  ",
        "※要確認  ",
        "\\[00:00:02\\] **田中**: 1\\. 予算",
      ].join("\n") + "\n",
    );
  });

  it("話者名・時刻を外せる", () => {
    const md = toMarkdown("t", [{ speaker: "A", text: "本文", start: 0, end: 1 }], 16_000, {
      speakers: false,
      timestamps: false,
    });
    expect(md).toBe("# t\n本文\n");
    expect(escapeMarkdown("- 項目 <b>")).toBe("\\- 項目 \\<b\\>");
  });

  it("複数行でも 2 行目以降の行頭の記号を文字にする（REV5-004）", () => {
    expect(escapeMarkdown("本文\n# 見出し\r\n- 箇条\n  > 引用\n12. 番号\n```")).toBe(
      "本文\n\\# 見出し\r\n\\- 箇条\n  \\> 引用\n12\\. 番号\n\\`\\`\\`",
    );
    const md = toMarkdown("題", [{ speaker: "A", text: "一\n# 二", start: 0, end: 1, notes: ["メモ\n- 続き"] }], 16_000, {
      speakers: false,
      timestamps: false,
    });
    expect(md).toContain("一  \n\\# 二");
    expect(md).toContain("※メモ  \n\\- 続き  \n");
  });
});

describe("発話の途中から始まる段落", () => {
  const marked = [
    { ...segments[0]!, paragraphStarts: [2, 4], note: "メモ" },
    segments[1]!,
    { ...segments[2]!, paragraphStarts: [3, 5] },
  ];
  const texts = (span?: Parameters<typeof speakerBlocks>[2]) =>
    speakerBlocks(marked, names, span).map((b) => b.text);
  it("段落ごとに分け、続く発話は最後の段落につなぐ", () => {
    expect(texts()).toEqual(["こん", "にち", "は。よろしく。", "はい、", "お願", "いします。"]);
    expect(speakerBlocks(marked, names)[0]!.notes).toEqual(["メモ"]);
  });
  it("範囲選択の中だけを分ける", () => {
    const at = (offset: number) => ({ segmentId: "1", offset });
    expect(texts({ start: at(1), end: at(3) })).toEqual(["ん", "に"]);
    expect(texts({ start: at(2), end: at(4) })).toEqual(["にち"]);
  });
  it("字幕と CSV は変わらない", () => {
    expect(toSrt(marked, names, R)).toBe(toSrt(segments, names, R));
    expect(toVtt(marked, names, R)).toBe(toVtt(segments, names, R));
    expect(toCsv(marked, names, R)).toBe(toCsv(segments, names, R));
  });
});

describe("冒頭の文書情報", () => {
  const info = [
    { label: "題名", value: "定例 *会議*" },
    { label: "説明", value: "1 行目\n\n2 行目" },
  ];
  const text = (format: "txt" | "md" | "docx" | "csv" | "srt", rows = info) =>
    new TextDecoder().decode(
      buildExport(format, {
        title: "t",
        segments: segments.slice(1, 2),
        names,
        rate: R,
        options: { speakers: true, timestamps: false },
        info: rows,
      }),
    );
  it("テキスト・Markdown・Word の本文の前に付ける", () => {
    expect(text("txt")).toMatch(/^題名: 定例 \*会議\*\n説明: 1 行目\n2 行目\n\S+: /);
    expect(text("md")).toContain("# t\n**題名**: 定例 \\*会議\\*  \n**説明**: 1 行目  \n2 行目  \n");
    const word = text("docx");
    expect(word.indexOf("題名: ")).toBeGreaterThan(0);
    expect(word).toContain("<w:br/>");
  });
  it("付けないとき・字幕・CSV は、今までと同じ", () => {
    expect(text("txt", [])).not.toContain("題名");
    for (const f of ["csv", "srt"] as const) expect(text(f)).toBe(text(f, []));
  });
});

it("コピーは、はじめの設定では段落の間に空行を入れない", () => {
  const { copy } = parseUiPrefs(JSON.stringify({ copy: { blankLine: true } }));
  const out = clipboardText(segments, names, R, copy);
  expect(out).toContain("\n");
  expect(out).not.toContain("\n\n");
});

it("メモは見出しに続けて「■見出し:メモ」とし、どの形式にも空の行を入れない", () => {
  const marked = segments.map((s, i) =>
    i === 0 ? { ...s, heading: "開会", note: "開始は\n\n5 分遅れ" } : i === 2 ? { ...s, note: "要確認" } : s,
  );
  const out = (format: "txt" | "md") =>
    new TextDecoder().decode(
      buildExport(format, {
        title: "t",
        segments: marked,
        names,
        rate: R,
        options: { speakers: true, timestamps: false },
        info: [{ label: "説明", value: "一\n\n二" }],
      }),
    );
  expect(out("txt")).toMatch(/^説明: 一\n二\n■開会:開始は\n5 分遅れ\n佐藤: .+\n※要確認\n鈴木: /);
  expect(out("md")).toContain("## ■開会:開始は 5 分遅れ\n**佐藤**: ");
  for (const f of ["txt", "md"] as const) expect(out(f)).not.toMatch(/\n\s*\n/);
});
