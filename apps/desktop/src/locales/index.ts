import ja from "./ja.json";

/**
 * 画面の文言。言語ファイル（ja.json）にまとめ、画面では `t("名前")` で読む。
 * 値を差し込む文は `{名前}` と書き、`t("名前", { 名前: 値 })` で渡す。
 * 言語を足すときは同じ名前の JSON を足し、ここで選ぶ（読み込みのとき 1 度だけ決まる）。
 */
export type MessageKey = keyof typeof ja;

const messages: Readonly<Record<MessageKey, string>> = ja;

export function t(key: MessageKey, params?: Readonly<Record<string, string | number>>): string {
  const text = messages[key];
  if (!params) return text;
  return text.replace(/\{(\w+)\}/g, (whole, name: string) =>
    Object.hasOwn(params, name) ? String(params[name]) : whole,
  );
}
