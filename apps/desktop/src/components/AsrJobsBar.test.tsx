import type { AsrRecoveryCandidateView } from "@desktop-asr/contract";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { AsrJobsBar } from "./AsrJobsBar.tsx";

const render = (lifecycle: AsrRecoveryCandidateView["lifecycle"]) =>
  renderToStaticMarkup(
    <AsrJobsBar
      locks={[]}
      candidates={[{ journalId: "j", jobId: "job", generation: 1, lifecycle }]}
      rate={16_000}
      readOnly={false}
      onCommand={async () => ({ status: "accepted" })}
    />,
  );

describe("AsrJobsBar", () => {
  it("認識中に落ちた記録と、復旧の途中で中断した記録の復旧を勧める", () => {
    for (const lifecycle of ["active", "interrupted"] as const) {
      expect(render(lifecycle)).toContain("復旧する");
    }
  });

  it("終わった認識・止めた認識では帯を出さない", () => {
    expect(render("completed")).toBe("");
    expect(render("cancelled")).toBe("");
  });
});
