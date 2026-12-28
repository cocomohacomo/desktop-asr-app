// 入力デバイスの一覧と選択の Mock（UX-06）。
import type {
  Command,
  CommandResult,
  CoreEvent,
  InputDeviceView,
  InputDevicesView,
  StreamEvent,
} from "@desktop-asr/contract";
import { amplitudeDbfs } from "../../app/inputLevel.ts";

const DEVICES: InputDeviceView[] = [
  {
    id: "mock-default",
    name: "内蔵マイク",
    isDefault: true,
    channels: 1,
    sampleRate: 48_000,
    loopback: false,
  },
  {
    id: "mock-usb",
    name: "USB オーディオインターフェース",
    isDefault: false,
    channels: 2,
    sampleRate: 44_100,
    loopback: false,
  },
  {
    id: "loopback:default",
    name: "PC の音（既定の出力: スピーカー）",
    isDefault: false,
    channels: 2,
    sampleRate: 48_000,
    loopback: true,
  },
  {
    id: "loopback:mock-headphones",
    name: "PC の音: ヘッドホン",
    isDefault: false,
    channels: 2,
    sampleRate: 48_000,
    loopback: true,
  },
];

export interface InputDeviceState {
  selected: string | null;
  channels: number[] | null;
  /** 入力レベルの確認のタイマー。 */
  levelTest: ReturnType<typeof setInterval> | null;
}

/** 選択が無ければ Web会議（コアと同じ）。 */
function isMeeting(state: InputDeviceState): boolean {
  return state.selected === null || state.selected.startsWith("meeting:");
}

function exists(id: string): boolean {
  const listed = (x: string) => DEVICES.some((d) => d.id === x);
  if (!id.startsWith("meeting:")) return id === "mic:default" || listed(id);
  if (id === "meeting:default") return true;
  const [mic = "", output = ""] = id.slice("meeting:".length).split("|");
  return (mic === "" || listed(mic)) && (output === "" || listed(`loopback:${output}`));
}

function activeDevice(state: InputDeviceState): InputDeviceView | undefined {
  return state.selected && state.selected !== "mic:default"
    ? DEVICES.find((d) => d.id === state.selected)
    : DEVICES.find((d) => d.isDefault);
}

function stopTest(state: InputDeviceState) {
  if (state.levelTest !== null) clearInterval(state.levelTest);
  state.levelTest = null;
}

function view(state: InputDeviceState): InputDevicesView {
  return {
    devices: DEVICES,
    selected: state.selected,
    selectedMissing:
      state.selected !== null && !exists(state.selected),
    error: null,
    selectedChannels: state.channels,
    levelTest: state.levelTest !== null,
    loopbackSupported: true,
  };
}

export function handleInputDeviceCommand(
  command: Command,
  state: InputDeviceState,
  emitAll: (events: CoreEvent[]) => void,
  emitStream: (event: StreamEvent) => void = () => {},
): CommandResult | null {
  if (command.type === "SetInputChannels") {
    const picked = command.channels ? [...new Set(command.channels)] : null;
    if (picked && picked.length === 0) {
      return {
        status: "rejected",
        code: "InvalidSetting",
        message: "使う入力チャンネルを 1 つ以上選んでください。",
      };
    }
    if (isMeeting(state)) {
      return {
        status: "rejected",
        code: "InvalidSetting",
        message: "Web会議の録音では、マイクと PC の音の両方を使います。",
      };
    }
    const total = activeDevice(state)?.channels ?? null;
    const over = picked?.find((c) => total !== null && c >= total);
    if (over !== undefined) {
      return {
        status: "rejected",
        code: "InvalidSetting",
        message: `入力チャンネル ${over + 1} はありません（このデバイスは ${total} チャンネル）。`,
      };
    }
    stopTest(state);
    state.channels = picked;
    emitAll([{ type: "InputDevicesChanged", devices: view(state) }]);
    return { status: "accepted" };
  }
  if (command.type === "SetInputLevelTest") {
    stopTest(state);
    if (command.active) {
      const device = activeDevice(state);
      const meeting = isMeeting(state);
      const count = meeting ? 2 : state.channels?.length ?? device?.channels ?? 1;
      const started = Date.now();
      state.levelTest = setInterval(() => {
        // PC の音は「4 秒鳴って 3 秒止まる」を繰り返す（無音の表示も確かめられるように）。
        const quiet = (Date.now() - started) % 7000 >= 4000;
        emitStream({
          type: "InputLevel",
          channels: Array.from({ length: count }, (_, i) =>
            quiet && (device?.loopback === true || (meeting && i === 1)) ? -120 : amplitudeDbfs((0.1 + Math.random() * 0.5) / (i + 1)),
          ),
        });
      }, 50);
    }
    emitAll([{ type: "InputDevicesChanged", devices: view(state) }]);
    return { status: "accepted" };
  }
  if (command.type === "RequestInputDevices") {
    emitAll([{ type: "InputDevicesChanged", devices: view(state) }]);
    return { status: "accepted" };
  }
  if (command.type === "SetInputDevice") {
    const id = command.deviceId?.trim() || null;
    if (id && !exists(id)) {
      return {
        status: "rejected",
        code: "UnknownItem",
        message: "選んだ入力デバイスが見つかりません。一覧を更新してください。",
      };
    }
    if (state.selected !== id) state.channels = null;
    stopTest(state);
    state.selected = id;
    emitAll([{ type: "InputDevicesChanged", devices: view(state) }]);
    return { status: "accepted" };
  }
  return null;
}
