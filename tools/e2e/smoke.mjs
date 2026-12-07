import { session } from "./wd.mjs";
// 実機スモーク: 取り込み → 文字起こし → 編集 → 保存 → 開き直し（tools/e2e/README.md）。
const S = process.env.E2E_WORK ?? "/tmp/desktop-asr-e2e";
const APP = process.env.E2E_APP ?? new URL("../../target/debug/desktop-asr", import.meta.url).pathname;
const WAV = process.env.E2E_WAV ?? `${S}/meeting.wav`;
const btn = (t) => `//button[normalize-space()='${t}' and not(@disabled)]`;
const w = await session(APP);
const t0 = Date.now();
const log = (m) => console.log(`[${((Date.now() - t0) / 1000).toFixed(1)}s] ${m}`);
const vdoc = `${S}/meeting.vdoc`;
try {
  // 起動直後はホーム（編集画面から始まる版ではホームへ移る）。
  await w.waitText("音声から作成");
  await w.click(btn("音声から作成"));
  await w.type("//div[@role='dialog']//input", WAV);
  await w.keys("\uE007");
  await w.waitText("文字起こし開始");
  await w.click(btn("文字起こし開始"));
  for (let i = 0; ; i++) {
    const t = await w.text();
    if ((await w.findAll("//article[starts-with(@id,'segment-')]")).length >= 11 && !/認識中/.test(t)) break;
    if (i > 240) throw new Error("recognition timeout");
    await w.sleep(500);
  }
  log("recognized");
  // 編集: 1 つ目の Segment の本文をクリック → 書き換え → Enter。
  await w.dblclick("(//article[starts-with(@id,'segment-')])[1]//p");
  await w.keys("\uE010【実機編集】");
  await w.keys("\uE007");
  await w.waitText("【実機編集】");
  log("edited");
  await w.shot(`${S}/05-edited.png`);
  // 保存（保存先を聞かれる）。
  await w.click(btn("保存"));
  await w.type("//div[@role='dialog']//input", vdoc);
  await w.keys("\uE007");
  await w.waitText("保存済み");
  log("saved");
  await w.shot(`${S}/06-saved.png`);
  // 閉じて開き直す。
  await w.click(btn("ホーム"));
  await w.shot(`${S}/07-home.png`);
  await w.click(btn(".vdoc を開く"));
  await w.type("//div[@role='dialog']//input", vdoc);
  await w.keys("\uE007");
  await w.waitText("【実機編集】");
  log("reopened with edit");
  await w.sleep(1500);
  await w.shot(`${S}/08-reopened.png`);
  // 再生ボタン（デバイスが無いので拒否されるはず）
  await w.click(btn("再生"));
  await w.sleep(800);
  await w.shot(`${S}/09-play.png`);
  console.log((await w.text()).match(/再生[^\n]{0,80}/g)?.slice(0,6));
} catch (e) {
  console.log("FAIL", e.message);
  await w.shot(`${S}/fail.png`);
  process.exitCode = 1;
} finally { await w.quit(); }
