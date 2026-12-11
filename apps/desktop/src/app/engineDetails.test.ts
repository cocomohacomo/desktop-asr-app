import type { StatusView } from "@desktop-asr/contract";
import { describe, expect, it } from "vitest";
import { engineDetails } from "./engineDetails.ts";

const status = (over: Partial<StatusView> = {}) =>
  ({
    engines: { live: "ready", offline: "released" },
    limitedByMemory: [],
    ...over,
  }) as unknown as StatusView;

describe("engineDetails", () => {
  it("両エンジンの状態を出す", () => {
    const rows = engineDetails(status(), null, [], null);
    expect(rows.map((r) => [r.label, r.stateLabel])).toEqual([
      ["リアルタイム認識", "使えます"],
      ["再認識・ファイル認識", "待機（未読み込み）"],
    ]);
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
