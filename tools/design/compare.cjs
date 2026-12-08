// デザイン（.pen を HTML へ近似）とアプリ（Mock）の画面を同じ大きさで撮って並べる。
//   pnpm --filter desktop exec vite --port 5199   # 別の端末で
//   node tools/design/compare.cjs "APP-01 Main Editor / Idle" "?scenario=idle" out/APP-01
// → out/APP-01-design.png と out/APP-01-app.png（1440×900）。Playwright（npm の playwright と Chromium）が要る。
const { execFileSync } = require("node:child_process");
const path = require("node:path");
const fs = require("node:fs");
const { chromium } = require("playwright");

(async () => {
  const [frame, query = "?scenario=idle", prefix = "ui-compare/out"] = process.argv.slice(2);
  fs.mkdirSync(path.dirname(prefix), { recursive: true });
  const html = `${prefix}-design.html`;
  execFileSync("python3", [path.join(__dirname, "penrender.py"),
    path.join(__dirname, "../../design/desktop-asr.pen"), frame, html]);
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  await page.goto("file://" + path.resolve(html));
  await page.screenshot({ path: `${prefix}-design.png` });
  await page.goto(`http://127.0.0.1:5199/${query}`);
  await page.waitForTimeout(1500);
  await page.screenshot({ path: `${prefix}-app.png` });
  await browser.close();
})();
