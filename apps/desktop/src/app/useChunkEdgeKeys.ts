import { useEffect, useRef } from "react";

type KeyUp = Pick<KeyboardEvent, "key" | "ctrlKey" | "metaKey" | "altKey" | "shiftKey">;

/**
 * 修飾キーを全部離した（修飾キーの無い割り当てなら、そのキーを離した）。
 * 離した修飾キー自身の印は見ない（Linux の WebKit では、離した通知にもまだ付いている）。
 */
export function lettingGo(event: KeyUp): boolean {
  return !(
    (event.ctrlKey && event.key !== "Control") ||
    (event.metaKey && event.key !== "Meta") ||
    (event.altKey && event.key !== "Alt") ||
    (event.shiftKey && event.key !== "Shift")
  );
}

/**
 * チャンクの端を動かす操作を、Space の組み合わせでないキーに割り当てたときの確定と取消。
 * Space のときと同じく、離したら確定、押したまま Esc で取消（Space のときは useSpaceKey が行う）。
 * 返す関数を、キーで端を動かしたときに呼ぶ。
 */
export function useChunkEdgeKeys(actions: { commit: () => void; cancel: () => void }): () => void {
  const latest = useRef(actions);
  latest.current = actions;
  const moving = useRef(false);
  useEffect(() => {
    const finish = (how: "commit" | "cancel") => {
      if (!moving.current) return;
      moving.current = false;
      latest.current[how]();
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || !moving.current) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      finish("cancel");
    };
    const onKeyUp = (event: KeyboardEvent) => {
      if (lettingGo(event)) finish("commit");
    };
    const onBlur = () => finish("commit");
    window.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("keyup", onKeyUp, true);
    window.addEventListener("blur", onBlur);
    return () => {
      window.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("keyup", onKeyUp, true);
      window.removeEventListener("blur", onBlur);
    };
  }, []);
  return () => {
    moving.current = true;
  };
}
