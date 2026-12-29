import {
  EDITOR_COMMANDS,
  EDITOR_COMMAND_PLACES,
  commandShown,
} from "../app/editorCommands.ts";
import { updateUiPrefs, useUiPrefs } from "../app/uiPrefs.ts";
import styles from "./CommandChooser.module.css";

/** 編集画面に出すボタンの一覧（設定 › 表示）。 */
export function CommandChooser() {
  const { commands } = useUiPrefs();
  return (
    <div className={styles.list}>
      {EDITOR_COMMAND_PLACES.map((group) => (
        <fieldset key={group} className={styles.group}>
          <legend className={styles.legend}>{group}</legend>
          {EDITOR_COMMANDS.filter((c) => c.place === group).map(({ id, text, tip }) => (
            <label key={id} className={styles.item} title={tip}>
              <input
                type="checkbox"
                checked={commandShown(commands, id)}
                onChange={(e) =>
                  updateUiPrefs({ commands: { ...commands, [id]: e.target.checked } })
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
        onClick={() => updateUiPrefs({ commands: {} })}
      >
        はじめの組み合わせに戻す
      </button>
    </div>
  );
}
