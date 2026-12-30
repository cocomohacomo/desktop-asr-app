import { t } from "../locales/index.ts";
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
        text={t("reservationChip.chip", { startAt: formatWhen(reservation.startAt, now) })}
        label={t("reservationChip.label", { reservation: describeReservation(reservation, now) })}
        tip={t("reservationChip.tip")}
        onClick={onOpen}
      />
    </span>
  );
}
