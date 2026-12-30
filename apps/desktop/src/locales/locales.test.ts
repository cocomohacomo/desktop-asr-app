import { parseAst } from "vite";
import { describe, expect, it } from "vitest";
import ja from "./ja.json";
import { t } from "./index.ts";

/**
 * 画面の文言は言語ファイルにまとめる（basic-specification「将来の多言語化を妨げない」）。
 * 部品に日本語を直接書くと、ここで止まる。文言は ja.json に足して `t("名前")` で読む。
 */
const sources = import.meta.glob<string>(
  ["../app/**/*.{ts,tsx}", "../components/**/*.{ts,tsx}", "../backend/**/*.{ts,tsx}", "../*.tsx", "!../**/*.test.{ts,tsx}", "!../backend/mock/**"],
  { query: "?raw", import: "default", eager: true },
);

/** 表示の文言ではない日本語（ファイルの形式・コアが付ける名前）。 */
const NOT_LABELS: Record<string, readonly string[]> = {
  "../app/AppShell.tsx": ["無題"],
  "../app/dictionaryCsv.ts": ["用語", "読み", "表示ゆらぎ", "カテゴリ", "重み"],
  "../app/dictionaryTerms.ts": ["、"],
};

const JAPANESE = /[\u3001-\u303f\u3041-\u30ff\u4e00-\u9fff\uff01-\uff60]/;
const messages: Record<string, string> = ja;
const references = Object.entries(messages).flatMap(([key, text]) =>
  [...text.matchAll(/\{@([\w.]+)\}/g)].map((m) => ({ from: key, to: m[1]! })),
);

type Node = { type: string; start: number; [key: string]: unknown };
type Call = { key: string; params: string[]; raw: string[]; at: string };

const isNode = (v: unknown): v is Node =>
  typeof v === "object" && v !== null && typeof (v as Node).type === "string";

function scan(file: string, source: string) {
  const literals: string[] = [];
  const calls: Call[] = [];
  const at = (node: Node) => `${file}:${source.slice(0, node.start).split("\n").length}`;
  const text = (node: Node, value: unknown) => {
    if (typeof value !== "string" || !JAPANESE.test(value)) return;
    if (!NOT_LABELS[file]?.includes(value)) literals.push(`${at(node)} ${value.trim()}`);
  };
  const visit = (node: Node) => {
    if (node.type === "Literal" || node.type === "JSXText") text(node, node.value);
    if (node.type === "TemplateElement") text(node, (node.value as { cooked: string }).cooked);
    const callee = node.callee as Node | undefined;
    if (node.type === "CallExpression" && callee?.type === "Identifier" && callee.name === "t") {
      const [key, params] = node.arguments as Node[];
      const props = (params?.properties ?? []) as Node[];
      calls.push({
        key: String(key?.value),
        params: props.map((p) => String((p.key as Node).name)),
        raw: props.map((p) => p.value as Node).filter((v) => v.type === "MemberExpression").map((v) => String((v.property as Node).name)),
        at: at(node),
      });
    }
    for (const child of Object.values(node)) {
      if (Array.isArray(child)) child.filter(isNode).forEach(visit);
      else if (isNode(child)) visit(child);
    }
  };
  visit(parseAst(source, { lang: file.endsWith("x") ? "tsx" : "ts" }) as unknown as Node);
  return { literals, calls };
}

const scanned = Object.entries(sources).map(([file, source]) => scan(file, source));
const calls = scanned.flatMap((s) => s.calls);
const holes = (text: string) => [...new Set([...text.matchAll(/\{(\w+)\}/g)].map((m) => m[1]))].sort();

describe("言語ファイル", () => {
  it("監査の規則は直接書いた日本語を見つける", () => {
    expect(Object.keys(sources).length).toBeGreaterThan(100);
    const found = scan("x.tsx", 'const a = <p title="題">本文 {`${b} 件`}</p>; // 注釈');
    expect(found.literals).toEqual(["x.tsx:1 題", "x.tsx:1 本文", "x.tsx:1 件"]);
  });

  it("画面のコードに日本語の文言を直接書いていない", () => {
    expect(scanned.flatMap((s) => s.literals)).toEqual([]);
  });

  it("使っていない文言・無い文言がない", () => {
    const used = new Set([...calls.map((c) => c.key), ...references.map((r) => r.to)]);
    expect(Object.keys(messages).filter((key) => !used.has(key))).toEqual([]);
    expect([...used].filter((key) => !(key in messages))).toEqual([]);
  });

  it("ほかの文言の名前は、書き写さずに {@名前} で引く", () => {
    const names = new Set(Object.values(messages).map((text) => text.replace(/…$/, "")));
    const copied = Object.entries(messages).flatMap(([key, text]) =>
      [...text.matchAll(/「([^「」{}]{2,})」/g)].filter((m) => names.has(m[1]!)).map((m) => `${key} ${m[1]}`),
    );
    expect(copied).toEqual([]);
    // 引いた先に差し込む値があると、値の渡し漏れになる。
    expect(references.filter((r) => holes(messages[r.to] ?? "").length > 0)).toEqual([]);
    expect(t("homeNewProject.emptyNoteInfo")).toContain(`「${t("editorCommands.projectInfoText")}」`);
  });

  it("差し込む値の名前が文言の { } と合う", () => {
    const bad = calls.filter((c) => holes(messages[c.key] ?? "").join() !== [...c.params].sort().join());
    expect(bad.map((c) => `${c.at} ${c.key}`)).toEqual([]);
  });

  it("内部の状態名・生の時刻を差し込んでいない", () => {
    const raw = /^(kind|state|stage|verdict|level|mode|createdAt|modifiedAt|openedAt|savedAt|lastSavedAt)$/;
    expect(calls.filter((c) => c.raw.some((name) => raw.test(name))).map((c) => c.at)).toEqual([]);
  });

  it("値を差し込む（値の中の { } は置き換えない）", () => {
    expect(t("common.close")).toBe("閉じる");
    expect(t("asrSettingsPane.exportedTo", { path: "/a/{path}.json" })).toBe(
      "エクスポートしました: /a/{path}.json",
    );
  });
});
