#!/usr/bin/env node
// 文書の検査（S4-002 / S5-005）。文書だけの変更でも CI で走らせる（.github/workflows/docs.yml）。
//
// - Markdown の相対リンク先ファイルと、Markdown 見出し anchor が存在すること。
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

function headingAnchors(markdown) {
  const anchors = new Set();
  const counts = new Map();
  for (const match of markdown.matchAll(/^#{1,6}\s+(.+?)\s*#*\s*$/gm)) {
    const heading = match[1]
      .replace(/<[^>]*>/g, "")
      .replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
      .replace(/[`*_~]/g, "")
      .trim()
      .toLocaleLowerCase();
    const base = heading
      .replace(/[^\p{L}\p{N}\s-]/gu, "")
      .replace(/\s+/g, "-")
      .replace(/-+/g, "-")
      .replace(/^-|-$/g, "");
    const count = counts.get(base) ?? 0;
    counts.set(base, count + 1);
    anchors.add(count === 0 ? base : `${base}-${count}`);
  }
  return anchors;
}

const problems = [];
const LINK = /\[[^\]]*\]\(([^)\s]+)(?:\s+"[^"]*")?\)/g;
const markdownByPath = new Map(
  files.map((file) => [file, readFileSync(join(root, file), "utf8")]),
);
for (const file of files) {
  const text = markdownByPath.get(file);
  // コードブロックの中は見ない
  const body = text.replace(/```[\s\S]*?```/g, "");
  for (const match of body.matchAll(LINK)) {
    const target = match[1];
    if (/^(https?:|mailto:|<)/.test(target)) continue;
    const [rawPath, rawAnchor] = target.split("#", 2);
    const path = decodeURIComponent(rawPath.split("?")[0]);
    const absolute = path.startsWith("/")
      ? resolve(root, `.${path}`)
      : path
        ? resolve(root, dirname(file), path)
        : resolve(root, file);
    if (absolute !== root && !absolute.startsWith(`${root}/`)) {
      problems.push(`${file}: リンク先が文書ルート外です: ${target}`);
      continue;
    }
    if (!existsSync(absolute)) {
      problems.push(`${file}: リンク先がありません: ${target}`);
      continue;
    }
    if (rawAnchor && absolute.toLowerCase().endsWith(".md")) {
      const linkedFile = absolute.slice(root.length + 1).replaceAll("\\\\", "/");
      const linkedText = markdownByPath.get(linkedFile) ?? readFileSync(absolute, "utf8");
      const anchor = decodeURIComponent(rawAnchor).toLocaleLowerCase();
      if (!headingAnchors(linkedText).has(anchor)) {
        problems.push(`${file}: 見出し anchor がありません: ${target}`);
      }
    }
  }
}


const reviewDoc = markdownByPath.get("docs/full-code-five-stage-deep-review-2026-12-19.md");
if (reviewDoc) {
  const definedIds = new Map();
  for (const match of reviewDoc.matchAll(/^####\\s+(R[1-5]-\\d{3})\\b/gm)) {
    const id = match[1];
    definedIds.set(id, (definedIds.get(id) ?? 0) + 1);
  }
  for (const [id, count] of definedIds) {
    if (count > 1) problems.push(`docs/full-code-five-stage-deep-review-2026-12-19.md: Review ID ${id} の定義が ${count} 回あります`);
  }
}

const ledger = markdownByPath.get("docs/acceptance-ledger.md");
if (ledger) {
  const allowedStatuses = ["PASS", "FAIL", "BLOCKED", "NOT RUN", "是正済み・再試験待ち", "既知の制約"];
  for (const [index, line] of ledger.split("\\n").entries()) {
    if (!/^\\|/.test(line) || !/DEVICE|PERF|MW-|NOTIF-|UX-|ROBUST-|§/.test(line)) continue;
    const cells = line.split("|").map((cell) => cell.trim());
    if (cells.length < 5) continue;
    const status = cells[3];
    if (!allowedStatuses.some((allowed) => status === allowed || status.startsWith(`${allowed}（`) || status.startsWith(`${allowed} \/ `))) {
      problems.push(`docs/acceptance-ledger.md:${index + 1}: 未定義の受け入れ状態です: ${status}`);
    }
  }
}

if (problems.length > 0) {
  console.error(problems.join("\n"));
  console.error(`\n${problems.length} 件`);
  process.exit(1);
}
console.log(`文書の検査 OK（${files.length} ファイル）`);
