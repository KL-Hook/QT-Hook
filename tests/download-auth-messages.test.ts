import { expect, test } from "bun:test";
import { getAuthMessages, getErrorMessage } from "../src/features/downloads/authMessages";
import { getDependencyMessages } from "../src/features/dependencies/messages";
import { getSettingsMessages } from "../src/lib/i18n/settings";
import { languages } from "../src/lib/i18n";

test("known command errors map to user-facing messages", () => {
  expect(getErrorMessage("download_auth_browser_required", "saveError")).toBe("browserRequired");
  expect(getErrorMessage("download_auth_invalid_profile", "saveError")).toBe("invalidProfile");
  expect(getErrorMessage("download_auth_file_required", "saveError")).toBe("fileRequired");
  expect(getErrorMessage("download_auth_invalid_file", "saveError")).toBe("invalidFile");
  expect(getErrorMessage("download_directory_unavailable", "saveError")).toBe("directoryError");
});

test("unknown or malformed errors fall back to the caller default", () => {
  expect(getErrorMessage("download_failed", "pickerError")).toBe("pickerError");
  expect(getErrorMessage(new Error("boom"), "loadError")).toBe("loadError");
  expect(getErrorMessage(undefined, "saveError")).toBe("saveError");
  expect(getErrorMessage("toString", "saveError")).toBe("saveError");
});

test("every language exposes the same message keys and translated copy", () => {
  const english = getAuthMessages("en");
  const expected = Object.keys(english).sort();
  for (const { code } of languages) {
    const copy = getAuthMessages(code);
    expect(Object.keys(copy).sort()).toEqual(expected);
    if (code !== "en") expect(copy.title).not.toBe(english.title);
  }
});

test("settings and dependency copy follow the selected language", () => {
  for (const { code } of languages) {
    const settings = getSettingsMessages(code);
    const dependencies = getDependencyMessages(code);
    expect(settings.saved).toBeTruthy();
    expect(dependencies.t.install).toBeTruthy();
    if (code !== "en") {
      expect(settings.saved).not.toBe("Saved");
      expect(dependencies.t.install).not.toBe("Download and switch");
    }
  }
});

test("language selection resolves the expected copy", () => {
  expect(getAuthMessages("zh-Hans").save).toBe("保存");
  expect(getAuthMessages("zh-Hant").save).toBe("儲存");
  expect(getAuthMessages("ja").save).toBe("保存");
  expect(getAuthMessages("fr").save).toBe("Enregistrer");
  expect(getAuthMessages("ar").save).toBe("حفظ");
});
