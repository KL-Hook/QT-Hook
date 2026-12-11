import type { MouseEvent } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";

/** Drag the native window from inert areas of the title bar or sidebar header. */
export function startWindowDrag(event: MouseEvent<HTMLElement>) {
  if (
    !isTauri() ||
    event.button !== 0 ||
    !(event.target instanceof Element) ||
    event.target.closest("button, a, input, select, textarea, [role='button']")
  ) return;

  void getCurrentWindow().startDragging().catch((error: unknown) => {
    console.error("Could not drag the window", error);
  });
}
