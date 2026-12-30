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
import { tr } from "../i18n.ts";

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
            aria-label={tr("homeNewProject.buttonLabel", { title })}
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
          {tr("homeNewProject.text")}
        </h2>
        <span className={styles.groupHint}>
          <Upload size={14} aria-hidden="true" />
          {tr("homeNewProject.text2")}
        </span>
      </div>
      <div className={styles.starts}>
        <StartCard
          icon={Mic}
          title={tr("homeNewProject.title")}
          lead={tr("homeNewProject.lead")}
          notes={[
            tr("homeNewProject.notes"),
            tr("homeNewProject.notes2"),
            tr("homeNewProject.notes3"),
            tr("homeNewProject.notes4"),
          ]}
        >
          {onCommand && (
            <RecordingSourcePicker inputDevices={inputDevices} onCommand={onCommand} backend={backend} />
          )}
          <Button className={ws.cardAction} variant="primary" onClick={onStartRecording}>
            {tr("homeNewProject.text3")}
          </Button>
        </StartCard>
        <StartCard
          icon={FileAudio}
          title={tr("homeNewProject.title2")}
          lead={tr("homeNewProject.lead2")}
          notes={[
            tr("homeNewProject.notes5"),
            tr("homeNewProject.notes6", { list: list(AUDIO_EXTENSIONS) }),
            tr("homeNewProject.notes7", { list: list(VIDEO_EXTENSIONS) }),
            tr("homeNewProject.notes8"),
          ]}
        >
          <div className={ws.cardActions}>
            <Button onClick={() => onChooseMedia("video")}>{tr("homeNewProject.text4")}</Button>
            <Button variant="primary" onClick={() => onChooseMedia("audio")}>
              {tr("homeNewProject.text5")}
            </Button>
          </div>
        </StartCard>
        <StartCard
          icon={Layers}
          title={tr("homeNewProject.title3")}
          lead={tr("homeNewProject.lead3")}
          notes={[
            tr("homeNewProject.notes9"),
            tr("homeNewProject.notes10"),
            tr("homeNewProject.notes11"),
            tr("homeNewProject.notes12"),
          ]}
        >
          <Button className={ws.cardAction} onClick={() => onChooseMedia("batch")}>
            {tr("homeNewProject.text6")}
          </Button>
        </StartCard>
        <StartCard
          icon={FilePlus}
          title={tr("homeNewProject.title4")}
          lead={tr("homeNewProject.lead4")}
          notes={[
            tr("homeNewProject.notes13"),
            tr("homeNewProject.notes14"),
          ]}
        >
          <Button className={ws.cardAction} onClick={onNewProject}>
            {tr("homeNewProject.text7")}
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
