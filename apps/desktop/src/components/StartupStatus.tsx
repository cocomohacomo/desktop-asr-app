import { useEffect, useState } from "react";
import type { StartupPhase } from "../app/startupPhase.ts";
import styles from "./StartupStatus.module.css";
import { tr } from "../i18n.ts";

/** これより長く続いたら、待てばよいのか分かる説明に変える。 */
const SLOW_MS = 60_000;

const TEXT: Record<StartupPhase, { now: string; slow: string }> = {
  core: {
    now: tr("startupStatus.coreNow"),
    slow: tr("startupStatus.coreSlow"),
  },
  engine: {
    now: tr("startupStatus.engineNow"),
    slow: tr("startupStatus.engineSlow"),
  },
};

/** ホームの見出しの横に出す、起動の途中の表示。済んだら何も出さない。 */
export function StartupStatus({ phase }: { phase: StartupPhase | null }) {
  const [slow, setSlow] = useState(false);
  useEffect(() => {
    setSlow(false);
    if (!phase) return undefined;
    const timer = window.setTimeout(() => setSlow(true), SLOW_MS);
    return () => window.clearTimeout(timer);
  }, [phase]);

  return (
    <div role="status" className={styles.wrap}>
      {phase && (
        <span className={styles.status}>
          <span className={styles.spinner} aria-hidden="true" />
          {slow ? TEXT[phase].slow : TEXT[phase].now}
        </span>
      )}
    </div>
  );
}
