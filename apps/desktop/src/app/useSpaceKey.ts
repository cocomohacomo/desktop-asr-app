import { useEffect, useRef, type RefObject } from "react";
import { hostOf } from "./bodyCaret.ts";
import { selectionPoints, type BodySelection } from "./documentSelection.ts";
import { isTypingTarget, type Bindings } from "./keyboardShortcuts.ts";
import { POPUPS } from "./useCaretKeeper.ts";
import { MODIFIERS, SpaceKey, isUnknownKey, usesSpace } from "./spaceKey.ts";

/** 日本語入力が入れる空白を、Space を離した後も止める時間（ミリ秒）。 */
const LATE_INPUT_MS = 150;

/** Space を押している間の印（`<html data-space-held>`）が変わった。 */
export const SPACE_HELD_EVENT = "spaceheldchange";
/** これより長く押したら印を付ける（単押しでキーの表示をちらつかせない）。 */
const MARK_MS = 250;

const BLANK = /^\s+$/;

/** 本文の発話か、入力欄・ダイアログ・メニュー以外の所。 */
function usableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof Element)) return true;
  // キーの割り当てを受けている所（設定）は、Space も自分で読む。
  if (target.closest(POPUPS) || target.closest("[data-key-capture]")) return false;
  return Boolean(hostOf(target)) || !isTypingTarget(target);
}

/**
 * Space で再生を操作する（単押しと `Space+…`）。
 *
 * Space を押している間は、フォーカスを発話から本文の枠へ移す。発話にあると、日本語入力がオンのとき、
 * 組み合わせのキーで変換が始まるため（変換の始まりはアプリから止められない）。離したら元へ戻す。
 */
export function useSpaceKey({
  bindings,
  onCombo,
  onRelease,
  restore,
  heldRef,
}: {
  bindings: Bindings;
  /** `Space` か `Space+…`。 */
  onCombo: (combo: string, repeat: boolean) => void;
  /** Space と、組み合わせたキーを離した。 */
  onRelease: () => void;
  /** 本文の選択を戻す。 */
  restore: (selection: BodySelection) => void;
  /** Space の操作の途中（この間に入る空白は、本文の入力として扱わない）。 */
  heldRef: RefObject<boolean>;
}) {
  const latest = useRef({ bindings, onCombo, onRelease, restore });
  latest.current = { bindings, onCombo, onRelease, restore };

  useEffect(() => {
    const space = new SpaceKey();
    let parked: { body: HTMLElement; selection: BodySelection | null } | null = null;
    let release = 0;
    let marking = 0;
    /** 直前の keydown が、日本語入力が受けたキー名の無いもの（変換中・修飾キー付きを除く）。 */
    let unknown: { at: number; shifted: boolean } | null = null;
    /** 押している修飾キー。キー名の無い keydown には、修飾キーの印も付かない。 */
    const modifiers = new Set<string>();
    /** 空白が本文に入る前に止めた。 */
    let blocked = false;

    const mark = (on: boolean) => {
      window.clearTimeout(marking);
      const change = () => {
        document.documentElement.toggleAttribute("data-space-held", on);
        document.dispatchEvent(new Event(SPACE_HELD_EVENT));
      };
      if (on) marking = window.setTimeout(change, MARK_MS);
      else if (document.documentElement.hasAttribute("data-space-held")) change();
    };

    const park = () => {
      const host = hostOf(document.activeElement);
      const body = host?.closest<HTMLElement>("[data-transcript-body]");
      if (!host?.isContentEditable || !body) return;
      parked = { body, selection: selectionPoints() };
      body.focus({ preventScroll: true });
    };
    const unpark = () => {
      if (!parked) return;
      const from = parked;
      parked = null;
      // 操作でほかの所へ移っていたら、フォーカスを奪わない。
      if (from.selection && document.activeElement === from.body) {
        latest.current.restore(from.selection);
      }
    };
    const setHeld = (held: boolean) => {
      window.clearTimeout(release);
      mark(held);
      if (held) heldRef.current = true;
      else release = window.setTimeout(() => (heldRef.current = false), LATE_INPUT_MS);
    };
    /** 本文のキャレットに空白を入れる（Shift+Space）。 */
    const insertBlank = () => {
      const active = document.activeElement;
      if (!(active instanceof HTMLElement) || !active.isContentEditable) return;
      const held = heldRef.current;
      heldRef.current = false;
      document.execCommand("insertText", false, " ");
      heldRef.current = held;
    };
    const letGo = () => {
      setHeld(false);
      unpark();
      latest.current.onRelease();
    };
    const stop = (event: Event) => {
      event.preventDefault();
      event.stopImmediatePropagation();
    };

    const onKeyDown = (event: KeyboardEvent) => {
      if (MODIFIERS.has(event.key)) modifiers.add(event.key);
      const usable = usableTarget(event.target) && usesSpace(latest.current.bindings);
      // 離したことが届かなかった修飾キーは、印の付くキーが来たときに忘れる。
      const modified = event.ctrlKey || event.metaKey || event.altKey || event.shiftKey;
      if (!modified && !isUnknownKey(event) && !MODIFIERS.has(event.key)) modifiers.clear();
      blocked = false;
      const shifted = modifiers.has("Shift");
      unknown =
        isUnknownKey(event) &&
        usable &&
        !modified &&
        modifiers.size === Number(shifted) &&
        !event.isComposing &&
        !space.active
          ? { at: event.timeStamp, shifted }
          : null;
      const result = space.keyDown(event, usable);
      if (result.type === "pass") {
        // 離したことが届かないまま次のキーが来た: 打つ前にキャレットを戻す。
        if (!space.active) unpark();
        return;
      }
      if (result.type === "blank") {
        letGo();
        insertBlank();
        return;
      }
      stop(event);
      if (result.type === "hold") {
        setHeld(true);
        // Shift+Space は空白にもなるので、キャレットを発話に置いたままにする。
        if (!result.shifted) park();
      } else if (result.type === "combo") {
        latest.current.onCombo(result.combo, result.repeat);
      }
    };
    const onKeyUp = (event: KeyboardEvent) => {
      modifiers.delete(event.key);
      const result = space.keyUp(event);
      if (result.type === "pass") return;
      stop(event);
      if (!space.active) letGo();
      if (result.type === "blank") insertBlank();
      if (result.type === "combo") latest.current.onCombo(result.combo, false);
    };
    const onLeave = () => {
      modifiers.clear();
      if (!space.active) return;
      space.reset();
      letGo();
    };
    // 前後の発話へ移る操作で発話にフォーカスが入ったら、押している間はまた枠へ移す。
    const onFocusIn = () => {
      if (space.active) window.setTimeout(() => space.active && park(), 0);
    };
    // 日本語入力は、keydown を止めても空白を入れることがある。
    const onBeforeInput = (event: InputEvent) => {
      const asked = unknown;
      unknown = null;
      if (!event.data || !BLANK.test(event.data)) return;
      if (asked && space.imeBlank(asked.at, asked.shifted).type === "hold") {
        setHeld(true);
        // 日本語入力の処理が終わってから移す。すぐ離したら移さない。
        if (!asked.shifted) window.setTimeout(() => space.active && park(), 0);
      }
      if (!heldRef.current) return;
      stop(event);
      blocked = event.defaultPrevented;
    };
    const onCompositionEnd = (event: CompositionEvent) => {
      const inserted = !blocked;
      blocked = false;
      if (!inserted || !heldRef.current || !event.data || !BLANK.test(event.data)) return;
      if (!hostOf(event.target as Node)) return;
      window.getSelection()?.modify("extend", "backward", "character");
      document.execCommand("delete");
    };

    window.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("keyup", onKeyUp, true);
    window.addEventListener("blur", onLeave);
    window.addEventListener("focusin", onFocusIn);
    window.addEventListener("beforeinput", onBeforeInput, true);
    window.addEventListener("compositionend", onCompositionEnd, true);
    return () => {
      window.clearTimeout(release);
      mark(false);
      window.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("keyup", onKeyUp, true);
      window.removeEventListener("blur", onLeave);
      window.removeEventListener("focusin", onFocusIn);
      window.removeEventListener("beforeinput", onBeforeInput, true);
      window.removeEventListener("compositionend", onCompositionEnd, true);
    };
  }, [heldRef]);
}
