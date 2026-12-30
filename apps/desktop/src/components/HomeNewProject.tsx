import { t } from "../locales/index.ts";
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
            aria-label={t("homeNewProject.startCardAriaLabel", { title })}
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
          {t("homeNewProject.title")}
        </h2>
        <span className={styles.groupHint}>
          <Upload size={14} aria-hidden="true" />
          {t("homeNewProject.dropHint")}
        </span>
      </div>
      <div className={styles.starts}>
        <StartCard
          icon={Mic}
          title={t("homeNewProject.recordTitle")}
          lead={t("homeNewProject.recordLead")}
          notes={[
            t("homeNewProject.recordNoteStart"),
            t("homeNewProject.recordNoteSources"),
            t("homeNewProject.recordNotePause"),
            t("homeNewProject.recordNoteSave"),
          ]}
        >
          {onCommand && (
            <RecordingSourcePicker inputDevices={inputDevices} onCommand={onCommand} backend={backend} />
          )}
          <Button className={ws.cardAction} variant="primary" onClick={onStartRecording}>
            {t("homeNewProject.recordButton")}
          </Button>
        </StartCard>
        <StartCard
          icon={FileAudio}
          title={t("homeNewProject.fileTitle")}
          lead={t("homeNewProject.fileLead")}
          notes={[
            t("homeNewProject.fileNoteCheck"),
            t("homeNewProject.fileNoteAudio", { audioExtensions: list(AUDIO_EXTENSIONS) }),
            t("homeNewProject.fileNoteVideo", { videoExtensions: list(VIDEO_EXTENSIONS) }),
            t("homeNewProject.fileNoteOriginal"),
          ]}
        >
          <div className={ws.cardActions}>
            <Button onClick={() => onChooseMedia("video")}>{t("homeNewProject.chooseVideo")}</Button>
            <Button variant="primary" onClick={() => onChooseMedia("audio")}>
              {t("homeNewProject.chooseAudio")}
            </Button>
          </div>
        </StartCard>
        <StartCard
          icon={Layers}
          title={t("homeNewProject.batchTitle")}
          lead={t("homeNewProject.batchLead")}
          notes={[
            t("homeNewProject.batchNoteOrder"),
            t("homeNewProject.batchNoteFiles"),
            t("homeNewProject.batchNoteFolder"),
            t("homeNewProject.batchNoteProgress"),
          ]}
        >
          <Button className={ws.cardAction} onClick={() => onChooseMedia("batch")}>
            {t("homeNewProject.chooseFiles")}
          </Button>
        </StartCard>
        <StartCard
          icon={FilePlus}
          title={t("homeNewProject.emptyTitle")}
          lead={t("homeNewProject.emptyLead")}
          notes={[
            t("homeNewProject.emptyNoteImport"),
            t("homeNewProject.emptyNoteInfo"),
          ]}
        >
          <Button className={ws.cardAction} onClick={onNewProject}>
            {t("homeNewProject.createButton")}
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
