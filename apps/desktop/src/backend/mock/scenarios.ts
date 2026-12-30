// Mock のシナリオ（docs/implementation-code-plan.md §5 / cursor-ui-work-instructions.md）。
// Mock はコアの不変条件を実装しない（表示確認用）。正しさはコアのテストで検証する。
import type {
  ChunkView,
  DocumentView,
  SegmentView,
  SpeakerView,
  StatusView,
  SuggestionView,
} from "@desktop-asr/contract";

export interface Scenario {
  document: DocumentView;
  status: StatusView;
}

export const SCENARIO_NAMES = [
  "idle",
  "editing",
  "suggestions",
  "recording",
  "playback",
  "home",
  "saveFailed",
  "leftovers",
  "batch",
  "rerecognition",
  "gaps",
  "recoveries",
  "readOnly",
] as const;
export type ScenarioName = (typeof SCENARIO_NAMES)[number];

export const RATE = 16_000;

export function id(prefix: string, n: number): string {
  return `${prefix}${String(n).padStart(16 - prefix.length, "0")}`;
}

const PHRASES = [
  "本日の打ち合わせを始めます。",
  "よろしくお願いします。",
  "前回の議事録を確認しましょう。",
  "資料は共有済みです。",
  "次の議題に移ります。",
  "スケジュールに変更はありません。",
  "その点は持ち帰って検討します。",
  "質問があればお願いします。",
];

export function idleStatus(): StatusView {
  return {
    recording: { state: "idle", persistence: "ok" },
    engines: { live: "ready", offline: "released" },
    asr: { state: "idle", progress: { kind: "none" }, resumable: false },
    speaker: { state: "off" },
    save: { state: "saved" },
    batch: { running: 0, queued: 0, progress: { kind: "none" } },
    limitedByMemory: [],
    issues: [],
  };
}

function speakersAbc(): SpeakerView[] {
  return ["A", "B", "C"].map((name, i) => ({
    id: id("spk", i + 1),
    name: `話者${name}`,
    role: name === "A" ? "司会" : null,
  }));
}

/** APP-01: 30分音声、Chunk 40件、Segment 300件、話者3名。 */
function idle(): Scenario {
  const speakers = speakersAbc();
  const total = 30 * 60 * RATE;
  const chunkLength = total / 40;
  const chunks: ChunkView[] = Array.from({ length: 40 }, (_, i) => ({
    id: id("c", i + 1),
    start: i * chunkLength,
    end: (i + 1) * chunkLength,
    state: "recognized",
    representativeSpeaker: { kind: "unknown" },
  }));
  const segmentLength = total / 300;
  const segments: SegmentView[] = Array.from({ length: 300 }, (_, i) => {
    const start = i * segmentLength;
    const end = start + segmentLength;
    const first = PHRASES[i % PHRASES.length] ?? "";
    // 同じ話者が数発話続く会話（段落表示の確認用）。
    const speaker = speakers[[0, 0, 1, 0, 2, 2, 2, 1][i % 8]!]?.id ?? null;
    const merged = i % 25 === 24;
    const second = PHRASES[(i + 3) % PHRASES.length] ?? "";
    const text = merged ? first + second : first;
    const firstLength = [...first].length;
    return {
      id: id("s", i + 1),
      text,
      start,
      end,
      timePrecision: i % 50 === 49 ? "chunk" : "segment",
      chunkIds: chunks
        .filter((c) => c.start < end && start < c.end)
        .map((c) => c.id),
      speakerSpans: merged
        ? [
            { from: 0, to: firstLength, speakerId: speaker },
            {
              from: firstLength,
              to: [...text].length,
              speakerId: speakers[(i + 1) % 3]?.id ?? null,
            },
          ]
        : [{ from: 0, to: [...text].length, speakerId: speaker }],
      language: "ja",
      editProtected: i % 40 === 7,
      locked: false,
      suggestions: [],
    };
  });
  return {
    document: {
      docRevision: 1,
      audio: { sampleRate: RATE, channels: 1, totalSamples: total },
      chunks,
      segments,
      speakers,
      locks: [],
    },
    status: idleStatus(),
  };
}

/**
 * APP-04: 提案・自動置き換え・編集保護付きの短い文書。
 * `?scenario=editing` / `?scenario=suggestions`
 */
function editing(): Scenario {
  const speakers = speakersAbc();
  const total = 60 * RATE;
  const chunks: ChunkView[] = [
    {
      id: id("c", 1),
      start: 0,
      end: total / 2,
      state: "recognized",
      representativeSpeaker: { kind: "single", id: speakers[0]!.id },
    },
    {
      id: id("c", 2),
      start: total / 2,
      end: total,
      state: "recognized",
      representativeSpeaker: { kind: "single", id: speakers[1]!.id },
    },
  ];
  const suggestions: SuggestionView[] = [
    {
      id: "sug-norm-1",
      kind: "normalized",
      from: 4,
      to: 7,
      replacement: "です",
    },
    {
      id: "sug-homo-1",
      kind: "homophone",
      from: 4,
      to: 7,
      replacement: "でス",
    },
  ];
  const segments: SegmentView[] = [
    {
      id: id("s", 1),
      text: "本日はですね、よろしくお願いします。",
      start: 0,
      end: total / 3,
      timePrecision: "segment",
      chunkIds: [chunks[0]!.id],
      speakerSpans: [
        {
          from: 0,
          to: [..."本日はですね、よろしくお願いします。"].length,
          speakerId: speakers[0]!.id,
        },
      ],
      language: "ja",
      editProtected: true,
      locked: false,
      suggestions,
    },
    {
      id: id("s", 2),
      text: "資料は共有済みです。",
      start: total / 3,
      end: (total * 2) / 3,
      timePrecision: "segment",
      chunkIds: [chunks[0]!.id, chunks[1]!.id],
      speakerSpans: [
        {
          from: 0,
          to: [..."資料は共有済みです。"].length,
          speakerId: speakers[1]!.id,
        },
      ],
      language: "ja",
      editProtected: false,
      locked: false,
      autoReplaced: { kind: "normalized", at: 1 },
      suggestions: [],
    },
    {
      id: id("s", 3),
      text: "次の議題に移ります。",
      start: (total * 2) / 3,
      end: total,
      timePrecision: "segment",
      chunkIds: [chunks[1]!.id],
      speakerSpans: [
        {
          from: 0,
          to: [..."次の議題に移ります。"].length,
          speakerId: speakers[0]!.id,
        },
      ],
      language: "ja",
      editProtected: false,
      locked: false,
      suggestions: [],
    },
  ];
  return {
    document: {
      docRevision: 1,
      audio: { sampleRate: RATE, channels: 1, totalSamples: total },
      chunks,
      segments,
      speakers,
      locks: [],
    },
    status: {
      ...idleStatus(),
      save: { state: "dirty" },
    },
  };
}

/** APP-02: 録音開始直後相当。Partial は Mock が Stream/イベントで流す。 */
function recording(): Scenario {
  const base = editing();
  return {
    document: base.document,
    status: {
      ...idleStatus(),
      recording: {
        state: "recording",
        device: "Mock Mic",
        channels: 1,
        capturedUntil: RATE * 5,
        persistedUntil: RATE * 4,
        persistence: "ok",
      },
      engines: { live: "preparing", offline: "released" },
      asr: {
        state: "running",
        stage: "認識中",
        progress: { kind: "indeterminate" },
        resumable: false,
      },
      save: { state: "dirty" },
    },
  };
}

/** APP-03: 再生可能な確定文書。 */
function playback(): Scenario {
  const base = editing();
  return {
    document: base.document,
    status: idleStatus(),
  };
}

/** APP-08: ホーム（プロジェクト未オープン相当の空文書）。 */
function home(): Scenario {
  return {
    document: {
      docRevision: 1,
      audio: null,
      chunks: [],
      segments: [],
      speakers: [],
      locks: [],
    },
    status: idleStatus(),
  };
}

/** APP-06: 保存が失敗する。 */
function saveFailed(): Scenario {
  const base = editing();
  return {
    document: base.document,
    status: {
      ...idleStatus(),
      save: { state: "dirty" },
    },
  };
}

/** APP-17: 残存一時ファイルあり。 */
function leftovers(): Scenario {
  const base = editing();
  return {
    document: base.document,
    status: {
      ...idleStatus(),
      save: { state: "failed", lastSavedAt: "2026-12-07T08:00:00.000Z" },
      issues: [
        {
          level: "error",
          code: "saveFailed",
          message: "前回の保存に失敗しました。復旧データを確認してください。",
        },
      ],
    },
  };
}

/** APP-10: バッチ実行中。 */
function batch(): Scenario {
  const base = editing();
  return {
    document: base.document,
    status: {
      ...idleStatus(),
      batch: {
        running: 1,
        queued: 1,
        progress: { kind: "determinate", done: 0, total: 3 },
      },
    },
  };
}

/** APP-05: 再認識ロック中。 */
function rerecognition(): Scenario {
  const base = editing();
  const segments = base.document.segments.map((s, i) =>
    i === 0 ? { ...s, locked: true } : s,
  );
  return {
    document: { ...base.document, segments },
    status: {
      ...idleStatus(),
      asr: {
        state: "running",
        stage: "再認識中",
        progress: { kind: "indeterminate" },
        resumable: false,
      },
    },
  };
}

/** 途中の発話が文字起こしされていない文書。 */
function gaps(): Scenario {
  const base = editing();
  const segments = base.document.segments.filter((_, i) => i !== 1);
  // 本物の認識と同じく、チャンクは声のある所だけを覆う。
  const chunks = base.document.chunks.flatMap((c) => {
    const inside = segments.filter((s) => c.start <= s.start && s.start < c.end);
    return inside.length === 0
      ? []
      : [{ ...c, start: Math.max(c.start, inside[0]!.start), end: Math.min(c.end, inside.at(-1)!.end) }];
  });
  return { ...base, document: { ...base.document, segments, chunks } };
}

/** APP-17: 残った録音あり。 */
function recoveries(): Scenario {
  return home();
}

/** 共有 .vdoc の読み取り専用（契約 v0.19 / §11）。 */
function readOnly(): Scenario {
  return editing();
}

export function loadScenario(name: ScenarioName): Scenario {
  switch (name) {
    case "idle":
      return idle();
    case "editing":
    case "suggestions":
      return editing();
    case "recording":
      return recording();
    case "playback":
      return playback();
    case "home":
      return home();
    case "saveFailed":
      return saveFailed();
    case "leftovers":
      return leftovers();
    case "batch":
      return batch();
    case "rerecognition":
      return rerecognition();
    case "gaps":
      return gaps();
    case "recoveries":
      return recoveries();
    case "readOnly":
      return readOnly();
  }
}
