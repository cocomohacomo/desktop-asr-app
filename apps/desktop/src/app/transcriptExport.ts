/**
 * 文字起こしの書き出しとコピー（話者ごと）。本文・話者・時刻から各形式の中身を作る。
 * テキスト・字幕（SRT / WebVTT）・CSV・Word（.docx）。どれも本文を変えずに読むだけ。
 */
import type { SegmentView } from "@desktop-asr/contract";
import { speakerTextParts } from "./speakerText.ts";
import type { CopyPrefs, SubtitlePrefs } from "./uiPrefs.ts";
import { graphemeSlice, graphemes } from "./textOffsets.ts";
import { csvCell } from "./csvSafety.ts";
import { tr } from "../i18n.ts";

/** 話者がそろった、ひと続きの発言（同じ話者の発話をまとめる）。 */
export interface SpeakerBlock {
  speaker: string;
  text: string;
  /** サンプル位置。 */
  start: number;
  end: number;
  /** この段落の前に置く見出し。 */
  heading?: string;
  /** 見出しの後ろに続けるメモ。 */
  headingNote?: string;
  /** 話者が同じでも、ここから新しい段落。 */
  paragraph?: boolean;
  /** 見出しの無い発話のメモ（段落の前に置く）。 */
  notes?: string[];
}

/** 書き出し・コピーの対象の一部（範囲選択の端）。無ければ発話の全体。 */
export interface PartialSpan {
  start: { segmentId: string; offset: number };
  end: { segmentId: string; offset: number };
}

type Seg = Pick<SegmentView, "id" | "text" | "start" | "end" | "speakerSpans"> &
  Partial<Pick<SegmentView, "heading" | "note" | "paragraph" | "paragraphStarts">>;

/** 発話ごとの話者の断片（範囲があれば、その中だけ）。 */
function pieces(
  segments: readonly Seg[],
  names: ReadonlyMap<string, string>,
  span?: PartialSpan,
): SpeakerBlock[] {
  let list = segments;
  if (span) {
    const from = segments.findIndex((s) => s.id === span.start.segmentId);
    const to = segments.findIndex((s) => s.id === span.end.segmentId);
    if (from < 0 || to < from) return [];
    list = segments.slice(from, to + 1);
  }
  const out: SpeakerBlock[] = [];
  for (const segment of list) {
    const lo = span && segment.id === span.start.segmentId ? span.start.offset : 0;
    const hi = span && segment.id === span.end.segmentId ? span.end.offset : Infinity;
    let cursor = 0;
    const first = out.length;
    for (const part of speakerTextParts(segment, names)) {
      const length = graphemes(part.text).length;
      const a = Math.max(lo, cursor);
      const b = Math.min(hi, cursor + length);
      // 発話の途中から始まる段落でも分ける（時刻は発話のもの）。
      const starts = (segment.paragraphStarts ?? []).filter((at) => at >= a && at < b);
      for (const [i, from] of [...new Set([a, ...starts])].entries()) {
        const to = Math.min(b, starts.find((at) => at > from) ?? b);
        if (to <= from) continue;
        out.push({
          speaker: part.speaker ?? tr("common.unassigned"),
          text: graphemeSlice(part.text, from - cursor, to - cursor),
          start: segment.start,
          end: segment.end,
          ...(i > 0 || (from > lo && starts.includes(from)) ? { paragraph: true } : {}),
        });
      }
      cursor += length;
    }
    // 見出しとメモは、発話の最初の断片に付ける（発話の始めから入っているときだけ）。
    if (out.length > first) {
      if (segment.paragraph && lo === 0) out[first]!.paragraph = true;
      if (segment.heading && lo === 0) {
        out[first]!.heading = segment.heading;
        if (segment.note) out[first]!.headingNote = segment.note;
      } else if (segment.note && lo === 0) out[first]!.notes = [segment.note];
    }
  }
  return out;
}

/**
 * 同じ話者が続く断片をまとめる（発話の区切りは空白なしでつなぐ）。見出し・改段落の印のある所からは新しい段落。
 * `join` が false なら発話（話者の断片）ごとに段落にする。
 */
export function speakerBlocks(
  segments: readonly Seg[],
  names: ReadonlyMap<string, string>,
  span?: PartialSpan,
  join = true,
): SpeakerBlock[] {
  const blocks: SpeakerBlock[] = [];
  for (const piece of pieces(segments, names, span)) {
    const last = blocks.at(-1);
    if (join && last && last.speaker === piece.speaker && !piece.heading && !piece.paragraph) {
      last.text += piece.text;
      last.end = Math.max(last.end, piece.end);
      if (piece.notes) last.notes = [...(last.notes ?? []), ...piece.notes];
    } else {
      blocks.push({ ...piece });
    }
  }
  return blocks.filter((b) => b.text.trim() !== "" || b.heading || b.notes);
}

function pad(n: number, width = 2): string {
  return String(n).padStart(width, "0");
}

/** サンプル → `01:02:03`（字幕・CSV の時刻は `,` / `.` とミリ秒を足す）。 */
export function clock(samples: number, rate: number, msSep?: "," | "."): string {
  const totalMs = Math.max(0, Math.round((samples / rate) * 1000));
  const h = Math.floor(totalMs / 3_600_000);
  const m = Math.floor((totalMs % 3_600_000) / 60_000);
  const s = Math.floor((totalMs % 60_000) / 1000);
  const base = `${pad(h)}:${pad(m)}:${pad(s)}`;
  return msSep ? `${base}${msSep}${pad(totalMs % 1000, 3)}` : base;
}

/** 冒頭に付ける文書情報の 1 項目（値は改行を含むことがある）。 */
export interface InfoRow {
  label: string;
  value: string;
}

/** 空の行を詰める（値の中の改行は残す）。 */
export const compact = (text: string) => text.replace(/\s*\n\s*/g, "\n").trim();

/** 見出しの行（「■見出し:メモ」）。 */
export function headingLine(heading: string, note?: string | null): string {
  return `■${heading}${note ? `:${compact(note)}` : ""}`;
}

/** 本文の前に置く行: 見出しと、見出しの無いメモ。 */
function leadLines(b: SpeakerBlock): string[] {
  return [
    ...(b.heading ? [headingLine(b.heading, b.headingNote)] : []),
    ...(b.notes ?? []).map((note) => `※${compact(note)}`),
  ];
}

/** 文書情報（.txt）。1 行に 1 項目。 */
function infoText(info: readonly InfoRow[]): string {
  if (info.length === 0) return "";
  return `${info.map((r) => `${r.label}: ${compact(r.value)}`).join("\n")}\n`;
}

export interface TextOptions {
  speakers: boolean;
  timestamps: boolean;
  /** 時刻を「開始〜終了」にする（既定は開始だけ）。 */
  range?: boolean;
  /** 段落のあいだを 1 行空ける（既定 false）。 */
  blankLine?: boolean;
  /** 見出し・メモを入れる（既定 true）。 */
  notes?: boolean;
}

/** 話者ごとのテキスト（コピー・.txt）。空の行は入れない。見出しは「■見出し:メモ」、見出しの無いメモは「※」。 */
export function toSpeakerText(
  blocks: readonly SpeakerBlock[],
  rate: number,
  options: TextOptions = { speakers: true, timestamps: false },
): string {
  const notes = options.notes ?? true;
  return blocks
    .map((b) => {
      const lines = notes ? leadLines(b) : [];
      if (b.text.trim() !== "") {
        const time = options.range
          ? `[${clock(b.start, rate)}–${clock(b.end, rate)}]`
          : `[${clock(b.start, rate)}]`;
        const head = [options.timestamps ? time : "", options.speakers ? `${b.speaker}:` : ""]
          .filter(Boolean)
          .join(" ");
        lines.push(head ? `${head} ${b.text}` : b.text);
      }
      return lines.join("\n");
    })
    .filter((text) => text !== "")
    .join(options.blankLine ? "\n\n" : "\n");
}

/** 全文コピーの中身（設定 › コピーと書き出しの好みに従う）。 */
export function clipboardText(
  segments: readonly Seg[],
  names: ReadonlyMap<string, string>,
  rate: number,
  prefs: CopyPrefs,
): string {
  return toSpeakerText(speakerBlocks(segments, names, undefined, prefs.joinSpeaker), rate, {
    speakers: prefs.speaker,
    timestamps: prefs.time !== "none",
    range: prefs.time === "range",
    blankLine: prefs.paragraphGap,
    notes: prefs.notes,
  });
}

/**
 * Markdown の記号として読まれないようにする。行ごとに、行頭の見出し・引用・箇条書き・番号も文字にする
 * （本文・見出し・メモに改行があっても、2 行目以降が構造にならない, REV5-004）。
 */
export function escapeMarkdown(text: string): string {
  return text
    .replace(/[\\`*_[\]<>|~]/g, (c) => `\\${c}`)
    .replace(/^([ \t]*)([#>+=-])/gmu, (_, space: string, mark: string) => `${space}\\${mark}`)
    // 番号付きの箇条書き（「1. 」「2) 」）は、数字の後ろの記号を文字にする。
    .replace(/^([ \t]*\d+)([.)])/gmu, (_, number: string, mark: string) => `${number}\\${mark}`);
}

/**
 * Markdown（.md）。題は `#`、見出しは `##`、話者は太字、時刻は角かっこ。空の行を入れないので、
 * 行の終わりに空白 2 つ（強制の改行）を付けて、表示したときに段落がつながらないようにする。
 * 段落・話者名・時刻の有無は .txt と同じ選択に従う。
 */
export function toMarkdown(
  title: string,
  blocks: readonly SpeakerBlock[],
  rate: number,
  options: TextOptions = { speakers: true, timestamps: false },
  info: readonly InfoRow[] = [],
): string {
  const notes = options.notes ?? true;
  const parts = [`# ${escapeMarkdown(title)}`];
  if (info.length > 0) {
    // 箇条書きにすると、空の行が無いので本文が最後の項目に入ってしまう。
    for (const r of info) {
      parts.push(`**${escapeMarkdown(r.label)}**: ${escapeMarkdown(compact(r.value))}`);
    }
  }
  for (const b of blocks) {
    if (notes) {
      for (const line of leadLines(b)) {
        // 見出しは 1 行だけなので、メモの改行は空白にする。
        const heading = b.heading && line.startsWith("■");
        parts.push(heading ? `## ${escapeMarkdown(line).replaceAll("\n", " ")}` : escapeMarkdown(line));
      }
    }
    if (b.text.trim() !== "") {
      const time = options.range
        ? `[${clock(b.start, rate)}–${clock(b.end, rate)}]`
        : `[${clock(b.start, rate)}]`;
      const head = [
        options.timestamps ? `\\${time.slice(0, -1)}\\]` : "",
        options.speakers ? `**${escapeMarkdown(b.speaker)}**:` : "",
      ]
        .filter(Boolean)
        .join(" ");
      const body = escapeMarkdown(b.text);
      parts.push(head ? `${head} ${body}` : body);
    }
  }
  // 強制の改行は、見出しと最後の行には要らない。
  const lines = parts.map((part) => (part.startsWith("#") ? part : part.replaceAll("\n", "  \n")));
  return `${lines.map((line, i) => (i === lines.length - 1 || line.startsWith("#") ? line : `${line}  `)).join("\n")}\n`;
}

// ---- 字幕の分け方（1 行の文字数・行数・秒数） ----

const BREAK_AFTER = /[、。，．,.!?！？…」』）)\s]/u;

/** 目安の位置の近くで、句読点の後ろを優先して切る位置（書記素の位置）。 */
function breakNear(chars: readonly string[], target: number, window: number): number {
  const lo = Math.max(1, target - window);
  const hi = Math.min(chars.length - 1, target + Math.floor(window / 2));
  for (let i = target; i >= lo; i -= 1) if (BREAK_AFTER.test(chars[i - 1]!)) return i;
  for (let i = target + 1; i <= hi; i += 1) if (BREAK_AFTER.test(chars[i - 1]!)) return i;
  return Math.max(1, Math.min(chars.length - 1, target));
}

/** 文を `n` 個に分ける（長さをそろえ、句読点の後ろを優先）。 */
export function splitInto(text: string, n: number): string[] {
  const chars = graphemes(text);
  if (n <= 1 || chars.length < 2) return [text];
  const out: string[] = [];
  let from = 0;
  for (let k = 1; k < n; k += 1) {
    const rest = chars.length - from;
    const target = from + Math.round(rest / (n - k + 1));
    if (target <= from || target >= chars.length) break;
    const at = Math.max(from + 1, breakNear(chars, target, Math.max(2, Math.floor(rest / (n - k + 1) / 3))));
    if (at >= chars.length) break;
    out.push(chars.slice(from, at).join(""));
    from = at;
  }
  out.push(chars.slice(from).join(""));
  return out.map((t) => t.trim()).filter((t) => t !== "");
}

/** 1 行 `maxChars` 文字以下に折り返す（0 なら折り返さない）。 */
export function wrapLines(text: string, maxChars: number): string[] {
  const length = graphemes(text).length;
  if (maxChars <= 0 || length <= maxChars) return [text];
  return splitInto(text, Math.ceil(length / maxChars));
}

interface Cue {
  start: number;
  end: number;
  text: string;
}

/** 1 つの字幕を規則に合わせて分ける（時間は文字数で按分）。 */
export function splitCue(
  cue: { start: number; end: number; speaker: string | null; text: string },
  rate: number,
  rules: SubtitlePrefs,
): Cue[] {
  const length = graphemes(cue.text).length;
  const perCue = rules.maxChars > 0 ? rules.maxChars * Math.max(1, rules.maxLines) : Infinity;
  const seconds = (cue.end - cue.start) / rate;
  const n = Math.max(
    1,
    Number.isFinite(perCue) ? Math.ceil(length / perCue) : 1,
    rules.maxSeconds > 0 ? Math.ceil(seconds / rules.maxSeconds - 1e-9) : 1,
  );
  const pieces = splitInto(cue.text, Math.min(n, Math.max(1, length)));
  const total = pieces.reduce((sum, p) => sum + graphemes(p).length, 0) || 1;
  let at = cue.start;
  let used = 0;
  return pieces.map((piece, i) => {
    used += graphemes(piece).length;
    const end = i === pieces.length - 1 ? cue.end : Math.round(cue.start + ((cue.end - cue.start) * used) / total);
    const lines = wrapLines(piece, rules.maxChars);
    const body = (cue.speaker && i === 0 ? [`${cue.speaker}: ${lines[0]}`, ...lines.slice(1)] : lines).join("\n");
    const out = { start: at, end, text: body };
    at = end;
    return out;
  });
}

/**
 * 字幕の 1 件（発話ごと。複数の話者がいれば話者ごと）。分け方の規則があれば、長い発話を
 * 文字数・秒数で分ける（話者の断片の時間は文字数で按分）。
 */
function cues(
  segments: readonly Seg[],
  names: ReadonlyMap<string, string>,
  rate: number,
  rules?: SubtitlePrefs,
): Cue[] {
  return segments
    .filter((s) => s.text.trim() !== "" && s.end > s.start)
    .flatMap((s) => {
      const parts = speakerTextParts(s, names).filter((p) => p.text.trim() !== "");
      if (!rules || (rules.maxChars <= 0 && rules.maxSeconds <= 0)) {
        const text = parts.map((p) => (p.speaker ? `${p.speaker}: ${p.text}` : p.text)).join("\n");
        return [{ start: s.start, end: s.end, text }];
      }
      const total = parts.reduce((sum, p) => sum + graphemes(p.text).length, 0) || 1;
      let at = s.start;
      let used = 0;
      return parts.flatMap((p, i) => {
        used += graphemes(p.text).length;
        const end = i === parts.length - 1 ? s.end : Math.round(s.start + ((s.end - s.start) * used) / total);
        const out = splitCue({ start: at, end, speaker: p.speaker, text: p.text }, rate, rules);
        at = end;
        return out;
      });
    });
}

export function toSrt(
  segments: readonly Seg[],
  names: ReadonlyMap<string, string>,
  rate: number,
  rules?: SubtitlePrefs,
): string {
  return cues(segments, names, rate, rules)
    .map((c, i) => `${i + 1}\n${clock(c.start, rate, ",")} --> ${clock(c.end, rate, ",")}\n${c.text}\n`)
    .join("\n");
}

export function toVtt(
  segments: readonly Seg[],
  names: ReadonlyMap<string, string>,
  rate: number,
  rules?: SubtitlePrefs,
): string {
  const body = cues(segments, names, rate, rules)
    .map((c) => `${clock(c.start, rate, ".")} --> ${clock(c.end, rate, ".")}\n${c.text}\n`)
    .join("\n");
  return `WEBVTT\n\n${body}`;
}

/** CSV（Excel で文字化けしないよう BOM つき）。1 行 1 発話・話者。 */
export function toCsv(segments: readonly Seg[], names: ReadonlyMap<string, string>, rate: number): string {
  const rows = [[tr("transcriptExport.toCsvRows"), tr("common.exit"), tr("common.speaker"), tr("common.body")]];
  for (const s of segments) {
    for (const part of speakerTextParts(s, names)) {
      if (part.text.trim() === "") continue;
      rows.push([clock(s.start, rate, "."), clock(s.end, rate, "."), part.speaker ?? tr("common.unassigned"), part.text]);
    }
  }
  return `\uFEFF${rows.map((r) => r.map(csvCell).join(",")).join("\r\n")}\r\n`;
}

// ---- Word（.docx）: 最小の OOXML を無圧縮の ZIP に詰める ----

function xmlEscape(value: string): string {
  return value
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

const CRC_TABLE = (() => {
  const table = new Uint32Array(256);
  for (let n = 0; n < 256; n += 1) {
    let c = n;
    for (let k = 0; k < 8; k += 1) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    table[n] = c >>> 0;
  }
  return table;
})();

export function crc32(data: Uint8Array): number {
  let crc = 0xffffffff;
  for (const byte of data) crc = CRC_TABLE[(crc ^ byte) & 0xff]! ^ (crc >>> 8);
  return (crc ^ 0xffffffff) >>> 0;
}

/** 無圧縮（stored）の ZIP。 */
export function zipStore(files: readonly { name: string; data: Uint8Array }[]): Uint8Array {
  const enc = new TextEncoder();
  const chunks: Uint8Array[] = [];
  const central: Uint8Array[] = [];
  let offset = 0;
  for (const file of files) {
    const name = enc.encode(file.name);
    const crc = crc32(file.data);
    const local = new DataView(new ArrayBuffer(30));
    local.setUint32(0, 0x04034b50, true);
    local.setUint16(4, 20, true);
    local.setUint16(6, 0x0800, true); // UTF-8 の名前
    local.setUint16(8, 0, true);
    local.setUint32(14, crc, true);
    local.setUint32(18, file.data.length, true);
    local.setUint32(22, file.data.length, true);
    local.setUint16(26, name.length, true);
    chunks.push(new Uint8Array(local.buffer), name, file.data);
    const entry = new DataView(new ArrayBuffer(46));
    entry.setUint32(0, 0x02014b50, true);
    entry.setUint16(4, 20, true);
    entry.setUint16(6, 20, true);
    entry.setUint16(8, 0x0800, true);
    entry.setUint32(16, crc, true);
    entry.setUint32(20, file.data.length, true);
    entry.setUint32(24, file.data.length, true);
    entry.setUint16(28, name.length, true);
    entry.setUint32(42, offset, true);
    central.push(new Uint8Array(entry.buffer), name);
    offset += 30 + name.length + file.data.length;
  }
  const centralSize = central.reduce((n, c) => n + c.length, 0);
  const end = new DataView(new ArrayBuffer(22));
  end.setUint32(0, 0x06054b50, true);
  end.setUint16(8, files.length, true);
  end.setUint16(10, files.length, true);
  end.setUint32(12, centralSize, true);
  end.setUint32(16, offset, true);
  const all = [...chunks, ...central, new Uint8Array(end.buffer)];
  const out = new Uint8Array(all.reduce((n, c) => n + c.length, 0));
  let at = 0;
  for (const c of all) {
    out.set(c, at);
    at += c.length;
  }
  return out;
}

/** Word 文書: 見出し（題）と、話者ごとの段落（話者名は太字、時刻は任意）。 */
export function toDocx(
  title: string,
  blocks: readonly SpeakerBlock[],
  rate: number,
  options: TextOptions = { speakers: true, timestamps: true },
  info: readonly InfoRow[] = [],
): Uint8Array {
  const run = (text: string, bold = false, color?: string) =>
    `<w:r><w:rPr>${bold ? "<w:b/>" : ""}${color ? `<w:color w:val="${color}"/>` : ""}<w:rFonts w:eastAsia="Yu Gothic"/></w:rPr><w:t xml:space="preserve">${xmlEscape(text)}</w:t></w:r>`;
  /** 改行のある文字。 */
  const runLines = (text: string, bold = false, color?: string) =>
    text
      .split("\n")
      .map((line) => run(line, bold, color))
      .join("<w:r><w:br/></w:r>");
  // Word の標準の段落は後ろが空くので、0 と決めて段落のあいだを空けない。
  const paragraph = (runs: string, before = 0, after = 0) =>
    `<w:p><w:pPr><w:spacing w:before="${before}" w:after="${after}"/></w:pPr>${runs}</w:p>`;
  const notes = options.notes ?? true;
  const paragraphs = blocks
    .map((b) => {
      const lead = notes
        ? leadLines(b).map((line) =>
            b.heading && line.startsWith("■")
              ? paragraph(runLines(line, true))
              : paragraph(runLines(line, false, "7A5A00")),
          )
        : [];
      const head = [
        options.timestamps ? run(`[${clock(b.start, rate)}] `, false, "666666") : "",
        options.speakers ? run(`${b.speaker}: `, true) : "",
      ].join("");
      return [...lead, b.text.trim() === "" ? "" : paragraph(`${head}${run(b.text)}`)].join("");
    })
    .join("");
  const about = info
    .map((r) => paragraph(`${run(`${r.label}: `, true)}${runLines(compact(r.value))}`))
    .join("");
  const document = `<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:pPr><w:pStyle w:val="Title"/></w:pPr>${run(title, true)}</w:p>${about}${paragraphs}<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr></w:body></w:document>`;
  const enc = new TextEncoder();
  return zipStore([
    {
      name: "[Content_Types].xml",
      data: enc.encode(
        `<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>`,
      ),
    },
    {
      name: "_rels/.rels",
      data: enc.encode(
        `<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>`,
      ),
    },
    { name: "word/document.xml", data: enc.encode(document) },
  ]);
}

/** 書き出しの形式。 */
export type AudioFormat = "wav" | "flac" | "mp3" | "aac";
export type ExportFormat = "txt" | "md" | "srt" | "vtt" | "csv" | "docx" | AudioFormat;

export function isAudioFormat(format: ExportFormat): format is AudioFormat {
  return format === "wav" || format === "flac" || format === "mp3" || format === "aac";
}

export const EXPORT_FORMATS: readonly {
  format: ExportFormat;
  label: string;
  ext: string;
  mime: string;
  description: string;
}[] = [
  { format: "txt", label: tr("transcriptExport.exportFormatsLabel"), ext: "txt", mime: "text/plain;charset=utf-8", description: tr("transcriptExport.exportFormatsDescription") },
  { format: "md", label: "Markdown", ext: "md", mime: "text/markdown;charset=utf-8", description: tr("transcriptExport.exportFormatsDescription2") },
  { format: "docx", label: "Word", ext: "docx", mime: "application/vnd.openxmlformats-officedocument.wordprocessingml.document", description: tr("transcriptExport.exportFormatsDescription3") },
  { format: "srt", label: tr("transcriptExport.exportFormatsLabel2"), ext: "srt", mime: "application/x-subrip;charset=utf-8", description: tr("transcriptExport.exportFormatsDescription4") },
  { format: "vtt", label: tr("transcriptExport.exportFormatsLabel3"), ext: "vtt", mime: "text/vtt;charset=utf-8", description: tr("transcriptExport.exportFormatsDescription5") },
  { format: "csv", label: "CSV", ext: "csv", mime: "text/csv;charset=utf-8", description: tr("transcriptExport.exportFormatsDescription6") },
  { format: "mp3", label: tr("transcriptExport.exportFormatsLabel4"), ext: "mp3", mime: "audio/mpeg", description: tr("transcriptExport.exportFormatsDescription7") },
  { format: "aac", label: tr("transcriptExport.exportFormatsLabel5"), ext: "m4a", mime: "audio/mp4", description: tr("transcriptExport.exportFormatsDescription8") },
  { format: "flac", label: tr("transcriptExport.exportFormatsLabel6"), ext: "flac", mime: "audio/flac", description: tr("transcriptExport.exportFormatsDescription9") },
  { format: "wav", label: tr("transcriptExport.exportFormatsLabel7"), ext: "wav", mime: "audio/wav", description: tr("transcriptExport.exportFormatsDescription10") },
];

/** 書き出す中身（音声は除く。音声はコアが書く）。 */
export function buildExport(
  format: Exclude<ExportFormat, AudioFormat>,
  input: {
    title: string;
    segments: readonly Seg[];
    names: ReadonlyMap<string, string>;
    rate: number;
    options: TextOptions;
    /** 冒頭に付ける文書情報（テキスト・Markdown・Word）。 */
    info?: readonly InfoRow[];
    /** 字幕（SRT・WebVTT）の分け方。無ければ 1 発話 1 字幕。 */
    subtitle?: SubtitlePrefs;
  },
): Uint8Array {
  const { title, segments, names, rate, options, info = [], subtitle } = input;
  const enc = new TextEncoder();
  switch (format) {
    case "txt":
      return enc.encode(`${infoText(info)}${toSpeakerText(speakerBlocks(segments, names), rate, options)}\n`);
    case "md":
      return enc.encode(toMarkdown(title, speakerBlocks(segments, names), rate, options, info));
    case "docx":
      return toDocx(title, speakerBlocks(segments, names), rate, options, info);
    case "srt":
      return enc.encode(toSrt(segments, names, rate, subtitle));
    case "vtt":
      return enc.encode(toVtt(segments, names, rate, subtitle));
    case "csv":
      return enc.encode(toCsv(segments, names, rate));
  }
}
