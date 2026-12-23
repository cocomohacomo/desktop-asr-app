import type { InputDevicesView } from "@desktop-asr/contract";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { RecordingSourcePicker, activeSource } from "./RecordingSourcePicker.tsx";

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

const render = (v: InputDevicesView | null) =>
  renderToStaticMarkup(
    <RecordingSourcePicker inputDevices={v} onCommand={async () => ({ status: "accepted" })} />,
  );

describe("RecordingSourcePicker", () => {
  it("選択が無ければ既定のマイク、loopback: なら PC の音", () => {
    expect(activeSource(view(null)).kind).toBe("mic");
    expect(activeSource(view("loopback:default")).kind).toBe("loopback");
  });

  it("PC の音を選ぶと出力デバイスだけを並べる", () => {
    const html = render(view("loopback:default"));
    expect(html).toMatch(/aria-checked="true"[^>]*>.*PC の音/);
    expect(html).toContain("既定の出力: スピーカー");
    expect(html).not.toContain(">内蔵マイク<");
  });

  it("ループバックを取れない OS では PC の音を押せない", () => {
    const html = render(view(null, false));
    expect(html).toMatch(/disabled=""[^>]*title="この OS では/);
  });

  it("一覧が届くまでは「この OS では取れない」と言わない", () => {
    const html = render(null);
    expect(html).toContain('title="音源を確認しています"');
    expect(html).not.toContain("この OS では");
  });
});
