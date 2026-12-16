/** この PC に保存する小さな表示の好み（文字列）。保存できなければ、この起動の間だけ効く。 */
export function loadPref(
  key: string,
  storage: Pick<Storage, "getItem"> | null = safeStorage(),
): string | null {
  try {
    return storage?.getItem(key) ?? null;
  } catch {
    return null;
  }
}

export function savePref(
  key: string,
  value: string,
  storage: Pick<Storage, "setItem"> | null = safeStorage(),
) {
  try {
    storage?.setItem(key, value);
  } catch {
    // 容量・権限で保存できないときは何もしない。
  }
}

function safeStorage(): Storage | null {
  try {
    return typeof localStorage === "undefined" ? null : localStorage;
  } catch {
    return null;
  }
}
