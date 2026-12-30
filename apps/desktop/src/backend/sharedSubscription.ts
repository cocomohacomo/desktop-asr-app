// 1 本の購読を、同じ画面の複数の部品で分け合う。
import { t } from "../locales/index.ts";
import type { Unsubscribe } from "./Backend.ts";

interface Group<T> {
  handlers: Set<(message: T) => void>;
  started: boolean;
  close: Unsubscribe;
}

export interface SharedSubscriptionOptions {
  /**
   * 知らせが届き始めた購読に、後から加われるか。
   * 最初にだけ届く知らせがある購読では `false` にし、後から来た部品には新しい購読を開く。
   */
  joinAfterFirst: boolean;
}

/** `open` で開いた購読を分け合う関数を作る。最後の部品が外れたら購読を閉じる。 */
export function sharedSubscription<T>(
  open: (handler: (message: T) => void) => Unsubscribe,
  { joinAfterFirst }: SharedSubscriptionOptions,
): (handler: (message: T) => void) => Unsubscribe {
  let current: Group<T> | null = null;

  const start = (): Group<T> => {
    const group: Group<T> = {
      handlers: new Set(),
      started: false,
      close: () => {},
    };
    group.close = open((message) => {
      group.started = true;
      // 1 つの部品の失敗で、ほかの部品への知らせを止めない。
      for (const handler of [...group.handlers]) {
        try {
          handler(message);
        } catch (error) {
          console.error(t("sharedSubscription.start"), error);
        }
      }
    });
    return group;
  };

  return (handler) => {
    if (!current || (current.started && !joinAfterFirst)) current = start();
    const group = current;
    // 同じ関数を 2 回渡しても、別々に外せるようにする。
    const entry = (message: T) => handler(message);
    group.handlers.add(entry);
    return () => {
      if (!group.handlers.delete(entry) || group.handlers.size > 0) return;
      if (current === group) current = null;
      group.close();
    };
  };
}
