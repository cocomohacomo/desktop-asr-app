import type { StatusView } from "@desktop-asr/contract";
import { describe, expect, it } from "vitest";
import { startupPhase } from "./startupPhase.ts";

const status = (live: StatusView["engines"]["live"]) =>
  ({ engines: { live, offline: "released" } }) as Pick<StatusView, "engines">;

describe("起動の段階", () => {
  it("コアから何も届いていなければコアの準備中", () => {
    expect(startupPhase(null)).toBe("core");
  });
  it("音声認識の準備ができたか、使えないと分かったら終わり", () => {
    expect(startupPhase(status("preparing"))).toBe("engine");
    expect(startupPhase(status("ready"))).toBeNull();
    expect(startupPhase(status("error"))).toBeNull();
  });
});
