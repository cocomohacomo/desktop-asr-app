// Mock のシナリオ（docs/implementation-code-plan.md §5）。pen.dev のフレームと同名にそろえる。
// Mock はコアの不変条件を実装しない（表示確認用）。正しさはコアのテストで検証する。
import type {
  ChunkView,
  DocumentView,
  SegmentView,
  SpeakerView,
  StatusView,
} from "@desktop-asr/contract";

export interface Scenario {
  document: DocumentView;
  status: StatusView;
}

export const SCENARIO_NAMES = ["idle"] as const;
export type ScenarioName = (typeof SCENARIO_NAMES)[number];

const RATE = 16_000;

function id(prefix: string, n: number): string {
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
    asr: { state: "idle", progress: { kind: "none" } },
    speaker: { state: "off" },
    save: { state: "saved" },
    batch: { running: 0, queued: 0, progress: { kind: "none" } },
    limitedByMemory: [],
    issues: [],
  };
}

/** APP-01: 30分音声、Chunk 40件、Segment 300件、話者3名、複数話者の結合Segmentを含む。 */
function idle(): Scenario {
  const speakers: SpeakerView[] = ["A", "B", "C"].map((name, i) => ({
    id: id("spk", i + 1),
    name: `話者${name}`,
  }));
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
    const speaker = speakers[i % 3]?.id ?? null;
    const merged = i % 25 === 24; // 複数話者の結合Segment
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

export function loadScenario(name: ScenarioName): Scenario {
  switch (name) {
    case "idle":
      return idle();
  }
}
