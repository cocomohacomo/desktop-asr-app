import { describe, expect, it } from "vitest";

/**
 * UX-16: 画面に内部の英語の状態名・生の時刻を出さない（静的な監査）。
 * JSX の本文に enum の値（kind / state / stage / verdict / level / mode）や ISO 時刻をそのまま
 * 差し込んでいないかを見る。属性（className・key・value・title）は対象外。
 */
const sources = import.meta.glob<string>(
  ["../components/*.tsx", "!../components/*.test.tsx"],
  { query: "?raw", import: "default", eager: true },
);
const files = Object.keys(sources);

const RAW_ENUM = /(^|[>\s])\{[\w.?]+\.(kind|state|stage|verdict|level|mode)\}/;
const RAW_TIME =
  /(^|[>\s·])\{[\w.?]+\.(createdAt|modifiedAt|openedAt|savedAt|lastSavedAt)\}/;

describe("画面の表記の監査", () => {
  it("監査の規則は生の値の差し込みを見つける", () => {
    expect(files.length).toBeGreaterThan(10);
    expect(RAW_ENUM.test("  {backup.createdAt} · {backup.kind} · ")).toBe(true);
    expect(RAW_TIME.test("                  {item.createdAt} · 辞書")).toBe(true);
    expect(RAW_ENUM.test("{formatDateTime(item.createdAt)}")).toBe(false);
  });

  it.each(files)("%s は内部の状態名・生の時刻を本文に出さない", (file) => {
    const lines = (sources[file] ?? "").split("\n");
    const bad = lines
      .map((line, i) => [i + 1, line] as const)
      .filter(
        ([, line]) =>
          !/^\s*(className|key|value|title|aria-|id)=/.test(line.trim()),
      )
      .filter(([, line]) => RAW_ENUM.test(line) || RAW_TIME.test(line));
    expect(bad).toEqual([]);
  });
});
