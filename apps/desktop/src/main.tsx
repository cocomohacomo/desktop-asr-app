import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { DevShell } from "./app/DevShell.tsx";
import { createBackend } from "./backend/index.ts";

const root = document.getElementById("root");
if (!root) throw new Error("#root がありません");

createRoot(root).render(
  <StrictMode>
    <DevShell backend={createBackend()} />
  </StrictMode>,
);
