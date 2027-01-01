/**
 * この PC の表示・操作の好み（テーマ・フォント・全文コピー・聞き直し・字幕の分け方・集中モード）。
 * 1 つの JSON にまとめて保存し、設定画面と編集画面（と録音の小窓）が同じものを読む。
 * 文書やアプリ共通の設定（コア）には入れない。
 */
import { useSyncExternalStore } from "react";
import { loadPref, savePref } from "./localPref.ts";
import {
  DEFAULT_QUICK,
  DEFAULT_SIDE,
  parseCommandChoices,
  parseQuickLayout,
  parseSideItems,
  QUICK_REV,
  SIDE_PANELS,
  type CommandChoices,
  type QuickLayout,
  type SideItemId,
  type SidePanelTab,
} from "./editorCommands.ts";
import { tr } from "../i18n.ts";

export type ThemeMode = "system" | "light" | "dark";
export type LightThemeId = "standard" | "sepia" | "contrast";
export type DarkThemeId = "standard" | "midnight" | "contrast";
export type FontId = "noto" | "yugothic" | "meiryo" | "bizud" | "mincho" | "bizudMincho";
export type IconSize = "small" | "medium" | "large";
export type CopyTime = "none" | "start" | "range";

export interface CopyPrefs {
  /** 話者名を付ける（「話者: 本文」）。 */
  speaker: boolean;
  /** 時刻（無し・開始・開始〜終了）。 */
  time: CopyTime;
  /** 同じ話者の続く発話を 1 段落にまとめる。 */
  joinSpeaker: boolean;
  /** 段落のあいだを 1 行空ける（以前の `blankLine` は既定が入だったので、引き継がない）。 */
  paragraphGap: boolean;
  /** 見出し・メモも入れる。 */
  notes: boolean;
}

export interface AssistPrefs {
  /** 本文に打ち込みはじめたら再生を止める。 */
  pauseOnTyping: boolean;
  /** 再生を再開するときに戻す秒数（0 で戻さない）。 */
  rewindSec: number;
  /** 聞き直しの速さ（速さの切り替えキーで 1.0× と行き来する）。 */
  slowRate: number;
  /** 「戻る」「進む」（Space+←→ など）で動く秒数。 */
  seekSec: number;
}

export interface SubtitlePrefs {
  /** 1 行の最大文字数（0 で分けない）。 */
  maxChars: number;
  /** 1 字幕の最大行数。 */
  maxLines: number;
  /** 1 字幕の最大秒数（0 で分けない）。 */
  maxSeconds: number;
}

export interface SideMenuPrefs {
  /** ピン留めしたパネルを開いているか。ピン留めしていないときは一時的に出すだけで、覚えない。 */
  open: boolean;
  pinned: boolean;
  /** パネルの幅（px）。 */
  width: number;
  /** 最後に見ていた見出し。 */
  tab: SidePanelTab;
}

export interface UiPrefs {
  themeMode: ThemeMode;
  lightTheme: LightThemeId;
  darkTheme: DarkThemeId;
  uiFont: FontId;
  bodyFont: FontId;
  /** 本文の文字の大きさ（px）。 */
  bodySize: number;
  /** 画面のボタンのアイコンの大きさ（録音の小窓は変えない）。「中」から操作の名前も出す。 */
  buttonSize: IconSize;
  copy: CopyPrefs;
  assist: AssistPrefs;
  subtitle: SubtitlePrefs;
  /** エクスポートの冒頭に文書情報を付ける（最後に選んだもの）。 */
  exportInfo: boolean;
  /** クイックメニュー（タイトルバー）の割り付け。 */
  quick: QuickLayout;
  quickRev: number;
  /** サイドメニューに並べるもの。 */
  side: readonly SideItemId[];
  /** サイドメニューのパネルの開閉。 */
  sideMenu: SideMenuPrefs;
  /** 再生ツールバーのボタンのうち、出す・隠すを既定から変えたもの。 */
  commands: CommandChoices;
  /** タイムラインの目盛りを、実際の時刻（録音時刻）で出す。 */
  timelineClock: boolean;
  /** 集中モード（タイムライン・引出線を隠して本文だけにする）。 */
  focusMode: boolean;
}

export const DEFAULT_UI_PREFS: UiPrefs = {
  themeMode: "system",
  lightTheme: "standard",
  darkTheme: "standard",
  uiFont: "noto",
  bodyFont: "noto",
  bodySize: 17,
  buttonSize: "medium",
  copy: { speaker: true, time: "none", joinSpeaker: true, paragraphGap: false, notes: true },
  assist: { pauseOnTyping: false, rewindSec: 2, slowRate: 0.75, seekSec: 1 },
  subtitle: { maxChars: 20, maxLines: 2, maxSeconds: 6 },
  exportInfo: false,
  quick: DEFAULT_QUICK,
  quickRev: QUICK_REV,
  side: DEFAULT_SIDE,
  sideMenu: { open: false, pinned: false, width: 304, tab: "segment" },
  commands: {},
  timelineClock: false,
  focusMode: false,
};

export const SIDE_WIDTH_MIN = 240;
export const SIDE_WIDTH_MAX = 640;
export const BODY_SIZE_MIN = 13;
export const BODY_SIZE_MAX = 28;
/** ボタンの大きさごとの、コマンドのカードを 2 列に並べても名前が折り返さない最小の幅（px）。 */
const SIDE_TWO_COLUMNS: Record<IconSize, number> = { small: 352, medium: 372, large: 392 };
/** サイドメニューのパネルの幅。覚えた幅が狭くても、2 列が入る幅までは広げて出す。 */
export function sideWidth(width: number, buttonSize: IconSize): number {
  return Math.min(SIDE_WIDTH_MAX, Math.max(SIDE_TWO_COLUMNS[buttonSize], Math.round(width)));
}
/** アイコンの大きさ。`scale` は「小」に対する倍率。 */
export const ICON_SIZES: { id: IconSize; label: string; scale: number }[] = [
  { id: "small", label: tr("uiPrefs.smallLabel"), scale: 1 },
  { id: "medium", label: tr("uiPrefs.mediumLabel"), scale: 1.5 },
  { id: "large", label: tr("uiPrefs.largeLabel"), scale: 2 },
];
export const REWIND_CHOICES = [0, 1, 2, 3, 5] as const;
export const SEEK_CHOICES = [0.5, 1, 2, 3, 5, 10] as const;
export const SLOW_RATE_CHOICES = [0.5, 0.6, 0.75, 0.85] as const;

/** テーマのカタログ（おすすめの 6 つ）。 */
export const LIGHT_THEMES: { id: LightThemeId; label: string; desc: string; swatch: [string, string, string] }[] = [
  { id: "standard", label: tr("uiPrefs.standardLabel"), desc: tr("uiPrefs.standardDesc"), swatch: ["#FFFFFF", "#1C1F24", "#4F46E5"] },
  { id: "sepia", label: tr("uiPrefs.sepiaLabel"), desc: tr("uiPrefs.sepiaDesc"), swatch: ["#FBF6EC", "#3B3024", "#9A5B1E"] },
  { id: "contrast", label: tr("uiPrefs.contrastLabel"), desc: tr("uiPrefs.contrastDesc"), swatch: ["#FFFFFF", "#000000", "#0035B8"] },
];
export const DARK_THEMES: { id: DarkThemeId; label: string; desc: string; swatch: [string, string, string] }[] = [
  { id: "standard", label: tr("uiPrefs.standardLabel"), desc: tr("uiPrefs.standardDesc2"), swatch: ["#212429", "#F2F4F6", "#818CF8"] },
  { id: "midnight", label: tr("uiPrefs.midnightLabel"), desc: tr("uiPrefs.midnightDesc"), swatch: ["#111A2B", "#E6ECF5", "#6CB6FF"] },
  { id: "contrast", label: tr("uiPrefs.contrastLabel"), desc: tr("uiPrefs.contrastDesc2"), swatch: ["#000000", "#FFFFFF", "#FFD400"] },
];

/** フォント（Windows に入っているものを先に、無ければ同系統に落ちる）。 */
export const FONTS: { id: FontId; label: string; stack: string }[] = [
  { id: "noto", label: tr("uiPrefs.notoLabel"), stack: '"Noto Sans JP", "Hiragino Sans", "Yu Gothic UI", sans-serif' },
  { id: "yugothic", label: tr("uiPrefs.yugothicLabel"), stack: '"Yu Gothic UI", "Yu Gothic", YuGothic, "Hiragino Sans", sans-serif' },
  { id: "meiryo", label: tr("uiPrefs.meiryoLabel"), stack: 'Meiryo, "Meiryo UI", "Hiragino Sans", sans-serif' },
  { id: "bizud", label: tr("uiPrefs.bizudLabel"), stack: '"BIZ UDPGothic", "BIZ UDGothic", "Yu Gothic UI", sans-serif' },
  { id: "mincho", label: tr("uiPrefs.minchoLabel"), stack: '"Yu Mincho", YuMincho, "Hiragino Mincho ProN", serif' },
  { id: "bizudMincho", label: tr("uiPrefs.bizudMinchoLabel"), stack: '"BIZ UDPMincho", "BIZ UDMincho", "Yu Mincho", serif' },
];

const KEY = "desktop-asr.uiPrefs";

function oneOf<T extends string>(value: unknown, allowed: readonly T[], fallback: T): T {
  return allowed.includes(value as T) ? (value as T) : fallback;
}
function bool(value: unknown, fallback: boolean): boolean {
  return typeof value === "boolean" ? value : fallback;
}
function num(value: unknown, min: number, max: number, fallback: number): number {
  return typeof value === "number" && Number.isFinite(value)
    ? Math.min(max, Math.max(min, value))
    : fallback;
}

/** 保存した値を検証して既定と合わせる（壊れた・古い値は既定）。 */
export function parseUiPrefs(raw: string | null): UiPrefs {
  const d = DEFAULT_UI_PREFS;
  let v: Record<string, unknown> = {};
  try {
    const parsed: unknown = raw ? JSON.parse(raw) : {};
    if (parsed && typeof parsed === "object") v = parsed as Record<string, unknown>;
  } catch {
    v = {};
  }
  const c = (v.copy ?? {}) as Record<string, unknown>;
  const a = (v.assist ?? {}) as Record<string, unknown>;
  const s = (v.subtitle ?? {}) as Record<string, unknown>;
  const p = (v.sideMenu ?? {}) as Record<string, unknown>;
  const fonts = FONTS.map((f) => f.id);
  return {
    themeMode: oneOf(v.themeMode, ["system", "light", "dark"], d.themeMode),
    lightTheme: oneOf(v.lightTheme, ["standard", "sepia", "contrast"], d.lightTheme),
    darkTheme: oneOf(v.darkTheme, ["standard", "midnight", "contrast"], d.darkTheme),
    uiFont: oneOf(v.uiFont, fonts, d.uiFont),
    bodyFont: oneOf(v.bodyFont, fonts, d.bodyFont),
    bodySize: Math.round(num(v.bodySize, BODY_SIZE_MIN, BODY_SIZE_MAX, d.bodySize)),
    // 以前の `iconSize`（中が 1.25 倍、既定が小）は、大きさの意味が違うので引き継がない。
    buttonSize: oneOf(v.buttonSize, ICON_SIZES.map((s) => s.id), d.buttonSize),
    copy: {
      speaker: bool(c.speaker, d.copy.speaker),
      time: oneOf(c.time, ["none", "start", "range"], d.copy.time),
      joinSpeaker: bool(c.joinSpeaker, d.copy.joinSpeaker),
      paragraphGap: bool(c.paragraphGap, d.copy.paragraphGap),
      notes: bool(c.notes, d.copy.notes),
    },
    assist: {
      pauseOnTyping: bool(a.pauseOnTyping, d.assist.pauseOnTyping),
      rewindSec: num(a.rewindSec, 0, 10, d.assist.rewindSec),
      slowRate: num(a.slowRate, 0.25, 1, d.assist.slowRate),
      seekSec: num(a.seekSec, 0.1, 60, d.assist.seekSec),
    },
    subtitle: {
      maxChars: Math.round(num(s.maxChars, 0, 80, d.subtitle.maxChars)),
      maxLines: Math.round(num(s.maxLines, 1, 3, d.subtitle.maxLines)),
      maxSeconds: num(s.maxSeconds, 0, 30, d.subtitle.maxSeconds),
    },
    exportInfo: bool(v.exportInfo, d.exportInfo),
    quick: parseQuickLayout(v.quick, v.quickRev ?? 1),
    quickRev: QUICK_REV,
    side: parseSideItems(v.side),
    // 以前の `panel`（既定が開いた状態）は引き継がない。
    sideMenu: {
      open: bool(p.open, d.sideMenu.open),
      // ピン留めができる前に開いたままにしていた人は、開いたままにする。
      pinned: bool(p.pinned, bool(p.open, d.sideMenu.pinned)),
      width: Math.round(num(p.width, SIDE_WIDTH_MIN, SIDE_WIDTH_MAX, d.sideMenu.width)),
      tab: oneOf(p.tab, SIDE_PANELS.map((t) => t.id), d.sideMenu.tab),
    },
    commands: parseCommandChoices(v.commands),
    timelineClock: bool(v.timelineClock, d.timelineClock),
    focusMode: bool(v.focusMode, d.focusMode),
  };
}

let current: UiPrefs = parseUiPrefs(loadPref(KEY));
const listeners = new Set<() => void>();

export function getUiPrefs(): UiPrefs {
  return current;
}

/** 一部だけ変える（copy などの入れ子も一部だけでよい）。 */
export function updateUiPrefs(patch: DeepPartial<UiPrefs>) {
  const next = parseUiPrefs(
    JSON.stringify({
      ...current,
      ...patch,
      copy: { ...current.copy, ...patch.copy },
      assist: { ...current.assist, ...patch.assist },
      subtitle: { ...current.subtitle, ...patch.subtitle },
      sideMenu: { ...current.sideMenu, ...patch.sideMenu },
    }),
  );
  current = next;
  savePref(KEY, JSON.stringify(next));
  for (const listener of listeners) listener();
}

type DeepPartial<T> = {
  [K in keyof T]?: T[K] extends readonly unknown[] ? T[K] : T[K] extends object ? Partial<T[K]> : T[K];
};

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

// 別のウィンドウ（録音の小窓・設定）で変えたときも合わせる。
if (typeof window !== "undefined") {
  window.addEventListener("storage", (event) => {
    if (event.key !== KEY) return;
    current = parseUiPrefs(event.newValue);
    for (const listener of listeners) listener();
  });
}

export function useUiPrefs(): UiPrefs {
  return useSyncExternalStore(subscribe, getUiPrefs, getUiPrefs);
}

export function subscribeUiPrefs(listener: () => void) {
  return subscribe(listener);
}
