#!/usr/bin/env node
// アプリが使う第三者ソフトウェアのライセンス一覧と本文を作る（W3-3）。
//
//   node tools/package/third-party-notices.mjs          # 書き出す
//   node tools/package/third-party-notices.mjs --check  # 書き出し済みと一致するか（CI）
//
// 対象: Rust は desktop-asr が実行時に使うクレート（Windows と Linux の両方。dev・build 依存は除く）、
// npm は画面に同梱する本番依存。音声認識（ASR）一式のライセンスは別（asr/licenses、stage-asr が集める）。
// ライセンスのファイルを含まないクレートは、SPDX の識別子から標準の本文（license-texts/）を使う。
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const out = join(root, "apps/desktop/src-tauri/licenses/third-party-notices.txt");
const texts = join(root, "tools/package/license-texts");
const PLATFORMS = ["x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu"];
const LICENSE_FILE = /^(licen[cs]e|copying|notice|unlicense)/i;
/** 環境の言語設定に左右されない並べ方（CI と手元で同じ結果にする）。 */
const cmp = (a, b) => (a < b ? -1 : a > b ? 1 : 0);

function run(cmd, args, cwd = root) {
  // Windows の pnpm は pnpm.cmd で、.cmd はシェル経由でないと起動できない（引数は固定の値だけ）。
  const shell = process.platform === "win32" && cmd === "pnpm";
  return execFileSync(cmd, args, { cwd, encoding: "utf8", maxBuffer: 256 * 1024 * 1024, shell });
}

function rustPackages() {
  const found = new Map();
  for (const platform of PLATFORMS) {
    const meta = JSON.parse(
      run("cargo", ["metadata", "--format-version", "1", "--locked", "--filter-platform", platform]),
    );
    const packages = new Map(meta.packages.map((p) => [p.id, p]));
    const nodes = new Map(meta.resolve.nodes.map((n) => [n.id, n]));
    const members = new Set(meta.workspace_members);
    const app = meta.packages.find((p) => p.name === "desktop-asr");
    const stack = [app.id];
    const seen = new Set();
    while (stack.length > 0) {
      const id = stack.pop();
      if (seen.has(id)) continue;
      seen.add(id);
      for (const dep of nodes.get(id).deps) {
        // 実行時の依存だけ（kind が null）。
        if (dep.dep_kinds.some((k) => k.kind === null)) stack.push(dep.pkg);
      }
    }
    for (const id of seen) {
      if (members.has(id)) continue;
      const p = packages.get(id);
      found.set(`${p.name}@${p.version}`, {
        kind: "Rust",
        name: p.name,
        version: p.version,
        license: p.license ?? (p.license_file ? `ファイル ${p.license_file}` : "不明"),
        source: p.repository ?? `https://crates.io/crates/${p.name}`,
        authors: p.authors ?? [],
        dir: dirname(p.manifest_path),
      });
    }
  }
  return [...found.values()];
}

function npmPackages() {
  const listed = JSON.parse(
    run("pnpm", ["licenses", "list", "--prod", "--json"], join(root, "apps/desktop")),
  );
  const found = new Map();
  for (const [license, entries] of Object.entries(listed)) {
    for (const entry of entries) {
      entry.versions.forEach((version, i) => {
        found.set(`${entry.name}@${version}`, {
          kind: "npm",
          name: entry.name,
          version,
          license,
          source: entry.homepage ?? `https://www.npmjs.com/package/${entry.name}`,
          authors: entry.author ? [entry.author] : [],
          dir: entry.paths[i] ?? entry.paths[0],
        });
      });
    }
  }
  return [...found.values()];
}

function licenseFiles(dir) {
  if (!dir || !existsSync(dir)) return [];
  return readdirSync(dir)
    .filter((name) => LICENSE_FILE.test(name))
    .sort(cmp)
    .map((name) => readFileSync(join(dir, name), "utf8").replace(/\r\n/g, "\n").trim());
}

/** ファイルの無いパッケージ: SPDX の識別子から標準の本文を選ぶ。 */
function fallbackText(pkg) {
  const ids = pkg.license.split(/\s+(?:OR|AND)\s+|\/|[()]/).map((s) => s.trim()).filter(Boolean);
  const copyright =
    pkg.authors.length > 0 ? `Copyright (c) ${pkg.authors.join(", ")}\n\n` : "";
  for (const id of ["MIT", "BSD-3-Clause", "Apache-2.0"]) {
    if (ids.includes(id)) {
      const body = readFileSync(join(texts, `${id}.txt`), "utf8").replace(/\r\n/g, "\n").trim();
      return `${id}（パッケージにライセンスのファイルが無いため標準の本文）\n\n${copyright}${body}`;
    }
  }
  if (ids.includes("MPL-2.0")) {
    return `Mozilla Public License 2.0（本文: https://mozilla.org/MPL/2.0/）。ソースコード: ${pkg.source}`;
  }
  return null;
}

function render() {
  const packages = [...rustPackages(), ...npmPackages()].sort(
    (a, b) => cmp(a.kind, b.kind) || cmp(a.name, b.name) || cmp(a.version, b.version),
  );
  const bodies = new Map();
  const missing = [];
  for (const pkg of packages) {
    let found = licenseFiles(pkg.dir);
    if (found.length === 0) {
      const text = fallbackText(pkg);
      if (text) found = [text];
      else missing.push(`${pkg.kind} ${pkg.name} ${pkg.version}（${pkg.license}）`);
    }
    for (const text of found) {
      const key = createHash("sha256").update(text).digest("hex");
      if (!bodies.has(key)) bodies.set(key, { text, users: [] });
      bodies.get(key).users.push(`${pkg.name} ${pkg.version}`);
    }
  }
  if (missing.length > 0) {
    throw new Error(`ライセンスの本文が見つからないパッケージ:\n${missing.join("\n")}`);
  }
  const lines = [
    "VDoc Studio が使う第三者ソフトウェアのライセンス",
    "（tools/package/third-party-notices.mjs が生成。手で編集しない）",
    "",
    "VDoc Studio（開発名 desktop-asr）自体のライセンスは MIT。音声認識（ASR）一式（sherpa-embed-asr・sherpa-onnx・",
    "ONNX Runtime・各モデル）のライセンスは、同梱の asr/licenses にある。",
    "",
    `== 一覧（${packages.length} 件）==`,
    "",
    ...packages.map((p) => `[${p.kind}] ${p.name} ${p.version} — ${p.license} — ${p.source}`),
    "",
    `== ライセンス本文（重複をまとめて ${bodies.size} 件）==`,
  ];
  const sorted = [...bodies.values()].sort((a, b) => cmp(a.users[0], b.users[0]));
  for (const { text, users } of sorted) {
    lines.push("", "-".repeat(72), `適用: ${users.join(", ")}`, "-".repeat(72), "", text);
  }
  return `${lines.join("\n")}\n`;
}

const text = render();
if (process.argv.includes("--check")) {
  // Windows の checkout（autocrlf）では改行が CRLF になるので、比べる前に LF へそろえる。
  const current = existsSync(out) ? readFileSync(out, "utf8").replace(/\r\n/g, "\n") : "";
  if (current !== text) {
    console.error(
      `${out} が依存と合っていません。node tools/package/third-party-notices.mjs で作り直してください。`,
    );
    process.exit(1);
  }
  console.log("第三者ライセンスの一覧は最新です。");
} else {
  writeFileSync(out, text);
  console.log(`${out} を書きました（${text.length} 文字）。`);
}
