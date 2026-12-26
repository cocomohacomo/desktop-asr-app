import type { Command, CommandResult, KeyBinding } from "@desktop-asr/contract";
import { useMemo, useRef, useState, type KeyboardEvent } from "react";
import {
  FIXED_SHORTCUTS,
  SHORTCUT_ACTIONS,
  bindingProblem,
  comboFromEvent,
  keysLabel,
  overridesFrom,
  resolveBindings,
  type ShortcutAction,
  type ShortcutCategory,
} from "../app/keyboardShortcuts.ts";
import { spaceCombo } from "../app/spaceKey.ts";
import { Button } from "./Button.tsx";
import styles from "./ShortcutSettings.module.css";

export interface ShortcutSettingsProps {
  /** 保存済みの変更（既定から変えた操作だけ）。 */
  overrides: KeyBinding[];
  onCommand: (command: Command) => Promise<CommandResult>;
}

/** 1 つの操作に割り当てられるキーの数（コアの検査と同じ）。 */
const MAX_KEYS = 4;

const CATEGORIES: ShortcutCategory[] = [
  "ファイル",
  "編集",
  "話者",
  "再生・認識",
  "検索",
  "表示",
];

/**
 * キーボードショートカットの一覧と変更（UX-11）。検索・カテゴリ・競合の検知・既定に戻す。
 * 「変更」を押してから次に押したキーを割り当てる（Esc で取り消し）。
 */
export function ShortcutSettings({
  overrides,
  onCommand,
}: ShortcutSettingsProps) {
  const bindings = useMemo(() => resolveBindings(overrides), [overrides]);
  const [query, setQuery] = useState("");
  const [category, setCategory] = useState<ShortcutCategory | "all">("all");
  // 次に押したキーを割り当てる操作と、置き換えるか足すか（C3）。
  const [capturing, setCapturing] = useState<ShortcutAction | null>(null);
  const [adding, setAdding] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  const save = async (next: ReturnType<typeof resolveBindings>) => {
    const result = await onCommand({
      type: "SetKeyBindings",
      bindings: overridesFrom(next),
    });
    setProblem(result.status === "rejected" ? result.message : null);
  };

  // 割り当て中に Space を押している（別のキーと組み合わせるか、離したら Space だけ）。
  const spaceDown = useRef<"Space" | "Shift+Space" | null>(null);
  const startCapture = (action: ShortcutAction, add: boolean) => {
    spaceDown.current = null;
    setProblem(null);
    setAdding(add);
    setCapturing(action);
  };

  const assign = (action: ShortcutAction, combo: string | null) => {
    if (!combo) return;
    const reason = bindingProblem(bindings, action, combo);
    if (reason) {
      setProblem(reason);
      return;
    }
    setCapturing(null);
    const current = bindings[action];
    if (adding && current.some((k) => k.toLowerCase() === combo.toLowerCase())) {
      return;
    }
    void save({
      ...bindings,
      [action]: adding ? [...current, combo] : [combo],
    });
  };

  const onCapture =
    (action: ShortcutAction) => (event: KeyboardEvent<HTMLButtonElement>) => {
      // 割り当て中のキーはアプリの操作に使わない。
      event.preventDefault();
      event.stopPropagation();
      if (
        event.key === "Escape" &&
        !event.ctrlKey &&
        !event.altKey &&
        !event.shiftKey
      ) {
        setCapturing(null);
        setProblem(null);
        return;
      }
      const plain = comboFromEvent(event.nativeEvent);
      if (plain === "Space" || plain === "Shift+Space") {
        spaceDown.current ??= plain;
        return;
      }
      const held = spaceDown.current;
      const combo = held && spaceCombo(event.nativeEvent);
      const shift = combo && /[↑↓]$/.test(combo) && (held === "Shift+Space" || event.shiftKey);
      assign(action, held ? (shift ? `Shift+${combo}` : combo) : plain);
    };
  const onCaptureUp =
    (action: ShortcutAction) => (event: KeyboardEvent<HTMLButtonElement>) => {
      event.preventDefault();
      if (event.code !== "Space" || !spaceDown.current) return;
      const held = spaceDown.current;
      spaceDown.current = null;
      if (held === "Space") assign(action, "Space");
    };

  const q = query.trim().toLowerCase();
  const matches = (label: string, keys: string, cat: ShortcutCategory) =>
    (category === "all" || category === cat) &&
    (!q || label.toLowerCase().includes(q) || keys.toLowerCase().includes(q));

  const changed = new Set(overridesFrom(bindings).map((b) => b.action));

  return (
    <section className={styles.root} aria-label="キーボードショートカット">
      <div className={styles.toolbar}>
        <input
          type="search"
          className={styles.search}
          placeholder="操作・キーで検索"
          aria-label="ショートカットを検索"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
        <select
          className={styles.category}
          aria-label="カテゴリ"
          value={category}
          onChange={(e) =>
            setCategory(e.target.value as ShortcutCategory | "all")
          }
        >
          <option value="all">すべてのカテゴリ</option>
          {CATEGORIES.map((c) => (
            <option key={c} value={c}>
              {c}
            </option>
          ))}
        </select>
        <Button
          disabled={changed.size === 0}
          onClick={() => void save(resolveBindings())}
        >
          すべて既定に戻す
        </Button>
      </div>
      {problem && (
        <p className={styles.problem} role="alert">
          {problem}
        </p>
      )}
      {CATEGORIES.filter((c) => category === "all" || category === c).map(
        (cat) => {
          const rows = SHORTCUT_ACTIONS.filter(
            (d) =>
              d.category === cat &&
              matches(d.label, keysLabel(bindings, d.action), cat),
          );
          const fixed = FIXED_SHORTCUTS.filter(
            (f) => f.category === cat && matches(f.label, f.keys, cat),
          );
          if (rows.length === 0 && fixed.length === 0) return null;
          return (
            <div key={cat} className={styles.group}>
              <h3 className={styles.heading}>{cat}</h3>
              <ul className={styles.list}>
                {rows.map((def) => (
                  <li key={def.action} className={styles.row}>
                    <span className={styles.label}>{def.label}</span>
                    <span className={styles.keys}>
                      {bindings[def.action].length === 0 && (
                        <kbd className={styles.key}>なし</kbd>
                      )}
                      {bindings[def.action].map((key) => (
                        <kbd key={key} className={styles.key}>
                          {key}
                          <button
                            type="button"
                            className={styles.removeKey}
                            aria-label={`${def.label}の ${key} を外す`}
                            title="このキーを外す"
                            onClick={() =>
                              void save({
                                ...bindings,
                                [def.action]: bindings[def.action].filter(
                                  (k) => k !== key,
                                ),
                              })
                            }
                          >
                            ×
                          </button>
                        </kbd>
                      ))}
                    </span>
                    {capturing === def.action ? (
                      <button
                        type="button"
                        className={styles.capture}
                        autoFocus
                        onKeyDown={onCapture(def.action)}
                        onKeyUp={onCaptureUp(def.action)}
                        onBlur={() => setCapturing(null)}
                      >
                        キーを押してください（Esc で取消）
                      </button>
                    ) : (
                      <>
                        <Button
                          disabled={bindings[def.action].length >= MAX_KEYS}
                          title={
                            bindings[def.action].length >= MAX_KEYS
                              ? `1 つの操作に割り当てられるキーは ${MAX_KEYS} つまでです`
                              : undefined
                          }
                          aria-label={`${def.label}にキーを追加`}
                          onClick={() => startCapture(def.action, true)}
                        >
                          追加
                        </Button>
                        <Button
                          onClick={() => startCapture(def.action, false)}
                          aria-label={`${def.label}のキーを変更`}
                        >
                          変更
                        </Button>
                      </>
                    )}
                    <Button
                      disabled={!changed.has(def.action)}
                      aria-label={`${def.label}を既定に戻す`}
                      onClick={() =>
                        void save({
                          ...bindings,
                          [def.action]: [...def.defaults],
                        })
                      }
                    >
                      既定
                    </Button>
                  </li>
                ))}
                {fixed.map((f) => (
                  <li key={f.keys} className={styles.row}>
                    <span className={styles.label}>{f.label}</span>
                    <kbd className={styles.keys}>{f.keys}</kbd>
                    <span className={styles.fixed}>
                      固定（OS 標準・編集の基本操作）
                    </span>
                  </li>
                ))}
              </ul>
            </div>
          );
        },
      )}
    </section>
  );
}
