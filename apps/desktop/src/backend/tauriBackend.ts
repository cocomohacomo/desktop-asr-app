// 本番実装: Tauri の invoke と Channel でコアと通信する。
import type {
  Command,
  CommandResult,
  CoreEvent,
  StreamEvent,
} from "@desktop-asr/contract";
import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { getCurrentWindow } from "@tauri-apps/api/window";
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
    onCloseRequested(handler: () => void): Unsubscribe {
      let active = true;
      let unlisten: (() => void) | undefined;
      void listen("app-close-requested", () => {
        if (active) handler();
      })
        .then(async (fn) => {
          if (!active) {
            fn();
            return;
          }
          unlisten = fn;
          // 受け取れるようになってから、閉じる操作を止めてもらう。
          await invoke("set_close_guard", { active: true });
        })
        .catch(() => {
          active = false;
        });
      return () => {
        active = false;
        unlisten?.();
        void invoke("set_close_guard", { active: false });
      };
    },
    confirmClose: () => invoke("confirm_close"),
    takeLaunchFiles: () => invoke<string[]>("take_launch_files"),
    onOpenFiles(handler: () => void): Unsubscribe {
      let active = true;
      let unlisten: (() => void) | undefined;
      void listen("open-files", () => {
        if (active) handler();
      })
        .then((fn) => {
          if (!active) {
            fn();
            return;
          }
          unlisten = fn;
          // 受け取れるようになってから溜まっている分を取りに行く（REV5-003）。
          handler();
        })
        .catch(() => {
          // 知らせを受け取れなくても、起動時の分は開く。
          if (active) handler();
          active = false;
        });
      return () => {
        active = false;
        unlisten?.();
      };
    },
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
  try {
    return getCurrentWindow().label;
  } catch {
    return null;
  }
}

/** Tauri のウェブビュー内で動いているか。 */
export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}
