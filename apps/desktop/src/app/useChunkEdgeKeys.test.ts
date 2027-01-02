import { expect, it } from "vitest";
import { lettingGo } from "./useChunkEdgeKeys.ts";

const up = { key: "j", ctrlKey: false, metaKey: false, altKey: false, shiftKey: false };

it("修飾キーを押している間は端の移動を続け、離したら確定する", () => {
  expect(lettingGo({ ...up, altKey: true })).toBe(false); // Alt+J の J だけを離した
  expect(lettingGo({ ...up, key: "Alt", altKey: true })).toBe(true); // Linux の WebKit
  expect(lettingGo({ ...up, key: "Shift", shiftKey: true, altKey: true })).toBe(false); // Alt は押したまま
  expect(lettingGo(up)).toBe(true); // 修飾キーの無いキーを離した
});
