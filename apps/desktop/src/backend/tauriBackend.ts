// 本番実装: Tauri の invoke と Channel でコアと通信する。
import type {
  Command,
  CommandResult,
  CoreEvent,
  StreamEvent,
} from "@desktop-asr/contract";
import { Channel, invoke } from "@tauri-apps/api/core";
import type { Backend, Unsubscribe } from "./Backend.ts";

export function createTauriBackend(): Backend {
  return {
    kind: "tauri",
    contractVersion: () => invoke<string>("contract_version"),
    invoke: (command: Command) =>
      invoke<CommandResult>("execute_command", { command }),
    subscribe(handler: (event: CoreEvent) => void): Unsubscribe {
      let active = true;
      const channel = new Channel<CoreEvent>();
      channel.onmessage = (event) => {
        if (active) handler(event);
      };
      void invoke("subscribe_events", { onEvent: channel });
      // コア側はウィンドウが閉じるまで送り続ける。購読解除はUI側で無視する。
      return () => {
        active = false;
      };
    },
    subscribeStream(handler: (event: StreamEvent) => void): Unsubscribe {
      let active = true;
      const channel = new Channel<StreamEvent>();
      channel.onmessage = (event) => {
        if (active) handler(event);
      };
      void invoke("subscribe_stream", { onEvent: channel });
      return () => {
        active = false;
      };
    },
  };
}

/** Tauri のウェブビュー内で動いているか。 */
export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}
