import { t } from "./locales/index.ts";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { AppShell } from "./app/AppShell.tsx";
import { startAppearance } from "./app/appearance.ts";
import { removeRetiredPrefs } from "./app/localPref.ts";
import { currentWindowRole } from "./app/windowRole.ts";
import { createBackend } from "./backend/index.ts";
import { RecorderWidget } from "./components/RecorderWidget.tsx";
import { ScenarioSwitcher } from "./preview/ScenarioSwitcher.tsx";
import "./styles/tokens.css";

const root = document.getElementById("root");
if (!root) throw new Error(t("main.rootMissing"));

removeRetiredPrefs();
startAppearance();

const role = currentWindowRole();
document.documentElement.dataset.window = role;

createRoot(root).render(
  <StrictMode>
    {role === "recorder" ? (
      <RecorderWidget backend={createBackend()} />
    ) : (
      <>
        <AppShell backend={createBackend()} />
        {import.meta.env.VITE_PREVIEW === "1" && <ScenarioSwitcher />}
      </>
    )}
  </StrictMode>,
);
