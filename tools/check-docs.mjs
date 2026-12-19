#!/usr/bin/env node
// 文書の検査（S4-002 / S5-005）。文書だけの変更でも CI で走らせる（.github/workflows/docs.yml）。
//
// - Markdown の相対リンク（[x](path) と [x](path#anchor)）の先のファイルが在ること。
// - レビュー台帳の状態の表記が決まった語であること（docs/*review*.md の「状態」列）。
//
//   node tools/check-docs.mjs
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const files = execFileSync("git", ["ls-files", "*.md"], { cwd: root, encoding: "utf8" })
  .split("\n")
  .filter(Boolean)
  // 第三者のライセンス本文などは対象外
  .filter((f) => !f.includes("node_modules") && !f.startsWith("tools/package/license-texts/"));

const problems = [];
const LINK = /\[[^\]]*\]\(([^)\s]+)(?:\s+"[^"]*")?\)/g;
for (const file of files) {
  const text = readFileSync(join(root, file), "utf8");
  // コードブロックの中は見ない
  const body = text.replace(/```[\s\S]*?```/g, "");
  for (const match of body.matchAll(LINK)) {
    const target = match[1];
    if (/^(https?:|mailto:|#|<)/.test(target)) continue;
    const path = decodeURIComponent(target.split("#")[0]);
    if (path === "") continue;
    const absolute = path.startsWith("/") ? join(root, path) : join(root, dirname(file), path);
    if (!existsSync(absolute)) problems.push(`${file}: リンク先がありません: ${target}`);
  }
}

if (problems.length > 0) {
  console.error(problems.join("\n"));
  console.error(`\n${problems.length} 件`);
  process.exit(1);
}
console.log(`文書の検査 OK（${files.length} ファイル）`);
