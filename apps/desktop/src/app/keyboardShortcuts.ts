import type { KeyBinding } from "@desktop-asr/contract";

/**
 * キーボードショートカット（リリース判定 7 / 16.34.1 / UX-11）。
 *
 * - 変更できる操作（`SHORTCUT_ACTIONS`）と、文脈で決まる固定の操作（`FIXED_SHORTCUTS`）に分ける。
 * - 変更はコアに `SetKeyBindings` で送り、既定から変えた操作だけを保存する。
 * - OS 標準の操作（コピー・貼り付けなど）と、文字入力を妨げるキー（修飾なしの文字）は割り当てない。
 */

export type ShortcutAction =
  | "save"
  | "undo"
  | "redo"
  | "home"
  | "loopFromCaret"
  | "playFromCaret"
  | "togglePlayback"
  | "cyclePlaybackMode"
  | "seekBack"
  | "seekForward"
  | "setLoopA"
  | "setLoopB"
  | "prevSegmentPlay"
  | "nextSegmentPlay"
  | "chunkStartEarlier"
  | "chunkStartLater"
  | "chunkEndEarlier"
  | "chunkEndLater"
  | "startRecognition"
  | "reRecognizeSelection"
  | "renameSpeaker"
  | "commandMenu"
  | "nextReview"
  | "prevReview"
  | "focusBoundary"
  | "findInText"
  | "findNext"
  | "findPrev"
  | "searchHistory"
  | "openSettings"
  | "shortcutList"
  | "toggleProofread"
  | "nextUnproofed"
  | "prevUnproofed"
  | "editNote"
  | "replaceInText"
  | "copyAll"
  | "slowPlayback"
  | "slower"
  | "faster"
  | "volumeUp"
  | "volumeDown"
  | "toggleTheme"
  | "focusMode";

export type ShortcutCategory =
  | "ファイル"
  | "編集"
  | "話者"
  | "再生・認識"
  | "検索"
  | "表示";

export interface ShortcutDefinition {
  action: ShortcutAction;
  label: string;
  category: ShortcutCategory;
  defaults: readonly string[];
}

export const SHORTCUT_ACTIONS: readonly ShortcutDefinition[] = [
  { action: "save", label: "保存", category: "ファイル", defaults: ["Ctrl+S"] },
  {
    action: "home",
    label: "ワークスペース",
    category: "ファイル",
    defaults: ["Ctrl+O"],
  },
  { action: "undo", label: "元に戻す", category: "編集", defaults: ["Ctrl+Z"] },
  {
    action: "redo",
    label: "やり直す",
    category: "編集",
    defaults: ["Ctrl+Y", "Ctrl+Shift+Z"],
  },
  {
    action: "commandMenu",
    label: "コマンドメニュー（提案・話者・発話の操作・再生）",
    category: "編集",
    defaults: ["Ctrl+Space"],
  },
  {
    action: "nextReview",
    label: "次の要確認箇所",
    category: "編集",
    defaults: ["F8"],
  },
  {
    action: "prevReview",
    label: "前の要確認箇所",
    category: "編集",
    defaults: ["Shift+F8"],
  },
  {
    action: "toggleProofread",
    label: "発話を校正済みにして次の未校正へ（校正済みなら外す）",
    category: "編集",
    defaults: ["Ctrl+Enter"],
  },
  {
    action: "nextUnproofed",
    label: "次の未校正の発話",
    category: "編集",
    defaults: ["Ctrl+F8"],
  },
  {
    action: "prevUnproofed",
    label: "前の未校正の発話",
    category: "編集",
    defaults: ["Ctrl+Shift+F8"],
  },
  {
    action: "editNote",
    label: "見出し・メモを付ける",
    category: "編集",
    defaults: ["Alt+N"],
  },
  {
    action: "copyAll",
    label: "全文をコピー（内容は設定のコピーと書き出し）",
    category: "編集",
    defaults: ["Ctrl+Shift+C"],
  },
  {
    action: "renameSpeaker",
    label: "段落の話者名を直す（名前欄）",
    category: "話者",
    defaults: ["F2"],
  },
  {
    action: "loopFromCaret",
    label: "カーソル位置の音から発話をくり返し再生 / 停止",
    category: "再生・認識",
    defaults: ["Space"],
  },
  {
    action: "playFromCaret",
    label: "カーソル位置の音から続けて再生（くり返さない）/ 停止",
    category: "再生・認識",
    defaults: ["Space+Enter"],
  },
  {
    action: "togglePlayback",
    label: "止めた所から再開 / 一時停止（再開は少し戻す）",
    category: "再生・認識",
    defaults: ["Space+P", "Alt+P"],
  },
  {
    action: "cyclePlaybackMode",
    label: "ループを切り替え（なし → 発話 → A-B）",
    category: "再生・認識",
    defaults: ["Space+L", "Alt+L"],
  },
  {
    action: "seekBack",
    label: "3 秒戻る",
    category: "再生・認識",
    defaults: ["Space+←", "Ctrl+["],
  },
  {
    action: "seekForward",
    label: "3 秒進む",
    category: "再生・認識",
    defaults: ["Space+→", "Ctrl+]"],
  },
  {
    action: "setLoopA",
    label: "A-B ループの A を今の位置に置く",
    category: "再生・認識",
    defaults: ["Space+[", "Alt+["],
  },
  {
    action: "setLoopB",
    label: "A-B ループの B を今の位置に置く",
    category: "再生・認識",
    defaults: ["Space+]", "Alt+]"],
  },
  {
    action: "prevSegmentPlay",
    label: "前の発話へ移って再生",
    category: "再生・認識",
    defaults: ["Alt+↑"],
  },
  {
    action: "nextSegmentPlay",
    label: "次の発話へ移って再生",
    category: "再生・認識",
    defaults: ["Alt+↓"],
  },
  {
    action: "chunkStartEarlier",
    label: "チャンクの開始を前へ動かして再認識",
    category: "再生・認識",
    defaults: ["Shift+Space+↑"],
  },
  {
    action: "chunkStartLater",
    label: "チャンクの開始を後ろへ動かして再認識",
    category: "再生・認識",
    defaults: ["Shift+Space+↓"],
  },
  {
    action: "chunkEndEarlier",
    label: "チャンクの終了を前へ動かして再認識",
    category: "再生・認識",
    defaults: ["Space+↑"],
  },
  {
    action: "chunkEndLater",
    label: "チャンクの終了を後ろへ動かして再認識",
    category: "再生・認識",
    defaults: ["Space+↓"],
  },
  {
    action: "slowPlayback",
    label: "聞き直しの速さに切り替え / 1.0× に戻す",
    category: "再生・認識",
    defaults: ["Space+/", "Ctrl+Shift+Space"],
  },
  {
    action: "slower",
    label: "再生を 0.1 倍遅くする",
    category: "再生・認識",
    defaults: ["Space+,"],
  },
  {
    action: "faster",
    label: "再生を 0.1 倍速くする",
    category: "再生・認識",
    defaults: ["Space+."],
  },
  {
    action: "volumeUp",
    label: "音量を 5% 上げる",
    category: "再生・認識",
    defaults: ["Space+PageUp"],
  },
  {
    action: "volumeDown",
    label: "音量を 5% 下げる",
    category: "再生・認識",
    defaults: ["Space+PageDown"],
  },
  {
    action: "focusBoundary",
    label: "境界を調整（近くのチャンク境界を選ぶ）",
    category: "再生・認識",
    defaults: ["Alt+B"],
  },
  {
    action: "reRecognizeSelection",
    label: "選んだ文字を再認識（複数のチャンクなら1つに結合）",
    category: "再生・認識",
    defaults: ["Alt+R"],
  },
  {
    action: "startRecognition",
    label: "文字起こし開始",
    category: "再生・認識",
    defaults: ["Ctrl+Shift+R"],
  },
  {
    action: "findInText",
    label: "本文内を検索",
    category: "検索",
    defaults: ["Ctrl+F"],
  },
  {
    action: "replaceInText",
    label: "本文内を置換",
    category: "検索",
    defaults: ["Ctrl+H"],
  },
  { action: "findNext", label: "次を検索", category: "検索", defaults: ["F3"] },
  {
    action: "findPrev",
    label: "前を検索",
    category: "検索",
    defaults: ["Shift+F3"],
  },
  {
    action: "searchHistory",
    label: "検索の一致を一覧",
    category: "検索",
    defaults: ["Ctrl+Shift+F"],
  },
  {
    action: "openSettings",
    label: "設定",
    category: "表示",
    defaults: ["Ctrl+,"],
  },
  {
    action: "shortcutList",
    label: "ショートカット一覧",
    category: "表示",
    defaults: ["Ctrl+/"],
  },
  {
    action: "toggleTheme",
    label: "ライト / ダークを切り替え",
    category: "表示",
    defaults: ["Ctrl+Shift+L"],
  },
  {
    action: "focusMode",
    label: "集中モード（本文だけにする）",
    category: "表示",
    defaults: ["Ctrl+Shift+M"],
  },
];

/** 文脈で決まる固定のキー（変更できない。OS 標準・編集の基本操作）。 */
export const FIXED_SHORTCUTS: readonly {
  keys: string;
  label: string;
  category: ShortcutCategory;
}[] = [
  { keys: "クリック（本文）", label: "キャレットを置く", category: "編集" },
  { keys: "Enter（本文）", label: "改段落（話者はそのまま。入力は自動で確定）", category: "編集" },
  {
    keys: "Esc",
    label: "発話をまたぐ選択を解除 / メニュー・検索バーを閉じる（入力は消えない）",
    category: "編集",
  },
  {
    keys: "Shift+Enter（本文・範囲なし）",
    label: "改段落して後ろを別の話者にする（名前欄で Esc なら取り消し）",
    category: "編集",
  },
  {
    keys: "Shift+Enter（範囲選択）",
    label: "選択範囲のチャンクと発話を結合",
    category: "編集",
  },
  { keys: "Shift+↑↓（本文）", label: "文字範囲選択（発話をまたいで伸ばせる）", category: "編集" },
  { keys: "Ctrl+A（本文）", label: "本文の全文を選択", category: "編集" },
  {
    keys: "Backspace（段落の先頭）/ Delete（末尾）",
    label: "前後の段落とつなげる（話者は前側）",
    category: "編集",
  },
  {
    keys: "↑↓ / Enter / Tab / Esc（名前欄）",
    label: "候補を選ぶ / 確定 / 候補で補って確定 / 取消",
    category: "話者",
  },
  {
    keys: "Alt+1〜Alt+9 / Alt+0",
    label: "話者メニュー（Alt+S）の n 番目の話者を割り当て / 未割当にする",
    category: "話者",
  },
  {
    keys: "↑↓ / ドラッグ（境界）",
    label: "境界を動かす（Shift+↑↓ で 10 ms ずつ）",
    category: "再生・認識",
  },
  {
    keys: "←→ / Tab（境界）",
    label: "隣の境界へ（Shift+←→ でチャンク境界だけ）",
    category: "再生・認識",
  },
  {
    keys: "Enter / Esc（境界）",
    label: "確定して前後を再認識 / 取消（もう一度で本文へ）",
    category: "再生・認識",
  },
  { keys: "Shift+Space（本文）", label: "空白を入力する", category: "編集" },
  { keys: "Tab", label: "フォーカス移動", category: "表示" },
  {
    keys: "Ctrl+ホイール / Ctrl+= / Ctrl+- / Ctrl+0",
    label: "タイムラインの拡大 / 縮小 / 元に戻す",
    category: "表示",
  },
];

/** OS・ブラウザの標準操作として残すキー。 */
const RESERVED: Record<string, string> = {
  "ctrl+c": "コピー",
  "ctrl+v": "貼り付け",
  "ctrl+x": "切り取り",
  "ctrl+a": "すべて選択",
  "ctrl+p": "印刷",
  "ctrl+w": "ウィンドウを閉じる",
  "ctrl+q": "終了",
  "alt+f4": "ウィンドウを閉じる",
  "alt+tab": "ウィンドウの切り替え",
  enter: "改段落",
  escape: "取り消し",
  tab: "フォーカス移動",
  "shift+tab": "フォーカス移動",
};

export type Bindings = Record<ShortcutAction, string[]>;

type KeyEventLike = Pick<
  KeyboardEvent,
  "key" | "ctrlKey" | "metaKey" | "shiftKey" | "altKey"
> & { code?: string };

const KEY_NAMES: Record<string, string> = {
  " ": "Space",
  arrowup: "↑",
  arrowdown: "↓",
  arrowleft: "←",
  arrowright: "→",
  escape: "Escape",
  enter: "Enter",
  tab: "Tab",
  backspace: "Backspace",
  delete: "Delete",
  home: "Home",
  end: "End",
  pageup: "PageUp",
  pagedown: "PageDown",
};

/** キー操作の表記（`Ctrl+Shift+R` など）。修飾キーだけのときは `null`。Mac の ⌘ は Ctrl と同じ扱い。 */
export function comboFromEvent(event: KeyEventLike): string | null {
  const raw = event.key;
  if (
    [
      "Control",
      "Shift",
      "Alt",
      "Meta",
      "OS",
      "Process",
      "Dead",
      "Unidentified",
    ].includes(raw)
  ) {
    return null;
  }
  // Alt+文字は配列や OS で別の文字になる（Mac の Option など）ので、物理キーで読む。
  const physical =
    event.altKey && event.code
      ? /^Key([A-Z])$/.exec(event.code)?.[1] ??
        /^Digit([0-9])$/.exec(event.code)?.[1]
      : undefined;
  const lower = raw.toLowerCase();
  const name =
    physical ??
    KEY_NAMES[lower] ??
    (raw.length === 1 ? raw.toUpperCase() : raw);
  const parts: string[] = [];
  if (event.ctrlKey || event.metaKey) parts.push("Ctrl");
  if (event.altKey) parts.push("Alt");
  if (event.shiftKey) parts.push("Shift");
  parts.push(name);
  return parts.join("+");
}

const norm = (combo: string) => combo.trim().toLowerCase();

/** 既定に、保存した変更を重ねる。知らない操作の変更は無視する。 */
export function resolveBindings(
  overrides: readonly KeyBinding[] = [],
): Bindings {
  const out = {} as Bindings;
  for (const def of SHORTCUT_ACTIONS) out[def.action] = [...def.defaults];
  for (const o of overrides) {
    if (o.action in out) out[o.action as ShortcutAction] = [...o.keys];
  }
  return out;
}

/** 既定と違う操作だけを、保存する形にする。 */
export function overridesFrom(bindings: Bindings): KeyBinding[] {
  return SHORTCUT_ACTIONS.filter(
    (def) =>
      bindings[def.action].length !== def.defaults.length ||
      bindings[def.action].some(
        (k, i) => norm(k) !== norm(def.defaults[i] ?? ""),
      ),
  ).map((def) => ({ action: def.action, keys: [...bindings[def.action]] }));
}

/**
 * キーを `action` に割り当てられない理由（無ければ `null`）。OS 標準・文字入力・他の操作との競合を見る。
 */
export function bindingProblem(
  bindings: Bindings,
  action: ShortcutAction,
  combo: string,
): string | null {
  const key = norm(combo);
  const reserved = RESERVED[key];
  if (reserved)
    return `${combo} は OS 標準の「${reserved}」に使うため割り当てられません。`;
  const parts = key.split("+");
  const hasMod =
    parts.includes("ctrl") || parts.includes("alt") || /^(shift\+)?space\+/.test(key);
  const base = parts[parts.length - 1] ?? "";
  if (!hasMod && base.length === 1) {
    return `${combo} は文字の入力に使うため、Ctrl・Alt・Space のどれかと組み合わせてください。`;
  }
  for (const def of SHORTCUT_ACTIONS) {
    if (def.action === action) continue;
    if (bindings[def.action].some((k) => norm(k) === key)) {
      return `${combo} は「${def.label}」に割り当て済みです。`;
    }
  }
  return null;
}

/**
 * グローバルな操作。Space / ペイン固有キーの抑止は呼び出し側で行う。
 * 16.22.5: 本文入力中は文字入力を妨げない。
 */
export function shortcutActionFromEvent(
  event: KeyEventLike,
  bindings: Bindings = resolveBindings(),
): ShortcutAction | "none" {
  return shortcutActionOf(comboFromEvent(event), bindings);
}

/** キーの表記（`Ctrl+S`・`Space+L` など）に割り当てた操作。 */
export function shortcutActionOf(
  combo: string | null,
  bindings: Bindings,
): ShortcutAction | "none" {
  if (!combo) return "none";
  const key = norm(combo);
  for (const def of SHORTCUT_ACTIONS) {
    if (bindings[def.action].some((k) => norm(k) === key)) return def.action;
  }
  return "none";
}

/** 操作の表示用のキー（無ければ「なし」）。 */
export function keysLabel(bindings: Bindings, action: ShortcutAction): string {
  const keys = bindings[action];
  return keys.length === 0 ? "なし" : keys.join(" / ");
}

/** 入力欄・編集中はグローバル Space 等を抑止する。 */
export function isTypingTarget(target: EventTarget | null): boolean {
  if (!target || typeof target !== "object") return false;
  const el = target as {
    tagName?: string;
    isContentEditable?: boolean;
  };
  const tag = el.tagName;
  return (
    tag === "INPUT" ||
    tag === "TEXTAREA" ||
    tag === "SELECT" ||
    Boolean(el.isContentEditable)
  );
}

/**
 * 本文（発話）の上で、未確定の入力が無い。
 * このときの Ctrl+Z / Ctrl+Y はブラウザ標準の取り消しではなく文書の履歴に渡す。
 */
export function isCleanSegmentTarget(target: EventTarget | null): boolean {
  const el = target as { closest?: (s: string) => Element | null } | null;
  if (!el || typeof el.closest !== "function") return false;
  const segment = el.closest("[data-segment]");
  return Boolean(segment && !segment.hasAttribute("data-dirty"));
}

/** 本文で打った文字を、ブラウザの取り消しで戻した直後か（SegmentText が付ける印）。 */
export function isRedoableTarget(target: EventTarget | null): boolean {
  const el = target as { closest?: (s: string) => Element | null } | null;
  return Boolean(el?.closest?.("[data-redoable]"));
}

const BROWSER_KEYS = new Set([
  "f5", "ctrl+f5", "shift+f5", "ctrl+r", "ctrl+shift+r", "ctrl+f", "f3", "shift+f3", "ctrl+g",
  "ctrl+shift+g", "ctrl+p", "ctrl+u", "ctrl+j", "f7", "alt+←", "alt+→",
]);

/** ブラウザの部品が自分の機能に使うキー（読み込み直し・印刷・ページ内検索など）。アプリでは止める。 */
export function isBrowserKey(event: KeyEventLike): boolean {
  const combo = comboFromEvent(event);
  return combo !== null && BROWSER_KEYS.has(norm(combo));
}

/** 押し続けている間、くり返してよい操作。 */
export const REPEATABLE: ReadonlySet<ShortcutAction> = new Set([
  "chunkStartEarlier", "chunkStartLater", "chunkEndEarlier", "chunkEndLater",
  "seekBack", "seekForward", "slower", "faster", "volumeUp", "volumeDown",
]);

/** 入力中でも効かせてよい組み合わせ（Ctrl・Alt 付き、またはファンクションキー）。 */
export function isCommandCombo(event: KeyEventLike): boolean {
  return (
    event.ctrlKey ||
    event.metaKey ||
    event.altKey ||
    /^F([1-9]|1[0-9]|2[0-4])$/.test(event.key)
  );
}

/** Alt+0〜9（話者の割り当て）。数字（0 は未割当）か null。 */
export function speakerDigitFromEvent(event: KeyEventLike): number | null {
  if (!event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) {
    return null;
  }
  const fromCode = event.code ? /^(?:Digit|Numpad)([0-9])$/.exec(event.code)?.[1] : undefined;
  const digit = fromCode ?? (/^[0-9]$/.test(event.key) ? event.key : undefined);
  return digit === undefined ? null : Number(digit);
}
