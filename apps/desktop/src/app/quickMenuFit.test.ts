import { describe, expect, it } from "vitest";
import { DEFAULT_QUICK, type MenuCommandId } from "./editorCommands.ts";
import { dropOrder, fitQuickMenu } from "./quickMenuFit.ts";

describe("狭い窓のクイックメニュー", () => {
  const order = dropOrder(DEFAULT_QUICK);
  const fit = (width: number) => {
    let hidden = 0;
    let text = "";
    const moved = fitQuickMenu(order, {
      fits: () => (order.length - hidden) * { all: 90, most: 80, none: 40 }[text]! <= width,
      setText: (shown) => (text = shown),
      setHidden: (ids: readonly MenuCommandId[]) => (hidden = ids.length),
    });
    return { moved, text };
  };
  it("文書名と保存の状態は最後まで残し、中央・右・左の順に移す", () => {
    expect(order).toEqual([
      "projectInfo", "exportText", "findInText", "copyAll", "redo", "undo", "openSettings", "save", "home",
      "saveState", "documentName",
    ]);
  });
  it("名前を消し、足りなければ必要な数だけ移す", () => {
    expect(fit(2000)).toEqual({ moved: [], text: "all" });
    expect(fit(900)).toEqual({ moved: [], text: "most" });
    expect(fit(450)).toEqual({ moved: [], text: "none" });
    expect(fit(360)).toEqual({ moved: ["projectInfo", "exportText"], text: "none" });
    expect(fit(0).moved).toEqual(order);
  });
});
