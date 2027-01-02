import { Plus, SlidersHorizontal } from "lucide-react";
import { useState } from "react";
import {
  MENU_COMMANDS,
  QUICK_PLACES,
  SIDE_ITEMS,
  SIDE_PANELS,
  type MenuCommandId,
  type QuickPlace,
  type SideItemId,
} from "../app/editorCommands.ts";
import { placeCommand } from "../app/menuLayout.ts";
import { updateUiPrefs, useUiPrefs } from "../app/uiPrefs.ts";
import { commandIcon } from "./menuCommandIcons.ts";
import { MenuItems, PopoverButton, type MenuItem } from "./PopoverButton.tsx";
import styles from "./AddCommand.module.css";
import { tr } from "../i18n.ts";

/** まだ置いていないコマンドの一覧。終わりに、並べ替えと取り外しの画面への入口を付ける。 */
function choices<T extends MenuCommandId | SideItemId>(
  unused: readonly { id: T; text: string; tip: string }[],
  onAdd: (id: T) => void,
  onArrange: () => void,
): MenuItem[] {
  return [
    ...unused.map(
      ({ id, text, tip }): MenuItem => ({
        key: id,
        icon: commandIcon(id),
        label: text,
        tip,
        onSelect: () => onAdd(id),
      }),
    ),
    {
      key: "arrange",
      icon: SlidersHorizontal,
      label: tr("addCommand.arrangeLabel"),
      divided: true,
      onSelect: onArrange,
    },
  ];
}

/** クイックメニューの「＋」。置く場所（左・中央・右）を選んで、コマンドを足す。 */
export function QuickAdd({ onArrange }: { onArrange: () => void }) {
  const { quick } = useUiPrefs();
  const [place, setPlace] = useState<QuickPlace>("left");
  const used = new Set(QUICK_PLACES.flatMap((p) => quick[p.id]));
  return (
    <PopoverButton
      icon={Plus}
      label={tr("addCommand.quickAddLabel")}
      tip={tr("addCommand.quickAddTip")}
    >
      {(close) => (
        <>
          <div className={styles.places} role="group" aria-label={tr("addCommand.quickAddLabel2")}>
            <span className={styles.legend}>{tr("addCommand.quickAddLabel2")}</span>
            {QUICK_PLACES.map((p) => (
              <button
                key={p.id}
                type="button"
                className={styles.place}
                aria-pressed={place === p.id}
                onClick={() => setPlace(p.id)}
              >
                {p.text}
              </button>
            ))}
          </div>
          <MenuItems
            close={close}
            items={choices(
              MENU_COMMANDS.filter((c) => !used.has(c.id)),
              (id) => updateUiPrefs({ quick: placeCommand(quick, id, place) }),
              onArrange,
            )}
          />
        </>
      )}
    </PopoverButton>
  );
}

/** サイドメニューの「＋」。並びの終わりに、パネルかコマンドを足す。 */
export function SideAdd({ onArrange }: { onArrange: () => void }) {
  const { side } = useUiPrefs();
  const panels = new Set<string>(SIDE_PANELS.map((p) => p.id));
  const unused = SIDE_ITEMS.filter((c) => !side.includes(c.id)).map((c) =>
    panels.has(c.id) ? { ...c, text: tr("addCommand.unusedText", { text: c.text }) } : c,
  );
  return (
    <PopoverButton
      icon={Plus}
      text={tr("common.add")}
      label={tr("addCommand.sideAddLabel")}
      tip={tr("addCommand.sideAddTip")}
    >
      {(close) => (
        <MenuItems
          close={close}
          items={choices(unused, (id) => updateUiPrefs({ side: [...side, id] }), onArrange)}
        />
      )}
    </PopoverButton>
  );
}
