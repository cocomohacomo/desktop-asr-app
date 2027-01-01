import type { DocumentView, SegmentView } from "@desktop-asr/contract";
import { useEffect, useMemo, useRef, useState, type RefObject } from "react";
import { matchRange, type FindBarProps } from "../components/FindBar.tsx";
import type { TranscriptApi } from "../components/Transcript.tsx";
import type { BodySelection } from "./documentSelection.ts";
import { findMatches, matchFrom, matchParts, stepMatch, type TextMatch } from "./findInText.ts";
import { formatShort } from "./format.ts";
import type { Paragraph } from "./paragraphs.ts";
import { emptiedSegments, replaceOps } from "./replaceText.ts";
import { graphemeSlice } from "./textOffsets.ts";
import type { DocumentSession } from "./useDocumentSession.ts";
import { tr } from "../i18n.ts";

/** 本文内の検索と置換（Ctrl+F・Ctrl+H・F3）。 */
export function useFindReplace({
  session,
  segments,
  paragraphs,
  latestDocument,
  activeSegmentId,
  textApi,
  onShow,
  replaceBlocked,
}: {
  session: DocumentSession;
  segments: readonly SegmentView[];
  /** 本文の段落（話者名は見ない）。 */
  paragraphs: readonly Paragraph[];
  latestDocument: RefObject<DocumentView | null>;
  activeSegmentId: string | null;
  textApi: RefObject<TranscriptApi | null>;
  /** 一致を見せた（タイムラインも合わせる）。 */
  onShow: (segmentId: string) => void;
  /** 置換できない理由。 */
  replaceBlocked: string | null;
}) {
  /** 本文内の検索（Ctrl+F）。 */
  const [find, setFind] = useState<{ open: boolean; query: string; index: number }>(
    { open: false, query: "", index: -1 },
  );
  /** 検索の一致の一覧を開いているか（クイックメニューの検索ボタン・Ctrl+Shift+F で開く）。 */
  const [findList, setFindList] = useState(false);
  const findInputRef = useRef<HTMLInputElement>(null);
  /** 置換（Ctrl+H）。 */
  const [replace, setReplace] = useState({ open: false, text: "", register: false });
  const findMatchesList = useMemo(
    () => (find.open ? findMatches(paragraphs, find.query) : []),
    [find.open, find.query, paragraphs],
  );
  const findResults = useMemo(() => {
    if (!findList) return [];
    const byId = new Map(segments.map((seg) => [seg.id, seg]));
    const rate = session.document?.audio?.sampleRate ?? 16_000;
    return findMatchesList.map((m) => {
      const seg = byId.get(m.segmentId);
      const text = seg?.text ?? "";
      return {
        time: seg ? formatShort(seg.start, rate) : "",
        before: graphemeSlice(text, Math.max(0, m.from - 12), m.from),
        hit: matchParts(m)
          .map((part) => (byId.get(part.segmentId)?.text ?? "").slice(part.from, part.to))
          .join(""),
        after: m.rest ? "" : graphemeSlice(text, m.to, m.to + 24),
      };
    });
  }, [findList, findMatchesList, segments, session.document?.audio?.sampleRate]);
  /** 検索を始めた所の本文の選択（一致を選ばずに閉じたら戻す。最初の一致はここから探す）。 */
  const findOrigin = useRef<BodySelection | null>(null);
  const restoreRange = (selection: BodySelection | null) => {
    if (selection) textApi.current?.select(selection);
  };
  const segmentOrder = useMemo(() => segments.map((s) => s.id), [segments]);
  const selectionOf = (match: TextMatch): BodySelection => {
    const last = matchParts(match).at(-1)!;
    return {
      anchor: { segmentId: match.segmentId, codeUnit: match.from, after: true },
      focus: { segmentId: last.segmentId, codeUnit: last.to },
    };
  };
  /** 選択の、本文で前にある方の端。 */
  const startOf = ({ anchor, focus }: BodySelection) => {
    const a = segmentOrder.indexOf(anchor.segmentId);
    const f = segmentOrder.indexOf(focus.segmentId);
    return a < f || (a === f && anchor.codeUnit <= focus.codeUnit) ? anchor : focus;
  };
  /** 一致が見えていなければ、本文の中央へ送る。 */
  const revealMatch = (match: TextMatch) => {
    onShow(match.segmentId);
    const body = window.document.querySelector("[data-transcript-body]")?.getBoundingClientRect();
    const rect = matchRange(match)?.getBoundingClientRect();
    if (body && rect && rect.top >= body.top && rect.bottom <= body.bottom) return;
    window.document
      .getElementById(`segment-${match.segmentId}`)
      ?.scrollIntoView({ block: "center" });
  };
  const showMatch = (index: number) => {
    setFind((f) => ({ ...f, index }));
    const match = findMatchesList[index];
    if (match) revealMatch(match);
  };
  // 検索語が変わったら、検索を始めた所から見て最初の一致を「いまの一致」にする。
  // 置換で一致が減ったら、続きの一致を見せる。
  useEffect(() => {
    if (!find.open || findMatchesList.length === 0) return;
    if (find.index < 0 || find.index >= findMatchesList.length) {
      const origin = findOrigin.current;
      const index =
        find.index < 0 && origin ? matchFrom(findMatchesList, segmentOrder, startOf(origin)) : 0;
      setFind((f) => ({ ...f, index }));
      return;
    }
    // 本文を直している間は画面を動かさない。
    if (window.document.activeElement?.closest("[role=search]")) {
      revealMatch(findMatchesList[find.index]!);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [find.open, find.index, findMatchesList]);
  const stepFind = (direction: 1 | -1) => {
    if (find.query === "") {
      openFind();
      return;
    }
    // 閉じていても続きを探せる。
    const matches = find.open ? findMatchesList : findMatches(paragraphs, find.query);
    if (!find.open) setFind((f) => ({ ...f, open: true }));
    const inBody = window.document.activeElement?.closest("[data-transcript-body]");
    const caret = inBody ? textApi.current?.selection() : null;
    if (!caret) {
      const next = stepMatch(matches, find.index, direction, segmentOrder, activeSegmentId);
      if (next >= 0) showMatch(next);
      return;
    }
    // 本文から F3: キャレットの次・前の一致を本文で選ぶ。
    const start = startOf(caret);
    const collapsed =
      caret.anchor.segmentId === caret.focus.segmentId &&
      caret.anchor.codeUnit === caret.focus.codeUnit;
    let next = matchFrom(matches, segmentOrder, start, direction);
    const hit = matches[next];
    if (
      direction === 1 &&
      !collapsed &&
      hit?.segmentId === start.segmentId &&
      hit.from === start.codeUnit
    ) {
      next = (next + 1) % matches.length;
    }
    const match = matches[next];
    if (!match) return;
    setFind((f) => ({ ...f, index: next }));
    textApi.current?.select(selectionOf(match));
  };
  /** 検索・置換の欄へフォーカスを移す依頼（描き終わってから移す）。 */
  const [findFocus, setFindFocus] = useState<{ field: "find" | "replace" } | null>(null);
  useEffect(() => {
    if (!findFocus) return;
    const replaceInput = window.document.querySelector<HTMLInputElement>("[data-replace-input]");
    const target =
      findFocus.field === "replace" && replaceInput && !replaceInput.disabled
        ? replaceInput
        : findInputRef.current;
    target?.focus();
    target?.select();
  }, [findFocus]);
  /**
   * 検索バーを開く。開いているときも、本文で選んでいる文字を検索欄に入れる。
   * 置換なら、検索する文字が決まっていれば置換後の欄へ移る。
   */
  const openFind = (withReplace = false) => {
    // 検索バーの中で押したときは、入れてある文字を変えない。
    const inBar = window.document.activeElement?.closest("[role=search]");
    const selected = inBar ? null : textApi.current?.selection();
    if (selected) findOrigin.current = selected;
    const text = selected && selected.text.length <= 200 ? selected.text : "";
    const query = text || find.query;
    setFind((f) => ({ open: true, query, index: inBar ? f.index : -1 }));
    if (withReplace) setReplace((r) => ({ ...r, open: true }));
    setFindFocus({ field: withReplace && query !== "" ? "replace" : "find" });
  };
  const closeFind = (select: boolean) => {
    const match = findMatchesList[find.index];
    const origin = findOrigin.current;
    findOrigin.current = null;
    setFind((f) => ({ ...f, open: false }));
    if (select && match) textApi.current?.select(selectionOf(match));
    else restoreRange(origin);
  };

  /** 置き換える前に、置換後の語を辞書へ（誤記を別名に）足す。 */
  const registerReplacement = async () => {
    if (!replace.register || replace.text.trim() === "" || find.query.trim() === "") return;
    const dictionaryId =
      session.dictionaries.find((d) => !d.common)?.id ?? session.dictionaries[0]?.id;
    if (!dictionaryId) return;
    await session.run({
      type: "AddDictionaryTerm",
      dictionaryId,
      term: replace.text.trim(),
      alias: find.query.trim(),
    });
  };
  const commitReplace = async (matches: typeof findMatchesList) => {
    const doc = latestDocument.current;
    if (!doc || replaceBlocked) return false;
    const locked = new Set(doc.segments.filter((s) => s.locked).map((s) => s.id));
    const free = (m: TextMatch, blocked: ReadonlySet<string>) =>
      matchParts(m).every((part) => !blocked.has(part.segmentId));
    let usable = matches.filter((m) => free(m, locked));
    const emptied = new Set(emptiedSegments(doc.segments, usable, replace.text));
    usable = usable.filter((m) => free(m, emptied));
    const skipped = matches.length - usable.length;
    const ops = replaceOps(doc.segments, usable, replace.text);
    if (ops.length === 0) {
      if (skipped > 0) session.notify(tr("useFindReplace.commitReplaceNotify"), "warning");
      return false;
    }
    await registerReplacement();
    const sent = latestDocument.current?.docRevision;
    // 位置を数えた版に対して送る（辞書に足す間に届いた再認識の結果の上に、ずれた位置で書かない）。
    const result = await session.run({
      type: "ReplaceInSegments",
      baseDocRevision: doc.docRevision,
      ops,
    });
    if (result.status === "rejected") return false;
    // 続けて Enter を押しても、置き換えた後の本文の一致に対して行う。
    for (let i = 0; i < 50 && latestDocument.current?.docRevision === sent; i += 1) {
      await new Promise((resolve) => setTimeout(resolve, 10));
    }
    if (skipped > 0) session.notify(tr("useFindReplace.commitReplaceNotify2", { skipped }), "warning");
    return true;
  };
  const replacing = useRef(false);
  const replaceOne = async () => {
    if (replacing.current) return;
    replacing.current = true;
    await replaceCurrent().finally(() => {
      replacing.current = false;
    });
  };
  const replaceCurrent = async () => {
    const match = findMatchesList[find.index];
    if (!match) {
      stepFind(1);
      return;
    }
    const at = find.index;
    if (!(await commitReplace([match]))) return;
    // 置換後の語に検索語が含まれるときは、置き換えた語をもう一度選ばないよう次へ。
    const again = findMatches([{ segments: [{ id: "", text: replace.text }] }], find.query).length;
    setFind((f) => ({ ...f, index: at + again }));
  };
  const replaceAll = async () => {
    const count = findMatchesList.length;
    if (count === 0) return;
    if (await commitReplace(findMatchesList)) {
      session.notify(tr("useFindReplace.replaceAllNotify", { count }));
      setFind((f) => ({ ...f, index: -1 }));
    }
  };

  /** 本文にいるときの Esc: 選択はそのままで検索バーを閉じる。 */
  const dismissFind = () => {
    findOrigin.current = null;
    setFind((f) => ({ ...f, open: false }));
  };

  const barProps: FindBarProps = {
    query: find.query,
    matches: findMatchesList,
    index: find.index,
    inputRef: findInputRef,
    onQuery: (query) => setFind({ open: true, query, index: -1 }),
    onStep: stepFind,
    onClose: closeFind,
    listOpen: findList,
    onToggleList: () => setFindList((v) => !v),
    results: findResults,
    onPick: showMatch,
    replaceOpen: replace.open,
    onToggleReplace: () => {
      if (replace.open) setReplace((r) => ({ ...r, open: false }));
      else openFind(true);
    },
    replacement: replace.text,
    onReplacement: (text) => setReplace((r) => ({ ...r, text })),
    registerTerm: replace.register,
    onRegisterTerm: (register) => setReplace((r) => ({ ...r, register })),
    onReplaceOne: () => void replaceOne(),
    onReplaceAll: () => void replaceAll(),
    replaceBlocked,
  };

  return {
    open: find.open,
    openFind,
    /** 一致の一覧も開く（Ctrl+Shift+F）。 */
    openFindList: () => {
      setFindList(true);
      openFind();
    },
    closeFind,
    dismissFind,
    stepFind,
    barProps,
  };
}
