#!/usr/bin/env node
// 同梱した ASR 一式が揃っているかを確かめる（S4-001）。正本は tools/package/asr-files.txt。
//
//   node tools/package/check-asr-bundle.mjs <asr フォルダ> [--require-english]
//        [--write-manifest <json>] [--compare <json>]
//
// - 必須（! と =）が無ければ失敗する。a|b はどちらかがあればよい。
// - --require-english: 英語モデル（int8 と tokens・README）と、そのライセンス表記も必須にする。
// - --write-manifest: フォルダの全ファイルの大きさと SHA-256 を書く（成果物と照合する正本）。
// - --compare: 書いておいた一覧と、大きさ・SHA-256・ファイルの有無が一致するかを確かめる
//   （インストーラー・ZIP を展開したものが、ステージしたものと同じであること）。
import { createHash } from "node:crypto";
import { lstatSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, isAbsolute, join, relative, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const EN = "models/sherpa-onnx-zipformer-en-2023-06-26";
const ENGLISH = [
  `${EN}/encoder-epoch-99-avg-1.int8.onnx`,
  `${EN}/decoder-epoch-99-avg-1.int8.onnx`,
  `${EN}/joiner-epoch-99-avg-1.int8.onnx`,
  `${EN}/tokens.txt`,
  `${EN}/README.md`,
  "licenses/sherpa-onnx-zipformer-en-2023-06-26.NOTICE.txt",
  "licenses/Apache-2.0.txt",
];

/** asr-files.txt の必須の行（a|b の候補の配列）。 */
export function requiredEntries(text) {
  return text
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line.startsWith("!") || line.startsWith("="))
    .map((line) => line.slice(1).split("|"));
}

/** 実フォルダで、シンボリックリンクでない通常ファイルを 1 つ以上含むか。 */
function hasRegularFile(dir) {
  return readdirSync(dir, { withFileTypes: true }).some(
    (entry) => entry.isFile() || (entry.isDirectory() && hasRegularFile(join(dir, entry.name))),
  );
}

/**
 * A required entry must be a regular file, or a real directory holding at least one regular file
 * (models/campplus_split, models/seibunka), below the ASR root. Never a symlink.
 */
function isPresentBelow(dir, entry) {
  const root = resolve(dir);
  const path = resolve(root, ...entry.split(/[\\/]+/));
  const rel = relative(root, path);
  if (!rel || rel === ".." || rel.startsWith(`..${sep}`) || isAbsolute(rel)) return false;

  const parts = rel.split(sep);
  let current = root;
  for (let index = 0; index < parts.length; index += 1) {
    current = join(current, parts[index]);
    let info;
    try {
      info = lstatSync(current);
    } catch {
      return false;
    }
    if (info.isSymbolicLink()) return false;
    if (index === parts.length - 1) return info.isFile() || (info.isDirectory() && hasRegularFile(current));
    if (!info.isDirectory()) return false;
  }
  return false;
}

/** 足りない必須の項目（表示用の文字列）。Symlinkやroot外へのパスは存在扱いしない。 */
export function missingEntries(dir, entries) {
  return entries
    .filter((alternatives) => !alternatives.some((entry) => isPresentBelow(dir, entry)))
    .map((alternatives) => alternatives.join(" または "));
}

function files(dir) {
  const out = [];
  const rootInfo = lstatSync(dir);
  if (rootInfo.isSymbolicLink() || !rootInfo.isDirectory()) {
    throw new Error(`ASR root must be a real directory: ${dir}`);
  }
  const walk = (at) => {
    for (const entry of readdirSync(at, { withFileTypes: true })) {
      const path = join(at, entry.name);
      const info = lstatSync(path);
      if (info.isSymbolicLink()) {
        throw new Error(`ASR bundle contains a symbolic link: ${relative(dir, path)}`);
      }
      if (info.isDirectory()) walk(path);
      else if (info.isFile()) out.push(path);
      else throw new Error(`ASR bundle contains a non-regular file: ${relative(dir, path)}`);
    }
  };
  walk(dir);
  return out;
}

export function manifest(dir) {
  const result = {};
  for (const path of files(dir).sort()) {
    const name = relative(dir, path).split(sep).join("/");
    const data = readFileSync(path);
    result[name] = { size: data.length, sha256: createHash("sha256").update(data).digest("hex") };
  }
  return result;
}

/** 一覧どうしの違い（表示用）。 */
export function differences(expected, actual) {
  const out = [];
  for (const [name, want] of Object.entries(expected)) {
    const got = actual[name];
    if (!got) out.push(`無い: ${name}`);
    else if (got.size !== want.size || got.sha256 !== want.sha256) out.push(`中身が違う: ${name}`);
  }
  for (const name of Object.keys(actual)) {
    if (!expected[name]) out.push(`余分: ${name}`);
  }
  return out;
}

function main(argv) {
  const args = [...argv];
  const take = (flag) => {
    const i = args.indexOf(flag);
    if (i < 0) return undefined;
    const [, value] = args.splice(i, 2);
    return value;
  };
  const english = args.includes("--require-english");
  if (english) args.splice(args.indexOf("--require-english"), 1);
  const write = take("--write-manifest");
  const compare = take("--compare");
  const dir = args[0] && resolve(args[0]);
  let rootInfo;
  try {
    if (dir) rootInfo = lstatSync(dir);
  } catch {
    rootInfo = undefined;
  }
  if (!dir || !rootInfo || rootInfo.isSymbolicLink() || !rootInfo.isDirectory()) {
    console.error("使い方: check-asr-bundle.mjs <asr フォルダ> [--require-english] [--write-manifest f] [--compare f]");
    return 2;
  }
  const entries = requiredEntries(readFileSync(join(here, "asr-files.txt"), "utf8"));
  if (english) entries.push(...ENGLISH.map((entry) => [entry]));
  const missing = missingEntries(dir, entries);
  if (missing.length > 0) {
    console.error(`ASR の同梱物が足りません（${dir}）:\n  ${missing.join("\n  ")}`);
    return 1;
  }
  let current;
  try {
    current = manifest(dir);
  } catch (error) {
    console.error(`ASR bundle entry is unsafe: ${error instanceof Error ? error.message : String(error)}`);
    return 1;
  }
  if (compare) {
    const diff = differences(JSON.parse(readFileSync(compare, "utf8")), current);
    if (diff.length > 0) {
      console.error(`ステージした ASR 一式と違います（${dir}）:\n  ${diff.slice(0, 50).join("\n  ")}`);
      return 1;
    }
  }
  if (write) writeFileSync(write, `${JSON.stringify(current, null, 2)}\n`);
  const bytes = Object.values(current).reduce((sum, f) => sum + f.size, 0);
  console.log(`ASR の同梱物 OK: ${Object.keys(current).length} ファイル・${(bytes / 2 ** 20).toFixed(0)} MB（${dir}）`);
  return 0;
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  process.exit(main(process.argv.slice(2)));
}
