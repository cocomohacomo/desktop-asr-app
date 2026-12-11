import { describe, expect, it } from "vitest";
import {
  DEFAULT_WAVEFORM_PREFS,
  loadWaveformPrefs,
  saveWaveformPrefs,
} from "./waveformPrefs.ts";

const memory = () => {
  const map = new Map<string, string>();
  return {
    getItem: (k: string) => map.get(k) ?? null,
    setItem: (k: string, v: string) => void map.set(k, v),
  };
};

describe("波形の表示の保存", () => {
  it("保存した拡大率とチャンネル別を読み戻す", () => {
    const s = memory();
    saveWaveformPrefs({ zoom: 2.5, perChannel: true }, s);
    expect(loadWaveformPrefs(s)).toEqual({ zoom: 2.5, perChannel: true });
  });

  it("無い・壊れた・範囲外の値は既定か範囲内にする", () => {
    const s = memory();
    expect(loadWaveformPrefs(s)).toEqual(DEFAULT_WAVEFORM_PREFS);
    s.setItem("desktop-asr.waveformView", "{");
    expect(loadWaveformPrefs(s)).toEqual(DEFAULT_WAVEFORM_PREFS);
    s.setItem("desktop-asr.waveformView", '{"zoom":99,"perChannel":"yes"}');
    expect(loadWaveformPrefs(s)).toEqual({ zoom: 4, perChannel: false });
    expect(loadWaveformPrefs(null)).toEqual(DEFAULT_WAVEFORM_PREFS);
  });
});
