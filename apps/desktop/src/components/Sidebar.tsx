import type {
  Command,
  CommandResult,
  InputDevicesView,
  PlaybackView,
  StatusView,
} from "@desktop-asr/contract";
import {
  AudioLines,
  BookA,
  BookOpenCheck,
  Contact,
  Fingerprint,
  Focus,
  History,
  House,
  Info,
  Keyboard,
  Mic,
  Moon,
  NotebookPen,
  Pause,
  PictureInPicture2,
  Play,
  Redo2,
  Settings,
  SlidersHorizontal,
  Square,
  Sun,
  Undo2,
  UsersRound,
  ZoomIn,
  ZoomOut,
  type LucideIcon,
} from "lucide-react";
import { useContext, useEffect, useRef } from "react";
import { resolvedScheme } from "../app/appearance.ts";
import { keysLabel, type ShortcutAction } from "../app/keyboardShortcuts.ts";
import { ShortcutBindingsContext, withShortcut } from "../app/shortcutHints.tsx";
import {
  SIDEBAR_COMMANDS,
  SIDEBAR_GROUPS,
  sidebarShows,
  type SidebarCommand,
  type SidebarCommandId,
} from "../app/sidebarCommands.ts";
import { useUiPrefs } from "../app/uiPrefs.ts";
import { IconButton, type IconButtonProps } from "./IconButton.tsx";
import { PlaybackControls, withKey } from "./PlaybackControls.tsx";
import { PopoverButton } from "./PopoverButton.tsx";
import { RecognitionButton } from "./RecognitionButton.tsx";
import { activeSource } from "./RecordingSourcePicker.tsx";
import { SidebarCommandList } from "./SidebarCommandList.tsx";
import styles from "./Sidebar.module.css";

const ICONS: Partial<Record<SidebarCommandId, LucideIcon>> = {
  home: House,
  projectInfo: Info,
  changeHistoryAll: History,
  openDictionaries: BookA,
  openMiniWindow: PictureInPicture2,
  undo: Undo2,
  redo: Redo2,
  editNote: NotebookPen,
  toggleProofread: BookOpenCheck,
  nextReview: AudioLines,
  manageSpeakers: UsersRound,
  toggleSpeakerNames: Contact,
  openVoiceprints: Fingerprint,
  focusMode: Focus,
  shortcutList: Keyboard,
  zoomIn: ZoomIn,
  zoomOut: ZoomOut,
};

export interface SidebarProps {
  /** 名前つきで広げている（畳むとアイコンだけ）。 */
  open: boolean;
  /** 狭い窓で広げているとき、本文に重ねて出す。 */
  overlay: boolean;
  /** 重ねて出しているのを閉じる。 */
  onDismiss: () => void;
  /** 録音中（一時停止中も含む）。 */
  recording: boolean;
  paused: boolean;
  /** マイクを開き直していて、まだ再開できない。 */
  waitingDevice: boolean;
  hasContent: boolean;
  hasAudio: boolean;
  hasProject: boolean;
  readOnly: boolean;
  saving: boolean;
  asrRunning: boolean;
  recognitionDisabledReason: string | undefined;
  inputDevices: InputDevicesView | null;
  asr: StatusView["asr"] | undefined;
  playback: PlaybackView | null;
  sampleRate: number;
  canUndo: boolean;
  canRedo: boolean;
  undoLabel: string | null;
  redoLabel: string | null;
  showSpeakers: boolean;
  /** 録音のミニウィンドウを使えるか。 */
  miniWindow: boolean;
  settingsOpen: boolean;
  run: (command: Command) => Promise<CommandResult>;
  /** キーと同じ操作を行う。 */
  onAction: (action: ShortcutAction) => void;
  onSetPoint: (point: "a" | "b") => void;
}

/**
 * 編集画面の左のサイドバー（APP-01 v4.0）。保存・検索・共有のほかのコマンドをまとめる。広げると
 * 名前つき、畳むとアイコンだけになる。出すコマンドは設定 › 表示か、下の「コマンドを選ぶ」で変える。
 */
export function Sidebar(props: SidebarProps) {
  const { open, overlay, onDismiss, recording, paused, readOnly, saving, asrRunning, run, onAction } = props;
  const bindings = useContext(ShortcutBindingsContext);
  const prefs = useUiPrefs();
  const dark = resolvedScheme(prefs) === "dark";
  const ref = useRef<HTMLElement>(null);

  const dismiss = useRef(onDismiss);
  dismiss.current = onDismiss;
  useEffect(() => {
    if (!overlay) return;
    const outside = (event: PointerEvent) => {
      const target = event.target as Element;
      // 広げる・畳むボタンは、自分で開け閉めする。
      if (ref.current?.contains(target) || target.closest("[data-sidebar-toggle], [data-nontext]")) return;
      dismiss.current();
    };
    window.addEventListener("pointerdown", outside, true);
    return () => window.removeEventListener("pointerdown", outside, true);
  }, [overlay]);

  const labels = open ? "row" : "none";
  const tiles = !open || prefs.buttonSize === "small" ? "none" : "all";
  const shows = (id: SidebarCommandId) => sidebarShows(prefs.sidebar.commands, id);

  /** 今の状態で変わる見た目と、押せるか。 */
  const state = ({ id }: SidebarCommand): Partial<IconButtonProps> => {
    switch (id) {
      case "projectInfo":
        return { disabled: !props.hasProject };
      case "undo":
        return {
          disabled: !props.canUndo || saving || readOnly,
          tip: props.undoLabel
            ? `直前の操作（${props.undoLabel}）を取り消します。`
            : "直前の操作を取り消します。今は取り消す操作がありません。",
        };
      case "redo":
        return {
          disabled: !props.canRedo || saving || readOnly,
          ...(props.redoLabel
            ? { tip: `取り消した操作（${props.redoLabel}）を、もう一度行います。` }
            : {}),
        };
      case "editNote":
      case "toggleProofread":
        return { disabled: readOnly || !props.hasContent };
      case "toggleSpeakerNames":
        return { pressed: props.showSpeakers };
      case "focusMode":
        return { pressed: prefs.focusMode };
      case "toggleTheme":
        return { icon: dark ? Sun : Moon, text: dark ? "ライト" : "ダーク" };
      default:
        return {};
    }
  };

  const recordButtons = shows("toggleRecording") && (
    <span key="toggleRecording" className={styles.stack}>
      <IconButton
        icon={recording ? Square : Mic}
        text={recording ? "録音停止" : "録音"}
        label={withKey(recording ? "録音を止める" : "録音を始める", bindings.toggleRecording[0])}
        tip={
          recording
            ? "録音を終えます。次の録音は新しい文書になるので、続けて録るときは「録音休止」を使います。"
            : `${
                {
                  meeting: "マイクと PC の音（Web会議の相手の声）の両方",
                  mic: "マイクの音",
                  loopback: "PC で鳴っている音",
                }[activeSource(props.inputDevices).kind]
              }を録りながら、話した内容を文字にします。${
                props.hasContent ? "今の文書とは別の、新しい文書に録ります。" : ""
              }`
        }
        tone="recording"
        pressed={recording}
        disabled={readOnly || (!recording && (asrRunning || saving))}
        onClick={() => onAction("toggleRecording")}
      />
      {recording && (
        <IconButton
          icon={paused ? Play : Pause}
          text={paused ? "録音再開" : "録音休止"}
          label={withKey(paused ? "録音を再開する" : "録音を一時停止する", bindings.pauseRecording[0])}
          tip={
            paused
              ? "同じ文書に、続きから録音します。"
              : "録音を休みます。再開すると、同じ文書に続けて録れます。"
          }
          tone="recording"
          pressed={paused}
          disabled={paused && props.waitingDevice}
          onClick={() => onAction("pauseRecording")}
        />
      )}
    </span>
  );

  const button = (command: SidebarCommand) => {
    if (command.id === "toggleRecording") return recordButtons;
    if (command.id === "startRecognition") {
      // 動いている間は、隠していても止められるように出す。
      return (
        (shows("startRecognition") || props.asr?.jobId) && (
          <RecognitionButton
            key={command.id}
            asr={props.asr}
            disabledReason={props.recognitionDisabledReason}
            startKeys={keysLabel(bindings, "startRecognition")}
            stopKey={bindings.stopRecognition[0]}
            onCommand={run}
          />
        )
      );
    }
    if (!shows(command.id)) return null;
    if (command.id === "openMiniWindow" && !props.miniWindow) return null;
    const action = command.id as ShortcutAction;
    const now = state(command);
    const text = now.text ?? command.text;
    return (
      <IconButton
        key={command.id}
        icon={ICONS[command.id] ?? Info}
        tip={command.tip}
        {...now}
        text={text}
        label={withShortcut(action === "toggleTheme" ? `${text}の画面にする` : text, bindings, action)}
        onClick={() => onAction(action)}
      />
    );
  };

  const groups = SIDEBAR_GROUPS.map((group) => {
    const commands = SIDEBAR_COMMANDS.filter((c) => c.group === group);
    if (group === "再生") {
      return {
        group,
        labels: tiles,
        content: commands.some((c) => shows(c.id)) && (
          <PlaybackControls
            playback={props.playback}
            onCommand={run}
            onTogglePlay={() => onAction("togglePlayback")}
            onSeekBy={(seconds) => onAction(seconds < 0 ? "seekBack" : "seekForward")}
            onSetPoint={props.onSetPoint}
            sampleRate={props.sampleRate}
            disabled={!props.hasAudio}
            shows={shows}
            keys={{
              play: bindings.togglePlayback[0],
              loop: bindings.cyclePlaybackMode[0],
              back: bindings.seekBack[0],
              forward: bindings.seekForward[0],
              a: bindings.setLoopA[0],
              b: bindings.setLoopB[0],
              stop: bindings.stopPlayback[0],
              clear: bindings.clearLoopPoints[0],
              off: bindings.loopOff[0],
              segment: bindings.loopSegment[0],
              range: bindings.loopRange[0],
            }}
          />
        ),
      };
    }
    // 元に戻す・やり直しは、対で使うので横に並べる。
    const pair = commands.filter((c) => c.id === "undo" || c.id === "redo").map(button).filter(Boolean);
    const rest = commands.filter((c) => c.id !== "undo" && c.id !== "redo").map(button).filter(Boolean);
    return {
      group,
      labels: undefined,
      content: pair.length + rest.length > 0 && (
        <>
          {pair.length > 0 && (
            <div className={styles.pair} data-command-labels={tiles}>
              {pair}
            </div>
          )}
          {rest.length > 0 && (
            <div className={styles.stack} data-command-labels={labels}>
              {rest}
            </div>
          )}
        </>
      ),
    };
  }).filter((g) => g.content);

  return (
    <nav
      ref={ref}
      className={`${styles.sidebar} ${overlay ? styles.overlay : ""}`}
      aria-label="コマンド"
      data-sidebar={open ? "open" : "closed"}
    >
      <div className={styles.scroll}>
        {groups.map(({ group, labels: mode, content }) => (
          <div
            key={group}
            className={styles.group}
            role="group"
            aria-label={group}
            data-command-labels={mode}
          >
            {open && (
              <span className={styles.heading} aria-hidden="true">
                {group}
              </span>
            )}
            {content}
          </div>
        ))}
      </div>
      <div className={styles.foot} data-command-labels={labels}>
        <IconButton
          icon={Settings}
          text="設定"
          label={withShortcut("設定", bindings, "openSettings")}
          tip="文字起こし・話者・辞書・表示・キーなどを、使いやすいように変えます。"
          pressed={props.settingsOpen}
          aria-expanded={props.settingsOpen}
          onClick={() => onAction("openSettings")}
        />
        <PopoverButton
          icon={SlidersHorizontal}
          label="サイドバーのコマンドを選ぶ"
          tip="ここに出すコマンドを選びます。設定の「表示」でも変えられます。"
          side="right"
        >
          {() => (
            <div className={styles.chooser}>
              <SidebarCommandList />
            </div>
          )}
        </PopoverButton>
      </div>
    </nav>
  );
}
