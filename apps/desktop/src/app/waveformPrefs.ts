import { clampWaveformZoom } from "./waveformView.ts";

/** 波形の表示の好み（UX-09）。文字送りの速さと同じく、この PC に保存する（D2）。 */
export interface WaveformPrefs {
  zoom: number;
  perChannel: boolean;
}

export const DEFAULT_WAVEFORM_PREFS: WaveformPrefs = {
  zoom: 1,
  perChannel: false,
};

const KEY = "desktop-asr.waveformView";

/** 保存した表示（壊れた値・無ければ既定）。 */
export function loadWaveformPrefs(
  storage: Pick<Storage, "getItem"> | null = safeStorage(),
): WaveformPrefs {
  try {
    const raw = storage?.getItem(KEY);
    if (!raw) return DEFAULT_WAVEFORM_PREFS;
    const value = JSON.parse(raw) as Partial<WaveformPrefs>;
    return {
      zoom:
        typeof value.zoom === "number" && Number.isFinite(value.zoom)
          ? clampWaveformZoom(value.zoom)
          : DEFAULT_WAVEFORM_PREFS.zoom,
      perChannel: value.perChannel === true,
    };
  } catch {
    return DEFAULT_WAVEFORM_PREFS;
  }
}

export function saveWaveformPrefs(
  prefs: WaveformPrefs,
  storage: Pick<Storage, "setItem"> | null = safeStorage(),
) {
  try {
    storage?.setItem(KEY, JSON.stringify(prefs));
  } catch {
    // 保存できない（容量・権限）ときは、この起動の間だけ効く。
  }
}

function safeStorage(): Storage | null {
  try {
    return typeof localStorage === "undefined" ? null : localStorage;
  } catch {
    return null;
  }
}
