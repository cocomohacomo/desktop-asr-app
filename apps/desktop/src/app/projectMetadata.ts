// プロジェクトのメタ情報（.vdoc の project.json）の画面側の整え方・検査・入力候補。
import type {
  AudioInfo,
  MetadataFieldView,
  ProjectMetadataView,
  ProjectView,
} from "@desktop-asr/contract";
import type { InfoRow } from "./transcriptExport.ts";
import { formatDateTime, formatDuration } from "./format.ts";
import { tr } from "../i18n.ts";

/** 1 行の項目の上限（コアの vdoc::MAX_META_LINE と同じ）。 */
export const META_LINE_MAX = 200;
/** 説明・値の上限（vdoc::MAX_META_TEXT）。 */
export const META_TEXT_MAX = 4000;
/** 参加者・タグ・項目の件数の上限（vdoc::MAX_META_ITEMS）。 */
export const META_ITEMS_MAX = 100;

export function emptyMetadata(): ProjectMetadataView {
  return {
    title: null,
    description: null,
    author: null,
    recordedAt: null,
    recordedEndAt: null,
    location: null,
    participants: [],
    tags: [],
    custom: [],
  };
}

/** 何も入っていない。 */
export function isMetadataEmpty(m: ProjectMetadataView | undefined | null): boolean {
  if (!m) return true;
  return (
    !m.title &&
    !m.description &&
    !m.author &&
    !m.recordedAt &&
    !m.recordedEndAt &&
    !m.location &&
    m.participants.length === 0 &&
    m.tags.length === 0 &&
    m.custom.length === 0
  );
}

const chars = (text: string) => [...text].length;

/** 入力の問題（無ければ null）。コアの検査と同じ規則を先に画面で示す。 */
export function metadataProblem(m: ProjectMetadataView): string | null {
  const lines: [string, string | null][] = [
    [tr("projectMetadata.metadataProblemLines"), m.title],
    [tr("projectMetadata.metadataProblemLines2"), m.author],
    [tr("projectMetadata.metadataProblemLines3"), m.recordedAt],
    [tr("projectMetadata.recordedEnd"), m.recordedEndAt],
    [tr("common.location"), m.location],
  ];
  for (const [label, value] of lines) {
    if (value && (chars(value) > META_LINE_MAX || /[\r\n]/.test(value))) {
      return tr("projectMetadata.metadataProblem", { label, metaLineMax: META_LINE_MAX });
    }
  }
  if (m.description && chars(m.description) > META_TEXT_MAX) {
    return tr("projectMetadata.metadataProblem2", { metaTextMax: META_TEXT_MAX });
  }
  for (const [label, items] of [
    [tr("projectMetadata.metadataProblem3"), m.participants],
    [tr("projectMetadata.metadataProblem4"), m.tags],
  ] as const) {
    if (items.length > META_ITEMS_MAX) return tr("projectMetadata.metadataProblem5", { label, metaItemsMax: META_ITEMS_MAX });
    if (items.some((i) => chars(i) > META_LINE_MAX)) {
      return tr("projectMetadata.metadataProblem6", { label, metaLineMax: META_LINE_MAX });
    }
    const dup = items.find((v, i) => items.indexOf(v) !== i);
    if (dup !== undefined) return tr("projectMetadata.metadataProblem7", { label, dup });
  }
  const fields = m.custom.filter((f) => f.key.trim() || f.value.trim());
  if (fields.length > META_ITEMS_MAX) return tr("projectMetadata.metadataProblem8", { metaItemsMax: META_ITEMS_MAX });
  const seen = new Set<string>();
  for (const field of fields) {
    const key = field.key.trim();
    if (!key) return tr("projectMetadata.metadataProblem9");
    if (chars(key) > META_LINE_MAX) return tr("projectMetadata.metadataProblem10", { metaLineMax: META_LINE_MAX });
    if (chars(field.value) > META_TEXT_MAX) {
      return tr("projectMetadata.metadataProblem11", { key, metaTextMax: META_TEXT_MAX });
    }
    if (seen.has(key)) return tr("projectMetadata.metadataProblem12", { key });
    seen.add(key);
  }
  return null;
}

/** 送る前に整える（前後の空白・空の項目）。コアも同じことをする。 */
export function tidyMetadata(m: ProjectMetadataView): ProjectMetadataView {
  const one = (v: string | null) => (v?.trim() ? v.trim() : null);
  return {
    title: one(m.title),
    description: m.description?.trim() ? m.description.replace(/\s+$/, "") : null,
    author: one(m.author),
    recordedAt: normalRecordedAt(one(m.recordedAt)),
    recordedEndAt: normalRecordedAt(one(m.recordedEndAt)),
    location: one(m.location),
    participants: m.participants.map((p) => p.trim()).filter(Boolean),
    tags: m.tags.map((t) => t.trim()).filter(Boolean),
    custom: m.custom
      .filter((f) => f.key.trim() || f.value.trim())
      .map((f) => ({ key: f.key.trim(), value: f.value.replace(/\s+$/, "") })),
  };
}

const two = (n: number) => String(n).padStart(2, "0");

/** 日時として読める書き方（全角・`/`・「年月日」・1 桁の月日も）を分ける。時刻が無ければ null。 */
function recordedParts(value: string) {
  const m =
    /^\s*(\d{4})[-/.年](\d{1,2})[-/.月](\d{1,2})日?[T\s]+(\d{1,2})(?:[:時](\d{1,2}))(?:[:分](\d{1,2}))?[分秒]?\s*$/.exec(
      value.normalize("NFKC"),
    );
  if (!m) return null;
  const [year, month, day, hour, minute, second] = m.slice(1).map((n) => Number(n ?? 0)) as [
    number, number, number, number, number, number,
  ];
  const date = new Date(Date.UTC(year, month - 1, day));
  const real = date.getUTCMonth() === month - 1 && date.getUTCDate() === day;
  if (!real || hour > 23 || minute > 59 || second > 59) return null;
  return { date: `${year}-${two(month)}-${two(day)}`, hour, minute, second };
}

/** 日時として読めたら `YYYY-MM-DDTHH:MM:SS` にそろえる。読めなければ、そのまま。 */
function normalRecordedAt(value: string | null): string | null {
  const parts = value ? recordedParts(value) : null;
  if (!parts) return value;
  return `${parts.date}T${two(parts.hour)}:${two(parts.minute)}:${two(parts.second)}`;
}

/** 録音を始めた時刻（その日の 0 時からの秒）。日時として読めなければ null。 */
export function recordedClock(value: string | null | undefined): number | null {
  const parts = value ? recordedParts(value) : null;
  return parts && parts.hour * 3600 + parts.minute * 60 + parts.second;
}

/** この PC の時刻を `YYYY-MM-DDTHH:MM:SS` で書く。 */
export function localTimestamp(at: Date): string {
  const date = [at.getFullYear(), two(at.getMonth() + 1), two(at.getDate())].join("-");
  return `${date}T${two(at.getHours())}:${two(at.getMinutes())}:${two(at.getSeconds())}`;
}

/** 録音の開始・終了時刻の表示（日時なら日本の書き方に、それ以外はそのまま）。 */
export function formatRecordedAt(value: string): string {
  const m = /^(\d{4})-(\d{2})-(\d{2})(?:[T ](\d{2}):(\d{2})(?::\d{2})?)?/.exec(value);
  if (!m) return value;
  const date = `${m[1]}/${m[2]}/${m[3]}`;
  return m[4] ? `${date} ${m[4]}:${m[5]}` : date;
}

/** 書き出しの冒頭に付ける文書情報（書いてある項目だけ、画面と同じ名前で）。 */
export function metadataRows(m: ProjectMetadataView | null | undefined): InfoRow[] {
  if (!m) return [];
  return [
    { label: tr("projectMetadata.metadataProblemLines"), value: m.title ?? "" },
    { label: tr("projectMetadata.metadataProblemLines3"), value: m.recordedAt ? formatRecordedAt(m.recordedAt) : "" },
    { label: tr("projectMetadata.recordedEnd"), value: m.recordedEndAt ? formatRecordedAt(m.recordedEndAt) : "" },
    { label: tr("common.location"), value: m.location ?? "" },
    { label: tr("projectMetadata.metadataRowsLabel"), value: m.author ?? "" },
    { label: tr("projectMetadata.metadataProblem3"), value: m.participants.join("、") },
    { label: tr("projectMetadata.metadataProblem4"), value: m.tags.join("、") },
    ...m.custom.map((f) => ({ label: f.key, value: f.value })),
    { label: tr("projectMetadata.metadataRowsLabel2"), value: m.description ?? "" },
  ].filter((row) => row.value.trim() !== "");
}

/** 一覧などに出す 1 行の要約（題名以外）。 */
export function metadataSummary(m: ProjectMetadataView): string {
  return [
    m.recordedAt ? formatRecordedAt(m.recordedAt) : null,
    m.location,
    m.author,
    m.participants.length > 0 ? tr("projectMetadata.metadataSummary", { count: m.participants.length }) : null,
    ...m.tags.map((t) => `#${t}`),
  ]
    .filter(Boolean)
    .join(" · ");
}

// --- ユーザー定義の項目名の登録（次のプロジェクトで候補に出す） ---

const KEYS_STORAGE = "desktop-asr.metadataKeys";
/** 覚えておく項目名の数。 */
const KEYS_MAX = 50;

/** 登録した項目名（よく使う順ではなく、登録した順）。 */
export function savedMetadataKeys(): string[] {
  try {
    const raw = globalThis.localStorage?.getItem(KEYS_STORAGE);
    const parsed: unknown = raw ? JSON.parse(raw) : [];
    return Array.isArray(parsed)
      ? parsed.filter((k): k is string => typeof k === "string" && k.trim() !== "").slice(0, KEYS_MAX)
      : [];
  } catch {
    return [];
  }
}

/** 項目名の登録を置き換える。 */
export function saveMetadataKeys(keys: readonly string[]): string[] {
  const unique = [...new Set(keys.map((k) => k.trim()).filter(Boolean))].slice(0, KEYS_MAX);
  try {
    globalThis.localStorage?.setItem(KEYS_STORAGE, JSON.stringify(unique));
  } catch {
    // 保存できなくても入力はできる。
  }
  return unique;
}

/** 使った項目名を登録に足す（既にあれば何もしない）。 */
export function rememberMetadataKeys(fields: readonly MetadataFieldView[]): string[] {
  const saved = savedMetadataKeys();
  const added = fields.map((f) => f.key.trim()).filter((k) => k && !saved.includes(k));
  return added.length > 0 ? saveMetadataKeys([...saved, ...added]) : saved;
}

/** サイドメニューの文書情報に出す、変えられない情報。 */
export function projectFacts(
  project: ProjectView | null,
  audio: AudioInfo | null | undefined,
  segmentCount: number,
): { label: string; value: string }[] {
  if (!project) return [];
  const facts = [
    { label: tr("common.file"), value: project.path ?? tr("projectMetadata.factsValue") },
    project.info?.createdAt
      ? { label: tr("projectMetadata.factsLabel"), value: formatDateTime(project.info.createdAt) }
      : null,
    project.info?.updatedAt
      ? { label: tr("projectMetadata.factsLabel2"), value: formatDateTime(project.info.updatedAt) }
      : null,
    project.info?.createdBy ? { label: tr("projectMetadata.factsLabel3"), value: project.info.createdBy } : null,
    audio
      ? {
          label: tr("common.audio"),
          value: `${formatDuration(Number(audio.totalSamples), audio.sampleRate)} · ${audio.sampleRate / 1000} kHz · ${audio.channels} ch`,
        }
      : null,
    { label: tr("common.segment"), value: tr("projectMetadata.factsValue2", { segmentCount }) },
    { label: tr("common.saveHistory"), value: tr("common.countItems", { count: project.revisions.length }) },
  ];
  return facts.filter((f): f is { label: string; value: string } => f !== null);
}
