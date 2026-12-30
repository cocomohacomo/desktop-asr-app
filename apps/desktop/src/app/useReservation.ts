import { t } from "../locales/index.ts";
import { useEffect, useRef, useState } from "react";
import type { Backend } from "../backend/index.ts";
import { loadPref, savePref } from "./localPref.ts";
import {
  describeReservation,
  formatWhen,
  nextAlarm,
  parseReservation,
  reservationDue,
  startReserved,
  type Reservation,
  type ReservedStart,
} from "./reservation.ts";

const KEY = "desktop-asr.reservation";

/** 録音の予約（1 件）。時刻は本体の時計が知らせる。予約はこの PC に覚え、画面を作り直しても続ける。 */
export function useReservation(
  backend: Backend,
  options: ReservedStart & {
    recording: boolean;
    /** 録音を始めたので、本文を見せる。 */
    onStarted: () => void;
    notify: (message: string, level?: "info" | "warning" | "error") => void;
  },
) {
  const supported = Boolean(backend.setAlarm && backend.onAlarm);
  const [reservation, setReservation] = useState<Reservation | null>(() =>
    supported ? parseReservation(loadPref(KEY)) : null,
  );
  const latest = useRef(options);
  latest.current = options;
  const current = useRef(reservation);
  const busy = useRef(false);

  const save = (next: Reservation | null) => {
    current.current = next;
    setReservation(next);
    savePref(KEY, next ? JSON.stringify(next) : "");
  };
  const tell = (title: string, body: string, level: "info" | "warning" = "info") => {
    latest.current.notify(t("useReservation.tell", { title, body }), level);
    // 画面を見ていないときのために、OS の通知も出す。
    void backend.notify?.(title, body).catch(() => {});
  };
  const check = async () => {
    const r = current.current;
    if (!r || busy.current) return;
    const due = reservationDue(r, Date.now());
    if (due === "wait") return;
    const when = formatWhen(r.startAt, Date.now());
    if (due === "missed") {
      save(null);
      tell(t("useReservation.startFailed"), t("useReservation.startMissed", { when }), "warning");
      return;
    }
    if (due === "stop") {
      save(null);
      if (!latest.current.recording) return;
      await latest.current.run({ type: "StopRecording" });
      tell(t("useReservation.finished"), t("useReservation.finishedByLength"));
      return;
    }
    busy.current = true;
    try {
      const result = await startReserved(latest.current);
      // 始めている間に取り消した・変えた予約は、上書きしない。
      const same = current.current === r;
      if (!result.ok) {
        if (same) save(null);
        tell(t("useReservation.startFailed"), t("useReservation.reasonSentence", { reason: result.reason }), "warning");
        return;
      }
      if (same) save(r.minutes === null ? null : { ...r, started: true });
      latest.current.onStarted();
      tell(
        t("useReservation.started"),
        result.rescued
          ? t("useReservation.previousSaved", { rescued: result.rescued })
          : t("useReservation.startedDetail", { summary: describeReservation(r, Date.now()) }),
      );
    } catch {
      if (current.current === r) save(null);
      tell(t("useReservation.startFailed"), t("useReservation.notReady"), "warning");
    } finally {
      busy.current = false;
    }
  };
  const checkRef = useRef(check);
  checkRef.current = check;

  useEffect(() => backend.onAlarm?.(() => void checkRef.current()), [backend]);
  const ready = options.status() !== null;
  useEffect(() => {
    if (!supported || !ready) return;
    // 過ぎた時刻も本体へ渡す（すぐに知らせが返り、遅れて始めるかを決める）。
    void backend.setAlarm?.(nextAlarm(reservation));
  }, [backend, supported, ready, reservation]);
  // 前に開いていたときの録音は、もう続いていない（画面だけを作り直したときは続いている）。
  useEffect(() => {
    if (ready && current.current?.started && !latest.current.recording) save(null);
  }, [ready]);
  // 終わりの時刻の前に自分で止めたら、予約も終わり。
  const wasRecording = useRef(false);
  useEffect(() => {
    if (wasRecording.current && !options.recording && current.current?.started) save(null);
    wasRecording.current = options.recording;
  }, [options.recording]);

  return { supported, reservation, reserve: save };
}
