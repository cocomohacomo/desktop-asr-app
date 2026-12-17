// 本番実装: Tauri の invoke と Channel でコアと通信する。
import type {
  Command,
  CommandResult,
  CoreEvent,
  StreamEvent,
} from "@desktop-asr/contract";
import { Channel, invoke } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import type {
  AppInfo,
  Backend,
  PathKind,
  TaskbarStatus,
  Unsubscribe,
} from "./Backend.ts";

export function createTauriBackend(): Backend {
  return {
    kind: "tauri",
    contractVersion: () => invoke<string>("contract_version"),
    invoke: (command: Command) =>
      invoke<CommandResult>("execute_command", { command }),
    async choosePaths(kind: PathKind, suggested?: string) {
      try {
        return await invoke<string[] | null>("choose_paths", {
          kind,
          suggested: suggested ?? null,
        });
      } catch (error) {
        // 試験の設定（DESKTOP_ASR_PATH_PROMPT）ではダイアログを出さず、入力欄で聞く。
        if (error === "prompt") return undefined;
        throw error;
      }
    },
    appInfo: () => invoke<AppInfo>("app_info"),
    readNotice: (id: string) => invoke<string>("read_notice", { id }),
    pathExists: (path: string) => invoke<boolean>("path_exists", { path }),
    directoryWritable: (path: string) =>
      invoke<boolean>("directory_writable", { path }),
    tempDir: () => invoke<string>("import_temp_dir"),
    // 書き出し（W1-1）: 本体は生のバイト列、パスはヘッダーで渡す。書けるのは保存ダイアログで選んだパスだけ。
    writeFile: async (path: string, data: Uint8Array) => {
      await invoke("write_export_file", data, {
        headers: { path: encodeURIComponent(path) },
      });
    },
    openRecorderWindow: () => invoke("open_recorder_window"),
    showMainWindow: () => invoke("show_main_window"),
    closeRecorderWindow: () => invoke("close_recorder_window"),
    setTaskbarStatus: (status: TaskbarStatus) =>
      invoke("set_taskbar_status", { status }),
    notify: (title: string, body: string) => invoke("notify", { title, body }),
    onFileDrop(handler: (paths: string[]) => void): Unsubscribe {
      let active = true;
      let unlisten: (() => void) | undefined;
      void getCurrentWebview()
        .onDragDropEvent((event) => {
          if (active && event.payload.type === "drop") {
            handler(event.payload.paths);
          }
        })
        .then((fn) => {
          if (active) unlisten = fn;
          else fn();
        })
        .catch(() => {
          active = false;
        });
      return () => {
        active = false;
        unlisten?.();
      };
    },
    subscribe(handler: (event: CoreEvent) => void): Unsubscribe {
      let active = true;
      let subscriptionId: number | undefined;
      const channel = new Channel<CoreEvent>();
      channel.onmessage = (event) => {
        if (active) handler(event);
      };
      void invoke<number>("subscribe_events", { onEvent: channel })
        .then((id) => {
          subscriptionId = id;
          if (!active)
            void invoke("unsubscribe_events", { subscriptionId: id });
        })
        .catch(() => {
          active = false;
        });
      return () => {
        active = false;
        if (subscriptionId !== undefined) {
          void invoke("unsubscribe_events", { subscriptionId });
        }
      };
    },
    subscribeStream(handler: (event: StreamEvent) => void): Unsubscribe {
      let active = true;
      let subscriptionId: number | undefined;
      const channel = new Channel<StreamEvent>();
      channel.onmessage = (event) => {
        if (active) handler(event);
      };
      void invoke<number>("subscribe_stream", { onEvent: channel })
        .then((id) => {
          subscriptionId = id;
          if (!active)
            void invoke("unsubscribe_stream", { subscriptionId: id });
        })
        .catch(() => {
          active = false;
        });
      return () => {
        active = false;
        if (subscriptionId !== undefined) {
          void invoke("unsubscribe_stream", { subscriptionId });
        }
      };
    },
  };
}

/** このウェブビューのウィンドウの名前（`main`・`recorder`）。 */
export function tauriWindowLabel(): string | null {
  const internals = (
    window as unknown as {
      __TAURI_INTERNALS__?: { metadata?: { currentWindow?: { label?: string } } };
    }
  ).__TAURI_INTERNALS__;
  return internals?.metadata?.currentWindow?.label ?? null;
}

/** Tauri のウェブビュー内で動いているか。 */
export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}
