import { useEffect, useState } from "react";
import { Maximize2, Minus, X } from "lucide-react";
import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type { translations, LanguageCode } from "@/lib/i18n";

export function WindowControls({ t }: { t: (typeof translations)[LanguageCode] }) {
  const [maximized, setMaximized] = useState(false);
  useEffect(() => {
    if (!isTauri()) return;
    const current = getCurrentWindow();
    let disposed = false;
    const syncMaximized = () => {
      if (disposed) return;
      void current.isMaximized().then((value) => {
        if (!disposed) setMaximized(value);
      }).catch((error: unknown) => {
        if (!disposed) console.error("Could not read window state", error);
      });
    };
    const subscriptions = [
      current.onResized(syncMaximized),
      current.onScaleChanged(syncMaximized),
    ].map((subscription) => subscription.catch((error: unknown) => {
      if (!disposed) console.error("Could not subscribe to window events", error);
    }));
    syncMaximized();
    return () => {
      disposed = true;
      // StrictMode can clean up before Tauri returns the unlisten callbacks.
      for (const subscription of subscriptions) {
        void subscription.then((unlisten) => unlisten?.()).catch((error: unknown) => {
          console.error("Could not remove a window event listener", error);
        });
      }
    };
  }, []);
  if (!isTauri()) return null;
  const current = getCurrentWindow();
  return (
    <div className="no-drag flex shrink-0 items-center gap-1 px-2" dir="ltr">
      <button
        type="button"
        aria-label={t.minimize}
        title={t.minimize}
        className="window-control"
        onClick={() => void current.minimize()}
      >
        <Minus aria-hidden="true" />
      </button>
      <button
        type="button"
        aria-label={maximized ? t.restore : t.maximize}
        title={maximized ? t.restore : t.maximize}
        className="window-control"
        onClick={() => {
          void current
            .toggleMaximize()
            .then(() => current.isMaximized())
            .then(setMaximized);
        }}
      >
        {maximized ? (
          <span className="window-restore-icon" aria-hidden="true" />
        ) : (
          <Maximize2 aria-hidden="true" />
        )}
      </button>
      <button
        type="button"
        aria-label={t.close}
        title={t.close}
        className="window-control window-control-close"
        onClick={() => void current.close()}
      >
        <X aria-hidden="true" />
      </button>
    </div>
  );
}
