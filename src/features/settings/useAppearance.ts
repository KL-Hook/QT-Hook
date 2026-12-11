import { useEffect, useLayoutEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { LanguageCode } from "@/lib/i18n";
import {
  colorSchemeKey,
  getInitialColorScheme,
  getInitialLanguage,
  languageKey,
  type ColorScheme,
} from "./model";

/** Color scheme and language, persisted for the next launch and mirrored to the document. */
export function useAppearance(native: boolean) {
  const [colorScheme, setColorScheme] = useState<ColorScheme>(getInitialColorScheme);
  const [language, setLanguage] = useState<LanguageCode>(getInitialLanguage);

  useLayoutEffect(() => {
    document.documentElement.dataset.colorScheme = colorScheme;
  }, [colorScheme]);

  useEffect(() => {
    document.documentElement.lang = language;
    document.documentElement.dir = "ltr";
    if (native) {
      void invoke("save_tray_language", { language }).catch((error: unknown) => {
        console.error("Could not save the tray language", error);
      });
    }
  }, [language, native]);

  function changeColorScheme(next: ColorScheme) {
    setColorScheme(next);
    try {
      localStorage.setItem(colorSchemeKey, next);
    } catch {
      /* Session-only preference. */
    }
  }

  function changeLanguage(nextLanguage: LanguageCode) {
    setLanguage(nextLanguage);
    try {
      localStorage.setItem(languageKey, nextLanguage);
    } catch {
      /* Session-only preference. */
    }
  }

  return { colorScheme, language, changeColorScheme, changeLanguage };
}
