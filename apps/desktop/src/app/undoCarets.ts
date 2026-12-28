import type { SegmentView } from "@desktop-asr/contract";
import type { BodySelection } from "./documentSelection.ts";

type Seg = Pick<SegmentView, "id" | "text" | "start" | "end">;

/** 操作の前の文書と、そのときの選択。 */
export interface UndoCaret {
  segments: readonly Seg[];
  selection: BodySelection;
}

const LIMIT = 50;

/** 境界の移動・再認識の前の選択を覚える。元に戻したら、操作の前の選択に戻すため。 */
export function rememberCaret(carets: UndoCaret[], caret: UndoCaret): void {
  carets.push(caret);
  if (carets.length > LIMIT) carets.shift();
}

/** 元に戻した文書が、覚えた操作の前と同じなら、そのときの選択を取り出す。 */
export function takeCaret(carets: UndoCaret[], segments: readonly Seg[]): BodySelection | null {
  const index = carets.findLastIndex((caret) => sameSegments(caret.segments, segments));
  return index < 0 ? null : carets.splice(index)[0]!.selection;
}

const sameSegments = (a: readonly Seg[], b: readonly Seg[]) =>
  a.length === b.length &&
  a.every((s, i) => {
    const t = b[i]!;
    return s === t || (s.id === t.id && s.text === t.text && s.start === t.start && s.end === t.end);
  });
