import type { InputDevicesView } from "@desktop-asr/contract";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { RecordingSourcePicker, activeSource, meetingId, meetingParts } from "./RecordingSourcePicker.tsx";

const view = (selected: string | null, loopbackSupported = true): InputDevicesView => ({
  devices: [
    { id: "mic", name: "内蔵マイク", isDefault: true, channels: 1, sampleRate: 48_000, loopback: false },
    { id: "loopback:default", name: "PC の音（既定の出力: スピーカー）", isDefault: false, channels: 2, sampleRate: 48_000, loopback: true },
  ].filter((d) => loopbackSupported || !d.loopback),
  selected,
  selectedMissing: false,
  error: null,
  selectedChannels: null,
  levelTest: false,
  loopbackSupported,
});

const render = (v: InputDevicesView | null, compact = false) =>
  renderToStaticMarkup(
    <RecordingSourcePicker compact={compact} inputDevices={v} onCommand={async () => ({ status: "accepted" })} />,
  );

describe("RecordingSourcePicker", () => {
  it("選択が無ければ Web会議、PC の音を取れなければ既定のマイク", () => {
    expect(activeSource(view(null)).kind).toBe("meeting");
    expect(activeSource(view(null, false))).toMatchObject({ kind: "mic", device: { id: "mic" } });
    expect(activeSource(null).kind).toBe("mic");
    expect(activeSource(view("mic:default"))).toMatchObject({ kind: "mic", device: { id: "mic" } });
    expect(activeSource(view("meeting:mic|"))).toMatchObject({ kind: "meeting" });
    expect(activeSource(view("loopback:default")).kind).toBe("loopback");
  });

  it("Web会議の ID にマイクと出力を入れて戻せる", () => {
    expect(meetingId("", "")).toBe("meeting:default");
    expect(meetingParts(null)).toEqual({ mic: "", output: "" });
    expect(meetingParts("meeting:default")).toEqual({ mic: "", output: "" });
    expect(meetingParts(meetingId("mic", ""))).toEqual({ mic: "mic", output: "" });
    expect(meetingParts(meetingId("", "out"))).toEqual({ mic: "", output: "out" });
  });

  it("Web会議ではマイクと出力を別々に選べる", () => {
    const html = render(view(null));
    expect(html).toMatch(/aria-checked="true"[^>]*>.*Web会議/);
    expect(html).toContain('aria-label="Web会議で使うマイク"');
    expect(html).toContain('aria-label="Web会議の音が出ている出力デバイス"');
  });

  it("PC の音を選ぶと出力デバイスだけを並べる", () => {
    const html = render(view("loopback:default"));
    expect(html).toMatch(/aria-checked="true"[^>]*>.*PC の音/);
    expect(html).toContain("既定の出力: スピーカー");
    expect(html).not.toContain(">内蔵マイク<");
  });

  it("PC の音を取れない環境では Web会議と PC の音を押せない", () => {
    const html = render(view(null, false));
    expect(html).toMatch(/disabled=""[^>]*title="この PC では PC の音を取れません"/);
  });

  it("一覧が届くまでは「この PC では取れない」と言わない", () => {
    const html = render(null);
    expect(html).toContain('title="音源を確認しています"');
    expect(html).not.toContain("この PC では");
  });

  it("小さく出すときは、機器の選択をボタンの中にしまい、無い機器は知らせる", () => {
    const html = render(view(null), true);
    expect(html).toContain('aria-label="マイク・出力を選ぶ"');
    expect(html).not.toContain("<select");
    expect(html).toContain('title="内蔵マイク"');
    expect(html).not.toContain("機器が見つかりません");
    expect(render(view("meeting:gone|"), true)).toContain("機器が見つかりません");
    expect(render({ ...view("gone"), selectedMissing: true }, true)).toContain("機器が見つかりません");
  });
});
