import { CalendarClock } from "lucide-react";
import { describeReservation, formatWhen, type Reservation } from "../app/reservation.ts";
import { useUiPrefs } from "../app/uiPrefs.ts";
import { IconButton } from "./IconButton.tsx";
import styles from "./ActivityControls.module.css";
import { tr } from "../i18n.ts";

/** 予約している録音の時刻。押すと、変える・取り消す。 */
export function ReservationChip({ reservation, onOpen }: { reservation: Reservation; onOpen: () => void }) {
  const now = Date.now();
  const { buttonSize } = useUiPrefs();
  return (
    <span data-command-labels={buttonSize === "small" ? "row" : "all"} className={styles.reserved}>
      <IconButton
        icon={CalendarClock}
        text={tr("reservationChip.text", { when: formatWhen(reservation.startAt, now) })}
        label={tr("reservationChip.label", { reservation: describeReservation(reservation, now) })}
        tip={tr("reservationChip.tip")}
        onClick={onOpen}
      />
    </span>
  );
}
