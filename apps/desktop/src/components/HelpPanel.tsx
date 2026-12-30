import { t } from "../locales/index.ts";
import { useShortcutKeys } from "../app/shortcutHints.tsx";
import styles from "./HelpPanel.module.css";

/**
 * 使い方と困ったとき（オフラインで読める、アプリに入った説明）。
 * 細かい操作は各画面の説明（i）とキーボードショートカットの一覧にあるので、ここは流れと対処だけ。
 */
export function HelpPanel() {
  const nextKey = useShortcutKeys("nextUnproofed");
  return (
    <div className={styles.help}>
      <section>
        <h3 className={styles.heading}>{t("helpPanel.flowTitle")}</h3>
        <ol className={styles.list}>
          <li>
            <strong>{t("helpPanel.flowImport")}</strong>{t("helpPanel.flowOr")}<strong>{t("helpPanel.flowRecord")}</strong>{t("helpPanel.flowRecordRest")}
          </li>
          <li>
            {t("helpPanel.flowTranscribe")}
          </li>
          <li>
            {t("helpPanel.flowEdit", { nextKey })}
          </li>
          <li>
            <strong>{t("helpPanel.flowSave")}</strong>{t("helpPanel.flowSaveRest")}
          </li>
          <li>
            <strong>{t("helpPanel.flowExport")}</strong>{t("helpPanel.flowExportRest")}
          </li>
        </ol>
      </section>

      <section>
        <h3 className={styles.heading}>{t("helpPanel.troubleTitle")}</h3>
        <dl className={styles.faq}>
          <div>
            <dt>{t("helpPanel.asrTrouble")}</dt>
            <dd>
              {t("helpPanel.asrTroubleBody")}
            </dd>
          </div>
          <div>
            <dt>{t("helpPanel.micTrouble")}</dt>
            <dd>
              {t("helpPanel.micTroubleBody")}
            </dd>
          </div>
          <div>
            <dt>{t("helpPanel.crashTrouble")}</dt>
            <dd>
              {t("helpPanel.crashTroubleBody")}
            </dd>
          </div>
          <div>
            <dt>{t("helpPanel.saveTrouble")}</dt>
            <dd>
              {t("helpPanel.saveTroubleBody")}
            </dd>
          </div>
          <div>
            <dt>{t("helpPanel.sizeTrouble")}</dt>
            <dd>
              {t("helpPanel.sizeTroubleBody")}
            </dd>
          </div>
          <div>
            <dt>{t("helpPanel.dataWhere")}</dt>
            <dd>
              {t("helpPanel.dataWhereBody")}
            </dd>
          </div>
          <div>
            <dt>{t("helpPanel.privacy")}</dt>
            <dd>
              {t("helpPanel.privacyBody")}
            </dd>
          </div>
        </dl>
      </section>

      <section>
        <h3 className={styles.heading}>{t("helpPanel.performanceTitle")}</h3>
        <ul className={styles.list}>
          <li>{t("helpPanel.performanceSystem")}</li>
          <li>
            {t("helpPanel.performanceSpeed")}
          </li>
          <li>{t("helpPanel.performanceLength")}</li>
        </ul>
      </section>
    </div>
  );
}
