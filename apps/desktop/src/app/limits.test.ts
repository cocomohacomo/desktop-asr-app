import { describe, expect, it } from "vitest";
import * as limits from "./limits.ts";

/** コアの定数と、画面が文言・入力欄に使う数がずれていないか（Rust の定義をそのまま読む）。 */
const sources = import.meta.glob<string>(
  [
    "../../../../crates/app-core/src/{backup,dictionary_csv,enroll_quality,playback,rerecognition,voiceprint,voiceprint_backup}.rs",
    "../../../../crates/store/src/lib.rs",
  ],
  { query: "?raw", import: "default", eager: true },
);
const text = Object.values(sources).join("\n");

/** `const 名前: 型 = 値;` の値に出る数。 */
function core(name: string): number[] {
  const value = new RegExp(`const ${name}: [^=]+= ([^;]+);`).exec(text)?.[1] ?? "";
  return [...value.matchAll(/\d+(?:\.\d+)?/g)].map((m) => Number(m[0]));
}

describe("画面の数とコアの数", () => {
  it.each([
    ["RATE_RANGE", [limits.RATE_MIN, limits.RATE_MAX]],
    ["MAX_TEXT_CHARS", [limits.DICTIONARY_TEXT_MAX]],
    ["MAX_CSV_BYTES", [limits.CSV_MAX_MB, 1024, 1024]],
    ["MIN_PASSPHRASE_CHARS", [limits.PASSPHRASE_MIN]],
    ["ENROLL_SECONDS", [limits.ENROLL_MIN_SECONDS, limits.ENROLL_MAX_SECONDS]],
    ["MIN_SNR_DB", [limits.ENROLL_SNR_DB]],
    ["BACKUP_RANGE", [limits.BACKUP_MIN_MINUTES, limits.BACKUP_MAX_MINUTES]],
    ["AUTOSAVE_RANGE", [limits.MINUTES_STEP, limits.AUTOSAVE_MAX_MINUTES]],
    ["MINUTES_STEP", [limits.MINUTES_STEP]],
    ["MIN_NEW_CHUNK_MS", [limits.NEW_CHUNK_MIN_MS]],
  ])("%s が同じ", (name, expected) => {
    expect(core(name)).toEqual(expected);
  });
});
