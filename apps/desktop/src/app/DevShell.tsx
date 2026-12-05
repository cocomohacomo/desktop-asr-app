// 骨格確認用の仮画面。pen.dev のデザイン（APP-01〜）に沿った画面で置き換える（UI担当）。
// 契約どおりにイベントを受け取り、差分を適用し、コマンドの拒否理由を出せることだけを確かめる。
import {
  CONTRACT_VERSION,
  applyPatch,
  type CommandResult,
  type DocumentView,
  type StatusView,
} from "@desktop-asr/contract";
import { useEffect, useState } from "react";
import type { Backend } from "../backend/index.ts";

function seconds(samples: number, rate: number): string {
  return (samples / rate).toFixed(1);
}

export function DevShell({ backend }: { backend: Backend }) {
  const [doc, setDoc] = useState<DocumentView | null>(null);
  const [status, setStatus] = useState<StatusView | null>(null);
  const [canUndo, setCanUndo] = useState(false);
  const [coreVersion, setCoreVersion] = useState<string | null>(null);
  const [lastResult, setLastResult] = useState<CommandResult | null>(null);

  useEffect(() => {
    void backend.contractVersion().then(setCoreVersion);
    return backend.subscribe((event) => {
      switch (event.type) {
        case "DocumentSnapshot":
          setDoc(event.document);
          break;
        case "DocumentPatch":
          setDoc((current) => {
            const next = current && applyPatch(current, event.patch);
            if (!next) void backend.invoke({ type: "GetDocumentSnapshot" });
            return next ?? current;
          });
          break;
        case "StatusChanged":
          setStatus(event.status);
          break;
        case "UndoStateChanged":
          setCanUndo(event.canUndo);
          break;
        default:
          break;
      }
    });
  }, [backend]);

  const run = async (command: Parameters<Backend["invoke"]>[0]) =>
    setLastResult(await backend.invoke(command));
  const rate = doc?.audio?.sampleRate ?? 16_000;

  return (
    <main style={{ fontFamily: "system-ui, sans-serif", padding: 16 }}>
      <h1 style={{ fontSize: 18 }}>Desktop ASR（骨格確認用）</h1>
      <p>
        Backend: {backend.kind} / 契約 UI {CONTRACT_VERSION}・コア{" "}
        {coreVersion ?? "…"}
        {coreVersion && coreVersion !== CONTRACT_VERSION && "（不一致）"}
        {" / "}版 {doc?.docRevision ?? "…"} / 録音 {status?.recording.state ?? "…"}
      </p>
      <p>
        <button
          type="button"
          disabled={!canUndo}
          onClick={() => void run({ type: "Undo" })}
        >
          元に戻す
        </button>{" "}
        {lastResult?.status === "rejected" && (
          <span role="alert">
            {lastResult.code}: {lastResult.message}
          </span>
        )}
      </p>
      <ol>
        {doc?.segments.map((s) => (
          <li key={s.id}>
            <small>
              {seconds(s.start, rate)}–{seconds(s.end, rate)}s
              {s.timePrecision === "chunk" && "（Chunk精度）"}
              {s.editProtected && "（編集済み）"}
            </small>{" "}
            {s.text}{" "}
            <button
              type="button"
              onClick={() =>
                void run({
                  type: "CommitSegmentEdit",
                  baseDocRevision: doc.docRevision,
                  ops: [
                    {
                      kind: "insert",
                      at: { segmentId: s.id, offset: [...s.text].length },
                      text: "！",
                    },
                  ],
                })
              }
            >
              末尾に「！」
            </button>
          </li>
        ))}
      </ol>
    </main>
  );
}
