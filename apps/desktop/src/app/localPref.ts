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

/** v3.0 で使わなくなった表示の好み（ペインの幅・波形の表示・左ペインの表示）。 */
export const RETIRED_PREF_KEYS = [
  "desktop-asr.layout",
  "desktop-asr.waveformView",
  "desktop-asr.leftView",
  "desktop-asr.segmentGap",
] as const;

/** 使わなくなった好みを消す（起動時に一度）。 */
export function removeRetiredPrefs(
  storage: Pick<Storage, "removeItem"> | null = safeStorage(),
) {
  for (const key of RETIRED_PREF_KEYS) {
    try {
      storage?.removeItem(key);
    } catch {
      // 消せなくても動きには関わらない。
    }
  }
}
