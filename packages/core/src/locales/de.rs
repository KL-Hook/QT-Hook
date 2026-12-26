pub(super) fn translate(zh: &'static str, en: &'static str) -> &'static str {
    match zh {
        "zh-CN" => "de",
        "跟随系统" => "Systemstandard",
        "浅色" => "Hell",
        "暗色" => "Dunkel",
        "设置已保存" => "Einstellungen gespeichert",
        "配置版本不受支持，原配置未更改。" => {
            "Konfigurationsversion nicht unterstützt. Die Datei bleibt unverändert."
        }
        "配置格式错误，请修复原文件后重试。" => {
            "Fehlerhafte Konfiguration. Bitte die Datei korrigieren und erneut versuchen."
        }
        "保存失败，设置未更改。请检查配置目录权限。" => {
            "Speichern fehlgeschlagen. Einstellungen unverändert. Berechtigungen des Konfigurationsordners prüfen."
        }
        "关闭通知" => "Meldung schließen",
        "打开文件夹" => "Ordner öffnen",
        "主导航" => "Hauptnavigation",
        "概览" => "Übersicht",
        "应用" => "Apps",
        "下载" => "Downloads",
        "设置" => "Einstellungen",
        "请先保存当前修改" => "Bitte zuerst Änderungen speichern",
        "看板连接" => "Dashboard-Verbindung",
        "本地直连与上传共享" => "Direktverbindung und Freigabe",
        "本地直连" => "Direktverbindung",
        "需在本机启动 Next-web 开发服务" => "Next-web-Entwicklungsserver lokal starten",
        "配置加载失败，已使用默认设置。原配置文件受保护。" => {
            "Konfiguration nicht geladen. Standardwerte aktiv. Die Originaldatei bleibt geschützt."
        }
        "已显示" => "Sichtbar",
        "不可用" => "Nicht verfügbar",
        "已关闭" => "Aus",
        "隐藏到托盘" => "In den Infobereich minimieren",
        "退出应用" => "App beenden",
        "桌面环境" => "Desktop-Umgebung",
        "运行平台" => "Plattform",
        "系统托盘" => "Infobereich",
        "关闭窗口时" => "Beim Schließen",
        "界面主题" => "Design",
        "本地存储" => "Lokaler Speicher",
        "配置文件" => "Konfigurationsdatei",
        "数据目录" => "Datenordner",
        "记住窗口大小" => "Fenstergröße merken",
        "启动时最小化" => "Minimiert starten",
        "显示托盘图标" => "Symbol im Infobereich anzeigen",
        "关闭时隐藏到托盘" => "Beim Schließen in den Infobereich minimieren",
        "恢复默认设置" => "Zurücksetzen",
        "系统托盘不可用，关闭窗口将退出应用。" => {
            "Kein Infobereich verfügbar. Schließen beendet die App."
        }
        "托盘图标已关闭，关闭窗口将退出应用。" => {
            "Symbol deaktiviert. Schließen beendet die App."
        }
        "恢复默认设置？" => "Einstellungen zurücksetzen?",
        "应用设置将恢复默认值。系统登录自启、历史记录和排除列表不变。" => {
            "Die App wird auf Standardwerte zurückgesetzt. Autostart, Verlauf und Ausschlüsse bleiben erhalten."
        }
        "下载完成" => "Download abgeschlossen",
        "下载完成后通知" => "Nach Download benachrichtigen",
        "下载时防止系统休眠" => "Ruhezustand bei Downloads verhindern",
        "代理地址" => "Proxy-Adresse",
        "正在测试连接…" => "Verbindung wird geprüft…",
        "手动" => "Manuell",
        "无法发送下载完成通知，请检查系统通知服务与权限。" => {
            "Benachrichtigung nicht gesendet. Systemdienst und Berechtigungen prüfen."
        }
        "无法阻止系统休眠，请检查电源设置。" => {
            "Ruhezustand nicht verhindert. Energieoptionen prüfen."
        }
        "未能更改自启动，请检查系统权限。" => {
            "Autostart nicht geändert. Berechtigungen prüfen."
        }
        "测试连接" => "Verbindung testen",
        "外观" => "Darstellung",
        "语言" => "Sprache",
        "配色" => "Farbschema",
        "启动与托盘" => "Start und Infobereich",
        "窗口置顶" => "Immer im Vordergrund",
        "开机启动" => "Autostart",
        "硬件加速" => "Hardwarebeschleunigung",
        "系统自启动不可用。" => "Autostart nicht verfügbar.",
        "代理模式" => "Proxy-Modus",
        "请输入有效的代理地址，不含用户名或密码。" => {
            "Gültige Proxy-Adresse ohne Benutzername oder Passwort eingeben."
        }
        "连接失败，请检查网络和代理设置。" => {
            "Verbindung fehlgeschlagen. Netzwerk und Proxy prüfen."
        }
        "连接成功" => "Verbunden",
        "重启应用后生效" => "Nach Neustart wirksam",
        "取消" => "Abbrechen",
        "显示主窗口" => "Hauptfenster anzeigen",
        "退出" => "Beenden",
        "请输入一个有效的 HTTP 或 HTTPS 链接。" => {
            "Gültigen HTTP- oder HTTPS-Link eingeben."
        }
        "请使用可写的绝对路径。" => "Beschreibbaren absoluten Pfad angeben.",
        "无法启动 yt-dlp，请检查依赖。" => "yt-dlp konnte nicht starten. Tools prüfen.",
        "下载失败，请检查链接、目录权限和依赖。" => {
            "Download fehlgeschlagen. Link, Ordnerrechte und Tools prüfen."
        }
        "队列不可用，请重启应用。" => "Warteschlange nicht verfügbar. App neu starten.",
        "视频链接" => "Videolink",
        "全不选" => "Auswahl aufheben",
        "全选" => "Alle auswählen",
        "限速 (MiB/s)" => "Limit (MiB/s)",
        "格式" => "Format",
        "自动" => "Automatisch",
        "最高画质" => "Maximale Qualität",
        "不限" => "Unbegrenzt",
        "暂无下载任务。" => "Keine Downloads.",
        "已暂停" => "Pausiert",
        "等待中" => "Wartet",
        "正在校验…" => "Prüfung läuft…",
        "正在解压…" => "Entpacken…",
        "正在安装…" => "Installation…",
        "下载中" => "Lädt herunter",
        "已完成" => "Fertig",
        "已取消" => "Abgebrochen",
        "恢复" => "Fortsetzen",
        "暂停" => "Pause",
        "失败" => "Fehlgeschlagen",
        "此平台请使用系统版本。" => "Auf dieser Plattform die Systemversion verwenden.",
        "请求失败，请检查网络和代理设置。" => {
            "Anfrage fehlgeschlagen. Netzwerk und Proxy prüfen."
        }
        "GitHub 拒绝访问或已限流，请稍后重试。" => {
            "GitHub verweigert oder begrenzt den Zugriff. Später erneut versuchen."
        }
        "GitHub 返回的版本信息无效。" => "Ungültige Versionsdaten von GitHub.",
        "代理连接失败，请检查代理设置。" => {
            "Proxy-Verbindung fehlgeschlagen. Proxy prüfen."
        }
        "请求超时，请稍后重试。" => "Zeitüberschreitung. Später erneut versuchen.",
        "无法启动 curl，请检查安装和权限。" => {
            "curl konnte nicht starten. Installation und Rechte prüfen."
        }
        "完整性校验失败。" => "Integritätsprüfung fehlgeschlagen.",
        "解压失败，请检查 tar。" => "Entpacken fehlgeschlagen. tar prüfen.",
        "工具版本验证失败。" => "Versionsprüfung des Tools fehlgeschlagen.",
        "请检查存储空间和目录权限。" => "Speicherplatz und Ordnerrechte prüfen.",
        "修复" => "Reparieren",
        "安装" => "Installieren",
        "更新" => "Aktualisieren",
        "检测中…" => "Suche läuft…",
        "资源" => "Ressourcen",
        "依赖" => "Tools",
        "切换侧栏" => "Seitenleiste umschalten",
        "最小化" => "Minimieren",
        "最大化" => "Maximieren",
        "还原" => "Wiederherstellen",
        "应用更新" => "App-Updates",
        "当前版本" => "Aktuelle Version",
        "启动时检查更新" => "Beim Start nach Updates suchen",
        "检查中…" => "Prüfung läuft…",
        "上次检查" => "Letzte Prüfung",
        "发现新版本" => "Neue Version verfügbar",
        "前往发布页下载" => "Zur Downloadseite",
        "当前版本高于稳定版" => "Neuer als die stabile Version",
        "未找到 QT-Hook 稳定版" => "Keine stabile QT-Hook-Version gefunden",
        "发布信息无效" => "Ungültige Versionsdaten",
        "检查失败，请检查网络或代理后重试。" => {
            "Prüfung fehlgeschlagen. Netzwerk oder Proxy prüfen und erneut versuchen."
        }
        "仅检查 GitHub 上的 QT-Hook 稳定版，不会自动安装。" => {
            "Prüft nur stabile QT-Hook-Versionen auf GitHub. Keine automatische Installation."
        }
        "视频下载引擎" => "Video-Downloader",
        "用于处理和合并媒体文件" => "Verarbeitet und kombiniert Medien",
        "稳定版" => "Stabil",
        "应用管理版" => "Verwaltet",
        "系统版" => "System",
        "使用中" => "Aktiv",
        "检查更新" => "Updates suchen",
        "已校验" => "Geprüft",
        "未安装" => "Nicht installiert",
        "安装成功，新任务将使用此版本。" => {
            "Installiert. Neue Aufgaben verwenden diese Version."
        }
        "已是最新" => "Aktuell",
        "从 GitHub 的 yt-dlp 和 FFmpeg-Builds 获取发布包，校验 SHA-256 后启用。需要 curl，解压需要 tar。" => {
            "Pakete von yt-dlp und FFmpeg-Builds auf GitHub werden nach SHA-256-Prüfung aktiviert. Benötigt curl und zum Entpacken tar."
        }
        "未检测到" => "Nicht gefunden",
        "重新检测" => "Erneut suchen",
        "启用应用使用统计" => "App-Nutzung erfassen",
        "按运行时间并行累计，含后台应用。共享开启时同步汇总时长。" => {
            "Laufzeiten werden parallel erfasst, auch im Hintergrund. Bei Freigabe werden Summen synchronisiert."
        }
        "未配对" => "Nicht gekoppelt",
        "正在连接" => "Verbinden…",
        "同步正常" => "Synchronisiert",
        "采集暂停，仍在共享" => "Erfassung pausiert, Freigabe aktiv",
        "已停止共享" => "Freigabe beendet",
        "同步失败，将自动重试" => "Synchronisierung fehlgeschlagen. Neuer Versuch folgt.",
        "配对已失效，请重新配对。" => "Kopplung abgelaufen. Erneut koppeln.",
        "请求被拒绝，请检查站点或配对码。" => {
            "Anfrage abgelehnt. Website oder Kopplungscode prüfen."
        }
        "请输入 HTTPS 站点根地址，本机可用 HTTP。" => {
            "HTTPS-Basisadresse eingeben. Lokal ist HTTP erlaubt."
        }
        "请检查设备名称、配对码和同步间隔。" => {
            "Gerätenamen, Kopplungscode und Intervall prüfen."
        }
        "无法连接看板，请稍后重试。" => {
            "Dashboard nicht erreichbar. Später erneut versuchen."
        }
        "站点地址" => "Website",
        "一次性配对码" => "Einmaliger Kopplungscode",
        "同步间隔" => "Sync-Intervall",
        "解除配对" => "Entkoppeln",
        "当前平台暂不支持应用统计" => {
            "App-Statistik auf dieser Plattform nicht verfügbar"
        }
        "秒" => "Sek.",
        "分钟" => "Min.",
        "小时" => "Std.",
        "天" => "Tg.",
        " 分" => " Min.",
        "采样间隔" => "Messintervall",
        "清除历史记录" => "Verlauf löschen",
        "应用使用时长" => "App-Nutzungsdauer",
        "统计读取或保存失败，请检查数据目录后重试。" => {
            "Lesen oder Speichern fehlgeschlagen. Datenordner prüfen und erneut versuchen."
        }
        "重试" => "Erneut versuchen",
        "统计间隔" => "Erfassungsintervall",
        "排除的应用" => "Ausgeschlossene Apps",
        "每隔指定时间采样一次正在运行的应用。" => {
            "Laufende Apps werden im festgelegten Intervall erfasst."
        }
        "输入应用名称或标识，如 Calculator" => "App-Name oder ID, z. B. Calculator",
        "尚未排除任何应用。" => "Keine Apps ausgeschlossen.",
        "七天" => "7 Tage",
        "月" => "Monat",
        "搜索应用..." => "Apps suchen…",
        "没有匹配的应用。" => "Keine passenden Apps.",
        "应用设置" => "App-Einstellungen",
        "今天" => "Heute",
        "所选日期暂无记录。" => "Keine Daten für diesen Tag.",
        "复制名称" => "Namen kopieren",
        "运行中" => "Aktiv",
        "排除" => "Ausschließen",
        "统计设置与排除列表" => "Statistik und Ausschlüsse",
        "排除后停止累计并隐藏历史记录，移除排除项可再次查看。" => {
            "Ausschließen stoppt die Erfassung und blendet den Verlauf bis zur Aufhebung aus."
        }
        "应用名称或 ID" => "App-Name oder ID",
        "全部" => "Alle",
        "进行中" => "Aktiv",
        "选择" => "Auswählen",
        "添加视频链接..." => "Videolink hinzufügen…",
        "视频" => "Video",
        "音频" => "Audio",
        "全高清 1080p" => "Full HD 1080p",
        "最佳画质" => "Beste Qualität",
        "8K 超高清" => "8K UHD",
        "4K 超高清" => "4K UHD",
        "2K 超清" => "2K QHD",
        "高清 720p" => "HD 720p",
        "标清 480p" => "SD 480p",
        "低清 360p" => "360p",
        "下载目录" => "Downloadordner",
        "设置下载位置" => "Zielordner wählen",
        "下载限速" => "Downloadlimit",
        "保存" => "Speichern",
        "自定义" => "Benutzerdefiniert",
        "下载设置" => "Download-Einstellungen",
        "开始下载" => "Downloads starten",
        "添加" => "Hinzufügen",
        "清空" => "Leeren",
        "移除" => "Entfernen",
        "删除本机所有应用时长记录，保留排除列表。此操作无法撤销。" => {
            "Alle lokalen Nutzungszeiten unwiderruflich löschen. Ausschlüsse bleiben erhalten."
        }
        "正在采样…" => "Messung läuft…",
        "时间范围" => "Zeitraum",
        "选择要下载的视频" => "Videos zum Download auswählen",
        " 项" => " Einträge",
        "关闭" => "Schließen",
        "正在解析列表…" => "Liste wird analysiert…",
        "当前" => "Aktuell",
        "加载中…" => "Laden…",
        "加载更多" => "Mehr laden",
        "清晰度" => "Auflösung",
        "该列表需要登录 Cookie 才能读取，请先在下载设置中配置 B 站 Cookie。" => {
            "Anmelde-Cookies erforderlich. Bilibili-Cookies in den Download-Einstellungen konfigurieren."
        }
        "列表为空或没有可下载的内容。" => {
            "Liste leer oder keine Downloads verfügbar."
        }
        "无法读取该列表，请检查网络后重试。" => {
            "Liste nicht lesbar. Netzwerk prüfen und erneut versuchen."
        }
        "Cookie 来源" => "Cookie-Quelle",
        "从浏览器读取" => "Aus Browser lesen",
        "Cookie 文件" => "Cookie-Datei",
        "浏览器" => "Browser",
        "请选择" => "Bitte wählen",
        "未检测到已安装的浏览器。" => "Keine installierten Browser gefunden.",
        "默认（最近使用）" => "Standard (zuletzt verwendet)",
        "请选择浏览器。" => "Browser auswählen.",
        "未检测到所选浏览器。" => "Ausgewählter Browser nicht gefunden.",
        "浏览器配置文件无效。" => "Ungültiges Browserprofil.",
        "请选择有效的 Netscape cookies.txt 文件。" => {
            "Gültige cookies.txt im Netscape-Format auswählen."
        }
        "请选择 Cookie 文件。" => "Cookie-Datei auswählen.",
        "CPU 使用率" => "CPU-Auslastung",
        "Cookie 保存时间" => "Cookie-Speicherdauer",
        "上传" => "Upload",
        "上传共享" => "Remote-Freigabe",
        "下载并切换" => "Laden und wechseln",
        "下载设置保存失败，请检查配置文件。" => {
            "Download-Einstellungen nicht gespeichert. Konfigurationsdatei prüfen."
        }
        "使用" => "Verwenden",
        "保存中…" => "Speichern…",
        "保存失败，设置未更改。" => {
            "Speichern fehlgeschlagen. Einstellungen unverändert."
        }
        "保存失败，请检查配置和统计目录后重试。" => {
            "Speichern fehlgeschlagen. Konfigurations- und Statistikordner prüfen und erneut versuchen."
        }
        "内存使用量" => "Speicherbelegung",
        "写入" => "Schreiben",
        "加载失败，重试" => "Laden fehlgeschlagen. Erneut versuchen",
        "取消全选" => "Auswahl aufheben",
        "可手动选择托管版或系统版；下载和预览会使用当前选中的来源。安装不会修改系统 PATH。" => {
            "Verwaltete oder Systemversion auswählen. Downloads und Vorschauen verwenden die gewählte Quelle. PATH bleibt unverändert."
        }
        "后台采集" => "Im Hintergrund erfassen",
        "启用应用统计后，会同步未排除的应用使用时长和图标缩略图。" => {
            "Bei aktiver Statistik werden Nutzungszeiten und Symbole nicht ausgeschlossener Apps synchronisiert."
        }
        "启用监控" => "Überwachung aktivieren",
        "在 Next-web 看板登录后，点击「添加设备 → 远程设备 → 生成一次性配对码」获取，5 分钟内有效。" => {
            "Im Next-web-Dashboard anmelden und unter „Gerät hinzufügen → Remote-Gerät → Einmalcode erstellen“ einen Code abrufen. 5 Minuten gültig."
        }
        "复制失败" => "Kopieren fehlgeschlagen",
        "实时" => "Live",
        "已复制" => "Kopiert",
        "开启监控后开始采集本机的 CPU、内存、磁盘和网络指标。" => {
            "Nach Aktivierung werden lokale CPU-, Speicher-, Datenträger- und Netzwerkwerte erfasst."
        }
        "无法创建或打开下载目录，请检查权限和文件管理器。" => {
            "Downloadordner nicht erstellt oder geöffnet. Rechte und Dateimanager prüfen."
        }
        "最佳" => "Beste",
        "检查清晰度中…" => "Auflösung wird geprüft…",
        "监控设置" => "Überwachungseinstellungen",
        "看板配置保存失败，重启后可能恢复旧设置。" => {
            "Dashboard-Einstellungen nicht gespeichert. Nach Neustart gelten eventuell alte Werte."
        }
        "磁盘读写速率" => "Datenträger-I/O",
        "离开资源页后继续采集" => "Nach Verlassen der Ressourcenseite weiter messen",
        "网络收发速率" => "Netzwerkdurchsatz",
        "视频合成中" => "Video wird zusammengefügt",
        "请检查下载设置中的 Cookie 配置。" => {
            "Cookies in den Download-Einstellungen prüfen."
        }
        "读取" => "Lesen",
        "资源监控" => "Ressourcenmonitor",
        "资源监控未运行" => "Ressourcenmonitor inaktiv",
        "配对" => "Koppeln",
        "采样失败" => "Messung fehlgeschlagen",
        "采样失败，将自动重试" => "Messung fehlgeschlagen. Neuer Versuch folgt.",
        "重试获取清晰度" => "Auflösung erneut prüfen",
        "需要登录 Cookie" => "Anmelde-Cookies erforderlich",
        "日志" => "Protokoll",
        "下载日志" => "Download-Protokoll",
        "暂无下载日志。" => "Noch keine Download-Protokolle.",
        "暂无日志输出。" => "Noch keine Protokollausgabe.",
        "Cookie 解密失败，请改用 Firefox 或 Cookie 文件" => {
            "Cookie-Entschlüsselung fehlgeschlagen. Firefox oder eine Cookie-Datei verwenden."
        }
        "浏览器可能正在占用 Cookie，请完全退出浏览器后重试" => {
            "Der Browser verwendet möglicherweise die Cookies. Beenden Sie den Browser vollständig und versuchen Sie es erneut."
        }
        "找不到浏览器配置文件，请检查下载设置" => {
            "Browserprofil nicht gefunden. Überprüfen Sie die Download-Einstellungen."
        }
        "无法读取 Cookie，请检查下载设置" => {
            "Cookies können nicht gelesen werden. Überprüfen Sie die Download-Einstellungen."
        }
        "未检测到 B 站登录状态，请检查 Cookie" => {
            "Keine Anmeldung bei Bilibili erkannt. Bitte die Cookies prüfen."
        }
        "当前仅可试看" => "Derzeit ist nur die Vorschau verfügbar.",
        "已登录，仅可试看，请检查观看权限" => {
            "Angemeldet, aber nur die Vorschau ist verfügbar. Bitte die Zugriffsrechte prüfen."
        }
        "未能确认 B 站登录状态，请稍后重试" => {
            "Der Anmeldestatus bei Bilibili konnte nicht bestätigt werden. Bitte später erneut versuchen."
        }
        _ => en,
    }
}
