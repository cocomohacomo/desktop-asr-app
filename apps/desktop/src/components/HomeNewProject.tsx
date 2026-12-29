import type {
  AudioInspectionView,
  Command,
  CommandResult,
  InputDevicesView,
} from "@desktop-asr/contract";
import { FileAudio, FilePlus, Info, Layers, Mic, Upload, type LucideIcon } from "lucide-react";
import { useId, useState, type ReactNode } from "react";
import { AUDIO_EXTENSIONS, VIDEO_EXTENSIONS } from "../app/pathKinds.ts";
import type { Backend } from "../backend/index.ts";
import { Button } from "./Button.tsx";
import { ImportReview } from "./ImportReview.tsx";
import { RecordingSourcePicker } from "./RecordingSourcePicker.tsx";
import styles from "./HomeScreen.module.css";
import ws from "./WorkspaceCards.module.css";

/** 新規プロジェクトの作り方（ホームの 4 つのカード）。 */
/** `media` は音声と動画のどちらも。 */
export type MediaKind = "audio" | "video" | "media" | "batch";

export interface NewProjectImport {
  paths: string[];
  batch: boolean;
  inspection: AudioInspectionView | null;
  savePath: string | null;
  saveFallback: boolean;
  busy: boolean;
  title: string;
}

export interface HomeNewProjectProps {
  /** 選んだファイルの確認中なら、その内容。 */
  pending: NewProjectImport | null;
  onStartRecording: () => void;
  onNewProject: () => void;
  onChooseMedia: (kind: MediaKind) => void;
  onDropPaths: (paths: string[]) => void;
  /** 本番（Tauri）は OS のドロップでパスが届くので、HTML のドロップは見た目だけにする。 */
  nativeDrop: boolean;
  onTitleChange: (title: string) => void;
  onChooseSave: () => void;
  onImport: () => void;
  onCancel: () => void;
  inputDevices?: InputDevicesView | null;
  onCommand?: (command: Command) => Promise<CommandResult>;
  backend?: Backend;
}

function StartCard({
  icon: Icon,
  title,
  lead,
  notes,
  children,
}: {
  icon: LucideIcon;
  title: string;
  /** カードに出す 1 行の説明。 */
  lead: string;
  /** ⓘ で開く詳しい説明（作られるもの・保存先など）。 */
  notes: string[];
  children: ReactNode;
}) {
  const [open, setOpen] = useState(false);
  const id = useId();
  return (
    <section className={`${ws.card} ${styles.start}`} aria-label={title}>
      <div className={styles.startHead}>
        <h3 className={ws.cardTitle}>
          <Icon size={18} aria-hidden="true" />
          {title}
        </h3>
        <span className={styles.infoWrap}>
          <button
            type="button"
            className={styles.info}
            aria-label={`${title}の詳しい説明`}
            aria-expanded={open}
            aria-controls={id}
            onClick={() => setOpen((v) => !v)}
            onBlur={() => setOpen(false)}
            onKeyDown={(e) => {
              if (e.key === "Escape" && open) {
                e.stopPropagation();
                setOpen(false);
              }
            }}
          >
            <Info size={16} aria-hidden="true" />
          </button>
          <ul id={id} role="note" className={`${styles.notes} ${open ? styles.notesOpen : ""}`}>
            {notes.map((note) => (
              <li key={note}>{note}</li>
            ))}
          </ul>
        </span>
      </div>
      <p className={ws.cardText}>{lead}</p>
      {children}
    </section>
  );
}

const list = (items: readonly string[]) => items.map((e) => e.toUpperCase()).join(" / ");

/**
 * ホームの「新規プロジェクト」: すぐ録音・ファイル 1 件・複数ファイル（バッチ）・空のプロジェクト。
 * 各カードに、作られるもの・保存先などの付属情報を並べる。ファイルはここへドロップしても始められる。
 */
export function HomeNewProject({
  pending,
  onStartRecording,
  onNewProject,
  onChooseMedia,
  onDropPaths,
  nativeDrop,
  onTitleChange,
  onChooseSave,
  onImport,
  onCancel,
  inputDevices = null,
  onCommand,
  backend,
}: HomeNewProjectProps) {
  const [dragging, setDragging] = useState(false);
  return (
    <section
      className={`${styles.group} ${dragging ? styles.dropActive : ""}`}
      aria-labelledby="home-new"
      onDragOver={(event) => {
        if (!event.dataTransfer.types.includes("Files")) return;
        event.preventDefault();
        setDragging(true);
      }}
      onDragLeave={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setDragging(false);
      }}
      onDrop={(event) => {
        event.preventDefault();
        setDragging(false);
        if (nativeDrop) return;
        const names = Array.from(event.dataTransfer.files, (f) => f.name);
        if (names.length > 0) onDropPaths(names);
      }}
    >
      <div className={styles.groupHead}>
        <h2 id="home-new" className={styles.groupTitle}>
          新規プロジェクト
        </h2>
        <span className={styles.groupHint}>
          <Upload size={14} aria-hidden="true" />
          ファイルをドロップしても始められます
        </span>
      </div>
      <div className={styles.starts}>
        <StartCard
          icon={Mic}
          title="録音して始める"
          lead="すぐ録音して文字起こし。"
          notes={[
            "空のプロジェクトを作り、すぐ録音とリアルタイムの文字起こしを始めます",
            "Web会議（自分のマイクと相手の声の両方）、マイクだけ、PC の音だけから選べます",
            "一時停止・再開ができ、機器を差し替えても自動で再開",
            "保存先は録音のあとで決めます",
          ]}
        >
          {onCommand && (
            <RecordingSourcePicker inputDevices={inputDevices} onCommand={onCommand} backend={backend} />
          )}
          <Button className={ws.cardAction} variant="primary" onClick={onStartRecording}>
            録音を開始
          </Button>
        </StartCard>
        <StartCard
          icon={FileAudio}
          title="ファイルから作る"
          lead="音声・動画を 1 件取り込む。"
          notes={[
            "検査してから新しいプロジェクトに取り込みます",
            `音声: ${list(AUDIO_EXTENSIONS)}`,
            `動画: ${list(VIDEO_EXTENSIONS)}（音声を取り出します）`,
            "原本は変更せず .vdoc に保持。保存先は元のフォルダ",
          ]}
        >
          <div className={ws.cardActions}>
            <Button onClick={() => onChooseMedia("video")}>動画を選ぶ</Button>
            <Button variant="primary" onClick={() => onChooseMedia("audio")}>
              音声を選ぶ
            </Button>
          </div>
        </StartCard>
        <StartCard
          icon={Layers}
          title="まとめて作る"
          lead="複数をバッチで文字起こし。"
          notes={[
            "いくつもの音声・動画を順に文字起こしします",
            "1 ファイルごとに 1 つの .vdoc を作ります",
            "保存先のフォルダを選べます",
            "進み具合は「バッチ処理」で確認・中止",
          ]}
        >
          <Button className={ws.cardAction} onClick={() => onChooseMedia("batch")}>
            ファイルを選ぶ
          </Button>
        </StartCard>
        <StartCard
          icon={FilePlus}
          title="空のプロジェクト"
          lead="空の .vdoc を作る。"
          notes={[
            "あとから録音・音声の取り込みができます",
            "題名・作成者・タグなどは編集画面の「文書情報」で",
          ]}
        >
          <Button className={ws.cardAction} onClick={onNewProject}>
            新規作成
          </Button>
        </StartCard>
      </div>
      {pending && pending.paths.length > 0 && (
        <ImportReview
          paths={pending.paths}
          batch={pending.batch}
          inspection={pending.inspection}
          savePath={pending.savePath}
          saveFallback={pending.saveFallback}
          busy={pending.busy}
          title={pending.title}
          onTitleChange={onTitleChange}
          onChooseSave={onChooseSave}
          onImport={onImport}
          onCancel={onCancel}
        />
      )}
    </section>
  );
}
