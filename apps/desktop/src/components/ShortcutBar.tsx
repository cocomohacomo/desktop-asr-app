import type { Command, CommandResult, KeyBinding } from "@desktop-asr/contract";
import { X } from "lucide-react";
import { useEffect, useState } from "react";
import type { Bindings } from "../app/keyboardShortcuts.ts";
import {
  CONTEXT_LABEL,
  shortcutContextOf,
  shortcutHints,
  type ShortcutContext,
} from "../app/shortcutContext.ts";
import { SPACE_HELD_EVENT } from "../app/useSpaceKey.ts";
import { Button } from "./Button.tsx";
import { IconButton } from "./IconButton.tsx";
import { ShortcutSettings } from "./ShortcutSettings.tsx";
import styles from "./ShortcutBar.module.css";

export interface ShortcutBarProps {
  bindings: Bindings;
  overrides: KeyBinding[];
  onCommand: (command: Command) => Promise<CommandResult>;
  onClose: () => void;
}

/**
 * 画面下のキー操作の表示（ヘッダーのキーボードボタン・Ctrl+/）。
 * いまフォーカスのある場所（本文・範囲選択・名前欄・境界・検索・メニュー）でよく使うキーを出す。
 * 「すべてのキー・変更」で一覧と割り当ての変更を開く。
 */
export function ShortcutBar({ bindings, overrides, onCommand, onClose }: ShortcutBarProps) {
  const [context, setContext] = useState<ShortcutContext>(() =>
    shortcutContextOf(document.activeElement, document.getSelection()),
  );
  const [all, setAll] = useState(false);

  useEffect(() => {
    const update = () => {
      const active = document.activeElement;
      // この表示そのものに入ったときは、直前の場所のまま。
      if (active?.closest("[data-shortcut-bar]")) return;
      setContext(shortcutContextOf(active, document.getSelection()));
    };
    document.addEventListener("focusin", update);
    document.addEventListener("selectionchange", update);
    document.addEventListener(SPACE_HELD_EVENT, update);
    return () => {
      document.removeEventListener("focusin", update);
      document.removeEventListener("selectionchange", update);
      document.removeEventListener(SPACE_HELD_EVENT, update);
    };
  }, []);

  const hints = shortcutHints(context, bindings);
  return (
    <section className={styles.bar} data-shortcut-bar="" aria-label="キー操作">
      <div className={styles.head}>
        <span className={styles.title}>
          キー操作 <span className={styles.context}>· {all ? "すべて" : CONTEXT_LABEL[context]}</span>
        </span>
        <span className={styles.actions}>
          <Button onClick={() => setAll((v) => !v)}>
            {all ? "よく使うキーに戻る" : "すべてのキー・変更…"}
          </Button>
          <IconButton icon={X} label="キー操作の表示を閉じる" onClick={onClose} />
        </span>
      </div>
      {all ? (
        <div className={styles.all}>
          <ShortcutSettings overrides={overrides} onCommand={onCommand} />
        </div>
      ) : (
        <ul className={styles.grid}>
          {hints.map((hint) => (
            <li key={`${hint.keys}-${hint.label}`} className={styles.item}>
              <span className={styles.keys}>
                {hint.keys.split(" / ").map((key) => (
                  <kbd key={key} className={styles.kbd}>
                    {key}
                  </kbd>
                ))}
              </span>
              <span className={styles.label}>{hint.label}</span>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
