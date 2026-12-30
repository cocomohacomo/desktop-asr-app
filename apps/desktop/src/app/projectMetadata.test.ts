import { describe, expect, it } from "vitest";
import { createMockBackend } from "../backend/mock/MockBackend.ts";
import {
  emptyMetadata,
  metadataRows,
  formatRecordedAt,
  isMetadataEmpty,
  metadataProblem,
  metadataSummary,
  recordedClock,
  rememberMetadataKeys,
  savedMetadataKeys,
  tidyMetadata,
} from "./projectMetadata.ts";

describe("プロジェクトのメタ情報", () => {
  it("整えると前後の空白と空の項目を除く", () => {
    const tidy = tidyMetadata({
      ...emptyMetadata(),
      title: "  会議 ",
      author: " ",
      tags: ["会議", " "],
      custom: [
        { key: " 案件 ", value: "A-1 " },
        { key: "", value: "" },
      ],
    });
    expect(tidy.title).toBe("会議");
    expect(tidy.author).toBeNull();
    expect(tidy.tags).toEqual(["会議"]);
    expect(tidy.custom).toEqual([{ key: "案件", value: "A-1" }]);
    expect(isMetadataEmpty(emptyMetadata())).toBe(true);
    expect(isMetadataEmpty(tidy)).toBe(false);
  });

  it("項目名の重複・値だけの項目・改行は問題にする", () => {
    const base = emptyMetadata();
    expect(metadataProblem(base)).toBeNull();
    expect(metadataProblem({ ...base, author: "a\nb" })).toMatch("作成者");
    expect(metadataProblem({ ...base, custom: [{ key: "", value: "x" }] })).toMatch("項目名");
    expect(
      metadataProblem({
        ...base,
        custom: [
          { key: "部署", value: "1" },
          { key: "部署", value: "2" },
        ],
      }),
    ).toMatch("2 回");
  });

  it("収録日時と要約の表示", () => {
    expect(formatRecordedAt("2026-12-01T10:00")).toBe("2026/12/01 10:00");
    expect(formatRecordedAt("12 月頃")).toBe("12 月頃");
    expect(
      metadataSummary({ ...emptyMetadata(), location: "本社", participants: ["a", "b"], tags: ["予算"] }),
    ).toBe("本社 · 参加 2 人 · #予算");
  });

  it("使った項目名を登録し、重ねて登録しない", () => {
    const store = new Map<string, string>();
    Object.defineProperty(globalThis, "localStorage", {
      configurable: true,
      value: {
        getItem: (k: string) => store.get(k) ?? null,
        setItem: (k: string, v: string) => void store.set(k, v),
      },
    });
    rememberMetadataKeys([{ key: "案件番号", value: "" }]);
    rememberMetadataKeys([{ key: "案件番号", value: "" }, { key: "部署", value: "" }]);
    expect(savedMetadataKeys()).toEqual(["案件番号", "部署"]);
  });

  it("Mock の SetProjectMetadata は未保存にし、重複は拒否する", async () => {
    const backend = createMockBackend("editing");
    const ok = await backend.invoke({
      type: "SetProjectMetadata",
      metadata: { ...emptyMetadata(), title: "題名" },
    });
    expect(ok).toEqual({ status: "accepted" });
    const bad = await backend.invoke({
      type: "SetProjectMetadata",
      metadata: {
        ...emptyMetadata(),
        tags: ["a", "a"],
      },
    });
    expect(bad).toMatchObject({ status: "rejected", code: "InvalidSetting" });
  });
});

describe("録音開始時刻", () => {
  it("いろいろな書き方を読み、保存の形にそろえる", () => {
    const tidy = (recordedAt: string) => tidyMetadata({ ...emptyMetadata(), recordedAt }).recordedAt;
    expect(tidy("2026-12-01 10:00")).toBe("2026-12-01T10:00:00");
    expect(tidy("２０２６/１２/１　９：０５")).toBe("2026-12-01T09:05:00");
    expect(tidy("2026年12月1日 9時5分")).toBe("2026-12-01T09:05:00");
    expect(tidy("12 月頃")).toBe("12 月頃");
    expect(tidy("2026-02-30 10:00")).toBe("2026-02-30 10:00");
  });
  it("時刻の分からないものは null", () => {
    expect(recordedClock("2026-12-01T10:00:05")).toBe(36_005);
    expect(recordedClock("2026-12-01")).toBeNull();
    expect(recordedClock(null)).toBeNull();
  });
});

it("書き出しに付けるのは、書いてある項目だけ", () => {
  expect(metadataRows(null)).toEqual([]);
  expect(
    metadataRows({
      ...emptyMetadata(),
      title: "定例",
      recordedAt: "2026-12-30T09:05:00",
      recordedEndAt: "2026-12-30T10:20:00",
      participants: ["佐藤", "鈴木"],
      custom: [{ key: "案件", value: "A" }, { key: "空", value: "" }],
    }),
  ).toEqual([
    { label: "題名", value: "定例" },
    { label: "録音開始時刻", value: "2026/12/30 09:05" },
    { label: "録音終了時刻", value: "2026/12/30 10:20" },
    { label: "参加者", value: "佐藤、鈴木" },
    { label: "案件", value: "A" },
  ]);
});
