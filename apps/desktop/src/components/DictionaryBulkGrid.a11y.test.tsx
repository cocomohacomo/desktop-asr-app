import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { GridRow } from "../app/dictionaryGrid.ts";
import { TermGrid } from "./DictionaryBulkGrid.tsx";

describe("TermGrid accessibility semantics", () => {
  it("publishes total row/column counts and absolute row indices when virtualized", () => {
    const rows: GridRow[] = Array.from({ length: 151 }, (_, index) => ({
      key: index + 1,
      term: `用語${index + 1}`,
      reading: "",
      category: "",
      aliases: "",
    }));
    const html = renderToStaticMarkup(
      <TermGrid rows={rows} onRowsChange={() => undefined} categories={[]} />,
    );

    expect(html).toContain('role="grid"');
    expect(html).toContain('aria-rowcount="152"');
    expect(html).toContain('aria-colcount="6"');
    expect(html).toContain('role="row" aria-rowindex="1"');
    expect(html).toContain('role="row" aria-rowindex="2"');
    expect(html).toContain('role="columnheader" aria-colindex="2"');
    expect(html).toContain('role="gridcell" aria-colindex="2"');
    expect(html).toContain('role="textbox"');
    expect(html).not.toContain('role="cell"');
  });

  it("keeps the non-virtualized row indices aligned with the header", () => {
    const rows: GridRow[] = [{
      key: 1,
      term: "議事録",
      reading: "",
      category: "",
      aliases: "",
    }];
    const html = renderToStaticMarkup(
      <TermGrid rows={rows} onRowsChange={() => undefined} categories={[]} />,
    );

    expect(html).toContain('aria-rowcount="2"');
    expect(html).toContain('role="row" aria-rowindex="2"');
  });
});
