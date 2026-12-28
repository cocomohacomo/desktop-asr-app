import type { DocumentView } from "@desktop-asr/contract";
import { expect, it } from "vitest";
import { createMockBackend } from "./MockBackend.ts";

const nextTick = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

it("切り取りは元に戻せて、保存で音声と本文から除く", async () => {
  const backend = createMockBackend("editing");
  let document!: DocumentView;
  backend.subscribe((e) => {
    if (e.type === "DocumentSnapshot") document = e.document;
  });
  await nextTick();
  const before = document;
  const total = before.audio!.totalSamples;
  const second = before.segments[1]!;
  const keep = { start: second.start, end: total };

  expect(await backend.invoke({ type: "TrimAudio", keep })).toEqual({ status: "accepted" });
  await nextTick();
  expect(document.trim?.keep).toEqual(keep);
  expect(document.trim?.discarded.map((d) => d.segmentId)).toEqual([before.segments[0]!.id]);
  expect(document.segments).toEqual(before.segments);

  await backend.invoke({ type: "Undo" });
  await nextTick();
  expect(document.trim).toBeUndefined();
  await backend.invoke({ type: "Redo" });
  await backend.invoke({ type: "SaveAs", path: "/tmp/cut.vdoc" });
  await nextTick();
  expect(document.trim).toBeUndefined();
  expect(document.audio?.totalSamples).toBe(total - second.start);
  expect(document.segments.map((s) => s.id)).toEqual(before.segments.slice(1).map((s) => s.id));
  expect(document.segments[0]).toMatchObject({ start: 0, text: second.text });
  expect((await backend.invoke({ type: "Undo" })).status).toBe("rejected");
});
