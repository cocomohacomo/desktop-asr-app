import type { SpeakerView } from "@desktop-asr/contract";
import { useMemo, useState } from "react";
import { speakerColorIndex } from "../app/timelineView.ts";
import styles from "./CaretMenu.module.css";

export interface SpeakerMenuProps {
  speakers: readonly SpeakerView[];
  /** 対象の発話のいまの話者（そろっていなければ "mixed"、未割当は null）。 */
  current: string | null | "mixed";
  targetCount: number;
  readOnly: boolean;
  showSpeakers: boolean;
  onAssign: (speakerId: string | null) => void;
  onCreate: (name: string) => void;
  onManage: () => void;
  onToggleShowSpeakers: (show: boolean) => void;
}

type Option =
  | { kind: "speaker"; speaker: SpeakerView; no: number }
  | { kind: "none" }
  | { kind: "create"; name: string };

/**
 * 話者メニュー（Alt+S, v3.0 §5.2）。打って絞り込み、↑↓ で選び Enter で割り当てる。
 * 一覧に無い名前は新しい話者として作って割り当てる。番号は凡例と Alt+数字に対応する。
 */
export function SpeakerMenu({
  speakers,
  current,
  targetCount,
  readOnly,
  showSpeakers,
  onAssign,
  onCreate,
  onManage,
  onToggleShowSpeakers,
}: SpeakerMenuProps) {
  const [filter, setFilter] = useState("");
  const [active, setActive] = useState(0);
  const colors = useMemo(() => speakerColorIndex(speakers), [speakers]);
  const query = filter.trim().toLowerCase();

  const options: Option[] = useMemo(() => {
    const list: Option[] = speakers
      .filter((s) => query === "" || s.name.toLowerCase().includes(query))
      .map((speaker) => ({
        kind: "speaker" as const,
        speaker,
        no: colors.get(speaker.id) ?? 0,
      }));
    if (query === "" || "未割当".includes(query)) list.push({ kind: "none" });
    const exact = speakers.some((s) => s.name.trim().toLowerCase() === query);
    if (query !== "" && !exact) list.push({ kind: "create", name: filter.trim() });
    return list;
  }, [speakers, colors, query, filter]);
  const activeIndex = Math.min(active, Math.max(0, options.length - 1));

  const choose = (option: Option | undefined) => {
    if (!option || readOnly || targetCount === 0) return;
    if (option.kind === "speaker") onAssign(option.speaker.id);
    else if (option.kind === "none") onAssign(null);
    else onCreate(option.name);
  };

  return (
    <>
      <input
        className={styles.filter}
        data-autofocus
        value={filter}
        placeholder="話者を絞り込み・新しい名前"
        aria-label="話者を絞り込み・新しい名前"
        disabled={readOnly}
        onChange={(event) => {
          setFilter(event.target.value);
          setActive(0);
        }}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing) return;
          if (event.key === "ArrowDown" || event.key === "ArrowUp") {
            event.preventDefault();
            const step = event.key === "ArrowDown" ? 1 : -1;
            setActive((activeIndex + step + options.length) % Math.max(1, options.length));
          } else if (event.key === "Enter") {
            event.preventDefault();
            choose(options[activeIndex]);
          }
        }}
      />
      <div role="listbox" aria-label="話者">
        {options.map((option, index) => {
          const key =
            option.kind === "speaker" ? option.speaker.id : option.kind;
          const isCurrent =
            option.kind === "speaker"
              ? current === option.speaker.id
              : option.kind === "none" && current === null;
          return (
            <button
              key={key}
              type="button"
              role="option"
              aria-selected={index === activeIndex}
              data-active={index === activeIndex}
              className={styles.item}
              disabled={readOnly || targetCount === 0}
              onMouseEnter={() => setActive(index)}
              onClick={() => choose(option)}
            >
              <span className={styles.key}>
                {option.kind === "speaker"
                  ? option.no <= 9
                    ? option.no
                    : ""
                  : option.kind === "none"
                    ? 0
                    : "+"}
              </span>
              {option.kind === "speaker" && (
                <span
                  className={styles.swatch}
                  style={{ background: `var(--speaker-${option.no})` }}
                  aria-hidden="true"
                />
              )}
              <span className={styles.name}>
                {option.kind === "speaker"
                  ? option.speaker.name
                  : option.kind === "none"
                    ? "未割当"
                    : `「${option.name}」を新しい話者にして割り当て`}
              </span>
              {isCurrent && <span className={styles.current}>いま</span>}
            </button>
          );
        })}
      </div>
      <div className={styles.section}>
        <button type="button" className={styles.item} onClick={onManage}>
          <span className={styles.key} />
          <span className={styles.name}>話者の管理（結合・改名・削除）…</span>
        </button>
        <label className={styles.check}>
          <input
            type="checkbox"
            checked={showSpeakers}
            onChange={(event) => onToggleShowSpeakers(event.target.checked)}
          />
          本文に話者を表示
        </label>
        <p className={styles.note}>
          {targetCount > 1 ? `${targetCount} 件の発話が対象。` : ""}
          Alt+1〜9 で直接割り当て、Alt+0 で未割当。
        </p>
      </div>
    </>
  );
}
