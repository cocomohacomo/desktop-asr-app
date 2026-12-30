import { t } from "../locales/index.ts";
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

const WEEK = t("reservationDialog.week");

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
    const name = n === 0 ? t("reservationDialog.today") : n === 1 ? t("reservationDialog.tomorrow") : "";
    return t("reservationDialog.days", { name, month: d.getMonth() + 1, date: d.getDate(), week: WEEK[d.getDay()] ?? "" });
  });
  const numbers = (count: number) =>
    Array.from({ length: count }, (_, n) => (
      <option key={n} value={n}>
        {String(n).padStart(2, "0")}
      </option>
    ));
  const reserve = () => {
    const startAt = startTime(opened, day, hour, minute);
    if (startAt <= Date.now()) return setProblem(t("reservationDialog.pastTime"));
    onReserve({ startAt, minutes });
    onClose();
  };
  return (
    <DialogWindow
      title={t("reservationDialog.title")}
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
              {t("reservationDialog.cancelReservation")}
            </Button>
          )}
          <span className={styles.spacer} />
          <Button onClick={onClose}>{t("common.close")}</Button>
          <Button variant="primary" onClick={reserve}>
            {reservation ? t("reservationDialog.change") : t("reservationDialog.reserve")}
          </Button>
        </>
      }
    >
      <div className={styles.row}>
        <span className={styles.label}>{t("reservationDialog.startTime")}</span>
        <span className={styles.fields}>
          <select
            aria-label={t("reservationDialog.day")}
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
            aria-label={t("reservationDialog.hour")}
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
            aria-label={t("reservationDialog.minute")}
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
        <span className={styles.label}>{t("reservationDialog.length")}</span>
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
        <span className={styles.label}>{t("reservationDialog.source")}</span>
        <RecordingSourcePicker inputDevices={inputDevices} onCommand={onCommand} backend={backend} />
      </div>
      <ul className={styles.notes}>
        <li>{t("reservationDialog.keepOpenHint")}</li>
        <li>{t("reservationDialog.sleepHint")}</li>
        <li>{t("reservationDialog.newDocumentHint")}</li>
      </ul>
    </DialogWindow>
  );
}
