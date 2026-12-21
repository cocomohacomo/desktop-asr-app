/**
 * 文書全体の取り直しを同時に 1 回だけにする（G-01）。差分の適用に続けて失敗しても、
 * 取り直しの要求は 1 回で、応答（DocumentSnapshot）が届くまでの差分は捨ててよい
 * （届く順は保たれるので、応答より前の差分は応答に含まれている）。
 */
export interface ResyncGate {
  /** 取り直しを待っている間は真（差分を捨てる）。 */
  readonly pending: () => boolean;
  /** 取り直しを要求する（待っている間は何もしない）。 */
  request: () => void;
  /** 取り直しの応答が届いた。 */
  settled: () => void;
}

export function createResyncGate(
  invoke: () => Promise<{ status: string }>,
): ResyncGate {
  let pending = false;
  return {
    pending: () => pending,
    request: () => {
      if (pending) return;
      pending = true;
      invoke().then(
        (result) => {
          // 受け付けられなかったら応答は来ない。次の失敗で取り直せるようにする。
          if (result.status !== "accepted") pending = false;
        },
        () => {
          pending = false;
        },
      );
    },
    settled: () => {
      pending = false;
    },
  };
}
