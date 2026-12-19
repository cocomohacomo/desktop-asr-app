// check-asr-bundle.mjs の試験（node --test tools/package）。
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { differences, manifest, missingEntries, requiredEntries } from "./check-asr-bundle.mjs";

const LIST = `# コメント
!models/a.onnx
!models/split|models/whole.onnx
=licenses/n.txt
models/optional.onnx
`;

function tree(files) {
  const dir = mkdtempSync(join(tmpdir(), "asr-check-"));
  for (const [name, body] of Object.entries(files)) {
    mkdirSync(dirname(join(dir, name)), { recursive: true });
    writeFileSync(join(dir, name), body);
  }
  return dir;
}

test("必須の行だけを読み、a|b は候補にする", () => {
  assert.deepEqual(requiredEntries(LIST), [
    ["models/a.onnx"],
    ["models/split", "models/whole.onnx"],
    ["licenses/n.txt"],
  ]);
});

test("足りない必須を挙げ、候補のどちらかがあればよい", () => {
  const dir = tree({ "models/a.onnx": "a", "models/whole.onnx": "w" });
  try {
    assert.deepEqual(missingEntries(dir, requiredEntries(LIST)), ["licenses/n.txt"]);
  } finally {
    rmSync(dir, { recursive: true });
  }
});

test("一覧の照合で、無い・中身が違う・余分を見つける", () => {
  const dir = tree({ "a.txt": "1", "b.txt": "2" });
  try {
    const before = manifest(dir);
    assert.deepEqual(differences(before, manifest(dir)), []);
    writeFileSync(join(dir, "a.txt"), "changed");
    rmSync(join(dir, "b.txt"));
    writeFileSync(join(dir, "c.txt"), "3");
    assert.deepEqual(differences(before, manifest(dir)), [
      "中身が違う: a.txt",
      "無い: b.txt",
      "余分: c.txt",
    ]);
  } finally {
    rmSync(dir, { recursive: true });
  }
});
