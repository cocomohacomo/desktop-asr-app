import type { Command, CommandResult, KeyBinding } from "@desktop-asr/contract";
import { Keyboard, X } from "lucide-react";
import { useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import {
  FIXED_SHORTCUTS,
  SHORTCUT_ACTIONS,
  WHEN_LABEL,
  assignKey,
  bindingProblem,
  clashingKeys,
  comboFromEvent,
  overridesFrom,
  resolveBindings,
  type Bindings,
  type BindingProblem,
  type ShortcutAction,
  type ShortcutCategory,
  type ShortcutDefinition,
} from "../app/keyboardShortcuts.ts";
import { spaceCombo } from "../app/spaceKey.ts";
import { Button } from "./Button.tsx";
import { IconButton } from "./IconButton.tsx";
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

type Show = ShortcutCategory | "all" | "changed" | "unassigned" | "clash";

/** 押したキーを読む（Space は、別のキーと組み合わせるか、離したら Space だけ）。`null` は Esc。 */
function useKeyCapture(onKey: (combo: string | null) => void) {
  const spaceDown = useRef<"Space" | "Shift+Space" | null>(null);
  return {
    "data-key-capture": "",
    onKeyDown: (event: KeyboardEvent<HTMLButtonElement>) => {
      // 割り当て中のキーはアプリの操作に使わない。
      event.preventDefault();
      event.stopPropagation();
      const plain = comboFromEvent(event.nativeEvent);
      if (plain === "Escape") {
        spaceDown.current = null;
        onKey(null);
        return;
      }
      if (plain === "Space" || plain === "Shift+Space") {
        spaceDown.current ??= plain;
        return;
      }
      const held = spaceDown.current;
      if (!held) {
        if (plain) onKey(plain);
        return;
      }
      const combo = spaceCombo(event.nativeEvent);
      if (!combo) return;
      const shift = /[↑↓]$/.test(combo) && (held === "Shift+Space" || event.shiftKey);
      onKey(shift ? `Shift+${combo}` : combo);
    },
    onKeyUp: (event: KeyboardEvent<HTMLButtonElement>) => {
      event.preventDefault();
      if (event.code !== "Space" || !spaceDown.current) return;
      const held = spaceDown.current;
      spaceDown.current = null;
      if (held === "Space") onKey("Space");
    },
  };
}

function CaptureButton({
  label,
  onKey,
  onLeave,
}: {
  label: string;
  onKey: (combo: string | null) => void;
  onLeave: () => void;
}) {
  const handlers = useKeyCapture(onKey);
  return (
    <button type="button" className={styles.capture} autoFocus onBlur={onLeave} {...handlers}>
      {label}
    </button>
  );
}

/**
 * キーボードショートカットの一覧と変更（UX-11）。操作の名前やキーで探し、「変更」「追加」を押してから
 * 次に押したキーを割り当てる（Esc で取り消し）。ほかの操作が使っているキーは、付け替えられる。
 */
export function ShortcutSettings({
  overrides,
  onCommand,
}: ShortcutSettingsProps) {
  const bindings = useMemo(() => resolveBindings(overrides), [overrides]);
  const [query, setQuery] = useState("");
  const [show, setShow] = useState<Show>("all");
  /** 押したキーで探している（`""` は、キーを待っている）。 */
  const [pressed, setPressed] = useState<string | null>(null);
  /** 次に押したキーを割り当てる操作と、置き換えるか足すか（C3）。 */
  const [capturing, setCapturing] = useState<{ action: ShortcutAction; add: boolean } | null>(null);
  const [problem, setProblem] = useState<
    (BindingProblem & { action?: ShortcutAction; combo?: string; add?: boolean }) | null
  >(null);

  const save = async (next: Bindings) => {
    const result = await onCommand({
      type: "SetKeyBindings",
      bindings: overridesFrom(next),
    });
    setProblem(result.status === "rejected" ? { message: result.message } : null);
  };

  const startCapture = (action: ShortcutAction, add: boolean) => {
    setProblem(null);
    setCapturing({ action, add });
  };
  const onCaptured = (combo: string | null) => {
    if (!capturing) return;
    const { action, add } = capturing;
    if (combo === null) {
      setCapturing(null);
      setProblem(null);
      return;
    }
    const reason = bindingProblem(bindings, action, combo);
    if (!reason) {
      setCapturing(null);
      void save(assignKey(bindings, action, combo, add));
      return;
    }
    setProblem({ ...reason, action, combo, add });
    // 付け替えるかどうかをボタンで選ぶ。使えないキーなら、続けて別のキーを押せる。
    if (reason.taken) setCapturing(null);
  };

  const changed = new Set(overridesFrom(bindings).map((b) => b.action));
  const clashes = useMemo(
    () =>
      new Map(
        SHORTCUT_ACTIONS.map((d) => [d.action, clashingKeys(bindings, d.action)] as const).filter(
          ([, keys]) => keys.length > 0,
        ),
      ),
    [bindings],
  );

  const q = query.trim().toLowerCase();
  const inShow = (category: ShortcutCategory, def?: ShortcutDefinition) => {
    if (show === "all") return true;
    if (show === "changed") return Boolean(def && changed.has(def.action));
    if (show === "unassigned") return Boolean(def && bindings[def.action].length === 0);
    if (show === "clash") return Boolean(def && clashes.has(def.action));
    return show === category;
  };
  const matches = (label: string, keys: readonly string[]) =>
    pressed
      ? keys.some((k) => k.toLowerCase() === pressed.toLowerCase())
      : !q || label.toLowerCase().includes(q) || keys.join(" / ").toLowerCase().includes(q);

  const groups = CATEGORIES.map((category) => ({
    category,
    rows: SHORTCUT_ACTIONS.filter(
      (d) => d.category === category && inShow(category, d) && matches(d.label, bindings[d.action]),
    ),
    fixed: FIXED_SHORTCUTS.filter(
      (f) => f.category === category && inShow(category) && matches(f.label, [f.keys]),
    ),
  })).filter(({ rows, fixed }) => rows.length + fixed.length > 0);

  return (
    <section className={styles.root} aria-label="キーボードショートカット">
      <div className={styles.toolbar}>
        {pressed === "" ? (
          <CaptureButton
            label="探すキーを押してください（Esc で取消）"
            onKey={setPressed}
            onLeave={() => setPressed((p) => p || null)}
          />
        ) : pressed ? (
          <span className={styles.pressed}>
            <kbd className={styles.key}>{pressed}</kbd> を使う操作
            <IconButton icon={X} label="キーでの絞り込みをやめる" onClick={() => setPressed(null)} />
          </span>
        ) : (
          <input
            type="search"
            className={styles.search}
            placeholder="操作・キーで検索"
            aria-label="ショートカットを検索"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
        )}
        <IconButton
          icon={Keyboard}
          label="キーを押して探す"
          onClick={() => setPressed("")}
        />
        <select
          className={styles.category}
          aria-label="表示する操作"
          value={show}
          onChange={(e) => setShow(e.target.value as Show)}
        >
          <option value="all">すべての操作</option>
          <option value="changed">変更したもの（{changed.size}）</option>
          <option value="unassigned">キーの無いもの</option>
          {(clashes.size > 0 || show === "clash") && (
            <option value="clash">キーが重なっているもの（{clashes.size}）</option>
          )}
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
          {problem.message}
          {problem.taken && problem.action && problem.combo && (
            <>
              <Button
                autoFocus
                onClick={() =>
                  void save(
                    assignKey(bindings, problem.action!, problem.combo!, problem.add ?? false, problem.taken),
                  )
                }
              >
                「{SHORTCUT_ACTIONS.find((d) => d.action === problem.action)?.label}」に付け替える
              </Button>
              <Button onClick={() => setProblem(null)}>やめる</Button>
            </>
          )}
        </p>
      )}
      {groups.length === 0 && <p className={styles.empty}>当てはまる操作がありません</p>}
      {groups.map(({ category, rows, fixed }) => (
        <div key={category} className={styles.group}>
          <h3 className={styles.heading}>{category}</h3>
          <ul className={styles.list}>
            {rows.map((def) => (
              <ShortcutRow
                key={def.action}
                def={def}
                keys={bindings[def.action]}
                clashes={clashes.get(def.action)}
                changed={changed.has(def.action)}
                capture={
                  capturing?.action === def.action && (
                    <CaptureButton
                      label="キーを押してください（Esc で取消）"
                      onKey={onCaptured}
                      onLeave={() => setCapturing(null)}
                    />
                  )
                }
                onCapture={(add) => startCapture(def.action, add)}
                onRemove={(key) =>
                  void save({
                    ...bindings,
                    [def.action]: bindings[def.action].filter((k) => k !== key),
                  })
                }
                onReset={() => {
                  // 既定のキーをほかの操作に使っていたら、そちらから外す。
                  let next: Bindings = { ...bindings, [def.action]: [] };
                  for (const key of def.defaults) {
                    const taken = bindingProblem(next, def.action, key)?.taken;
                    next = assignKey(next, def.action, key, true, taken);
                  }
                  void save(next);
                }}
              />
            ))}
            {fixed.map((f) => (
              <li key={f.keys} className={styles.row}>
                <span className={styles.label}>{f.label}</span>
                <kbd className={styles.keys}>{f.keys}</kbd>
                <span className={styles.fixed}>固定</span>
              </li>
            ))}
          </ul>
        </div>
      ))}
    </section>
  );
}

function ShortcutRow({
  def,
  keys,
  clashes = [],
  changed,
  capture,
  onCapture,
  onRemove,
  onReset,
}: {
  def: ShortcutDefinition;
  keys: readonly string[];
  /** 同時に効く別の操作と重なっているキー。 */
  clashes?: readonly string[];
  changed: boolean;
  /** キーを待っているときに出すもの。 */
  capture: ReactNode;
  onCapture: (add: boolean) => void;
  onRemove: (key: string) => void;
  onReset: () => void;
}) {
  const full = keys.length >= MAX_KEYS;
  return (
    <li className={styles.row}>
      <span className={styles.label}>
        {def.label}
        {def.when && <span className={styles.when}>{WHEN_LABEL[def.when]}</span>}
      </span>
      <span className={styles.keys}>
        {keys.length === 0 && <span className={styles.fixed}>なし</span>}
        {keys.map((key) => (
          <kbd
            key={key}
            className={[styles.key, clashes.includes(key) ? styles.clash : ""].join(" ")}
            title={clashes.includes(key) ? "ほかの操作と重なっています" : undefined}
          >
            {key}
            <button
              type="button"
              className={styles.removeKey}
              aria-label={`${def.label}の ${key} を外す`}
              title="このキーを外す"
              onClick={() => onRemove(key)}
            >
              ×
            </button>
          </kbd>
        ))}
      </span>
      {capture || (
        <>
          <Button
            disabled={full}
            title={full ? `1 つの操作に割り当てられるキーは ${MAX_KEYS} つまでです` : undefined}
            aria-label={`${def.label}にキーを追加`}
            onClick={() => onCapture(true)}
          >
            追加
          </Button>
          {keys.length > 0 && (
            <Button onClick={() => onCapture(false)} aria-label={`${def.label}のキーを変更`}>
              変更
            </Button>
          )}
        </>
      )}
      {changed && (
        <Button aria-label={`${def.label}を既定に戻す`} onClick={onReset}>
          既定
        </Button>
      )}
    </li>
  );
}
