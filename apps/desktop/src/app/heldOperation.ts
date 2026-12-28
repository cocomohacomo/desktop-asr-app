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
      console.error("変換が終わるのを待てませんでした", error);
    }
    return result;
  } finally {
    holding.current = false;
  }
}

/**
 * 隠し欄の変換の状態と、終わるのを待つ処理。
 *
 * 時間では打ち切らない。長い文の変換や候補選びは何秒もかかり、途中で欄を移すと、打ちかけの読みが
 * そのまま確定してしまう。終わりの知らせ（compositionend）が届かないときは、ほかの出来事
 * （変換でないキー・フォーカスを失う・画面が外れる）で終わったと分かるので、そこで `end` を呼ぶ。
 */
export class Composition {
  private composing = false;
  private waiting: (() => void)[] = [];

  /** 変換している。 */
  get active(): boolean {
    return this.composing;
  }

  start(): void {
    this.composing = true;
  }

  /** 終わった（何度呼んでもよい）。 */
  end(): void {
    this.composing = false;
    for (const resume of this.waiting.splice(0)) resume();
  }

  /** 変換が終わるまで待つ。変換していなければすぐ返る。 */
  ended(): Promise<void> {
    if (!this.composing) return Promise.resolve();
    return new Promise((resolve) => this.waiting.push(resolve));
  }
}

/** 変換に使われなかったキー（変換中のキーは `isComposing` か 229 で届く）。 */
export function plainKey(event: { isComposing: boolean; keyCode: number }): boolean {
  return !event.isComposing && event.keyCode !== 229;
}
