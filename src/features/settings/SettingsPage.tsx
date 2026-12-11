import { useId } from "react";
import { CheckCircle2, LoaderCircle, XCircle } from "lucide-react";
import { isTauri } from "@tauri-apps/api/core";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import {
  colorSchemeMessages,
  getSettingsMessages,
  languages,
  translations,
  type LanguageCode,
} from "@/lib/i18n";
import { colorSchemes, isColorScheme, speedLimits, type ColorScheme, type ProxySettings } from "./model";
import type { useDesktopSettings } from "./useDesktopSettings";
import { UpdateSection, updateMessages } from "@/features/updates/UpdateSection";

function ColorSchemeSettings({ colorScheme, onColorSchemeChange, language }: {
  colorScheme: ColorScheme;
  onColorSchemeChange: (scheme: ColorScheme) => void;
  language: LanguageCode;
}) {
  const [label, ...options] = colorSchemeMessages[language];
  return (
    <div className="flex min-h-15 flex-wrap items-center justify-between gap-3 px-4 py-2">
      <h3 className="text-sm font-medium">{label}</h3>
      <Select value={colorScheme} onValueChange={(value) => {
        if (isColorScheme(value)) onColorSchemeChange(value);
      }}>
        <SelectTrigger aria-label={label} className="h-9 w-36 rounded-xl">
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          {colorSchemes.map((scheme, index) => (
            <SelectItem key={scheme} value={scheme}>{options[index]}</SelectItem>
          ))}
        </SelectContent>
      </Select>
    </div>
  );
}

function SettingRow({
  label,
  checked,
  onCheckedChange,
  disabled = false,
  hint,
  badge,
}: {
  label: string;
  checked: boolean;
  onCheckedChange: (value: boolean) => void;
  disabled?: boolean;
  hint?: string;
  badge?: string;
}) {
  const id = useId();
  return (
    <div className="flex min-h-[50px] items-center justify-between gap-4 border-b px-4 py-2 last:border-b-0">
      <div className="min-w-0">
        <label htmlFor={id} className="text-sm">{label}</label>
        {hint && <p id={`${id}-hint`} className="mt-0.5 text-xs text-muted-foreground">{hint}</p>}
      </div>
      <div className="flex shrink-0 items-center gap-2">
        {badge && (
          <span className="rounded-full border border-amber-500/30 bg-amber-500/10 px-2 py-0.5 text-xs text-amber-700 dark:text-amber-300">
            {badge}
          </span>
        )}
        <Switch id={id} checked={checked} onCheckedChange={onCheckedChange}
          aria-label={label} aria-describedby={hint ? `${id}-hint` : undefined} disabled={disabled} />
      </div>
    </div>
  );
}

function SettingsSection({
  title,
  children,
}: {
  title?: string;
  children: React.ReactNode;
}) {
  return (
    <section className="overflow-hidden rounded-2xl border bg-card px-4 pt-3 sm:px-5">
      {title && (
        <h2 className="flex min-h-10 items-center border-b pb-2 text-sm font-semibold">
          {title}
        </h2>
      )}
      {children}
    </section>
  );
}

function LanguageSettings({
  language,
  onChange,
  t,
}: {
  language: LanguageCode;
  onChange: (language: LanguageCode) => void;
  t: (typeof translations)[LanguageCode];
}) {
  return (
    <div className="flex min-h-15 items-center justify-between gap-4 border-b px-4 py-2">
      <h3 id="interface-language" className="text-sm font-medium">
        {t.language}
      </h3>
      <Select
        items={languages.map((option) => ({
          value: option.code,
          label: `${option.flag} ${option.name}`,
        }))}
        value={language}
        onValueChange={(value) => {
          if (languages.some((option) => option.code === value))
            onChange(value as LanguageCode);
        }}
      >
        <SelectTrigger
          aria-labelledby="interface-language"
          className="w-2/3 min-w-0 max-w-66"
        >
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          <SelectGroup>
            {languages.map((option) => (
              <SelectItem
                key={option.code}
                value={option.code}
                label={`${option.flag} ${option.name}`}
              >
                <span aria-hidden="true">{option.flag}</span>
                {option.name}
              </SelectItem>
            ))}
          </SelectGroup>
        </SelectContent>
      </Select>
    </div>
  );
}

type SettingsPageProps = {
  language: LanguageCode;
  colorScheme: ColorScheme;
  onColorSchemeChange: (scheme: ColorScheme) => void;
  onLanguageChange: (language: LanguageCode) => void;
  settings: ReturnType<typeof useDesktopSettings>;
};

export function SettingsPage({ language, colorScheme, onColorSchemeChange, onLanguageChange, settings }: SettingsPageProps) {
  const {
    preferences, patchPreferences, desktop, desktopValues, desktopDisabled, trayDisabled,
    trayBehaviorDisabled, settingsLoading, settingsLoadFailed, saving, saveError, saveConfirmed,
    proxy, proxyChanged, proxyUrlDraft, invalidProxy, connection, testing,
    updateDesktop, toggleAutostart, changeProxyDraft, saveProxy, testConnection, retryLoad,
    resetConnection,
  } = settings;
  const native = isTauri();
  const t = translations[language];
  const messages = getSettingsMessages(language);
  const proxyOptions: { value: ProxySettings["mode"]; label: string }[] = [
    { value: "auto", label: messages.proxyAuto },
    { value: "direct", label: messages.proxyDirect },
    { value: "manual", label: messages.proxyManual },
  ];

  return (
    <main className="min-h-0 min-w-0 flex-1 overflow-y-auto">
      <div className="mx-auto flex w-full max-w-4xl flex-col gap-4 px-3 py-4 @container sm:px-5 sm:py-6">
        {settingsLoading && (
          <p role="status" className="rounded-lg border bg-card px-3.5 py-3 text-sm text-muted-foreground">{messages.loadingSettings}</p>
        )}
        {settingsLoadFailed && (
          <div role="alert" className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-destructive/30 bg-destructive/5 px-3.5 py-3">
            <p className="text-sm text-destructive">{messages.settingsLoadError}</p>
            <Button type="button" variant="outline" size="sm" onClick={retryLoad}>
              {messages.retrySettings}
            </Button>
          </div>
        )}
        {saveError && !settingsLoadFailed && (
          <p role="alert" className="rounded-lg border border-destructive/30 bg-destructive/5 px-3.5 py-3 text-sm text-destructive">
            {messages.settingsError}
          </p>
        )}
        {saving && <p role="status" className="text-xs text-muted-foreground">{messages.saving}</p>}
        {saveConfirmed && !saving && <p role="status" className="text-xs text-emerald-400">{messages.saved}</p>}
        <SettingsSection title={t.appearance}>
          <LanguageSettings
            language={language}
            onChange={onLanguageChange}
            t={t}
          />
          <ColorSchemeSettings
            colorScheme={colorScheme}
            onColorSchemeChange={onColorSchemeChange}
            language={language}
          />
        </SettingsSection>
        <SettingsSection title={t.startupTray}>
          <SettingRow
            label={t.rememberWindowSize}
            checked={desktopValues.rememberWindowSize}
            disabled={desktopDisabled}
            onCheckedChange={(value) => void updateDesktop({ rememberWindowSize: value })}
          />
          <SettingRow
            label={t.launchAtStartup}
            checked={desktop?.launchAtStartup ?? false}
            disabled={desktopDisabled || desktop?.launchAtStartup === null}
            hint={desktop?.launchAtStartup === null ? messages.autostartUnavailable : undefined}
            onCheckedChange={(value) => void toggleAutostart(value)}
          />
          <SettingRow
            label={t.showTrayIcon}
            checked={
              !!desktop?.trayAvailable && desktopValues.showTrayIcon
            }
            disabled={trayDisabled}
            onCheckedChange={(value) =>
              void updateDesktop({ showTrayIcon: value })
            }
          />
          <SettingRow
            label={t.minimizeToTrayOnStartup}
            checked={desktopValues.minimizeToTrayOnStartup}
            disabled={trayBehaviorDisabled}
            onCheckedChange={(value) =>
              void updateDesktop({ minimizeToTrayOnStartup: value })
            }
            hint={native && desktop && trayBehaviorDisabled ? t.trayFeatureNote : undefined}
          />
          <SettingRow
            label={t.minimizeToTrayOnClose}
            checked={desktopValues.minimizeToTrayOnClose}
            disabled={trayBehaviorDisabled}
            onCheckedChange={(value) =>
              void updateDesktop({ minimizeToTrayOnClose: value })
            }
          />
        </SettingsSection>
        <SettingsSection title={t.network}>
          <div className="flex min-h-13 flex-wrap items-center justify-between gap-2 px-4 py-2">
            <span id="proxy-mode" className="text-sm">{t.proxyMode}</span>
            <div className="ml-auto flex flex-wrap items-center justify-end gap-2">
              <Button
                variant="outline"
                size="sm"
                disabled={desktopDisabled || testing || proxyChanged}
                onClick={() => void testConnection()}
              >
                {testing ? t.testingConnection : t.testConnection}
              </Button>
              <Select
                value={proxy.mode}
                items={proxyOptions}
                onValueChange={(mode) => {
                  if (mode === "auto" || mode === "direct") changeProxyDraft({ mode });
                  if (mode === "manual") changeProxyDraft({ mode, url: proxyUrlDraft });
                }}
              >
                <SelectTrigger aria-labelledby="proxy-mode" className="w-36" disabled={desktopDisabled || testing}>
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectGroup>
                    {proxyOptions.map(({ value, label }) => (
                      <SelectItem key={value} value={value} label={label}>{label}</SelectItem>
                    ))}
                  </SelectGroup>
                </SelectContent>
              </Select>
              <Button
                variant={proxyChanged ? "default" : "secondary"}
                size="sm"
                disabled={desktopDisabled || testing || !proxyChanged}
                onClick={() => void saveProxy()}
              >
                {messages.saveProxy}
              </Button>
            </div>
          </div>
          {proxy.mode === "manual" && (
            <div className="px-4 pb-3">
              <div className="space-y-1.5">
                <Input
                  aria-label={messages.proxyAddress}
                  type="text"
                  spellCheck={false}
                  autoComplete="off"
                  value={proxy.url}
                  placeholder="http://127.0.0.1:7890"
                  disabled={desktopDisabled || testing}
                  aria-invalid={invalidProxy}
                  aria-describedby={invalidProxy ? "proxy-error" : undefined}
                  onChange={(event) => changeProxyDraft({ mode: "manual", url: event.target.value })}
                />
                {invalidProxy && <p id="proxy-error" role="alert" className="text-sm text-destructive">{messages.invalidProxy}</p>}
              </div>
            </div>
          )}
          {connection.status !== "idle" && (
            <p role="status" className="flex items-center gap-2 border-t px-4 py-2 text-sm">
              {connection.status === "testing" ? (
                <LoaderCircle className="size-4 shrink-0 animate-spin" aria-hidden="true" />
              ) : connection.status === "success" ? (
                <CheckCircle2 className="size-4 shrink-0" aria-hidden="true" />
              ) : (
                <XCircle className="size-4 shrink-0 text-destructive" aria-hidden="true" />
              )}
              {connection.status === "testing"
                ? t.testingConnection
                : connection.status === "success"
                  ? `${t.connectionSuccess} (${connection.latency} ms)`
                  : messages.connectionError(connection.error, t.connectionFailed)}
            </p>
          )}
        </SettingsSection>
        <SettingsSection title={messages.downloadOptions}>
          <div className="flex min-h-13 flex-wrap items-center justify-between gap-2 border-b px-4 py-2">
            <span id="speed-limit" className="text-sm">{messages.speedLimit}</span>
            <Select
              value={preferences.speedLimitMb === null ? "off" : String(preferences.speedLimitMb)}
              items={[
                { value: "off", label: messages.speedUnlimited },
                ...speedLimits.map((limit) => ({ value: String(limit), label: `${limit} MB/s` })),
              ]}
              onValueChange={(value) => {
                if (value === "off") patchPreferences({ speedLimitMb: null });
                else if (speedLimits.includes(Number(value) as (typeof speedLimits)[number])) {
                  patchPreferences({ speedLimitMb: Number(value) });
                }
              }}
            >
              <SelectTrigger aria-labelledby="speed-limit" className="w-36">
                <SelectValue>
                  {preferences.speedLimitMb === null ? messages.speedUnlimited : `${preferences.speedLimitMb} MB/s`}
                </SelectValue>
              </SelectTrigger>
              <SelectContent>
                <SelectGroup>
                  <SelectItem value="off">{messages.speedUnlimited}</SelectItem>
                  {speedLimits.map((limit) => (
                    <SelectItem key={limit} value={String(limit)}>{limit} MB/s</SelectItem>
                  ))}
                </SelectGroup>
              </SelectContent>
            </Select>
          </div>
          <SettingRow
            label={messages.notifyOnComplete}
            checked={preferences.notifyOnComplete}
            onCheckedChange={(value) => patchPreferences({ notifyOnComplete: value })}
          />
          <SettingRow
            label={messages.embedSubtitles}
            checked={preferences.embedSubtitles}
            onCheckedChange={(value) => patchPreferences({ embedSubtitles: value })}
          />
          {preferences.embedSubtitles && (
            <div className="border-b px-4 py-3">
              <label htmlFor="subtitle-languages" className="text-sm">{messages.subtitleLanguages}</label>
              <Input
                id="subtitle-languages"
                className="mt-1.5"
                spellCheck={false}
                autoComplete="off"
                value={preferences.subtitleLanguages}
                placeholder="zh.*,en.*"
                onChange={(event) => patchPreferences({ subtitleLanguages: event.target.value })}
              />
              <p className="mt-1 text-xs text-muted-foreground">{messages.subtitleLanguagesHint}</p>
            </div>
          )}
          <SettingRow
            label={messages.embedMetadata}
            checked={preferences.embedMetadata}
            onCheckedChange={(value) => patchPreferences({ embedMetadata: value })}
          />
        </SettingsSection>
        <SettingsSection title={messages.testOptions}>
            <SettingRow
              label={t.allowLocalNetwork}
              checked={preferences.allowLocalNetwork}
              disabled={testing}
              onCheckedChange={(value) => {
                patchPreferences({ allowLocalNetwork: value });
                resetConnection();
              }}
              hint={messages.localNetworkHint}
            />
            <SettingRow
              label={messages.keepAwakeDuringTest}
              checked={preferences.keepAwakeWhileRunning}
              disabled={testing}
              onCheckedChange={(value) => {
                patchPreferences({ keepAwakeWhileRunning: value });
                resetConnection();
              }}
            />
        </SettingsSection>
        {desktop?.hardwareAccelerationSupported && (
          <SettingsSection title={t.performance}>
            <SettingRow
              label={t.disableHardwareAcceleration}
              checked={desktopValues.disableHardwareAcceleration}
              disabled={desktopDisabled}
              onCheckedChange={(value) => void updateDesktop({ disableHardwareAcceleration: value })}
              hint={desktop.graphicsRecovery ? messages.graphicsRecovery : undefined}
              badge={desktopValues.disableHardwareAcceleration !== desktop.disableHardwareAccelerationAtStartup
                ? t.restartRequired
                : undefined}
            />
          </SettingsSection>
        )}
        <SettingsSection title={updateMessages[language].title}>
          <UpdateSection language={language} />
        </SettingsSection>
      </div>
    </main>
  );
}
