import {
  SIDEBAR_COMMANDS,
  SIDEBAR_GROUPS,
  sidebarShows,
} from "../app/sidebarCommands.ts";
import { updateUiPrefs, useUiPrefs } from "../app/uiPrefs.ts";
import styles from "./SidebarCommandList.module.css";

/** 左のサイドバーに出すコマンドの一覧（設定 › 表示と、サイドバーの「コマンドを選ぶ」）。 */
export function SidebarCommandList() {
  const { commands } = useUiPrefs().sidebar;
  return (
    <div className={styles.list}>
      {SIDEBAR_GROUPS.map((group) => (
        <fieldset key={group} className={styles.group}>
          <legend className={styles.legend}>{group}</legend>
          {SIDEBAR_COMMANDS.filter((c) => c.group === group).map(({ id, text, tip }) => (
            <label key={id} className={styles.item} title={tip}>
              <input
                type="checkbox"
                checked={sidebarShows(commands, id)}
                onChange={(e) =>
                  updateUiPrefs({ sidebar: { commands: { ...commands, [id]: e.target.checked } } })
                }
              />
              {text}
            </label>
          ))}
        </fieldset>
      ))}
      <button
        type="button"
        className={styles.reset}
        disabled={Object.keys(commands).length === 0}
        onClick={() => updateUiPrefs({ sidebar: { commands: {} } })}
      >
        はじめの組み合わせに戻す
      </button>
    </div>
  );
}
