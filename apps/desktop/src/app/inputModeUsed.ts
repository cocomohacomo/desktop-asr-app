import { t } from "../locales/index.ts";

/** ライブラリが直近の認識で選んだ入力の扱い（`input_mode_used`, A3）の表示名。 */
const LABELS: Record<string, string> = {
  mix: t("inputModeUsed.labelsMix"),
  separate: t("inputModeUsed.labelsSeparate"),
  array: t("inputModeUsed.labelsArray"),
};

/** 表示する文。まだ認識していなければ null。知らない値はそのまま出す。 */
export function inputModeUsedText(
  used: string | null | undefined,
): string | null {
  if (!used) return null;
  return t("inputModeUsed.inputModeUsedText", { labels: LABELS[used] ?? used });
}
