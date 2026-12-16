import { Button } from "./Button.tsx";
import { SETTINGS_MAP, type SettingTarget } from "../app/settingsMap.ts";
import { InfoTip } from "./InfoTip.tsx";
import styles from "./SettingsMap.module.css";
import ws from "./WorkspaceCards.module.css";

/** 設定の置き場所（UX-17）: どの設定がどの範囲で、どこで変えるか。 */
export function SettingsMap({
  onOpen,
  editorAvailable = true,
}: {
  /** 一覧の行から変える画面へ移る（C2）。同じ画面の中の節はここで移る。 */
  onOpen?: (target: SettingTarget) => void;
  /** 編集画面を開けるか（プロジェクトが開いている）。 */
  editorAvailable?: boolean;
}) {
  const open = (target: SettingTarget) => {
    if (target.kind === "anchor") {
      const element = window.document.getElementById(target.id);
      element?.scrollIntoView({ block: "start" });
      element?.focus({ preventScroll: true });
      return;
    }
    onOpen?.(target);
  };
  const needsEditor = (target: SettingTarget) =>
    target.kind === "asrPane" || target.kind === "editor";
  return (
    <section className={ws.panel} aria-label="設定の置き場所">
      <h2 className={ws.panelTitle}>
        設定の置き場所
        <InfoTip label="範囲の説明">
          「アプリ共通」はすべてのプロジェクト、「プロジェクト」は開いているプロジェクトだけ、「この
          PC」はこの PC だけに効きます。
        </InfoTip>
      </h2>
      <div className={ws.tableWrap}>
        <table className={styles.table}>
          <thead>
            <tr>
              <th scope="col">設定</th>
              <th scope="col">範囲</th>
              <th scope="col">変える場所</th>
              <th scope="col">保存先</th>
              <th scope="col">
                <span className={styles.hidden}>開く</span>
              </th>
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
                <td>
                  {(onOpen || s.target.kind === "anchor") && (
                    <Button
                      disabled={needsEditor(s.target) && !editorAvailable}
                      title={
                        needsEditor(s.target) && !editorAvailable
                          ? "プロジェクトを開くと変えられます"
                          : `${s.where} を開く`
                      }
                      aria-label={`${s.name} を変える場所を開く`}
                      onClick={() => open(s.target)}
                    >
                      開く
                    </Button>
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </section>
  );
}
