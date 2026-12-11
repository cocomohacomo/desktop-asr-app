/** ライブラリが直近の認識で選んだ入力の扱い（`input_mode_used`, A3）の表示名。 */
const LABELS: Record<string, string> = {
  mix: "まとめて認識（mix）",
  separate: "チャンネル別（separate）",
  array: "マイクアレイ（array）",
};

/** 表示する文。まだ認識していなければ null。知らない値はそのまま出す。 */
export function inputModeUsedText(
  used: string | null | undefined,
): string | null {
  if (!used) return null;
  return `直近の認識で使われた扱い: ${LABELS[used] ?? used}`;
}
