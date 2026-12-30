import ja from "../../../locales/ja/ui.json";

/**
 * 画面の文言。文は `locales/ja/ui.json` だけに書き、コードからは `tr("区分.名前")` で引く。
 * `{名前}` の所には、渡した値が入る（秒数・上限・キーなど、設定や定数で変わる値は必ずこれで渡す）。
 * 読み込んだときに言語が決まる。モジュールの定数にも使うため、途中で言語を替えるなら画面を読み直す。
 * 本体（Rust）が作る文は `locales/ja/core.json`（crates/messages）。
 */
type Messages = typeof ja;
export type MessageKey = {
  [N in keyof Messages & string]: `${N}.${keyof Messages[N] & string}`;
}[keyof Messages & string];

const messages: Readonly<Record<string, Readonly<Record<string, string>>>> = ja;

export function tr(key: MessageKey, params?: Readonly<Record<string, string | number>>): string {
  const dot = key.indexOf(".");
  const text = messages[key.slice(0, dot)]?.[key.slice(dot + 1)] ?? key;
  return params
    ? text.replace(/\{(\w+)\}/g, (hole, name: string) => String(params[name] ?? hole))
    : text;
}
