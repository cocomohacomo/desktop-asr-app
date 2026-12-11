import { SETTINGS_MAP } from "../app/settingsMap.ts";
import styles from "./SettingsMap.module.css";

/** 設定の置き場所（UX-17）: どの設定がどの範囲で、どこで変えるか。 */
export function SettingsMap() {
  return (
    <section className={styles.panel} aria-label="設定の置き場所">
      <h2 className={styles.heading}>設定の置き場所</h2>
      <p className={styles.note}>
        「アプリ共通」はすべてのプロジェクト、「プロジェクト」は開いているプロジェクトだけ、「この
        PC」はこの PC だけに効きます。
      </p>
      <table className={styles.table}>
        <thead>
          <tr>
            <th scope="col">設定</th>
            <th scope="col">範囲</th>
            <th scope="col">変える場所</th>
            <th scope="col">保存先</th>
          </tr>
        </thead>
        <tbody>
          {SETTINGS_MAP.map((s) => (
            <tr key={s.name}>
              <td>{s.name}</td>
              <td>
                <span className={styles.scope}>{s.scope}</span>
              </td>
              <td>{s.where}</td>
              <td>{s.storedIn}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </section>
  );
}
