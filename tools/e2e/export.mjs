import { readFileSync, rmSync } from "node:fs";
import { session } from "./wd.mjs";
// 実機スモーク（書き出し, W1-1）: 取り込み → 文字起こし → テキストと字幕を書き出し、ファイルの中身を確かめる。
// 試験の設定（DESKTOP_ASR_PATH_PROMPT）では保存ダイアログの代わりにパスの入力欄で聞く（run-driver.sh）。
const S = process.env.E2E_WORK ?? "/tmp/desktop-asr-e2e";
const APP = process.env.E2E_APP ?? new URL("../../target/debug/desktop-asr", import.meta.url).pathname;
const WAV = process.env.E2E_WAV ?? `${S}/meeting.wav`;
const btn = (t) => `//button[normalize-space()='${t}' and not(@disabled)]`;
const icon = (t) => `//button[starts-with(@aria-label,'${t}') and not(@disabled)]`;
const w = await session(APP);
const fail = (m) => {
  throw new Error(m);
};
try {
  await w.waitText("音声から新規作成");
  // ホームの「音声を選ぶ」は取り込み画面へ移る。そこでもう一度押すとファイルを聞かれる。
  await w.click(btn("音声を選ぶ"));
  await w.waitText("選んだファイル");
  await w.click(btn("音声を選ぶ"));
  await w.type("//div[@role='dialog']//input", WAV);
  await w.keys("\uE007");
  // 取り込み画面で形式と保存先を確かめてから取り込む。編集画面のヘッダーの「文字起こし」で認識。
  await w.click(btn("取り込む"));
  const recognize = `//button[starts-with(@aria-label,'文字起こし') and not(@disabled)]`;
  await w.waitFor(recognize);
  await w.click(recognize);
  for (let i = 0; ; i++) {
    const t = await w.text();
    if ((await w.findAll("//*[starts-with(@id,'segment-')]")).length >= 1 && !/認識中/.test(t)) break;
    if (i > 240) fail("recognition timeout");
    await w.sleep(500);
  }
  const exported = async (label, file) => {
    rmSync(file, { force: true });
    await w.click(icon("書き出し"));
    await w.click(`//label[contains(normalize-space(),'${label}')]`);
    await w.click(btn("保存先を選ぶ…"));
    await w.type("//div[@role='dialog']//input", file);
    await w.keys("\uE007");
    for (let i = 0; i < 40; i++) {
      try {
        return readFileSync(file);
      } catch {
        await w.sleep(250);
      }
    }
    return fail(`${file} が書かれない`);
  };
  const txt = (await exported("テキスト", `${S}/export.txt`)).toString("utf8");
  if (!/^.+: .+/m.test(txt)) fail(`テキストに「話者: 本文」が無い: ${txt.slice(0, 200)}`);
  console.log("txt ok:", JSON.stringify(txt.slice(0, 80)));
  const srt = (await exported("字幕（SRT）", `${S}/export.srt`)).toString("utf8");
  if (!/^1\r?\n\d\d:\d\d:\d\d,\d{3} --> \d\d:\d\d:\d\d,\d{3}/.test(srt)) fail(`SRT の形が違う: ${srt.slice(0, 200)}`);
  console.log("srt ok:", JSON.stringify(srt.slice(0, 80)));
  const docx = await exported("Word", `${S}/export.docx`);
  if (docx[0] !== 0x50 || docx[1] !== 0x4b) fail("docx が ZIP でない");
  console.log("docx ok:", docx.length, "bytes");
  // 音声（W1-2）: WAV の原本はバイト単位で同じものが書き出される（コアが別スレッドで書く）。
  const wav = await exported("音声（WAV）", `${S}/export.wav`);
  if (!wav.equals(readFileSync(WAV))) fail("書き出した WAV が原本と違う");
  console.log("wav ok:", wav.length, "bytes");
  await w.shot(`${S}/export.png`);
  console.log("EXPORT OK");
} catch (e) {
  console.log("FAIL", e.message);
  await w.shot(`${S}/export-fail.png`);
  process.exitCode = 1;
} finally {
  await w.quit();
}
