#!/usr/bin/env node
// 画面の文言が言語ファイル（locales/ja）だけにあるかを調べる。
//   - コードに日本語の文字列が直接書かれていない（画面: apps/desktop/src、本体: crates・src-tauri）
//   - tr("…") / tr!("…") の名前が言語ファイルにあり、使っていない名前が残っていない
//   - 文の {名前} と、渡している値の名前が合っている
// 対象外: 試験、見本のデータ（backend/mock・preview・demo.rs）、ログ、expect などの開発者だけが見る文。
import { readFileSync, readdirSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, relative } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const require = createRequire(join(ROOT, "apps/desktop/package.json"));
const { parseSync } = await import(pathToFileURL(require.resolve("vite")).href);

const JAPANESE = /[ぁ-んァ-ヶ一-龥]/;
const problems = [];
const report = (file, src, at, text) =>
  problems.push(`${relative(ROOT, file)}:${src.slice(0, at).split("\n").length}: ${text}`);
const shorten = (text) => text.replace(/\s+/g, " ").trim().slice(0, 50);

function* walk(dir) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) yield* walk(path);
    else yield path;
  }
}

function loadMessages(name) {
  const table = new Map();
  for (const [area, entries] of Object.entries(JSON.parse(readFileSync(join(ROOT, "locales/ja", name), "utf8")))) {
    for (const [key, text] of Object.entries(entries)) table.set(`${area}.${key}`, text);
  }
  return table;
}

const holes = (text) => new Set([...text.matchAll(/\{(\w+)\}/g)].map((m) => m[1]));

/** 使った名前と値を言語ファイルと比べる。`params` が null なら、値はその場で分からない。 */
function checkCall(table, used, file, src, at, key, params) {
  used.add(key);
  const text = table.get(key);
  if (text === undefined) return report(file, src, at, `言語ファイルに ${key} がありません`);
  if (params === null) return;
  const want = holes(text);
  for (const name of want) if (!params.has(name)) report(file, src, at, `${key} に値 ${name} を渡していません`);
  for (const name of params) if (!want.has(name)) report(file, src, at, `${key} の文に {${name}} がありません`);
}

function checkUnused(table, used, name) {
  for (const key of table.keys()) if (!used.has(key)) problems.push(`locales/ja/${name}: ${key} は使われていません`);
}

// ---- 画面（TypeScript） ----
const ui = loadMessages("ui.json");
const uiUsed = new Set();
/** 文言ではなく、文字を読み分けるための正規表現など（ファイル名: 許す数）。 */
const UI_ALLOWED = { "app/projectMetadata.ts": 1, "components/RecordingSourcePicker.tsx": 1 };
const SRC = join(ROOT, "apps/desktop/src");
for (const file of walk(SRC)) {
  const name = relative(SRC, file).replaceAll("\\", "/");
  if (!/\.tsx?$/.test(name) || /\.test\.|^backend\/mock\/|^preview\//.test(name)) continue;
  const src = readFileSync(file, "utf8");
  const { program, errors } = parseSync(file, src);
  if (errors.length > 0) report(file, src, 0, `読めません: ${errors[0].message}`);
  let allowed = UI_ALLOWED[name] ?? 0;
  const visit = (node) => {
    if (Array.isArray(node)) return node.forEach(visit);
    if (!node || typeof node !== "object") return;
    const text =
      node.type === "Literal" ? (node.regex?.pattern ?? node.value)
      : node.type === "JSXText" ? node.value
      : node.type === "TemplateElement" ? node.value.raw
      : null;
    if (typeof text === "string" && JAPANESE.test(text) && allowed-- <= 0) {
      report(file, src, node.start, `文言が直接書かれています: ${shorten(text)}`);
    }
    if (node.type === "CallExpression" && node.callee.type === "Identifier" && node.callee.name === "tr") {
      const [key, params] = node.arguments;
      if (key?.type !== "Literal") report(file, src, node.start, "tr の名前は文字列で直接書いてください");
      else {
        const names =
          params === undefined ? new Set()
          : params.type === "ObjectExpression" && params.properties.every((p) => p.type === "Property")
            ? new Set(params.properties.map((p) => p.key.name ?? p.key.value))
            : null;
        checkCall(ui, uiUsed, file, src, node.start, key.value, names);
      }
    }
    for (const key in node) if (key !== "parent") visit(node[key]);
  };
  visit(program);
}
checkUnused(ui, uiUsed, "ui.json");

// ---- 本体（Rust） ----
const core = loadMessages("core.json");
const coreUsed = new Set();
const RUST_SKIP = /(^|\/)(demo|testing|\w*tests|export-ts)\.rs$|crates\/(messages|contract)\/|\/tests\//;
/** 開発者だけが見る文を書くマクロと関数。 */
const DEVELOPER = new Set([
  "eprintln!", "println!", "assert!", "assert_eq!", "assert_ne!", "debug_assert!", "debug_assert_eq!",
  "unreachable!", "panic!", "expect", "expect_err",
]);
/** 文言ではなく、CSV の見出しの読み分けと試験用の故障（ファイル名: 許す数）。 */
const RUST_ALLOWED = { "crates/app-core/src/dictionary_csv.rs": 13, "crates/app-core/src/fault.rs": 1 };
const TOKEN = /\/\/[^\n]*|\/\*[\s\S]*?\*\/|r(#*)"[\s\S]*?"\1|b?"(?:[^"\\]|\\[\s\S])*"|'(?:[^'\\\n]|\\[^\n]+?)'|\w+|\s+|[\s\S]/g;
for (const dir of [join(ROOT, "crates"), join(ROOT, "apps/desktop/src-tauri/src")]) {
  for (const file of walk(dir)) {
    const name = relative(ROOT, file).replaceAll("\\", "/");
    if (!name.endsWith(".rs") || !name.includes("/src/") || RUST_SKIP.test(name)) continue;
    const src = readFileSync(file, "utf8");
    const tests = src.search(/#\[cfg\(test\)\]\s*(pub )?mod \w+ \{/);
    const tokens = [...src.slice(0, tests < 0 ? undefined : tests).matchAll(TOKEN)]
      .map((m) => [m[0], m.index])
      .filter(([t]) => !/^(\s|\/\/|\/\*)/.test(t));
    const stack = [];
    let allowed = RUST_ALLOWED[name] ?? 0;
    tokens.forEach(([token, at], i) => {
      const before = tokens[i - 1]?.[0] ?? "";
      if (/^[([{]$/.test(token)) {
        const head = before === "!" ? `${tokens[i - 2]?.[0]}!` : /^\w+$/.test(before) ? before : "";
        stack.push(head);
        if (head !== "tr!") return;
        const key = tokens[i + 1][0].slice(1, -1);
        const params = new Set();
        for (let j = i + 2, depth = 1; j < tokens.length && depth > 0; j++) {
          const t = tokens[j][0];
          if (/^[([{]$/.test(t)) depth++;
          else if (/^[)\]}]$/.test(t)) depth--;
          else if (depth === 1 && t === "=" && tokens[j - 2][0] === "," && tokens[j + 1][0] !== "=") params.add(tokens[j - 1][0]);
        }
        checkCall(core, coreUsed, file, src, at, key, params);
      } else if (/^[)\]}]$/.test(token)) stack.pop();
      else if (/^(r#*|b)?"/.test(token) && JAPANESE.test(token)) {
        if (stack.some((head) => DEVELOPER.has(head))) return;
        if (allowed-- > 0) return;
        report(file, src, at, `文言が直接書かれています: ${shorten(token)}`);
      }
    });
  }
}
checkUnused(core, coreUsed, "core.json");

if (problems.length > 0) {
  console.error(problems.join("\n"));
  console.error(`文言の検査: ${problems.length} 件の問題があります（文は locales/ja に書きます）`);
  process.exit(1);
}
console.log(`文言の検査: 問題なし（画面 ${ui.size} 件・本体 ${core.size} 件）`);
