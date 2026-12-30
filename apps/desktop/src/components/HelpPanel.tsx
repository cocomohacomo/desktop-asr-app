import styles from "./HelpPanel.module.css";
import { useShortcutKeys } from "../app/shortcutHints.tsx";
import { tr } from "../i18n.ts";

/**
 * 使い方と困ったとき（オフラインで読める、アプリに入った説明）。
 * 細かい操作は各画面の説明（i）とキーボードショートカットの一覧にあるので、ここは流れと対処だけ。
 */
export function HelpPanel() {
  const nextKey = useShortcutKeys("nextUnproofed");
  return (
    <div className={styles.help}>
      <section>
        <h3 className={styles.heading}>{tr("helpPanel.text")}</h3>
        <ol className={styles.list}>
          <li>
            <strong>{tr("helpPanel.text2")}</strong>{tr("helpPanel.text3")}<strong>{tr("helpPanel.text4")}</strong>{tr("helpPanel.text5")}
          </li>
          <li>
            {tr("helpPanel.text6")}
          </li>
          <li>
            {tr("helpPanel.text7", { nextKey })}
          </li>
          <li>
            <strong>{tr("helpPanel.text8")}</strong>{tr("helpPanel.text9")}
          </li>
          <li>
            <strong>{tr("helpPanel.text10")}</strong>{tr("helpPanel.text11")}
          </li>
        </ol>
      </section>

      <section>
        <h3 className={styles.heading}>{tr("helpPanel.text12")}</h3>
        <dl className={styles.faq}>
          <div>
            <dt>{tr("helpPanel.text13")}</dt>
            <dd>
              {tr("helpPanel.text14")}
            </dd>
          </div>
          <div>
            <dt>{tr("helpPanel.text15")}</dt>
            <dd>
              {tr("helpPanel.text16")}
            </dd>
          </div>
          <div>
            <dt>{tr("helpPanel.text17")}</dt>
            <dd>
              {tr("helpPanel.text18")}
            </dd>
          </div>
          <div>
            <dt>{tr("helpPanel.text19")}</dt>
            <dd>
              {tr("helpPanel.text20")}
            </dd>
          </div>
          <div>
            <dt>{tr("helpPanel.text21")}</dt>
            <dd>
              {tr("helpPanel.text22")}
            </dd>
          </div>
          <div>
            <dt>{tr("helpPanel.text23")}</dt>
            <dd>
              {tr("helpPanel.text24")}
            </dd>
          </div>
          <div>
            <dt>{tr("helpPanel.text25")}</dt>
            <dd>
              {tr("helpPanel.text26")}
            </dd>
          </div>
        </dl>
      </section>

      <section>
        <h3 className={styles.heading}>{tr("helpPanel.text27")}</h3>
        <ul className={styles.list}>
          <li>{tr("helpPanel.text28")}</li>
          <li>
            {tr("helpPanel.text29")}
          </li>
          <li>{tr("helpPanel.text30")}</li>
        </ul>
      </section>
    </div>
  );
}
