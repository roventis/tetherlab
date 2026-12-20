import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { ToastProvider } from "./components/ui";
import { AdminProvider } from "./lib/core";
import { App } from "./App";
import "./index.css";


createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <ToastProvider>
      <AdminProvider>
        <App />
      </AdminProvider>
    </ToastProvider>
  </StrictMode>,
);
