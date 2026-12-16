/** 設定のパネルで詳細まで見せるか（§16.20.3 の基本・詳細の 2 層）。この PC に保存する。 */
const KEY = "desktop-asr.settingsDetail";

export function loadSettingsDetail(
  storage: Pick<Storage, "getItem"> | null = safeStorage(),
): boolean {
  try {
    return storage?.getItem(KEY) === "1";
  } catch {
    return false;
  }
}

export function saveSettingsDetail(
  value: boolean,
  storage: Pick<Storage, "setItem"> | null = safeStorage(),
) {
  try {
    storage?.setItem(KEY, value ? "1" : "0");
  } catch {
    // 保存できないときは、この起動の間だけ効く。
  }
}

function safeStorage(): Storage | null {
  try {
    return typeof localStorage === "undefined" ? null : localStorage;
  } catch {
    return null;
  }
}
