// CODE-17: コアが IPC で送る Notice（Rust の試験が固定した実データ）を、画面の受け取り
// （noticeQueue）と表示（NoticeStack）に通して確かめる。
import type { CoreEvent } from "@desktop-asr/contract";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { NoticeStack } from "../components/NoticeStack.tsx";
import fixture from "./fixtures/noticeIpc.json";
import { noticeTitle } from "./noticeLabels.ts";
import {
  appendNotice,
  floatingNotices,
  MAX_NOTICES,
  needsAttention,
  noticeFromPayload,
  removeNotice,
} from "./noticeQueue.ts";
import type { NoticeItem } from "./useDocumentSession.ts";

type NoticeEvent = Extract<CoreEvent, { type: "Notice" }>;

const known = fixture.known as NoticeEvent[];
const edge = fixture.edge as NoticeEvent[];

/** 届いた順に画面の受け取りへ通す（useDocumentSession と同じ手順）。 */
function receive(events: NoticeEvent[], start: NoticeItem[] = []) {
  let id = start.reduce((max, n) => Math.max(max, n.id), 0) + 1;
  let notices = start;
  for (const event of events) {
    notices = appendNotice(notices, noticeFromPayload(id, event));
    id += 1;
  }
  return notices;
}

function render(notices: NoticeItem[]) {
  return renderToStaticMarkup(
    <NoticeStack notices={notices} onDismiss={() => {}} />,
  );
}

describe("Notice: コア → IPC → 画面", () => {
  it("コアの全てのコードが利用者向けの見出しで表示される", () => {
    expect(known.length).toBeGreaterThan(40);
    for (const event of known) {
      expect(event.type).toBe("Notice");
      const title = noticeTitle(event.code);
      expect(title, event.code).not.toBe("お知らせ");
      const html = render(receive([event]));
      expect(html).toContain(title);
      // 本文（詳細）も出る。内部コードは title 属性の詳細にだけ出る。
      expect(html).toContain(event.message);
      expect(html).toContain(`内部コード: ${event.code}`);
      expect(html).toContain(
        event.level === "error" ? 'role="alert"' : 'role="status"',
      );
    }
  });

  it("届いた順を保ち、上限を超えた古いものから消える", () => {
    const events = known.slice(0, 8);
    const received = receive(events);
    // 浮かべるのは新しい 5 件まで。確認が必要なものは、浮かべなくなっても残る。
    const notices = floatingNotices(received);
    expect(notices).toHaveLength(MAX_NOTICES);
    expect(received.filter(needsAttention)).toHaveLength(events.filter(needsAttention).length);
    const plain = receive(
      Array.from({ length: 8 }, (_, i) => ({
        type: "Notice" as const,
        level: "info" as const,
        code: "saved",
        message: `${i}`,
      })),
    );
    expect(plain.map((n) => n.message)).toEqual(["3", "4", "5", "6", "7"]);
    const html = render(notices);
    const positions = notices.map((n) => html.indexOf(noticeTitle(n.code)));
    expect([...positions].sort((a, b) => a - b)).toEqual(positions);
  });

  it("同じ知らせの重複は 1 件だけ出し、本文が違えば別に出す", () => {
    const [, , , , saved1, saved2, backup1, backup2] = edge;
    const notices = receive([saved1!, saved2!, backup1!, backup2!]);
    expect(notices.map((n) => [n.code, n.message])).toEqual([
      ["saved", "保存しました。"],
      ["backupFailed", "1 件目"],
      ["backupFailed", "2 件目"],
    ]);
  });

  it("未知のコード・継承した名前のコードは汎用の見出しで、落ちない", () => {
    const [future, inherited] = edge;
    for (const event of [future!, inherited!]) {
      expect(noticeTitle(event.code)).toBe("お知らせ");
      const html = render(receive([event]));
      expect(html).toContain("お知らせ");
      expect(html).toContain(event.message);
    }
  });

  it("空の本文は見出しだけ、欠けた・壊れた項目も落ちない", () => {
    const empty = edge[2]!;
    const html = render(receive([empty]));
    expect(html).toContain("保存しました");
    expect(html.match(/<span/g)).toHaveLength(1);
    const broken = noticeFromPayload(1, {
      level: "fatal",
      code: undefined,
      message: null,
    } as unknown as NoticeEvent);
    expect(broken).toEqual({ id: 1, level: "info", code: "", message: "" });
    expect(() => render([broken])).not.toThrow();
  });

  it("本文の HTML はそのまま文字として出す（実行しない）", () => {
    const html = render(receive([edge[3]!]));
    expect(html).not.toContain("<img");
    expect(html).toContain("&lt;img src=x onerror=alert(1)&gt;");
  });

  it("閉じた知らせだけが消え、同じ知らせが再び届けばまた出る", () => {
    const notices = receive(known.slice(0, 3));
    const closed = notices[1]!;
    const after = removeNotice(notices, closed.id);
    expect(after.map((n) => n.id)).toEqual([notices[0]!.id, notices[2]!.id]);
    expect(render(after)).not.toContain(`内部コード: ${closed.code}"`);
    const again = receive([known[1]!], after);
    expect(again.map((n) => n.code)).toContain(closed.code);
    expect(render(again)).toContain(noticeTitle(closed.code));
  });

  it("知らせが無ければ何も出さない", () => {
    expect(render([])).toBe("");
  });

  it("次の操作があり受け手があれば、ボタンを出す（C1）", () => {
    const notice: NoticeItem = {
      id: 1,
      level: "error",
      code: "saveFailed",
      message: "保存できません",
    } as NoticeItem;
    const withAction = renderToStaticMarkup(
      <NoticeStack
        notices={[notice]}
        onDismiss={() => {}}
        onAction={() => {}}
      />,
    );
    expect(withAction).toContain(">名前を付けて保存</button>");
    expect(render([notice])).not.toContain(">名前を付けて保存</button>");
  });
});
