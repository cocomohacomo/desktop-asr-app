// プレビューのページ（`pnpm build:preview`）だけに出す、Mock のシナリオの切り替え。
// ページの URL にはクエリを渡せないため、#シナリオ名 で選び、選び直すと読み込み直す。
import { scenarioFromUrl } from "../backend/index.ts";
import { SCENARIO_NAMES } from "../backend/mock/scenarios.ts";

const LABELS: Record<(typeof SCENARIO_NAMES)[number], string> = {
  idle: "起動直後",
  editing: "編集中",
  suggestions: "修正候補あり",
  recording: "録音中",
  playback: "再生中",
  home: "ホーム",
  saveFailed: "保存失敗",
  leftovers: "前回の残り",
  batch: "バッチ処理",
  rerecognition: "再認識中",
  gaps: "文字の無い所",
  recoveries: "復旧の一覧",
  readOnly: "読み取り専用",
};

export function ScenarioSwitcher() {
  return (
    <label
      style={{
        position: "fixed",
        left: 8,
        bottom: 8,
        zIndex: 10000,
        display: "flex",
        gap: 6,
        alignItems: "center",
        padding: "4px 8px",
        borderRadius: 6,
        background: "rgba(20,24,28,0.85)",
        color: "#fff",
        font: "12px/1.4 system-ui, sans-serif",
      }}
    >
      プレビュー
      <select
        aria-label="プレビューの状態"
        value={scenarioFromUrl()}
        onChange={(e) => {
          window.location.hash = e.target.value;
          window.location.reload();
        }}
        style={{ font: "inherit" }}
      >
        {SCENARIO_NAMES.map((name) => (
          <option key={name} value={name}>
            {LABELS[name]}
          </option>
        ))}
      </select>
    </label>
  );
}
