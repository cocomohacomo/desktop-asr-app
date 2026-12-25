import type { StatusView } from "@desktop-asr/contract";
import { describe, expect, it } from "vitest";
import { engineDetails } from "./engineDetails.ts";

const status = (over: Partial<StatusView> = {}) =>
  ({
    engines: { live: "ready", offline: "released" },
    limitedByMemory: [],
    issues: [],
    ...over,
  }) as unknown as StatusView;

describe("engineDetails", () => {
  it("録音とファイルで共通のエンジンの状態だけを出し、未読み込みの行は出さない", () => {
    const rows = engineDetails(status(), null, [], null);
    expect(rows.map((r) => [r.label, r.stateLabel])).toEqual([
      ["音声認識（録音・ファイル・再認識）", "使えます"],
    ]);
  });

  it("別のエンジンを読み込んでいる間は、その状態も出す", () => {
    const rows = engineDetails(
      status({ engines: { live: "ready", offline: "busy" } }),
      null,
      [],
      null,
    );
    expect(rows.map((r) => [r.label, r.stateLabel])).toEqual([
      ["音声認識（録音・ファイル・再認識）", "使えます"],
      ["再認識エンジン", "処理中"],
    ]);
  });

  it("同梱の音声認識を読み込めないときは、その理由を出す", () => {
    const message = "音声認識を使えません: 同梱の音声認識（asr フォルダ）が見つかりません。";
    const rows = engineDetails(
      status({
        engines: { live: "error", offline: "released" },
        issues: [{ level: "warning", code: "asrUnavailable", message }],
      }),
      null,
      [],
      null,
    );
    expect(rows).toHaveLength(1);
    expect(rows[0]).toMatchObject({ stateLabel: "使えません", detail: message });
  });

  it("制限中の機能を理由と解除条件つきで、重複なく出す", () => {
    const rows = engineDetails(
      status({ limitedByMemory: ["diarization"] }),
      {
        englishUnavailable: "英語モデルがありません。",
        engine: { kind: "applied" },
      } as never,
      [
        { key: "diarization", state: { kind: "unavailable", reason: "x" } },
        { key: "normalization", state: { kind: "available" } },
      ],
      { state: { kind: "accessDenied", reason: "別の利用者の鍵" } } as never,
    );
    const limited = rows.filter((r) => r.tone === "limited");
    expect(limited.map((r) => r.label)).toEqual([
      "話者識別",
      "英語モデル",
      "声紋",
    ]);
    expect(limited[0]?.remedy).toMatch("メモリ");
    expect(limited.every((r) => r.detail && r.remedy)).toBe(true);
  });

  it("設定の反映に失敗したら前の設定で動いていることを示す", () => {
    const rows = engineDetails(
      status(),
      { engine: { kind: "failed", reason: "モデル不足" } } as never,
      [],
      null,
    );
    expect(rows[0]?.tone).toBe("limited");
    expect(rows[0]?.detail).toMatch("モデル不足");
  });
});
