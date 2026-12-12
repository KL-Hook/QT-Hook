import { useEffect, useState } from "react";
import { Download, FolderOpen, Play, RefreshCw, Settings, Square, Trash2, Wrench } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Sheet, SheetContent, SheetDescription, SheetFooter, SheetHeader, SheetTitle } from "@/components/ui/sheet";
import type { LanguageCode } from "@/lib/i18n";
import { toolLabels } from "./messages";
import type { ToolSettings } from "./types";
import { useTools } from "./useTools";

/** 设置面板里可选的按键，与后端白名单保持一致。 */
const HOTKEYS = [...Array.from({ length: 12 }, (_, index) => `F${index + 1}`), "Escape"];

const FIELDS = [
  { key: "toggle", labelKey: "toggleKey" },
  { key: "invert", labelKey: "invertKey" },
  { key: "pause", labelKey: "pauseKey" },
  { key: "exit", labelKey: "exitKey" },
] as const;

export function ToolsPage({ language, active }: { language: LanguageCode; active: boolean }) {
  const t = toolLabels(language);
  const {
    native, tools, error, busy, loaded, editing, settings,
    install, installFromFile, uninstall, launch, stop, openSettings, closeSettings, saveSettings,
  } = useTools(active);
  const [draft, setDraft] = useState<ToolSettings>();
  const editingTool = tools.find((tool) => tool.id === editing);

  // 设置读取完成后复制一份草稿，保存前不影响已保存的值。
  useEffect(() => {
    setDraft(settings);
  }, [settings]);

  return (
    <main hidden={!active} className="@container min-h-0 flex-1 overflow-y-auto p-3 sm:p-4">
      <div className="mx-auto grid max-w-3xl gap-4">
        {error && <p role="alert" className="text-xs text-destructive">{t.describe(error)}</p>}
        {!loaded && <p className="text-sm text-muted-foreground">{t.loading}</p>}
        {loaded && tools.length === 0 && <p className="text-sm text-muted-foreground">{t.empty}</p>}
        {tools.map((tool) => {
          const installed = tool.installed_version !== null;
          const working = busy === tool.id;
          const disabled = !native || working || !tool.supported;
          return (
            <section key={tool.id} aria-label={tool.name} className="rounded-2xl border bg-card p-4 text-card-foreground">
              <header className="flex items-center gap-3 border-b pb-3">
                <span className="grid size-11 shrink-0 place-items-center rounded-xl bg-slate-700 text-white">
                  <Wrench className="size-5" aria-hidden="true" />
                </span>
                <div className="min-w-0">
                  <div className="flex flex-wrap items-center gap-2">
                    <h3 className="font-semibold">{tool.name}</h3>
                    <span className="rounded-lg bg-muted px-2 py-0.5 text-xs text-muted-foreground">
                      {tool.installed_version ?? tool.version}
                    </span>
                    <span className={installed
                      ? "rounded-full bg-primary/10 px-2 py-0.5 text-xs font-medium text-foreground"
                      : "rounded-full bg-muted px-2 py-0.5 text-xs text-muted-foreground"}>
                      {installed ? t.installed : t.notInstalled}
                    </span>
                    {tool.running && (
                      <span className="rounded-full bg-emerald-600/10 px-2 py-0.5 text-xs font-medium text-emerald-700">
                        {t.running}
                      </span>
                    )}
                  </div>
                  <p className="mt-0.5 text-xs text-muted-foreground">{t.describeTool(tool)}</p>
                </div>
              </header>
              <div className="mt-3 flex flex-wrap items-center gap-2">
                {!tool.supported ? (
                  <p className="text-xs text-muted-foreground">{t.unsupportedHint}</p>
                ) : (
                  <>
                    {installed ? (
                      <>
                        {tool.running ? (
                          <Button size="sm" variant="outline" disabled={disabled} onClick={() => stop(tool.id)}>
                            <Square aria-hidden="true" />{t.stop}
                          </Button>
                        ) : (
                          <Button size="sm" disabled={disabled} onClick={() => launch(tool.id)}>
                            <Play aria-hidden="true" />{t.launch}
                          </Button>
                        )}
                        <Button size="sm" variant="outline" disabled={disabled} onClick={() => install(tool.id)}>
                          <RefreshCw aria-hidden="true" />{t.update}
                        </Button>
                        <Button size="sm" variant="outline" disabled={disabled} onClick={() => void openSettings(tool.id)}>
                          <Settings aria-hidden="true" />{t.settings}
                        </Button>
                        <Button size="sm" variant="ghost" className="text-destructive" disabled={disabled}
                          onClick={() => uninstall(tool.id)}>
                          <Trash2 aria-hidden="true" />{t.uninstall}
                        </Button>
                      </>
                    ) : (
                      <Button size="sm" disabled={disabled} onClick={() => install(tool.id)}>
                        <Download aria-hidden="true" />{t.install}
                      </Button>
                    )}
                    <Button size="sm" variant="ghost" className="text-muted-foreground" disabled={disabled}
                      onClick={() => installFromFile(tool.id)}>
                      <FolderOpen aria-hidden="true" />{t.installFromFile}
                    </Button>
                  </>
                )}
              </div>
            </section>
          );
        })}
      </div>

      <Sheet open={editingTool !== undefined} onOpenChange={(open) => { if (!open) closeSettings(); }}>
        <SheetContent>
          <SheetHeader>
            <SheetTitle>{editingTool?.name}</SheetTitle>
            <SheetDescription>{t.hotkeysHint}</SheetDescription>
          </SheetHeader>
          <div className="grid gap-3 px-4">
            {FIELDS.map((field) => (
              <label key={field.key} className="grid gap-1 text-sm">
                <span className="text-muted-foreground">{t[field.labelKey]}</span>
                <select
                  className="h-9 rounded-md border bg-background px-2 text-sm"
                  value={draft?.[field.key] ?? ""}
                  disabled={busy === editing}
                  onChange={(event) => {
                    const value = event.target.value;
                    setDraft((current) => (current ? { ...current, [field.key]: value } : current));
                  }}
                >
                  {HOTKEYS.map((key) => (
                    <option key={key} value={key}>{key}</option>
                  ))}
                </select>
              </label>
            ))}
          </div>
          <SheetFooter>
            <Button disabled={!draft || busy === editing} onClick={() => {
              if (editing && draft) void saveSettings(editing, draft);
            }}>
              {t.save}
            </Button>
            <Button variant="ghost" onClick={closeSettings}>{t.cancel}</Button>
          </SheetFooter>
        </SheetContent>
      </Sheet>
    </main>
  );
}
