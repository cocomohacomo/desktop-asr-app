// 入力デバイスの一覧と選択の Mock（UX-06）。
import type {
  Command,
  CommandResult,
  CoreEvent,
  InputDeviceView,
  InputDevicesView,
} from "@desktop-asr/contract";

const DEVICES: InputDeviceView[] = [
  {
    id: "mock-default",
    name: "内蔵マイク",
    isDefault: true,
    channels: 1,
    sampleRate: 48_000,
  },
  {
    id: "mock-usb",
    name: "USB オーディオインターフェース",
    isDefault: false,
    channels: 2,
    sampleRate: 44_100,
  },
];

export interface InputDeviceState {
  selected: string | null;
}

function view(state: InputDeviceState): InputDevicesView {
  return {
    devices: DEVICES,
    selected: state.selected,
    selectedMissing:
      state.selected !== null && !DEVICES.some((d) => d.id === state.selected),
    error: null,
  };
}

export function handleInputDeviceCommand(
  command: Command,
  state: InputDeviceState,
  emitAll: (events: CoreEvent[]) => void,
): CommandResult | null {
  if (command.type === "RequestInputDevices") {
    emitAll([{ type: "InputDevicesChanged", devices: view(state) }]);
    return { status: "accepted" };
  }
  if (command.type === "SetInputDevice") {
    const id = command.deviceId?.trim() || null;
    if (id && !DEVICES.some((d) => d.id === id)) {
      return {
        status: "rejected",
        code: "UnknownItem",
        message: "選んだ入力デバイスが見つかりません。一覧を更新してください。",
      };
    }
    state.selected = id;
    emitAll([{ type: "InputDevicesChanged", devices: view(state) }]);
    return { status: "accepted" };
  }
  return null;
}
