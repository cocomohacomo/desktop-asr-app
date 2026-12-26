import { comboFromEvent, type Bindings } from "./keyboardShortcuts.ts";

/**
 * Space を押しながら別のキー（`Space+←` など）と、Space の単押しを見分ける。
 *
 * - 単押しは Space を離したときに決まる。長く押した・別のキーと組み合わせたときは単押しにしない。
 * - 組み合わせのキーを Space より後に離しても、そのくり返しを文字として入力しない。
 */

/** これより長く押したら、単押しとみなさない（ミリ秒）。 */
export const TAP_MS = 500;

export interface SpaceKeyEvent {
  key: string;
  code: string;
  ctrlKey: boolean;
  metaKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
  repeat: boolean;
  isComposing: boolean;
  timeStamp: number;
}

export type SpaceKeyResult =
  /** Space の操作ではない。 */
  | { type: "pass" }
  /** キーを止めるだけ。 */
  | { type: "swallow" }
  /** 押し始めた。 */
  | { type: "hold" }
  /** 操作のキー（`Space` か `Space+…`）。 */
  | { type: "combo"; combo: string; repeat: boolean };

const PASS: SpaceKeyResult = { type: "pass" };
const SWALLOW: SpaceKeyResult = { type: "swallow" };

export const MODIFIERS = new Set(["Shift", "Control", "Alt", "Meta", "OS", "AltGraph", "CapsLock"]);

/** 日本語入力がオンだと key が "Process" になるので、配列で変わらないキーは code でも読む。 */
const BY_CODE: Record<string, string> = {
  Comma: ",",
  Period: ".",
  Slash: "/",
  Enter: "Enter",
  ArrowUp: "ArrowUp",
  ArrowDown: "ArrowDown",
  ArrowLeft: "ArrowLeft",
  ArrowRight: "ArrowRight",
  PageUp: "PageUp",
  PageDown: "PageDown",
};

const isSpace = (event: Pick<SpaceKeyEvent, "key" | "code">) =>
  event.code === "Space" || event.key === " " || event.key === "\u3000";

/** 日本語入力が受けて、どのキーか分からない keydown。 */
export const isUnknownKey = (event: Pick<SpaceKeyEvent, "key" | "code">) =>
  (event.key === "Unidentified" || event.key === "Process") &&
  (event.code === "Unidentified" || event.code === "");

/** Space を押しながら押したキーの表記（`Space+L` など）。読めないキーは null。 */
export function spaceCombo(event: Pick<SpaceKeyEvent, "key" | "code">): string | null {
  const byCode = /^Key([A-Z])$/.exec(event.code)?.[1] ?? BY_CODE[event.code];
  const key = event.key === "Process" ? byCode : event.key.normalize("NFKC");
  if (!key) return null;
  const name = comboFromEvent({
    key,
    ctrlKey: false,
    metaKey: false,
    altKey: false,
    shiftKey: false,
  });
  return name && `Space+${name}`;
}

/** Space を使う割り当てがあるか。無ければ、Space は普通の空白として入る。 */
export function usesSpace(bindings: Bindings): boolean {
  return Object.values(bindings).some((keys) =>
    keys.some((key) => /^space(\+|$)/i.test(key.trim())),
  );
}

export class SpaceKey {
  /** 押し始めた時刻。押していなければ null。 */
  private since: number | null = null;
  private combined = false;
  /** 日本語入力が入れようとした空白から始まった（その後のくり返しに repeat が付かないことがある）。 */
  private fromIme = false;
  /** 組み合わせに使い、まだ離していないキー。 */
  private readonly down = new Set<string>();

  /** Space か、組み合わせたキーをまだ押している。 */
  get active(): boolean {
    return this.since !== null || this.down.size > 0;
  }

  /** `usable`: Space を操作に使ってよい場所（入力欄やダイアログの外）。 */
  keyDown(event: SpaceKeyEvent, usable: boolean): SpaceKeyResult {
    if (this.since === null) {
      if (event.repeat && this.down.has(event.code)) return SWALLOW;
      // 新しく押したキーがあれば、離したことが届かなかったキーは忘れる。
      if (!event.repeat) this.down.clear();
      const modified = event.ctrlKey || event.metaKey || event.altKey || event.shiftKey;
      if (!isSpace(event) || modified || event.isComposing || !usable) return PASS;
      // 押したまま別の窓から戻ったときなどのくり返しでは始めない。
      if (event.repeat) return SWALLOW;
      this.begin(event.timeStamp, false);
      return { type: "hold" };
    }
    if (isSpace(event)) {
      if (event.repeat || this.fromIme) return SWALLOW;
      // 離したことが届かなかった: 押し直しとして数える。
      this.since = event.timeStamp;
      this.combined = false;
      return SWALLOW;
    }
    if (MODIFIERS.has(event.key)) return PASS;
    // どのキーか分からないもの（日本語入力が受けた Space のくり返しなど）は数えない。
    if (isUnknownKey(event)) return SWALLOW;
    this.combined = true;
    if (event.ctrlKey || event.metaKey || event.altKey) return PASS;
    this.down.add(event.code);
    const combo = spaceCombo(event);
    return combo ? { type: "combo", combo, repeat: event.repeat } : SWALLOW;
  }

  /**
   * キー名の無い keydown の後に、日本語入力が空白を入れようとした: Space を押したとみなす。
   * Linux（ibus）では、日本語入力がオンのとき Space の keydown にキー名が付かない。
   */
  imeBlank(timeStamp: number): SpaceKeyResult {
    if (this.since !== null) return SWALLOW;
    this.begin(timeStamp, true);
    return { type: "hold" };
  }

  private begin(at: number, fromIme: boolean): void {
    this.since = at;
    this.combined = false;
    this.fromIme = fromIme;
  }

  keyUp(event: SpaceKeyEvent): SpaceKeyResult {
    if (!isSpace(event)) return this.down.delete(event.code) ? SWALLOW : PASS;
    if (this.since === null) return PASS;
    const tapped = !this.combined && event.timeStamp - this.since < TAP_MS;
    this.since = null;
    return tapped ? { type: "combo", combo: "Space", repeat: false } : SWALLOW;
  }

  /** 別の窓へ移った（離したことが届かない）。 */
  reset(): void {
    this.since = null;
    this.combined = false;
    this.down.clear();
  }
}
