import { Children, isValidElement, type ReactNode } from "react";

/** 全角・半角、大文字・小文字、カタカナ・ひらがなの違いをならす。 */
function fold(text: string): string {
  return text
    .normalize("NFKC")
    .toLowerCase()
    .replace(/[\u30a1-\u30f6]/g, (c) => String.fromCharCode(c.charCodeAt(0) - 0x60));
}

/** 打った文字を、空白で区切った語にする。 */
export function searchWords(query: string): string[] {
  return fold(query).split(/\s+/).filter(Boolean);
}

/** すべての語を含むか（語が無ければ、いつも含む）。 */
export function matchesWords(words: readonly string[], text: string): boolean {
  if (words.length === 0) return true;
  const folded = fold(text);
  return words.every((word) => folded.includes(word));
}

/** 表示する中身の文字だけを取り出す（選択肢の名前も含む。部品の中で作る文字は含まない）。 */
export function nodeText(node: ReactNode): string {
  return Children.toArray(node)
    .map((child) =>
      isValidElement<{ children?: ReactNode }>(child) ? nodeText(child.props.children) : String(child),
    )
    .join(" ");
}
