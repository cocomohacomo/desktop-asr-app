// 本番実装: Tauri の invoke と Channel でコアと通信する。
import { t } from "../locales/index.ts";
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
  WindowFrame,
} from "./Backend.ts";
import { channelSubscription } from "./channelSubscription.ts";
import { sharedSubscription } from "./sharedSubscription.ts";

/** コアの知らせを受け取れなくなったときに画面へ出す知らせ。 */
export const SUBSCRIPTION_FAILED: CoreEvent = {
  type: "Notice",
  level: "error",
  code: "subscriptionFailed",
  message:
    t("tauriBackend.subscriptionFailedMessage"),
};

export function createTauriBackend(): Backend {
  // 通知は 1 件ごとに WebView でスクリプトを実行して届く。購読する部品の数だけ
  // 同じ通知を送らせないよう、チャンネルは画面ごとに 1 本にまとめる。
  const coreEvents = sharedSubscription<CoreEvent>(
    (handler) =>
      channelSubscription<CoreEvent, Channel<CoreEvent>>({
        channel: () => new Channel<CoreEvent>(),
        open: (onEvent) => invoke<number>("subscribe_events", { onEvent }),
        close: (subscriptionId) =>
          invoke("unsubscribe_events", { subscriptionId }),
        handler,
        // 作り直しても受け取れないときは、古い表示のまま黙らずに知らせる（S3-002）。
        onState: (state) => {
          if (state === "failed") handler(SUBSCRIPTION_FAILED);
        },
      }),
    // 最初に届く文書全体と状態を、後から購読した部品が取りこぼさないようにする。
    { joinAfterFirst: false },
  );
  const streamEvents = sharedSubscription<StreamEvent>(
    (handler) =>
      channelSubscription<StreamEvent, Channel<StreamEvent>>({
        channel: () => new Channel<StreamEvent>(),
        open: (onEvent) => invoke<number>("subscribe_stream", { onEvent }),
        close: (subscriptionId) =>
          invoke("unsubscribe_stream", { subscriptionId }),
        handler,
      }),
    { joinAfterFirst: true },
  );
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
    aacExport: navigator.userAgent.includes("Windows"),
    openRecorderWindow: () => invoke("open_recorder_window"),
    showMainWindow: () => invoke("show_main_window"),
    closeRecorderWindow: () => invoke("close_recorder_window"),
    keepRecorderWindow: (recording) => invoke("keep_recorder_window", { recording }),
    dragRecorderWindow: () => invoke("drag_recorder_window"),
    ...(navigator.userAgent.includes("Mac") ? {} : { windowFrame: windowFrame() }),
    setTaskbarStatus: (status: TaskbarStatus) =>
      invoke("set_taskbar_status", { status }),
    notify: (title: string, body: string) => invoke("notify", { title, body }),
    setAlarm: (at) => invoke("set_alarm", { at }),
    onAlarm(handler: () => void): Unsubscribe {
      let active = true;
      let unlisten: (() => void) | undefined;
      void listen("app-alarm", () => {
        if (active) handler();
      }).then((fn) => {
        if (active) unlisten = fn;
        else fn();
      });
      return () => {
        active = false;
        unlisten?.();
      };
    },
    documentsDir: () => invoke<string>("documents_dir"),
    onCloseRequested(handler: () => void): Unsubscribe {
      let active = true;
      let unlisten: (() => void) | undefined;
      void listen("app-close-requested", () => {
        // 受け取ったことを先に返す（返事が無いと、本体が「画面が応答していません」を出す）。
        void Promise.resolve(invoke("close_request_received")).catch(() => {});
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
    subscribe: coreEvents,
    subscribeStream: streamEvents,
  };
}

/** 主のウィンドウは OS のタイトルバーを出さずに作る（`open_main_window`）。操作は本体のコマンドで行う。 */
function windowFrame(): WindowFrame {
  const act = (action: "drag" | "minimize" | "toggleMaximize" | "close") => () =>
    void invoke("main_window_action", { action }).catch(() => {});
  return {
    system: navigator.userAgent.includes("Windows") ? "windows" : "linux",
    drag: act("drag"),
    minimize: act("minimize"),
    toggleMaximize: act("toggleMaximize"),
    close: act("close"),
    onMaximized(handler) {
      let active = true;
      const offs: (() => void)[] = [];
      const keep = (off: () => void) => {
        if (active) offs.push(off);
        else off();
      };
      const alive = () => void Promise.resolve(invoke("page_alive")).catch(() => {});
      void listen<boolean>("app-maximized", (event) => active && handler(event.payload))
        .then(async (off) => {
          keep(off);
          const now = await invoke<boolean>("main_window_maximized");
          if (active) handler(now);
        })
        .catch(() => {});
      // 答えないと、画面が固まったものとして本体が OS のタイトルバーを出す。
      void listen("app-page-ping", alive)
        .then((off) => {
          keep(off);
          if (active) alive();
        })
        .catch(() => {});
      return () => {
        active = false;
        for (const off of offs) off();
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
