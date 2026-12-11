export const languages = [
  { code: "en", flag: "🇺🇸", name: "English", locales: ["en"] },
  {
    code: "zh-Hans",
    flag: "🇨🇳",
    name: "简体中文",
    locales: ["zh-hans", "zh-cn", "zh-sg"],
  },
  {
    code: "zh-Hant",
    flag: "🇹🇼",
    name: "繁體中文",
    locales: ["zh-hant", "zh-tw", "zh-hk", "zh-mo"],
  },
  { code: "ja", flag: "🇯🇵", name: "日本語", locales: ["ja"] },
  { code: "ko", flag: "🇰🇷", name: "한국어", locales: ["ko"] },
  { code: "fr", flag: "🇫🇷", name: "Français", locales: ["fr"] },
  { code: "de", flag: "🇩🇪", name: "Deutsch", locales: ["de"] },
  { code: "es", flag: "🇪🇸", name: "Español", locales: ["es"] },
  { code: "pt", flag: "🇧🇷", name: "Português", locales: ["pt"] },
  { code: "ru", flag: "🇷🇺", name: "Русский", locales: ["ru"] },
  { code: "ar", flag: "🇸🇦", name: "العربية", locales: ["ar"] },
  { code: "hi", flag: "🇮🇳", name: "हिन्दी", locales: ["hi"] },
] as const;

export type LanguageCode = (typeof languages)[number]["code"];

export function resolveSystemLanguage(
  locales: readonly string[] = navigator.languages,
): LanguageCode {
  for (const locale of locales) {
    const normalized = locale.toLowerCase().replace(/_/g, "-");
    for (const language of languages) {
      if (
        language.locales.some(
          (supported) =>
            normalized === supported || normalized.startsWith(`${supported}-`),
        ) ||
        (language.code === "en" &&
          /^en-[a-z0-9]+(?:-[a-z0-9]+)*$/.test(normalized))
      ) {
        return language.code;
      }
    }
  }
  return "en";
}
