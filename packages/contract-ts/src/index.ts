// 契約の型（src/generated は crates/contract から自動生成。手で編集しない）と、
// 契約に沿った共通処理。
export * from "./generated/index.ts";
export { applyPatch } from "./patch.ts";
