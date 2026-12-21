import { describe, expect, it } from "vitest";
import {
  editorStateLabel,
  latestSaveFailure,
  nextSaveBanner,
  transcriptTitle,
} from "./editorState.ts";

const idle = {
  saving: false,
  recording: false,
  locked: false,
  editing: false,
  playing: false,
};

describe("editorStateLabel（pen.dev APP-01〜06 のフッター）", () => {
  it.each([
    [idle, "再生停止中"],
    [{ ...idle, playing: true }, "ループ再生中 · 本文は編集できます"],
    [{ ...idle, editing: true }, "再生停止中 · 編集内容は未確定"],
    [
      { ...idle, recording: true, editing: true },
      "録音中 · 確定済みの本文は編集できます",
    ],
    [
      { ...idle, locked: true, playing: true },
      "対象区間をロック中 · 対象外は編集・再生できます",
    ],
    [
      { ...idle, saving: true, recording: true },
      "保存中は本文を編集できません",
    ],
  ])("%o → %s", (state, label) => {
    expect(editorStateLabel(state)).toBe(label);
  });

  it("保存中は見出しにも編集不可を出す", () => {
    expect(transcriptTitle(true)).toBe("文字起こし · 保存中は編集不可");
    expect(transcriptTitle(false)).toBe("文字起こし");
  });
});

describe("nextSaveBanner", () => {
  const t1 = "2026-12-10T10:00:00Z";
  const t2 = "2026-12-10T10:05:00Z";

  it("保存中 → 成功（保存日時が進んだ）・失敗の結果を出し、次の保存まで残す", () => {
    let banner = nextSaveBanner(
      null,
      { state: "dirty", lastSavedAt: t1 },
      { state: "saving", lastSavedAt: t1 },
      null,
    );
    expect(banner).toEqual({ kind: "saving" });
    banner = nextSaveBanner(
      banner,
      { state: "saving", lastSavedAt: t1 },
      { state: "saved", lastSavedAt: t2 },
      null,
    );
    expect(banner).toEqual({ kind: "saved" });
    banner = nextSaveBanner(
      banner,
      { state: "saved", lastSavedAt: t2 },
      { state: "dirty", lastSavedAt: t2 },
      null,
    );
    expect(banner).toEqual({ kind: "saved" });
  });

  it("保存中の描画を経ずに失敗へ変わっても、失敗を出す", () => {
    const banner = nextSaveBanner(
      null,
      { state: "dirty" },
      { state: "failed" },
      "容量不足",
    );
    expect(banner).toEqual({ kind: "failed", reason: "容量不足" });
  });

  it("失敗の理由が後から届いたら添える", () => {
    let banner = nextSaveBanner(
      null,
      { state: "dirty" },
      { state: "failed" },
      null,
    );
    expect(banner).toEqual({ kind: "failed", reason: null });
    banner = nextSaveBanner(
      banner,
      { state: "failed" },
      { state: "failed" },
      "容量不足",
    );
    expect(banner).toEqual({ kind: "failed", reason: "容量不足" });
  });

  it("保存を経ない状態の変化・最初の表示では何も出さない", () => {
    expect(
      nextSaveBanner(
        null,
        { state: "saved", lastSavedAt: t1 },
        { state: "dirty", lastSavedAt: t1 },
        null,
      ),
    ).toBeNull();
    expect(
      nextSaveBanner(
        null,
        undefined,
        { state: "saved", lastSavedAt: t1 },
        null,
      ),
    ).toBeNull();
  });

  it("保存失敗の理由は今回の保存を始めた後の通知だけから取る（R-10）", () => {
    const notices = [
      { id: 1, code: "saveFailedFull", message: "前回: 空き不足" },
      { id: 2, code: "saved", message: "ok" },
    ];
    expect(latestSaveFailure(notices, -1)?.message).toBe("前回: 空き不足");
    // 2 回目の保存を id 2 の時点で始めた。新しい理由がまだ届いていなければ理由なし。
    expect(latestSaveFailure(notices, 2)).toBeUndefined();
    const later = [
      ...notices,
      { id: 3, code: "saveFailedDenied", message: "今回: 権限" },
    ];
    expect(latestSaveFailure(later, 2)?.message).toBe("今回: 権限");
    // 理由が状態の変化より後に届いたとき、理由なしの失敗表示を新しい理由で置き換える。
    const failed = nextSaveBanner(
      { kind: "saving" },
      { state: "saving" },
      { state: "failed" },
      null,
    );
    expect(failed).toEqual({ kind: "failed", reason: null });
    expect(
      nextSaveBanner(
        failed,
        { state: "failed" },
        { state: "failed" },
        "今回: 権限",
      ),
    ).toEqual({ kind: "failed", reason: "今回: 権限" });
  });
});
