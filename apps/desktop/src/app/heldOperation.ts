import { t } from "../locales/index.ts";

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
      console.error(t("heldOperation.editFailed"), error);
    }
    try {
      await composed();
    } catch (error) {
      console.error(t("heldOperation.compositionTimeout"), error);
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
  async ended(): Promise<void> {
    // 終わってすぐ次の変換が始まることがある。
    while (this.composing) await new Promise<void>((resolve) => this.waiting.push(resolve));
  }
}

/** 隠し欄が受けた出来事のうち、変換の扱いに要るもの。値はそのときの欄の中身。 */
export interface ProxyEvents {
  compositionStart: () => void;
  compositionEnd: (value: string) => void;
  keyDown: (event: { isComposing: boolean; keyCode: number }, value: string) => void;
  input: (event: { isComposing: boolean }, value: string) => void;
  blur: (value: string) => void;
}

/**
 * 隠し欄の出来事から、確定した文字を 1 度だけ `commit` へ渡す。
 * 終わりの知らせ・最後の input・キー・フォーカスの移動は、ブラウザと入力ソフトによって順序が違い、
 * 届かないこともある。`commit` は欄を空にするので、後から届いた知らせの値は空になる。
 */
export function proxyEvents(
  composition: Composition,
  deps: {
    /** 操作か名前欄を待っている（文字は欄に溜めておく）。 */
    holding: () => boolean;
    commit: (text: string) => void;
  },
): ProxyEvents {
  const composed = (value: string) => {
    composition.end();
    if (!deps.holding()) deps.commit(value);
  };
  return {
    compositionStart: () => composition.start(),
    compositionEnd: composed,
    keyDown: (event, value) => {
      if (composition.active && plainKey(event)) composed(value);
    },
    input: (event, value) => {
      if (!event.isComposing && !deps.holding()) deps.commit(value);
    },
    // 変換したままほかへ移った: 終わりの知らせより先に届いても、打った文字を捨てない。
    blur: (value) => {
      if (composition.active) composed(value);
    },
  };
}

/** 変換に使われなかったキー（変換中のキーは `isComposing` か 229 で届く）。 */
export function plainKey(event: { isComposing: boolean; keyCode: number }): boolean {
  return !event.isComposing && event.keyCode !== 229;
}
