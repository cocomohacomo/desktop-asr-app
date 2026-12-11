import type { CoreEvent, InputDevicesView } from "@desktop-asr/contract";
import { describe, expect, it } from "vitest";
import { createMockBackend } from "./MockBackend.ts";

describe("MockBackend UX-06 入力デバイス", () => {
  it("一覧を返し、既知のデバイスだけ選べる", async () => {
    const backend = createMockBackend("idle");
    const seen: InputDevicesView[] = [];
    backend.subscribe((e: CoreEvent) => {
      if (e.type === "InputDevicesChanged") seen.push(e.devices);
    });
    await backend.invoke({ type: "RequestInputDevices" });
    expect(seen.at(-1)?.devices.length).toBeGreaterThan(1);
    expect(seen.at(-1)?.selected).toBeNull();

    expect(
      (await backend.invoke({ type: "SetInputDevice", deviceId: "nope" }))
        .status,
    ).toBe("rejected");
    await backend.invoke({ type: "SetInputDevice", deviceId: "mock-usb" });
    expect(seen.at(-1)?.selected).toBe("mock-usb");
    await backend.invoke({ type: "SetInputDevice", deviceId: null });
    expect(seen.at(-1)?.selected).toBeNull();
  });
});
