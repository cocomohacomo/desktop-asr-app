import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { FileProgressLabel } from "../components/FileProgressLabel.tsx";
import type { FileProgress } from "./fileProgress.ts";

const markup = (progress: Partial<FileProgress>) =>
  renderToStaticMarkup(
    <FileProgressLabel
      progress={{
        operation: "save",
        name: "会議.vdoc",
        stage: "writing",
        progress: { kind: "determinate", done: 85, total: 200 },
        ...progress,
      }}
    />,
  );

test("測れた割合を切り捨てて出す", () => {
  const html = markup({});
  expect(html).toContain("保存中");
  expect(html).toContain("42%");
  expect(html).toContain('aria-valuenow="42"');
});

test("測れない段階では割合を出さない", () => {
  const html = markup({
    operation: "open",
    stage: "preparing",
    progress: { kind: "indeterminate" },
  });
  expect(html).toContain("読込中");
  expect(html).toContain("…");
  expect(html).not.toContain("aria-valuenow");
  expect(html).not.toMatch(/\d%/);
});
