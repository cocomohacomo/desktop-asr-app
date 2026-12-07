// 長時間音声の性能測定（tools/e2e/README.md）。E2E_WAV に長い音声、E2E_SECONDS にその長さ（秒）。
import { session } from "./wd.mjs";
import fs from "node:fs";
import { execSync } from "node:child_process";
const W = process.env.E2E_WORK ?? "/tmp/desktop-asr-e2e";
const WAV = process.env.E2E_WAV ?? `${W}/long60.wav`;
const SECONDS = Number(process.env.E2E_SECONDS ?? 3604.7);
const btn = (t) => `//button[normalize-space()='${t}' and not(@disabled)]`;
const w = await session(process.env.E2E_APP ?? new URL("../../target/release/desktop-asr", import.meta.url).pathname);
const t0 = Date.now();
const log = (m) => console.log(`[${((Date.now() - t0) / 1000).toFixed(1)}s] ${m}`);
const pids = () => execSync("pgrep -f 'target/release/desktop-asr$|WebKitWebProcess' || true").toString().trim().split("\n").filter(Boolean);
const mem = (pid) => { try { const s = fs.readFileSync(`/proc/${pid}/status`, "utf8"); const g = (k) => +(s.match(new RegExp(`${k}:\\s+(\\d+)`))?.[1] ?? 0) / 1024; const st = fs.readFileSync(`/proc/${pid}/stat`, "utf8").split(") ")[1].split(" "); return { name: s.match(/Name:\s+(\S+)/)[1], rss: g("VmRSS"), hwm: g("VmHWM"), cpu: (+st[11] + +st[12]) / 100 }; } catch { return null; } };
const snap = () => pids().map(mem).filter(Boolean);
const segCount = () => w.js("return document.querySelectorAll('article[id^=segment-]').length");
const statusText = () => w.js("const f=[...document.querySelectorAll('footer,[class*=status]')]; return f.map(e=>e.innerText).join(' | ').slice(0,200)");
try {
  await w.waitText("ホーム");
  await w.sleep(3000);
  log("start " + JSON.stringify(snap()));
  await w.click(btn("ホーム"));
  await w.click(btn("音声から作成"));
  await w.type("//div[@role='dialog']//input", WAV);
  const ti = Date.now();
  await w.keys("");
  await w.waitText("文字起こし開始", 120000);
  log(`imported in ${((Date.now() - ti) / 1000).toFixed(1)}s ` + JSON.stringify(snap()));
  await w.sleep(1000);
  const tr = Date.now();
  const cpu0 = snap();
  await w.click(btn("文字起こし開始"));
  let last = -1, stable = 0, peak = {};
  for (;;) {
    await w.sleep(5000);
    const n = await segCount();
    for (const m of snap()) peak[m.name] = Math.max(peak[m.name] ?? 0, m.rss);
    const st = await statusText();
    if (n === last && !/認識中|認識|Chunk/.test(st)) stable++; else stable = 0;
    if ((Date.now() - tr) % 60000 < 5000) log(`segments=${n} status=${st} ` + JSON.stringify(snap()));
    if (stable >= 3) break;
    last = n;
    if (Date.now() - tr > 3600_000) throw new Error("timeout");
  }
  const sec = (Date.now() - tr) / 1000 - 15;
  const cpu1 = snap();
  log(`recognized: ${last} segments in ${sec.toFixed(0)}s, RTF=${(sec / SECONDS).toFixed(3)} peakRSS=${JSON.stringify(peak)} cpu0=${JSON.stringify(cpu0)} cpu1=${JSON.stringify(cpu1)}`);
  // 保存
  await w.click(btn("保存"));
  for (let i = 0; i < 50 && (await w.findAll("//div[@role='dialog']//input")).length === 0; i++) await w.sleep(100);
  await w.type("//div[@role='dialog']//input", `${W}/long.vdoc`);
  const ts = Date.now();
  await w.keys("");
  await w.waitText("保存しました", 300000);
  log(`saved in ${((Date.now() - ts) / 1000).toFixed(1)}s ` + JSON.stringify(snap()));
  // スクロール操作の応答（最後まで）
  const tscroll = Date.now();
  await w.js("const b=document.querySelector('[class*=_body_]'); b.scrollTop=b.scrollHeight;");
  await w.sleep(200);
  log(`scroll ${Date.now() - tscroll}ms`);
  await w.shot(`${W}/done.png`);
} catch (e) { console.log("FAIL", e.message); await w.shot(`${W}/fail.png`); }
finally { await w.quit(); }
