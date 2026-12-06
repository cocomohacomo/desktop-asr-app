import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { MainEditor } from "./app/MainEditor.tsx";
import { createBackend } from "./backend/index.ts";
import "./styles/tokens.css";

const root = document.getElementById("root");
if (!root) throw new Error("#root がありません");

createRoot(root).render(
  <StrictMode>
    <MainEditor backend={createBackend()} />
  </StrictMode>,
);
