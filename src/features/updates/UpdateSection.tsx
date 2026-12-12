import { useEffect, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { check, type Update } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";
import { Button } from "@/components/ui/button";
import type { LanguageCode } from "@/lib/i18n";

export const updateMessages = {
  en: { title: "Updates", current: "Current version", check: "Check for updates", checking: "Checking…", latest: "You are up to date", available: "New version", install: "Download and install", installing: "Downloading update", ready: "Update installed. Restart to finish.", restart: "Restart now", error: "Update failed", unsupported: "Updates are only available in the desktop app" },
  "zh-Hans": { title: "更新", current: "当前版本", check: "检查更新", checking: "检查中…", latest: "已是最新版本", available: "新版本", install: "下载并安装", installing: "正在下载更新", ready: "更新已安装，重启后生效", restart: "立即重启", error: "更新失败", unsupported: "仅桌面应用支持更新" },
  "zh-Hant": { title: "更新", current: "目前版本", check: "檢查更新", checking: "檢查中…", latest: "已是最新版本", available: "新版本", install: "下載並安裝", installing: "正在下載更新", ready: "更新已安裝，重新啟動後生效", restart: "立即重新啟動", error: "更新失敗", unsupported: "僅桌面應用程式支援更新" },
  ja: { title: "アップデート", current: "現在のバージョン", check: "アップデートを確認", checking: "確認中…", latest: "最新です", available: "新しいバージョン", install: "ダウンロードしてインストール", installing: "アップデートをダウンロード中", ready: "インストール完了。再起動してください。", restart: "今すぐ再起動", error: "アップデートに失敗しました", unsupported: "デスクトップアプリでのみ利用可能" },
  ko: { title: "업데이트", current: "현재 버전", check: "업데이트 확인", checking: "확인 중…", latest: "최신 버전입니다", available: "새 버전", install: "다운로드 후 설치", installing: "업데이트 다운로드 중", ready: "설치 완료. 재시작하세요.", restart: "지금 재시작", error: "업데이트 실패", unsupported: "데스크톱 앱에서만 지원됩니다" },
  fr: { title: "Mises à jour", current: "Version actuelle", check: "Vérifier les mises à jour", checking: "Vérification…", latest: "Vous êtes à jour", available: "Nouvelle version", install: "Télécharger et installer", installing: "Téléchargement de la mise à jour", ready: "Mise à jour installée. Redémarrez.", restart: "Redémarrer", error: "Échec de la mise à jour", unsupported: "Disponible uniquement dans l’application de bureau" },
  de: { title: "Updates", current: "Aktuelle Version", check: "Auf Updates prüfen", checking: "Prüfen…", latest: "Sie sind aktuell", available: "Neue Version", install: "Herunterladen und installieren", installing: "Update wird heruntergeladen", ready: "Update installiert. Neu starten.", restart: "Jetzt neu starten", error: "Update fehlgeschlagen", unsupported: "Nur in der Desktop-App verfügbar" },
  es: { title: "Actualizaciones", current: "Versión actual", check: "Buscar actualizaciones", checking: "Comprobando…", latest: "Está actualizado", available: "Nueva versión", install: "Descargar e instalar", installing: "Descargando actualización", ready: "Actualización instalada. Reinicie.", restart: "Reiniciar ahora", error: "Error de actualización", unsupported: "Solo disponible en la app de escritorio" },
  pt: { title: "Atualizações", current: "Versão atual", check: "Verificar atualizações", checking: "Verificando…", latest: "Você está atualizado", available: "Nova versão", install: "Baixar e instalar", installing: "Baixando atualização", ready: "Atualização instalada. Reinicie.", restart: "Reiniciar agora", error: "Falha na atualização", unsupported: "Disponível apenas no aplicativo desktop" },
  ru: { title: "Обновления", current: "Текущая версия", check: "Проверить обновления", checking: "Проверка…", latest: "Установлена последняя версия", available: "Новая версия", install: "Скачать и установить", installing: "Загрузка обновления", ready: "Обновление установлено. Перезапустите.", restart: "Перезапустить", error: "Ошибка обновления", unsupported: "Доступно только в настольном приложении" },
  ar: { title: "التحديثات", current: "الإصدار الحالي", check: "التحقق من التحديثات", checking: "جارٍ التحقق…", latest: "أنت محدّث", available: "إصدار جديد", install: "تنزيل وتثبيت", installing: "جارٍ تنزيل التحديث", ready: "تم تثبيت التحديث. أعد التشغيل.", restart: "إعادة التشغيل الآن", error: "فشل التحديث", unsupported: "متاح في تطبيق سطح المكتب فقط" },
  hi: { title: "अपडेट", current: "वर्तमान संस्करण", check: "अपडेट जाँचें", checking: "जाँच हो रही है…", latest: "आप अद्यतित हैं", available: "नया संस्करण", install: "डाउनलोड और इंस्टॉल करें", installing: "अपडेट डाउनलोड हो रहा है", ready: "अपडेट इंस्टॉल हो गया। पुनः आरंभ करें।", restart: "अभी पुनः आरंभ करें", error: "अपडेट विफल", unsupported: "केवल डेस्कटॉप ऐप में उपलब्ध" },
} as const;

// Shown instead of the install button on packages that cannot self-update.
const manualUpdateMessages: Record<LanguageCode, string> = {
  en: "Update via your package manager (apt / flatpak) or the Releases page",
  "zh-Hans": "请通过包管理器（apt / flatpak）或发布页更新",
  "zh-Hant": "請透過套件管理員（apt / flatpak）或發布頁更新",
  ja: "パッケージマネージャー（apt / flatpak）またはリリースページで更新してください",
  ko: "패키지 관리자(apt / flatpak) 또는 릴리스 페이지에서 업데이트하세요",
  fr: "Mettez à jour via votre gestionnaire de paquets (apt / flatpak) ou la page Releases",
  de: "Aktualisieren Sie über Ihren Paketmanager (apt / flatpak) oder die Releases-Seite",
  es: "Actualice con su gestor de paquetes (apt / flatpak) o la página de lanzamientos",
  pt: "Atualize pelo gerenciador de pacotes (apt / flatpak) ou pela página de Releases",
  ru: "Обновляйте через пакетный менеджер (apt / flatpak) или страницу релизов",
  ar: "حدِّث عبر مدير الحزم (apt / flatpak) أو صفحة الإصدارات",
  hi: "पैकेज मैनेजर (apt / flatpak) या रिलीज़ पेज से अपडेट करें",
};

type Phase = "idle" | "checking" | "upToDate" | "available" | "installing" | "ready" | "error";

export function UpdateSection({ language }: { language: LanguageCode }) {
  const t = updateMessages[language];
  const native = isTauri();
  const [version, setVersion] = useState<string>();
  const [phase, setPhase] = useState<Phase>("idle");
  const [update, setUpdate] = useState<Update>();
  const [percent, setPercent] = useState<number>();
  const [error, setError] = useState<string>();
  const [installKind, setInstallKind] = useState<string>();

  useEffect(() => {
    if (!native) return;
    void getVersion().then(setVersion).catch(() => {});
    void invoke<string>("updater_install_kind").then(setInstallKind).catch(() => {});
  }, [native]);

  // Only AppImage / NSIS self-update; deb and Flatpak use their package manager.
  const selfUpdate = installKind !== "deb" && installKind !== "flatpak";

  async function checkUpdate() {
    setPhase("checking");
    setError(undefined);
    try {
      const result = await check();
      setUpdate(result ?? undefined);
      setPhase(result ? "available" : "upToDate");
    } catch (reason) {
      setError(typeof reason === "string" ? reason : String(reason));
      setPhase("error");
    }
  }

  async function install() {
    if (!update) return;
    setPhase("installing");
    setError(undefined);
    setPercent(0);
    let total = 0;
    let received = 0;
    try {
      await update.downloadAndInstall((event) => {
        if (event.event === "Started") {
          total = event.data.contentLength ?? 0;
          setPercent(0);
        } else if (event.event === "Progress") {
          received += event.data.chunkLength;
          if (total > 0) setPercent(Math.min(99, Math.round((received / total) * 100)));
        } else {
          setPercent(100);
        }
      });
      setPhase("ready");
    } catch (reason) {
      setError(typeof reason === "string" ? reason : String(reason));
      setPhase("error");
    }
  }

  if (!native) {
    return <p className="px-4 py-3 text-sm text-muted-foreground">{t.unsupported}</p>;
  }

  return (
    <div className="space-y-3 px-4 py-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="text-sm text-muted-foreground">
          {t.current}: <span className="tabular-nums text-foreground">{version ?? "—"}</span>
        </span>
        <Button size="sm" variant="outline" disabled={phase === "checking" || phase === "installing"} onClick={() => void checkUpdate()}>
          {phase === "checking" ? t.checking : t.check}
        </Button>
      </div>
      {phase === "upToDate" && <p role="status" className="text-sm text-emerald-400">{t.latest}</p>}
      {phase === "available" && update && (
        <div className="space-y-2">
          <p className="text-sm">
            {t.available}: <span className="font-medium tabular-nums">{update.version}</span>
          </p>
          {update.body && <p className="max-h-28 overflow-y-auto whitespace-pre-wrap text-xs text-muted-foreground">{update.body}</p>}
          {selfUpdate ? (
            <Button size="sm" onClick={() => void install()}>{t.install}</Button>
          ) : (
            <p className="text-xs text-muted-foreground">{manualUpdateMessages[language]}</p>
          )}
        </div>
      )}
      {phase === "installing" && (
        <div className="space-y-1 text-xs text-muted-foreground">
          <div className="flex justify-between gap-2">
            <span>{t.installing}</span>
            {percent !== undefined && <span className="tabular-nums">{percent}%</span>}
          </div>
          <progress value={percent} max={100} className="block h-2 w-full accent-primary" />
        </div>
      )}
      {phase === "ready" && (
        <div className="space-y-2">
          <p role="status" className="text-sm">{t.ready}</p>
          <Button size="sm" onClick={() => void relaunch()}>{t.restart}</Button>
        </div>
      )}
      {phase === "error" && error && (
        <p role="alert" className="break-words text-xs text-destructive">{t.error}: {error}</p>
      )}
    </div>
  );
}
