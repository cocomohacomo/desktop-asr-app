import type { LucideIcon } from "lucide-react";
import type { MenuCommandId, SideItemId } from "../app/editorCommands.ts";
import { tr } from "../i18n.ts";

/** コマンドの今の見た目と、押せるか。 */
export interface MenuCommandState {
  icon: LucideIcon;
  /** 今の状態で変わる名前。 */
  text?: string;
  tip?: string;
  /** 切り替えなら、入っているか。 */
  pressed?: boolean;
  disabled?: boolean;
}

/** クイックメニューとサイドメニューのコマンドを動かすもの。 */
export interface MenuCommands {
  state: (id: MenuCommandId | SideItemId) => MenuCommandState;
  run: (id: MenuCommandId | SideItemId) => void;
  /** 今の割り当てのキー。 */
  keyOf: (id: MenuCommandId | SideItemId) => string | undefined;
  /** 押す直前の本文の選択を覚える（コピー・貼り付けの対象）。 */
  remember: () => void;
}

/** 「名前（キー）」。 */
export function commandLabel(text: string, key: string | undefined): string {
  return key ? tr("common.withKey", { text, key }) : text;
}
