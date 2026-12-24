import { classifyHref } from "./router.ts";

export type RuntimeKind = "tauri" | "browser";
export type ColorScheme = "light" | "dark";

export function detectRuntime(win: Window = window): RuntimeKind {
  const candidate = win as Window & {
    __TAURI__?: unknown;
    __TAURI_INTERNALS__?: unknown;
  };
  return candidate.__TAURI__ || candidate.__TAURI_INTERNALS__ ? "tauri" : "browser";
}

export interface ExternalOpenResult {
  opened: boolean;
  href: string;
  reason?: string;
}

export function openExternalLink(
  href: string,
  options: {
    runtime?: RuntimeKind;
    opener?: (href: string) => boolean;
    win?: Window;
  } = {},
): ExternalOpenResult {
  const classified = classifyHref(href);
  if (classified.kind !== "external") {
    return { opened: false, href, reason: classified.reason ?? "Not an external link" };
  }
  if (options.opener) {
    return { opened: options.opener(classified.href), href: classified.href };
  }
  const runtime = options.runtime ?? detectRuntime(options.win);
  if (runtime === "tauri") {
    return {
      opened: false,
      href: classified.href,
      reason: "External opener permission is not granted in this phase",
    };
  }
  const opened = (options.win ?? window).open(classified.href, "_blank");
  if (opened) opened.opener = null;
  return { opened: opened !== null, href: classified.href };
}

export async function copyText(
  text: string,
  nav: Navigator = navigator,
): Promise<{ copied: boolean; reason?: string }> {
  try {
    if (!nav.clipboard?.writeText) {
      return { copied: false, reason: "Clipboard API unavailable" };
    }
    await nav.clipboard.writeText(text);
    return { copied: true };
  } catch (error) {
    return {
      copied: false,
      reason: error instanceof Error ? error.message : "Clipboard write failed",
    };
  }
}

export function currentColorScheme(win: Window = window): ColorScheme {
  return win.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
}

export function subscribeColorScheme(
  listener: (scheme: ColorScheme) => void,
  win: Window = window,
): () => void {
  const query = win.matchMedia("(prefers-color-scheme: dark)");
  const notify = () => listener(query.matches ? "dark" : "light");
  query.addEventListener("change", notify);
  return () => query.removeEventListener("change", notify);
}

export function breakpointForWidth(width: number): "base" | "sm" | "md" | "lg" | "xl" | "2xl" {
  if (width >= 1536) return "2xl";
  if (width >= 1280) return "xl";
  if (width >= 1024) return "lg";
  if (width >= 768) return "md";
  if (width >= 640) return "sm";
  return "base";
}
