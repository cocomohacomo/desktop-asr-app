// 切り取った音声のある文書の保存（ADR-0003 §7.3）。保存先と、保存の終わりの見分け方。
import type { StatusView } from "@desktop-asr/contract";
import type { TrimSavePurpose } from "../components/TrimSaveDialog.tsx";

/** Windows のパスは、大文字と小文字・区切りの向きが違っても同じファイルを指す。 */
function comparablePath(path: string): string {
  const plain = path.replace(/^\\\\\?\\(UNC\\)?/i, (_, unc) => (unc ? "\\\\" : ""));
  return /^([a-z]:|\\\\)/i.test(plain) ? plain.replace(/[\\/]+/g, "/").toLowerCase() : plain;
}

export function samePath(a: string, b: string): boolean {
  return comparablePath(a) === comparablePath(b);
}

/**
 * 「名前を付けて保存」の保存先。やめたら null。
 * 開いている文書のファイルそのものを選んだら上書きになり、切り取る前の音声が残らないので、改めて確かめる。
 */
export async function chooseSaveAsPath(deps: {
  currentPath: string | null | undefined;
  confirmTrim: (purpose: TrimSavePurpose) => Promise<boolean>;
  askPath: () => Promise<string | null>;
}): Promise<string | null> {
  if (!(await deps.confirmTrim("saveAs"))) return null;
  const path = await deps.askPath();
  if (!path) return null;
  const overwrites = !!deps.currentPath && samePath(path, deps.currentPath);
  return !overwrites || (await deps.confirmTrim("save")) ? path : null;
}

/** 今回の保存が失敗したか。`before` は保存を頼む前の状態（前回の失敗が残っていることがある）。 */
export function saveFailedSince(status: StatusView | null, before: StatusView | null): boolean {
  return status !== before && status?.save.state === "failed";
}

/** 切り取りの保存の結果。まだ終わっていなければ null。 */
export function trimSaveResult(
  trimmed: boolean,
  status: StatusView | null,
  before: StatusView | null,
): boolean | null {
  if (!trimmed) return true;
  return saveFailedSince(status, before) ? false : null;
}
