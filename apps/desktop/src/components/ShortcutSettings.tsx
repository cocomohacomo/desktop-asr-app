import type { Command, CommandResult, KeyBinding } from "@desktop-asr/contract";
import { ChevronDown, ChevronRight, Keyboard, X } from "lucide-react";
import { useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import {
  CATEGORY_LABEL,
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
import { SHORTCUT_NOTES } from "../app/shortcutNotes.ts";
import { spaceCombo } from "../app/spaceKey.ts";
import { Button } from "./Button.tsx";
import { IconButton } from "./IconButton.tsx";
import styles from "./ShortcutSettings.module.css";
import { matchesWords } from "../app/settingsSearch.ts";
import { useUiPrefs } from "../app/uiPrefs.ts";
import { tr } from "../i18n.ts";

export interface ShortcutSettingsProps {
  /** 保存済みの変更（既定から変えた操作だけ）。 */
  overrides: KeyBinding[];
  onCommand: (command: Command) => Promise<CommandResult>;
  /** 置く場所。`bar` は画面下のキー操作、`panel` は歯車のパネル、`page` はワークスペースの設定。 */
  layout?: "bar" | "panel" | "page";
  /** 設定の検索で探している語。合う操作だけを出し、この一覧の検索欄はしまう。 */
  find?: readonly string[];
  /** 設定の検索に合ったしるしを付ける。 */
  marked?: boolean;
}

/** 1 つの操作に割り当てられるキーの数（コアの検査と同じ）。 */
const MAX_KEYS = 4;

const CATEGORIES: ShortcutCategory[] = ["file", "edit", "speaker", "playback", "search", "view"];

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
  overrides: saved,
  onCommand,
  layout = "bar",
  find = [],
  marked = false,
}: ShortcutSettingsProps) {
  /** 受け付けられ、まだ届いていない変更。続けて割り当てても、前の変更を消さない。 */
  const [sent, setSent] = useState<{ saved: KeyBinding[]; next: KeyBinding[] } | null>(null);
  const overrides = sent?.saved === saved ? sent.next : saved;
  const bindings = useMemo(() => resolveBindings(overrides), [overrides]);
  useUiPrefs(); // 「戻る」「進む」の名前に入る秒数が変わったら書き直す。
  const [query, setQuery] = useState("");
  const [show, setShow] = useState<Show>("all");
  /** 押したキーで探している（`""` は、キーを待っている）。 */
  const [pressed, setPressed] = useState<string | null>(null);
  /** 次に押したキーを割り当てる操作と、置き換えるか足すか（C3）。 */
  const [capturing, setCapturing] = useState<{ action: ShortcutAction; add: boolean } | null>(null);
  const [problem, setProblem] = useState<
    (BindingProblem & { action?: ShortcutAction; combo?: string; add?: boolean }) | null
  >(null);

  /** 開け閉めを変えた分類。狭いパネルでは最初は閉じておく（探すとき・絞り込むときは全部開く）。 */
  const [toggled, setToggled] = useState<ReadonlySet<ShortcutCategory>>(new Set());

  const save = async (next: Bindings) => {
    const changes = overridesFrom(next);
    setSent({ saved, next: changes });
    const result = await onCommand({ type: "SetKeyBindings", bindings: changes });
    if (result.status === "rejected") setSent(null);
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
  const finding = find.length > 0;
  const matches = (label: string, note: string, keys: readonly string[]) =>
    finding
      ? matchesWords(find, [label, note, ...keys].join(" "))
      : pressed
      ? keys.some((k) => k.toLowerCase() === pressed.toLowerCase())
      : !q || `${label}\n${note}`.toLowerCase().includes(q) || keys.join(" / ").toLowerCase().includes(q);

  const groups = CATEGORIES.map((category) => ({
    category,
    rows: SHORTCUT_ACTIONS.filter(
      (d) => d.category === category && inShow(category, d) && matches(d.label, SHORTCUT_NOTES[d.action], bindings[d.action]),
    ),
    fixed: FIXED_SHORTCUTS.filter(
      (f) => f.category === category && inShow(category) && matches(f.label, f.note, [f.keys]),
    ),
  })).filter(({ rows, fixed }) => rows.length + fixed.length > 0);

  const narrowed = finding || show !== "all" || q !== "" || Boolean(pressed);
  const isOpen = (category: ShortcutCategory) =>
    layout === "bar" || narrowed || (layout === "page") !== toggled.has(category);
  const toggle = (category: ShortcutCategory) =>
    setToggled((current) => {
      const next = new Set(current);
      if (!next.delete(category)) next.add(category);
      return next;
    });

  if (finding && groups.length === 0) return null;
  return (
    <section
      data-found={marked ? "" : undefined}
      className={[styles.root, layout === "bar" ? styles.bar : styles.settings, layout === "page" ? styles.page : ""].join(" ")}
      aria-label={tr("shortcutSettings.label")}
    >
      {!finding && <div className={styles.toolbar}>
        {pressed === "" ? (
          <CaptureButton
            label={tr("shortcutSettings.label2")}
            onKey={setPressed}
            onLeave={() => setPressed((p) => p || null)}
          />
        ) : pressed ? (
          <span className={styles.pressed}>
            <kbd className={styles.key}>{pressed}</kbd>{tr("shortcutSettings.text")}
            <IconButton icon={X} label={tr("shortcutSettings.label3")} onClick={() => setPressed(null)} />
          </span>
        ) : (
          <input
            type="search"
            className={styles.search}
            placeholder={tr("shortcutSettings.searchPlaceholder")}
            aria-label={tr("shortcutSettings.searchLabel")}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
        )}
        <Button onClick={() => setPressed("")}>
          <Keyboard size={14} aria-hidden="true" />
          {tr("shortcutSettings.text2")}
        </Button>
        <select
          className={styles.category}
          aria-label={tr("shortcutSettings.label4")}
          value={show}
          onChange={(e) => setShow(e.target.value as Show)}
        >
          <option value="all">{tr("shortcutSettings.text3")}</option>
          <option value="changed">{tr("shortcutSettings.text4", { count: changed.size })}</option>
          <option value="unassigned">{tr("shortcutSettings.text5")}</option>
          {(clashes.size > 0 || show === "clash") && (
            <option value="clash">{tr("shortcutSettings.text6", { count: clashes.size })}</option>
          )}
          {CATEGORIES.map((c) => (
            <option key={c} value={c}>
              {CATEGORY_LABEL[c]}
            </option>
          ))}
        </select>
        <Button
          disabled={changed.size === 0}
          onClick={() => void save(resolveBindings())}
        >
          {tr("shortcutSettings.text7")}
        </Button>
      </div>}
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
                {tr("shortcutSettings.text8", {
                  label: SHORTCUT_ACTIONS.find((d) => d.action === problem.action)?.label ?? "",
                })}
              </Button>
              <Button onClick={() => setProblem(null)}>{tr("common.quit")}</Button>
            </>
          )}
        </p>
      )}
      {groups.length === 0 && <p className={styles.empty}>{tr("shortcutSettings.text9")}</p>}
      {groups.map(({ category, rows, fixed }) => (
        <div key={category} className={styles.group}>
          <h3 className={styles.heading}>
            {layout === "bar" || narrowed ? (
              CATEGORY_LABEL[category]
            ) : (
              <button
                type="button"
                className={styles.toggle}
                aria-expanded={isOpen(category)}
                onClick={() => toggle(category)}
              >
                {isOpen(category) ? (
                  <ChevronDown size={14} aria-hidden="true" />
                ) : (
                  <ChevronRight size={14} aria-hidden="true" />
                )}
                {CATEGORY_LABEL[category]}
                <span className={styles.count}>{rows.length + fixed.length}</span>
              </button>
            )}
          </h3>
          {isOpen(category) && <ul className={styles.list}>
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
                      label={tr("shortcutSettings.label5")}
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
                <Label text={f.label} note={f.note} />
                <span className={styles.keys}>
                  <kbd className={styles.key}>{f.keys}</kbd>
                </span>
                <span className={styles.actions}>
                  <span className={styles.fixed}>{tr("shortcutSettings.text10")}</span>
                </span>
              </li>
            ))}
          </ul>}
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
      <Label text={def.label} note={SHORTCUT_NOTES[def.action]} where={def.when && WHEN_LABEL[def.when]} />
      <span className={styles.keys}>
        {keys.length === 0 && !capture && <span className={styles.fixed}>{tr("common.none")}</span>}
        {keys.map((key) => (
          <kbd
            key={key}
            className={[styles.key, clashes.includes(key) ? styles.clash : ""].join(" ")}
            title={clashes.includes(key) ? tr("shortcutSettings.shortcutRowTitle") : undefined}
          >
            {key}
            <button
              type="button"
              className={styles.removeKey}
              aria-label={tr("shortcutSettings.buttonLabel", { label: def.label, key })}
              title={tr("shortcutSettings.buttonTitle")}
              onClick={() => onRemove(key)}
            >
              ×
            </button>
          </kbd>
        ))}
      </span>
      <span className={styles.actions}>
        {capture || (
          <>
            {keys.length > 0 && (
              <button
                type="button"
                className={styles.action}
                aria-label={tr("shortcutSettings.buttonLabel2", { label: def.label })}
                onClick={() => onCapture(false)}
              >
                {tr("common.change")}
              </button>
            )}
            <button
              type="button"
              className={styles.action}
              disabled={full}
              title={full ? tr("shortcutSettings.buttonTitle2", { maxKeys: MAX_KEYS }) : undefined}
              aria-label={tr("shortcutSettings.buttonLabel4", { label: def.label, value: keys.length > 0 ? tr("common.add") : tr("shortcutSettings.buttonLabel3") })}
              onClick={() => onCapture(true)}
            >
              {keys.length > 0 ? tr("common.add") : tr("shortcutSettings.buttonLabel3")}
            </button>
          </>
        )}
        {changed && !capture && (
          <button
            type="button"
            className={styles.action}
            aria-label={tr("shortcutSettings.buttonLabel5", { label: def.label })}
            onClick={onReset}
          >
            {tr("shortcutSettings.shortcutRowText")}
          </button>
        )}
      </span>
    </li>
  );
}

/** 操作の名前と、その下の説明（効く場所と、何が起きるか）。 */
function Label({ text, note, where }: { text: string; note: string; where?: string }) {
  return (
    <span className={styles.label}>
      <span className={styles.name}>{text}</span>
      <span className={styles.desc}>
        {where ? tr("shortcutSettings.labelDesc", { where, note }) : note}
      </span>
    </span>
  );
}
