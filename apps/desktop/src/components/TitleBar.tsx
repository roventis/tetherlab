import { Minus, Square, X } from "lucide-react";
import { isTauri } from "../lib/core";

/** Custom title bar for the Tauri window (decorations disabled in config). */
export function TitleBar() {
  if (!isTauri()) return null;

  async function windowAction(action: "minimize" | "toggle" | "close") {
    const { getCurrentWindow } = await import("@tauri-apps/api/window");
    const win = getCurrentWindow();
    if (action === "minimize") await win.minimize();
    else if (action === "toggle") await win.toggleMaximize();
    else await win.close();
  }

  const buttonClass =
    "flex w-11 items-center justify-center text-text-secondary transition-colors hover:bg-surface-elevated hover:text-text-primary focus-visible:outline-2 focus-visible:outline-accent";
  return (
    <div
      data-tauri-drag-region
      className="flex h-11 shrink-0 select-none items-center border-b border-border bg-surface pl-4 text-text-primary"
      onDoubleClick={() => void windowAction("toggle")}
    >
      <div data-tauri-drag-region className="flex items-center gap-3">
        <span className="flex h-6 w-6 items-center justify-center rounded-md bg-accent font-mono text-xs font-semibold text-white">₮</span>
        <span data-tauri-drag-region className="font-display text-sm font-bold">TETHERLAB</span>
        <span data-tauri-drag-region className="hidden text-xs text-text-secondary sm:inline">Educational USDT Simulator</span>
      </div>
      <div className="ml-auto flex h-full">
        <button type="button" aria-label="Minimize" className={buttonClass} onClick={() => void windowAction("minimize")}>
          <Minus className="h-4 w-4" />
        </button>
        <button type="button" aria-label="Maximize or restore" className={buttonClass} onClick={() => void windowAction("toggle")}>
          <Square className="h-4 w-4" />
        </button>
        <button
          type="button"
          aria-label="Close"
          className="flex w-11 items-center justify-center text-text-secondary transition-colors hover:bg-error hover:text-white focus-visible:outline-2 focus-visible:outline-accent"
          onClick={() => void windowAction("close")}
        >
          <X className="h-5 w-5" />
        </button>
      </div>
    </div>
  );
}
