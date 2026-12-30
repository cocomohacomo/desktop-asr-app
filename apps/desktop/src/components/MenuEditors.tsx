import { ArrowDown, ArrowUp, X } from "lucide-react";
import type { ReactNode } from "react";
import {
  commandShown,
  DEFAULT_QUICK,
  DEFAULT_SIDE,
  MENU_COMMANDS,
  PLAYER_COMMANDS,
  QUICK_PLACES,
  SIDE_ITEMS,
  SIDE_PANELS,
  type MenuCommandId,
  type QuickPlace,
  type SideItemId,
} from "../app/editorCommands.ts";
import { moveItem, placeCommand } from "../app/menuLayout.ts";
import { updateUiPrefs, useUiPrefs } from "../app/uiPrefs.ts";
import { IconButton } from "./IconButton.tsx";
import { commandIcon } from "./menuCommandIcons.ts";
import styles from "./MenuEditors.module.css";
import { tr } from "../i18n.ts";

interface Item<T> {
  id: T;
  text: string;
  tip: string;
}

/** 並べているコマンドの一覧。上下に動かし、外し、下の欄で足す。 */
function OrderedList<T extends MenuCommandId | SideItemId>({
  name,
  items,
  all,
  unused,
  extra,
  onMove,
  onRemove,
  onAdd,
}: {
  name: string;
  items: readonly T[];
  all: readonly Item<T>[];
  unused: readonly Item<T>[];
  /** 行に足す操作（置き場所の選択）。 */
  extra?: (id: T, text: string) => ReactNode;
  onMove: (id: T, by: -1 | 1) => void;
  onRemove: (id: T) => void;
  onAdd: (id: T) => void;
}) {
  return (
    <section className={styles.group} aria-label={name}>
      <ol className={styles.items}>
        {items.map((id, index) => {
          const item = all.find((c) => c.id === id)!;
          const Icon = commandIcon(id);
          return (
            <li key={id} className={styles.row} title={item.tip}>
              <Icon size={16} aria-hidden="true" className={styles.icon} />
              <span className={styles.text}>{item.text}</span>
              {extra?.(id, item.text)}
              <IconButton
                icon={ArrowUp}
                size={14}
                label={tr("menuEditors.orderedListLabel", { text: item.text })}
                disabled={index === 0}
                onClick={() => onMove(id, -1)}
              />
              <IconButton
                icon={ArrowDown}
                size={14}
                label={tr("menuEditors.orderedListLabel2", { text: item.text })}
                disabled={index === items.length - 1}
                onClick={() => onMove(id, 1)}
              />
              <IconButton
                icon={X}
                size={14}
                label={tr("menuEditors.orderedListLabel3", { text: item.text })}
                onClick={() => onRemove(id)}
              />
            </li>
          );
        })}
        {items.length === 0 && <li className={styles.none}>{tr("menuEditors.orderedListText")}</li>}
      </ol>
      <select
        className={styles.select}
        aria-label={tr("menuEditors.orderedListLabel4", { name })}
        value=""
        disabled={unused.length === 0}
        onChange={(e) => onAdd(e.target.value as T)}
      >
        <option value="">{tr("menuEditors.orderedListText2")}</option>
        {unused.map((c) => (
          <option key={c.id} value={c.id}>
            {c.text}
          </option>
        ))}
      </select>
    </section>
  );
}

function Reset({ disabled, onClick }: { disabled: boolean; onClick: () => void }) {
  return (
    <button type="button" className={styles.reset} disabled={disabled} onClick={onClick}>
      {tr("menuEditors.resetText")}
    </button>
  );
}

const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

/** クイックメニューの割り付け（設定 › 表示）。 */
export function QuickMenuEditor() {
  const { quick } = useUiPrefs();
  const used = new Set(QUICK_PLACES.flatMap((p) => quick[p.id]));
  const unused = MENU_COMMANDS.filter((c) => !used.has(c.id));
  const place = (id: MenuCommandId, to: QuickPlace | null) =>
    updateUiPrefs({ quick: placeCommand(quick, id, to) });
  return (
    <div className={styles.list} data-menu-editor="">
      {QUICK_PLACES.map((p) => (
        <div key={p.id}>
          <h4 className={styles.legend}>{p.text}</h4>
          <OrderedList<MenuCommandId>
            name={tr("menuEditors.quickMenuEditorName", { text: p.text })}
            items={quick[p.id]}
            all={MENU_COMMANDS}
            unused={unused}
            onMove={(id, by) => updateUiPrefs({ quick: { ...quick, [p.id]: moveItem(quick[p.id], id, by) } })}
            onRemove={(id) => place(id, null)}
            onAdd={(id) => place(id, p.id)}
            extra={(id, text) => (
              <select
                className={styles.place}
                aria-label={tr("menuEditors.quickMenuEditorLabel", { text })}
                value={p.id}
                onChange={(e) => place(id, e.target.value as QuickPlace)}
              >
                {QUICK_PLACES.map((q) => (
                  <option key={q.id} value={q.id}>
                    {q.text}
                  </option>
                ))}
              </select>
            )}
          />
        </div>
      ))}
      <Reset
        disabled={same(quick, DEFAULT_QUICK)}
        onClick={() => updateUiPrefs({ quick: DEFAULT_QUICK })}
      />
    </div>
  );
}

/** サイドメニューの項目と順序（設定 › 表示）。 */
export function SideMenuEditor() {
  const { side } = useUiPrefs();
  const panels = new Set<string>(SIDE_PANELS.map((p) => p.id));
  const save = (next: readonly SideItemId[]) => updateUiPrefs({ side: next });
  return (
    <div className={styles.list}>
      <OrderedList<SideItemId>
        name={tr("common.sideMenu")}
        items={side}
        all={SIDE_ITEMS}
        unused={SIDE_ITEMS.filter((c) => !side.includes(c.id)).map((c) =>
          panels.has(c.id) ? { ...c, text: tr("menuEditors.sideMenuEditorText", { text: c.text }) } : c,
        )}
        onMove={(id, by) => save(moveItem(side, id, by))}
        onRemove={(id) => save(side.filter((x) => x !== id))}
        onAdd={(id) => save([...side, id])}
      />
      <Reset disabled={same(side, DEFAULT_SIDE)} onClick={() => save(DEFAULT_SIDE)} />
    </div>
  );
}

/** 再生ツールバーに出すボタン（設定 › 表示）。 */
export function PlayerChooser() {
  const { commands } = useUiPrefs();
  return (
    <div className={styles.checks}>
      {PLAYER_COMMANDS.map(({ id, text, tip }) => (
        <label key={id} className={styles.check} title={tip}>
          <input
            type="checkbox"
            checked={commandShown(commands, id)}
            onChange={(e) => updateUiPrefs({ commands: { ...commands, [id]: e.target.checked } })}
          />
          {text}
        </label>
      ))}
    </div>
  );
}
