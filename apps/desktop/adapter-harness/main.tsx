import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "./index.css";
import { AdapterHarness } from "./App";

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <AdapterHarness />
  </StrictMode>,
);
