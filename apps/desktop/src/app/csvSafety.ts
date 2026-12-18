/**
 * CSV を表計算ソフトで開くときの数式インジェクション対策。
 * 先頭に空白・制御文字があっても、その後が数式開始文字ならアポストロフィを付けて文字列扱いにする。
 */
export function csvCell(value: string): string {
  const safe = /^[\s\u0000-\u001f]*[=+\-@]/u.test(value) ? `'${value}` : value;
  return /[",\r\n]/.test(safe) ? `"${safe.replaceAll('"', '""')}"` : safe;
}
