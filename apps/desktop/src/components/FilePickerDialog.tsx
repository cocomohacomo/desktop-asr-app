import { t } from "../locales/index.ts";
import { ArrowUp, File, FileAudio, FileText, FileVideo, Folder, HardDrive } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import type { Backend, DirEntry } from "../backend/Backend.ts";
import { formatDateTime } from "../app/format.ts";
import { Button } from "./Button.tsx";
import { IconButton } from "./IconButton.tsx";
import styles from "./FilePickerDialog.module.css";

export type FilePickerMode = "open" | "openMany" | "save" | "folder";

export interface FilePickerProps {
  title: string;
  confirmLabel: string;
  mode: FilePickerMode;
  /** 見せるファイルの種類（拡張子は小文字・ドットなし）。無ければすべて。 */
  filter?: { label: string; extensions: readonly string[] } | null;
  /** 最初のパス（ファイルかフォルダ。保存ならファイル名まで）。 */
  initialPath?: string;
  backend?: Pick<Backend, "fileRoots" | "listDirectory">;
  /** 選んだパス（複数は改行でつなぐ）。 */
  onConfirm: (value: string) => void;
  onCancel: () => void;
}

function dirOf(path: string): string {
  const at = path.replace(/\/+$/, "").lastIndexOf("/");
  return at > 0 ? path.slice(0, at) : path;
}

function baseOf(path: string): string {
  const trimmed = path.replace(/\/+$/, "");
  return trimmed.slice(trimmed.lastIndexOf("/") + 1);
}

function join(dir: string, name: string): string {
  return `${dir.replace(/\/+$/, "")}/${name}`;
}

function extOf(name: string): string {
  const at = name.lastIndexOf(".");
  return at > 0 ? name.slice(at + 1).toLowerCase() : "";
}

function sizeText(bytes?: number): string {
  if (bytes == null) return "";
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 ** 2) return `${Math.round(bytes / 1024)} KB`;
  if (bytes < 1024 ** 3) return `${(bytes / 1024 ** 2).toFixed(1)} MB`;
  return `${(bytes / 1024 ** 3).toFixed(1)} GB`;
}

const AUDIO = ["wav", "mp3", "m4a", "flac", "ogg", "aac", "wma", "opus"];
const VIDEO = ["mp4", "mov", "mkv", "webm", "avi"];
const TEXT = ["txt", "srt", "vtt", "csv", "json", "docx", "vdoc"];

function iconOf(entry: DirEntry) {
  if (entry.kind === "dir") return Folder;
  const ext = extOf(entry.name);
  if (AUDIO.includes(ext)) return FileAudio;
  if (VIDEO.includes(ext)) return FileVideo;
  if (TEXT.includes(ext)) return FileText;
  return File;
}

/**
 * アプリのファイル・フォルダ選択ウィンドウ。OS のダイアログを使えないとき（Mock・試験の設定）に出す。
 * 左によく使う場所、右にフォルダの中身。上の欄にパスを直接打っても選べる（Enter で確定）。
 */
export function FilePickerDialog({
  title,
  confirmLabel,
  mode,
  filter = null,
  initialPath = "",
  backend,
  onConfirm,
  onCancel,
}: FilePickerProps) {
  const browsable = Boolean(backend?.listDirectory);
  const [roots, setRoots] = useState<{ label: string; path: string }[]>([]);
  const [dir, setDir] = useState<string | null>(null);
  const [entries, setEntries] = useState<DirEntry[] | null>(null);
  const [value, setValue] = useState(initialPath);
  const [selected, setSelected] = useState<ReadonlySet<string>>(new Set());
  const lastClicked = useRef<string | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);

  // 最初のフォルダ: 最初のパスのフォルダ（無ければよく使う場所の先頭）。
  useEffect(() => {
    if (!backend?.listDirectory) return;
    let alive = true;
    void (async () => {
      const list = (await backend.fileRoots?.()) ?? [];
      if (!alive) return;
      setRoots(list);
      const first = initialPath.split(/[\n,;]/)[0]?.trim() ?? "";
      const candidates = [
        mode === "folder" && first ? first : null,
        first ? dirOf(first) : null,
        list[0]?.path ?? null,
      ].filter((p): p is string => Boolean(p));
      for (const candidate of candidates) {
        const found = await backend.listDirectory!(candidate);
        if (!alive) return;
        if (found) {
          setDir(candidate);
          setEntries(found);
          return;
        }
      }
    })();
    return () => {
      alive = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const go = async (path: string) => {
    const found = await backend?.listDirectory?.(path);
    if (!found) return;
    setDir(path);
    setEntries(found);
    setSelected(new Set());
    if (mode === "save") setValue(join(path, baseOf(value) || t("common.untitled")));
    else if (mode === "folder") setValue(path);
  };

  const shown = useMemo(() => {
    const list = (entries ?? []).filter((e) => {
      if (e.kind === "dir") return true;
      if (mode === "folder") return false;
      return !filter || filter.extensions.includes(extOf(e.name));
    });
    return list.sort((a, b) =>
      a.kind !== b.kind ? (a.kind === "dir" ? -1 : 1) : a.name.localeCompare(b.name, "ja"),
    );
  }, [entries, filter, mode]);

  const pick = (entry: DirEntry, event: { ctrlKey: boolean; metaKey: boolean; shiftKey: boolean }) => {
    if (!dir) return;
    const path = join(dir, entry.name);
    if (entry.kind === "dir") {
      if (mode === "folder") setValue(path);
      setSelected(new Set([path]));
      return;
    }
    let next: Set<string>;
    if (mode === "openMany" && (event.ctrlKey || event.metaKey)) {
      next = new Set(selected);
      if (next.has(path)) next.delete(path);
      else next.add(path);
    } else if (mode === "openMany" && event.shiftKey && lastClicked.current) {
      const files = shown.filter((e) => e.kind === "file").map((e) => join(dir, e.name));
      const a = files.indexOf(lastClicked.current);
      const b = files.indexOf(path);
      next = new Set(files.slice(Math.min(a, b), Math.max(a, b) + 1));
    } else {
      next = new Set([path]);
    }
    lastClicked.current = path;
    setSelected(next);
    setValue(mode === "save" ? path : [...next].join(", "));
  };

  const open = (entry: DirEntry) => {
    if (!dir) return;
    if (entry.kind === "dir") void go(join(dir, entry.name));
    else submit(join(dir, entry.name));
  };

  const paths = (raw: string) =>
    raw
      .split(/[\n,;]/)
      .map((p) => p.trim())
      .filter(Boolean);
  const submit = (raw = value) => {
    const list = paths(raw);
    if (list.length === 0) return;
    onConfirm((mode === "openMany" ? list : list.slice(0, 1)).join("\n"));
  };

  const crumbs = useMemo(() => {
    if (!dir) return [];
    const parts = dir.split("/").filter(Boolean);
    return parts.map((name, i) => ({ name, path: parts.slice(0, i + 1).join("/") }));
  }, [dir]);

  const hint =
    mode === "openMany"
      ? t("filePickerDialog.hintMultiple")
      : mode === "save"
        ? t("filePickerDialog.hintSave")
        : mode === "folder"
          ? t("filePickerDialog.hintFolder")
          : "";

  return (
    <div className={styles.backdrop} role="presentation" onMouseDown={(e) => e.target === e.currentTarget && onCancel()}>
      <div
        className={styles.window}
        role="dialog"
        aria-modal="true"
        aria-labelledby="file-picker-title"
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            e.preventDefault();
            onCancel();
          }
        }}
      >
        <h2 id="file-picker-title" className={styles.title}>
          {title}
        </h2>
        <label className={styles.location}>
          <span className={styles.locationLabel}>
            {mode === "folder" ? t("filePickerDialog.folder") : mode === "save" ? t("common.destination") : t("filePickerDialog.file")}
          </span>
          <input
            ref={inputRef}
            className={styles.input}
            aria-label={t("filePickerDialog.path")}
            value={value}
            autoFocus
            spellCheck={false}
            onChange={(e) => setValue(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !e.nativeEvent.isComposing) {
                e.preventDefault();
                submit();
              }
            }}
          />
        </label>
        {browsable && (
          <div className={styles.body}>
            <nav className={styles.places} aria-label={t("filePickerDialog.places")}>
              {roots.map((root) => (
                <button
                  key={root.path}
                  type="button"
                  className={[styles.place, dir === root.path ? styles.placeActive : ""]
                    .filter(Boolean)
                    .join(" ")}
                  onClick={() => void go(root.path)}
                >
                  {roots.every((r) => r.path.startsWith(root.path)) ? <HardDrive size={15} aria-hidden="true" /> : <Folder size={15} aria-hidden="true" />}
                  {root.label}
                </button>
              ))}
            </nav>
            <div className={styles.main}>
              <div className={styles.crumbs}>
                <IconButton
                  icon={ArrowUp}
                  label={t("filePickerDialog.label")}
                  disabled={!dir || crumbs.length <= 1}
                  onClick={() => dir && void go(dirOf(dir))}
                />
                <ol className={styles.crumbList} aria-label={t("filePickerDialog.currentFolder")}>
                  {crumbs.map((c, i) => (
                    <li key={c.path}>
                      <button
                        type="button"
                        className={styles.crumb}
                        aria-current={i === crumbs.length - 1 ? "location" : undefined}
                        onClick={() => void go(c.path)}
                      >
                        {c.name}
                      </button>
                    </li>
                  ))}
                </ol>
              </div>
              <div className={styles.listHead} aria-hidden="true">
                <span>{t("filePickerDialog.columnName")}</span>
                <span>{t("filePickerDialog.columnModified")}</span>
                <span className={styles.num}>{t("filePickerDialog.columnSize")}</span>
              </div>
              <ul className={styles.list} role="listbox" aria-label={t("filePickerDialog.folderContents")} aria-multiselectable={mode === "openMany"}>
                {shown.map((entry) => {
                  const path = dir ? join(dir, entry.name) : entry.name;
                  const Icon = iconOf(entry);
                  return (
                    <li
                      key={entry.name}
                      role="option"
                      aria-selected={selected.has(path)}
                      className={[styles.row, selected.has(path) ? styles.selected : ""]
                        .filter(Boolean)
                        .join(" ")}
                      onClick={(e) => pick(entry, e)}
                      onDoubleClick={() => open(entry)}
                    >
                      <span className={styles.name}>
                        <Icon size={16} aria-hidden="true" className={entry.kind === "dir" ? styles.dirIcon : styles.fileIcon} />
                        {entry.name}
                      </span>
                      <span className={styles.meta}>{entry.modified ? formatDateTime(entry.modified) : ""}</span>
                      <span className={`${styles.meta} ${styles.num}`}>{entry.kind === "file" ? sizeText(entry.size) : ""}</span>
                    </li>
                  );
                })}
                {entries && shown.length === 0 && (
                  <li className={styles.empty}>
                    {mode === "folder" ? t("filePickerDialog.noFolders") : t("filePickerDialog.noFiles")}
                  </li>
                )}
              </ul>
            </div>
          </div>
        )}
        <div className={styles.footer}>
          <span className={styles.filter}>
            {filter ? t("filePickerDialog.fileKind", { label: filter.label, extensions: filter.extensions.map((e) => `.${e}`).join(" ") }) : ""}
            {hint && <span className={styles.hint}>{hint}</span>}
          </span>
          <span className={styles.actions}>
            <Button onClick={onCancel}>{t("common.cancel")}</Button>
            <Button variant="primary" disabled={paths(value).length === 0} onClick={() => submit()}>
              {confirmLabel}
            </Button>
          </span>
        </div>
      </div>
    </div>
  );
}
