// 最小の WebDriver クライアント（依存なし）。
import fs from "node:fs";
const B = "http://127.0.0.1:4444";
const E = "element-6066-11e4-a52e-4f735466cecf";
async function call(method, path, body) {
  const r = await fetch(B + path, { method, headers: { "content-type": "application/json" }, body: body ? JSON.stringify(body) : undefined });
  const j = await r.json();
  if (j.value && j.value.error) throw new Error(`${path}: ${j.value.error} ${j.value.message}`);
  return j.value;
}
export async function session(app) {
  const v = await call("POST", "/session", { capabilities: { alwaysMatch: { "tauri:options": { application: app } } } });
  const id = v.sessionId;
  const s = (m, p, b) => call(m, `/session/${id}${p}`, b);
  const api = {
    id,
    sleep: (ms) => new Promise((r) => setTimeout(r, ms)),
    js: (script, args = []) => s("POST", "/execute/sync", { script, args }),
    // 要素が出るまで最大 5 秒待つ（ダイアログは非同期に開く）。
    find: async (xpath) => {
      for (let i = 0; ; i++) {
        try { return (await s("POST", "/element", { using: "xpath", value: xpath }))[E]; }
        catch (e) { if (i >= 50 || !String(e.message).includes("no such element")) throw e; await api.sleep(100); }
      }
    },
    findAll: async (xpath) => (await s("POST", "/elements", { using: "xpath", value: xpath })).map((e) => e[E]),
    click: async (xpath) => s("POST", `/element/${await api.find(xpath)}/click`, {}),
    type: async (xpath, text) => { const el = await api.find(xpath); await s("POST", `/element/${el}/clear`, {}); return s("POST", `/element/${el}/value`, { text }); },
    keys: async (text) => s("POST", "/actions", { actions: [{ type: "key", id: "k", actions: [...text].flatMap((c) => [{ type: "keyDown", value: c }, { type: "keyUp", value: c }]) }] }),
    dblclick: async (xpath) => { const el = await api.find(xpath); return s("POST", "/actions", { actions: [{ type: "pointer", id: "m", parameters: { pointerType: "mouse" }, actions: [{ type: "pointerMove", origin: { [E]: el }, x: 0, y: 0 }, { type: "pointerDown", button: 0 }, { type: "pointerUp", button: 0 }, { type: "pointerDown", button: 0 }, { type: "pointerUp", button: 0 }] }] }); },
    text: async () => api.js("return document.body.innerText"),
    shot: async (file) => fs.writeFileSync(file, Buffer.from(await s("GET", "/screenshot"), "base64")),
    waitText: async (needle, ms = 60000) => {
      const t0 = Date.now();
      for (;;) { const t = await api.text(); if (t.includes(needle)) return t; if (Date.now() - t0 > ms) throw new Error(`timeout: ${needle}\n---\n${t.slice(0, 1500)}`); await api.sleep(300); }
    },
    // 要素（押せるボタンなど）が出るまで待つ。
    waitFor: async (xpath, ms = 60000) => {
      const t0 = Date.now();
      for (;;) { if ((await api.findAll(xpath)).length > 0) return; if (Date.now() - t0 > ms) throw new Error(`timeout: ${xpath}`); await api.sleep(300); }
    },
    quit: () => s("DELETE", "", undefined),
  };
  return api;
}
