import type { Command, CommandResult, InputDevicesView } from "@desktop-asr/contract";
import { useState } from "react";
import {
  dayOffset,
  defaultStart,
  RESERVE_DAYS,
  RESERVE_LENGTHS,
  startTime,
  type Reservation,
} from "../app/reservation.ts";
import type { Backend } from "../backend/index.ts";
import { Button } from "./Button.tsx";
import { DialogWindow } from "./DialogWindow.tsx";
import { RecordingSourcePicker } from "./RecordingSourcePicker.tsx";
import styles from "./ReservationDialog.module.css";
import { tr } from "../i18n.ts";

const WEEK = tr("reservationDialog.week");

/** 録音の予約: 始める日時・録る長さ・音源を決める。 */
export function ReservationDialog({
  reservation,
  inputDevices,
  backend,
  onCommand,
  onReserve,
  onClose,
}: {
  /** 今の予約（あれば変える・取り消す）。 */
  reservation: Reservation | null;
  inputDevices: InputDevicesView | null;
  backend: Backend;
  onCommand: (command: Command) => Promise<CommandResult>;
  onReserve: (next: Reservation | null) => void;
  onClose: () => void;
}) {
  const [opened] = useState(() => Date.now());
  const [first] = useState(() => new Date(reservation?.startAt ?? defaultStart(opened)));
  const [day, setDay] = useState(() =>
    Math.min(RESERVE_DAYS - 1, Math.max(0, dayOffset(opened, first.getTime()))),
  );
  const [hour, setHour] = useState(first.getHours());
  const [minute, setMinute] = useState(first.getMinutes());
  const [minutes, setMinutes] = useState<number | null>(reservation?.minutes ?? null);
  const [problem, setProblem] = useState<string | null>(null);
  const days = Array.from({ length: RESERVE_DAYS }, (_, n) => {
    const d = new Date(startTime(opened, n, 0, 0));
    const name = n === 0 ? tr("reservationDialog.daysName") : n === 1 ? tr("reservationDialog.daysName2") : "";
    return `${name}${d.getMonth() + 1}/${d.getDate()}（${WEEK[d.getDay()]}）`;
  });
  const numbers = (count: number) =>
    Array.from({ length: count }, (_, n) => (
      <option key={n} value={n}>
        {String(n).padStart(2, "0")}
      </option>
    ));
  const reserve = () => {
    const startAt = startTime(opened, day, hour, minute);
    if (startAt <= Date.now()) return setProblem(tr("reservationDialog.reserveSetProblem"));
    onReserve({ startAt, minutes });
    onClose();
  };
  return (
    <DialogWindow
      title={tr("common.reserveRecording")}
      onClose={onClose}
      footer={
        <>
          {reservation && (
            <Button
              onClick={() => {
                onReserve(null);
                onClose();
              }}
            >
              {tr("reservationDialog.text")}
            </Button>
          )}
          <span className={styles.spacer} />
          <Button onClick={onClose}>{tr("common.close")}</Button>
          <Button variant="primary" onClick={reserve}>
            {reservation ? tr("reservationDialog.text2") : tr("reservationDialog.text3")}
          </Button>
        </>
      }
    >
      <div className={styles.row}>
        <span className={styles.label}>{tr("reservationDialog.text4")}</span>
        <span className={styles.fields}>
          <select
            aria-label={tr("reservationDialog.label")}
            value={day}
            onChange={(e) => {
              setProblem(null);
              setDay(Number(e.target.value));
            }}
          >
            {days.map((label, n) => (
              <option key={n} value={n}>
                {label}
              </option>
            ))}
          </select>
          <select
            aria-label={tr("reservationDialog.label2")}
            data-autofocus=""
            value={hour}
            onChange={(e) => {
              setProblem(null);
              setHour(Number(e.target.value));
            }}
          >
            {numbers(24)}
          </select>
          <span aria-hidden="true">:</span>
          <select
            aria-label={tr("common.minutes")}
            value={minute}
            onChange={(e) => {
              setProblem(null);
              setMinute(Number(e.target.value));
            }}
          >
            {numbers(60)}
          </select>
        </span>
      </div>
      {problem && (
        <p className={styles.problem} role="alert">
          {problem}
        </p>
      )}
      <label className={styles.row}>
        <span className={styles.label}>{tr("reservationDialog.text5")}</span>
        <select
          value={minutes ?? ""}
          onChange={(e) => setMinutes(e.target.value === "" ? null : Number(e.target.value))}
        >
          {RESERVE_LENGTHS.map((l) => (
            <option key={l.label} value={l.minutes ?? ""}>
              {l.label}
            </option>
          ))}
        </select>
      </label>
      <div className={styles.source}>
        <span className={styles.label}>{tr("reservationDialog.text6")}</span>
        <RecordingSourcePicker inputDevices={inputDevices} onCommand={onCommand} backend={backend} />
      </div>
      <ul className={styles.notes}>
        <li>{tr("reservationDialog.text7")}</li>
        <li>{tr("reservationDialog.text8")}</li>
        <li>{tr("reservationDialog.text9")}</li>
      </ul>
    </DialogWindow>
  );
}
