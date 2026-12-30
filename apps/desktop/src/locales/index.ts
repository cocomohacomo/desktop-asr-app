import ja from "./ja.json";

/**
 * 画面の文言。言語ファイル（ja.json）にまとめ、画面では `t("名前")` で読む。
 * 値を差し込む文は `{名前}` と書き、`t("名前", { 名前: 値 })` で渡す。
 * ほかの文言の名前を出すときは、書き写さず `「{@名前}」` と書く。
 * 変えられるキーは今の割り当てから（`useShortcutKeys`）、操作の量は定数から（steps.ts）渡す。
 * 言語を足すときは同じ名前の JSON を足し、ここで選ぶ（読み込みのとき 1 度だけ決まる）。
 */
export type MessageKey = keyof typeof ja;

const source: Readonly<Record<string, string>> = ja;

/** 「{@名前}」を、その文言に置き換える（ボタンや見出しの名前を、説明の文に 2 度書かないため）。 */
function expand(text: string): string {
  return text.replace(/\{@([\w.]+)\}/g, (whole, key: string) =>
    Object.hasOwn(source, key) ? expand(source[key]!).replace(/…$/, "") : whole,
  );
}

const messages = Object.fromEntries(
  Object.entries(source).map(([key, text]) => [key, expand(text)]),
) as Readonly<Record<MessageKey, string>>;

export function t(key: MessageKey, params?: Readonly<Record<string, string | number>>): string {
  const text = messages[key];
  if (!params) return text;
  return text.replace(/\{(\w+)\}/g, (whole, name: string) =>
    Object.hasOwn(params, name) ? String(params[name]) : whole,
  );
}
