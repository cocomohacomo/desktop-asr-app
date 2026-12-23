// check-asr-bundle.mjs の試験（node --test tools/package）。
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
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

test("必須の項目がフォルダなら、中にファイルがあるときだけ揃っているとみなす", () => {
  const dir = tree({ "models/split/part/a.onnx": "a" });
  try {
    mkdirSync(join(dir, "models/empty/nested"), { recursive: true });
    assert.deepEqual(missingEntries(dir, [["models/split", "models/whole.onnx"]]), []);
    assert.deepEqual(missingEntries(dir, [["models/empty"]]), ["models/empty"]);
  } finally {
    rmSync(dir, { recursive: true });
  }
});

test("asr-files.txt の必須の項目が揃った一式を合格にする", () => {
  const list = readFileSync(new URL("./asr-files.txt", import.meta.url), "utf8");
  const folders = new Set(["models/campplus_split", "models/seibunka"]);
  const entries = requiredEntries(list);
  const dir = tree(
    Object.fromEntries(entries.map(([first]) => [folders.has(first) ? `${first}/x.bin` : first, "x"])),
  );
  try {
    assert.deepEqual(missingEntries(dir, entries), []);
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


test("required entries reject symlinks even when their targets exist", { skip: process.platform === "win32" }, () => {
  const dir = tree({ "outside/model.onnx": "model" });
  try {
    mkdirSync(join(dir, "models"), { recursive: true });
    symlinkSync(join(dir, "outside/model.onnx"), join(dir, "models/model.onnx"));
    assert.deepEqual(missingEntries(dir, [["models/model.onnx"]]), ["models/model.onnx"]);
    assert.throws(() => manifest(dir), /symbolic link/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("manifest rejects directory symlinks and special filesystem entries", { skip: process.platform === "win32" }, () => {
  const dir = tree({ "real/file.txt": "content" });
  try {
    symlinkSync(join(dir, "real"), join(dir, "linked"), "dir");
    assert.deepEqual(missingEntries(dir, [["linked"]]), ["linked"]);
    assert.throws(() => manifest(dir), /symbolic link/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("required entries cannot escape the ASR root", () => {
  const dir = tree({ "outside.txt": "not a model" });
  try {
    assert.deepEqual(missingEntries(dir, [["../outside.txt"]]), ["../outside.txt"]);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
