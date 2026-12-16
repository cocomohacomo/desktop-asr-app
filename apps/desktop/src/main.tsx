import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { AppShell } from "./app/AppShell.tsx";
import { removeRetiredPrefs } from "./app/localPref.ts";
import { createBackend } from "./backend/index.ts";
import { ScenarioSwitcher } from "./preview/ScenarioSwitcher.tsx";
import "./styles/tokens.css";

const root = document.getElementById("root");
if (!root) throw new Error("#root がありません");

removeRetiredPrefs();

createRoot(root).render(
  <StrictMode>
    <AppShell backend={createBackend()} />
    {import.meta.env.VITE_PREVIEW === "1" && <ScenarioSwitcher />}
  </StrictMode>,
);
