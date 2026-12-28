/**
 * `holding` を立てたまま操作を行い、その間に始まった変換が終わるのも待つ。
 * 操作が例外で終わっても投げず、何も変わらなかったもの（null）として返す。呼び出し側は、
 * 溜めた入力とキャレットを必ず戻せる。
 */
export async function heldOperation<T>(
  holding: { current: boolean },
  op: () => Promise<T | null>,
  composed: () => Promise<void>,
): Promise<T | null> {
  holding.current = true;
  try {
    let result: T | null = null;
    try {
      result = await op();
    } catch (error) {
      console.error("本文の操作に失敗しました", error);
    }
    await composed();
    return result;
  } finally {
    holding.current = false;
  }
}
