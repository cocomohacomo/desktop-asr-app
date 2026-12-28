import type { BatchJobState, BatchJobView, BatchView } from "@desktop-asr/contract";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { BatchScreen } from "./BatchScreen.tsx";

function job(state: BatchJobState): BatchJobView {
  return {
    id: "job-a",
    inputPath: "/in/a.wav",
    inputName: "a.wav",
    outputDir: "/out",
    outputPath: null,
    state,
    stage: null,
    progress: { kind: "none" },
    error: null,
    attempts: 1,
  };
}

describe("BatchScreen", () => {
  const actions = ["再試行", "入力を変更", "取消", "削除"];
  const show = (state: BatchJobState) => {
    const batch: BatchView = {
      unavailable: null,
      paused: false,
      throttle: "full",
      lastOutputDir: null,
      jobs: [job(state)],
      completed: 0,
      total: 1,
    };
    const html = renderToStaticMarkup(
        <BatchScreen
          batch={batch}
          onCommand={async () => ({ status: "accepted" })}
          nav={{} as never}
          askEnqueue={async () => null}
          askRelocate={async () => null}
        />,
    );
    return actions.filter((label) => html.includes(`>${label}</button>`));
  };

  it("コアが受け付ける操作だけを出す", () => {
    expect(show("queued")).toEqual(["取消"]);
    expect(show("running")).toEqual(["取消"]);
    expect(show("publishing")).toEqual([]);
    expect(show("interrupted")).toEqual(["再試行", "取消"]);
    expect(show("unconfirmed")).toEqual(["再試行", "削除"]);
    expect(show("failed")).toEqual(["再試行", "入力を変更", "削除"]);
    expect(show("needsInput")).toEqual(["入力を変更", "削除"]);
    expect(show("completed")).toEqual(["削除"]);
  });
});
