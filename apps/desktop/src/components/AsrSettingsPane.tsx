import styles from "./AsrSettingsPane.module.css";

interface SettingRow {
  label: string;
  scope: string;
}

const BASIC: SettingRow[] = [
  { label: "認識モード", scope: "共通既定 · auto" },
  { label: "主言語", scope: "共通既定 · 日本語" },
  { label: "正文化", scope: "共通既定 · オン · 次回認識から · available" },
  { label: "英語モデル", scope: "共通既定 · オフ · オンデマンド · 次の認識から" },
  { label: "話者識別", scope: "プロジェクト上書き · オン" },
  { label: "追加辞書", scope: "プロジェクト参照" },
];

/** Right / AsrSettings（APP-15 の静的スケルトン。設定イベント接続は後続）。 */
export function AsrSettingsPane() {
  return (
    <aside className={styles.pane} aria-label="ASR設定">
      <div className={styles.header}>ASR 設定</div>
      <div className={styles.body}>
        {BASIC.map((row) => (
          <div key={row.label} className={styles.row}>
            <span className={styles.label}>{row.label}</span>
            <span className={styles.scope}>{row.scope}</span>
          </div>
        ))}
        <p className={styles.note}>
          値 / スコープ / 反映時期 / FeatureState の4点表示。設定変更は
          AsrSettingsChanged 接続後に操作可能。
        </p>
      </div>
    </aside>
  );
}
