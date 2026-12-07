import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { AppShell } from "./app/AppShell.tsx";
import { createBackend } from "./backend/index.ts";
import "./styles/tokens.css";

const root = document.getElementById("root");
if (!root) throw new Error("#root がありません");

createRoot(root).render(
  <StrictMode>
    <AppShell backend={createBackend()} />
  </StrictMode>,
);
