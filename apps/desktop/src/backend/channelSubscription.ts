import { t } from "../locales/index.ts";

// コアのイベント購読の寿命（S2-003 / S3-002）。登録・解除・失敗・再試行をここに集める。
//
// - 状態は pending → ready、失敗したら少し待って作り直す（retries 回まで）。尽きたら failed。
// - 解除（closed）の後に登録が済んだら、すぐ外す（遅れて完了した登録を残さない）。
// - 作り直すたびに前のチャンネルを黙らせる（二重にイベントを受けない）。
// - コアは登録ごとに最初の文書全体と状態を送るので、作り直しても画面は最新に揃う。

export type SubscriptionState = "pending" | "ready" | "failed" | "closed";

export interface ChannelLike<T> {
  onmessage: (message: T) => void;
}

export interface ChannelSubscriptionOptions<T, C extends ChannelLike<T>> {
  /** 新しいチャンネル。 */
  channel: () => C;
  /** チャンネルを登録し、購読の番号を返す。 */
  open: (channel: C) => Promise<number>;
  /** 購読を外す。 */
  close: (id: number) => Promise<unknown>;
  handler: (message: T) => void;
  /** 失敗したときに作り直す回数（既定 3）。 */
  retries?: number;
  /** 作り直すまでの待ち（ms、回ごとに 2 倍。既定 250）。 */
  delayMs?: number;
  onState?: (state: SubscriptionState, error?: unknown) => void;
  /** 待ちに使うタイマー（試験用）。 */
  setTimer?: (fn: () => void, ms: number) => unknown;
  /** 解除時に未実行の再試行タイマーを破棄する（試験用）。 */
  clearTimer?: (timer: unknown) => void;
}

export function channelSubscription<T, C extends ChannelLike<T>>(
  options: ChannelSubscriptionOptions<T, C>,
): () => void {
  const retries = options.retries ?? 3;
  const delayMs = options.delayMs ?? 250;
  const setTimer =
    options.setTimer ?? ((fn: () => void, ms: number) => setTimeout(fn, ms));
  const clearTimer =
    options.clearTimer ?? ((timer: unknown) => clearTimeout(timer as ReturnType<typeof setTimeout>));
  let closed = false;
  let generation = 0;
  let subscriptionId: number | undefined;
  let retryTimer: unknown;
  let hasRetryTimer = false;

  const attempt = (tries: number) => {
    const mine = ++generation;
    options.onState?.("pending");
    const channel = options.channel();
    channel.onmessage = (message) => {
      if (!closed && mine === generation) options.handler(message);
    };
    options
      .open(channel)
      .then((id) => {
        if (closed || mine !== generation) {
          void options.close(id).catch(() => undefined);
          return;
        }
        subscriptionId = id;
        options.onState?.("ready");
      })
      .catch((error: unknown) => {
        if (closed || mine !== generation) return;
        if (tries >= retries) {
          console.error(t("channelSubscription.attempt"), error);
          options.onState?.("failed", error);
          return;
        }
        hasRetryTimer = true;
        retryTimer = setTimer(
          () => {
            hasRetryTimer = false;
            retryTimer = undefined;
            if (!closed && mine === generation) attempt(tries + 1);
          },
          delayMs * 2 ** tries,
        );
      });
  };
  attempt(0);

  return () => {
    if (closed) return;
    closed = true;
    if (hasRetryTimer) {
      clearTimer(retryTimer);
      hasRetryTimer = false;
      retryTimer = undefined;
    }
    options.onState?.("closed");
    if (subscriptionId !== undefined) {
      void options.close(subscriptionId).catch(() => undefined);
      subscriptionId = undefined;
    }
  };
}
