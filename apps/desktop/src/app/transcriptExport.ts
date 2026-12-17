/**
 * 文字起こしの書き出しとコピー（話者ごと）。本文・話者・時刻から各形式の中身を作る。
 * テキスト・字幕（SRT / WebVTT）・CSV・Word（.docx）。どれも本文を変えずに読むだけ。
 */
import type { SegmentView } from "@desktop-asr/contract";
import { speakerTextParts } from "./speakerText.ts";
import { graphemeSlice, graphemes } from "./textOffsets.ts";

/** 話者がそろった、ひと続きの発言（同じ話者の発話をまとめる）。 */
export interface SpeakerBlock {
  speaker: string;
  text: string;
  /** サンプル位置。 */
  start: number;
  end: number;
}

/** 書き出し・コピーの対象の一部（範囲選択の端）。無ければ発話の全体。 */
export interface PartialSpan {
  start: { segmentId: string; offset: number };
  end: { segmentId: string; offset: number };
}

type Seg = Pick<SegmentView, "id" | "text" | "start" | "end" | "speakerSpans">;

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
    for (const part of speakerTextParts(segment, names)) {
      const length = graphemes(part.text).length;
      const a = Math.max(lo, cursor);
      const b = Math.min(hi, cursor + length);
      if (b > a) {
        out.push({
          speaker: part.speaker ?? "未割当",
          text: graphemeSlice(part.text, a - cursor, b - cursor),
          start: segment.start,
          end: segment.end,
        });
      }
      cursor += length;
    }
  }
  return out;
}

/** 同じ話者が続く断片をまとめる（発話の区切りは空白なしでつなぐ）。 */
export function speakerBlocks(
  segments: readonly Seg[],
  names: ReadonlyMap<string, string>,
  span?: PartialSpan,
): SpeakerBlock[] {
  const blocks: SpeakerBlock[] = [];
  for (const piece of pieces(segments, names, span)) {
    const last = blocks.at(-1);
    if (last && last.speaker === piece.speaker) {
      last.text += piece.text;
      last.end = Math.max(last.end, piece.end);
    } else {
      blocks.push({ ...piece });
    }
  }
  return blocks.filter((b) => b.text.trim() !== "");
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

export interface TextOptions {
  speakers: boolean;
  timestamps: boolean;
}

/** 話者ごとのテキスト（コピー・.txt）。段落のあいだは 1 行空ける。 */
export function toSpeakerText(
  blocks: readonly SpeakerBlock[],
  rate: number,
  options: TextOptions = { speakers: true, timestamps: false },
): string {
  return blocks
    .map((b) => {
      const head = [
        options.timestamps ? `[${clock(b.start, rate)}]` : "",
        options.speakers ? `${b.speaker}:` : "",
      ]
        .filter(Boolean)
        .join(" ");
      return head ? `${head} ${b.text}` : b.text;
    })
    .join("\n\n");
}

/** 字幕の 1 件（発話ごと。複数の話者がいれば話者ごと）。 */
function cues(segments: readonly Seg[], names: ReadonlyMap<string, string>) {
  return segments
    .filter((s) => s.text.trim() !== "" && s.end > s.start)
    .map((s) => {
      const parts = speakerTextParts(s, names).filter((p) => p.text.trim() !== "");
      const text = parts.map((p) => (p.speaker ? `${p.speaker}: ${p.text}` : p.text)).join("\n");
      return { start: s.start, end: s.end, text };
    });
}

export function toSrt(segments: readonly Seg[], names: ReadonlyMap<string, string>, rate: number): string {
  return cues(segments, names)
    .map((c, i) => `${i + 1}\n${clock(c.start, rate, ",")} --> ${clock(c.end, rate, ",")}\n${c.text}\n`)
    .join("\n");
}

export function toVtt(segments: readonly Seg[], names: ReadonlyMap<string, string>, rate: number): string {
  const body = cues(segments, names)
    .map((c) => `${clock(c.start, rate, ".")} --> ${clock(c.end, rate, ".")}\n${c.text}\n`)
    .join("\n");
  return `WEBVTT\n\n${body}`;
}

function csvCell(value: string): string {
  return /[",\n\r]/.test(value) ? `"${value.replace(/"/g, '""')}"` : value;
}

/** CSV（Excel で文字化けしないよう BOM つき）。1 行 1 発話・話者。 */
export function toCsv(segments: readonly Seg[], names: ReadonlyMap<string, string>, rate: number): string {
  const rows = [["開始", "終了", "話者", "本文"]];
  for (const s of segments) {
    for (const part of speakerTextParts(s, names)) {
      if (part.text.trim() === "") continue;
      rows.push([clock(s.start, rate, "."), clock(s.end, rate, "."), part.speaker ?? "未割当", part.text]);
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
): Uint8Array {
  const run = (text: string, bold = false, color?: string) =>
    `<w:r><w:rPr>${bold ? "<w:b/>" : ""}${color ? `<w:color w:val="${color}"/>` : ""}<w:rFonts w:eastAsia="Yu Gothic"/></w:rPr><w:t xml:space="preserve">${xmlEscape(text)}</w:t></w:r>`;
  const paragraphs = blocks
    .map((b) => {
      const head = [
        options.timestamps ? run(`[${clock(b.start, rate)}] `, false, "666666") : "",
        options.speakers ? run(`${b.speaker}: `, true) : "",
      ].join("");
      return `<w:p><w:pPr><w:spacing w:after="160"/></w:pPr>${head}${run(b.text)}</w:p>`;
    })
    .join("");
  const document = `<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:pPr><w:pStyle w:val="Title"/></w:pPr>${run(title, true)}</w:p>${paragraphs}<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr></w:body></w:document>`;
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
export type ExportFormat = "txt" | "srt" | "vtt" | "csv" | "docx" | "wav";

export const EXPORT_FORMATS: readonly {
  format: ExportFormat;
  label: string;
  ext: string;
  mime: string;
  description: string;
}[] = [
  { format: "txt", label: "テキスト", ext: "txt", mime: "text/plain;charset=utf-8", description: "話者ごとの段落。話者名・時刻は選べます" },
  { format: "docx", label: "Word", ext: "docx", mime: "application/vnd.openxmlformats-officedocument.wordprocessingml.document", description: "話者名を太字にした Word 文書" },
  { format: "srt", label: "字幕（SRT）", ext: "srt", mime: "application/x-subrip;charset=utf-8", description: "動画編集ソフト向け。1 発話 1 字幕" },
  { format: "vtt", label: "字幕（WebVTT）", ext: "vtt", mime: "text/vtt;charset=utf-8", description: "Web の動画プレーヤー向け" },
  { format: "csv", label: "CSV", ext: "csv", mime: "text/csv;charset=utf-8", description: "開始・終了・話者・本文の表。Excel で開けます" },
  { format: "wav", label: "音声（WAV）", ext: "wav", mime: "audio/wav", description: "録音・取り込んだ音声。WAV の原本はそのまま" },
];

/** 書き出す中身（音声は除く。音声はコアが書く）。 */
export function buildExport(
  format: Exclude<ExportFormat, "wav">,
  input: {
    title: string;
    segments: readonly Seg[];
    names: ReadonlyMap<string, string>;
    rate: number;
    options: TextOptions;
  },
): Uint8Array {
  const { title, segments, names, rate, options } = input;
  const enc = new TextEncoder();
  switch (format) {
    case "txt":
      return enc.encode(`${toSpeakerText(speakerBlocks(segments, names), rate, options)}\n`);
    case "docx":
      return toDocx(title, speakerBlocks(segments, names), rate, options);
    case "srt":
      return enc.encode(toSrt(segments, names, rate));
    case "vtt":
      return enc.encode(toVtt(segments, names, rate));
    case "csv":
      return enc.encode(toCsv(segments, names, rate));
  }
}
