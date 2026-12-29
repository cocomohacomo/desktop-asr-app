import { CalendarClock } from "lucide-react";
import { describeReservation, formatWhen, type Reservation } from "../app/reservation.ts";
import { IconButton } from "./IconButton.tsx";
import styles from "./ActivityControls.module.css";

/** 予約している録音の時刻。押すと、変える・取り消す。 */
export function ReservationChip({ reservation, onOpen }: { reservation: Reservation; onOpen: () => void }) {
  const now = Date.now();
  return (
    <span data-command-labels="row" className={styles.reserved}>
      <IconButton
        icon={CalendarClock}
        text={`${formatWhen(reservation.startAt, now)} 録音予約`}
        label={`録音の予約: ${describeReservation(reservation, now)}します`}
        tip="押すと、予約を変えるか取り消せます。"
        onClick={onOpen}
      />
    </span>
  );
}
