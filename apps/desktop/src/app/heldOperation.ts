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
    try {
      await composed();
    } catch (error) {
      // 本文操作の結果と入力欄の退避を返し、呼び出し側が入力・キャレットを復元できるようにする。
      console.error("入力変換の完了待ちに失敗しました", error);
    }
    return result;
  } finally {
    holding.current = false;
  }
}


/**
 * IME の完了通知を待つ。WebView が compositionend を送らない場合も、
 * 上限時間で待機を解き、呼び出し側に入力欄の退避を続けさせる。
 */
export async function waitForCompositionEnd(
  isComposing: () => boolean,
  wait: () => Promise<void>,
  onTimeout: () => void,
  timeoutMs = 5_000,
): Promise<void> {
  if (!isComposing()) return;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let timedOut = false;
  try {
    await Promise.race([
      wait(),
      new Promise<void>((resolve) => {
        timer = setTimeout(() => {
          timedOut = true;
          resolve();
        }, timeoutMs);
      }),
    ]);
  } finally {
    if (timer !== undefined) clearTimeout(timer);
  }
  if (timedOut) onTimeout();
}
