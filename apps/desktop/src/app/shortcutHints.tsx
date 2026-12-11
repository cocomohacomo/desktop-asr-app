import { createContext, useContext } from "react";
import {
  resolveBindings,
  type Bindings,
  type ShortcutAction,
} from "./keyboardShortcuts.ts";

/**
 * 部品のツールチップに出すキー（UX-11, C3）。保存した割り当てを編集画面が渡し、
 * 各部品は操作名から今のキーを引く（既定のキーを文言に書き込まない）。
 */
export const ShortcutBindingsContext =
  createContext<Bindings>(resolveBindings());

/** 「文言（キー）」。キーが無ければ文言だけ。複数のキーは「 / 」でつなぐ。 */
export function withShortcut(
  text: string,
  bindings: Bindings,
  action: ShortcutAction,
): string {
  const keys = bindings[action];
  return keys.length === 0 ? text : `${text}（${keys.join(" / ")}）`;
}

/** 今の割り当てで「文言（キー）」を作る。 */
export function useShortcutHint(text: string, action: ShortcutAction): string {
  return withShortcut(text, useContext(ShortcutBindingsContext), action);
}
