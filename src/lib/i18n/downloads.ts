import type { LanguageCode } from "./languages";
import { translations } from "./shell";

const englishDownloadMessages = {
  toggleSidebar: "Toggle sidebar", minimize: "Minimize", maximize: "Maximize", restore: "Restore", close: "Close",
  cancel: "Cancel",
  playlist: "Import playlist",
  playlistLoading: "Parsing playlist…",
  playlistSelectAll: "Select all",
  playlistClear: "Clear",
  playlistSelected: "Selected",
  playlistAdd: "Add selected",
  playlistTruncated: "Only the first part of this list is shown.",
  playlistLoadMore: "Load more",
  playlistMore: "Show more",
  playlistAuth: "This creator's uploads need a login. Add a Bilibili cookie in download settings.",
  playlistEmpty: "This creator has no uploaded videos.",
  playlistUnavailable: "Unable to parse this list. Check that yt-dlp is available and try again.",
  playlistLoadFailed: "Failed to load more items. Try again later.",
  playlistRetry: "Retry",
  bulkQuality: "Set resolution",
  pauseAll: "Pause all",
  paste: "Paste from clipboard",
  clipboardUnavailable: "Clipboard access is unavailable. Paste the link manually.",
  qualityOptions: { best: "Best quality", "4320p": "8K Ultra HD", "2160p": "4K Ultra HD", "1440p": "2K QHD", "1080p": "Full HD 1080p", "720p": "HD 720p", "480p": "SD 480p", "360p": "Low 360p" },
  navigation: "Navigation", download: "Downloads", plugins: "Plugins", dependencies: "Dependencies",
  noPlugins: "No plugins configured", noDependencies: "No dependencies configured",
  link: "Media link", pasteLink: "Paste a video link…", add: "Add",
  mediaType: "Media type", video: "Video", audio: "Audio", quality: "Resolution", format: "Format", captions: "Subtitles", more: "More",
  queue: "Queue", filter: "Filter queue", all: "All", waiting: "Waiting", running: "In progress", cancelled: "Cancelled",
  completed: "Completed", failed: "Failed", skipped: "Skipped", empty: "No tasks",
  start: "Start download", schedule: "Schedule", clear: "Clear queue", unavailable: "Download engine unavailable",
  invalidLink: "Enter an HTTP or HTTPS link without credentials", duplicateLink: "This link is already in the queue",
  copyLink: "Copy link", copied: "Copied",
};

const localizedDownloadMessages: Partial<Record<LanguageCode, Partial<typeof englishDownloadMessages>>> = {
  "zh-Hans": {
    toggleSidebar: "切换侧边栏", minimize: "最小化", maximize: "最大化", restore: "还原", close: "关闭",
    cancel: "取消", playlist: "导入列表", playlistLoading: "正在解析列表…", playlistSelectAll: "全选", playlistClear: "清空", playlistSelected: "已选", playlistAdd: "添加所选", playlistTruncated: "仅显示列表前一部分，其余可稍后继续添加。", playlistLoadMore: "加载更多", playlistMore: "显示更多", playlistAuth: "UP 主空间需要登录，请在下载设置中配置 B 站 Cookie。", playlistEmpty: "该 UP 主暂无投稿视频。", playlistUnavailable: "无法解析该列表，请确认 yt-dlp 可用后重试。", playlistLoadFailed: "加载更多失败，请稍后重试。", playlistRetry: "重试", bulkQuality: "批量分辨率", pauseAll: "全部暂停", paste: "从剪贴板粘贴", clipboardUnavailable: "无法读取剪贴板，请手动粘贴链接。",
    qualityOptions: { best: "最佳画质", "4320p": "8K 超高清", "2160p": "4K 超高清", "1440p": "2K QHD", "1080p": "全高清 1080p", "720p": "高清 720p", "480p": "标清 480p", "360p": "低清 360p" },
    navigation: "导航", download: "下载", plugins: "插件", dependencies: "依赖", noPlugins: "暂无插件", noDependencies: "暂无依赖",
    link: "视频链接", pasteLink: "粘贴视频链接…", add: "添加", mediaType: "媒体类型", video: "视频", audio: "音频", quality: "分辨率", format: "格式", captions: "字幕", more: "更多",
    queue: "队列", filter: "筛选队列", all: "全部", waiting: "等待中", running: "进行中", cancelled: "已取消", completed: "已完成", failed: "失败", skipped: "已跳过", empty: "暂无任务",
    start: "开始下载", schedule: "设置定时", clear: "清空队列", unavailable: "下载引擎尚未接入", invalidLink: "请输入不带账号密码的 HTTP 或 HTTPS 链接", duplicateLink: "该链接已在队列中", copyLink: "复制链接", copied: "已复制",
  },
  "zh-Hant": {
    toggleSidebar: "切換側邊欄", minimize: "最小化", maximize: "最大化", restore: "還原", close: "關閉",
    cancel: "取消", playlist: "匯入清單", playlistLoading: "正在解析清單…", playlistSelectAll: "全選", playlistClear: "清空", playlistSelected: "已選", playlistAdd: "新增所選", playlistTruncated: "僅顯示清單前一部分，其餘可稍後繼續新增。", playlistLoadMore: "載入更多", playlistMore: "顯示更多", playlistAuth: "UP 主空間需要登入，請在下載設定中設定 B 站 Cookie。", playlistEmpty: "該 UP 主暫無投稿影片。", playlistUnavailable: "無法解析此清單，請確認 yt-dlp 可用後重試。", playlistLoadFailed: "載入更多失敗，請稍後重試。", playlistRetry: "重試", bulkQuality: "批量解析度", pauseAll: "全部暫停", paste: "從剪貼簿貼上", clipboardUnavailable: "無法讀取剪貼簿，請手動貼上連結。",
    qualityOptions: { best: "最佳畫質", "4320p": "8K 超高畫質", "2160p": "4K 超高畫質", "1440p": "2K QHD", "1080p": "全高清 1080p", "720p": "高清 720p", "480p": "標清 480p", "360p": "低畫質 360p" },
    navigation: "導覽", download: "下載", plugins: "外掛", dependencies: "相依項目", noPlugins: "尚無外掛", noDependencies: "尚無相依項目",
    link: "影片連結", pasteLink: "貼上影片連結…", add: "新增", mediaType: "媒體類型", video: "影片", audio: "音訊", quality: "解析度", format: "格式", captions: "字幕", more: "更多",
    queue: "佇列", filter: "篩選佇列", all: "全部", waiting: "等待中", running: "進行中", cancelled: "已取消", completed: "已完成", failed: "失敗", skipped: "已略過", empty: "尚無工作",
    start: "開始下載", schedule: "設定排程", clear: "清空佇列", unavailable: "下載引擎尚未接入", invalidLink: "請輸入不含帳號密碼的 HTTP 或 HTTPS 連結", duplicateLink: "此連結已在佇列中", copyLink: "複製連結", copied: "已複製",
  },
  ja: { navigation: "ナビゲーション", download: "ダウンロード", plugins: "プラグイン", dependencies: "依存関係", noPlugins: "プラグインはありません", noDependencies: "依存関係はありません", link: "動画リンク", pasteLink: "動画リンクを貼り付け…", add: "キューに追加", mediaType: "メディア形式", video: "動画", audio: "音声", quality: "解像度", format: "形式", captions: "字幕", more: "その他", queue: "キュー", filter: "キューを絞り込む", all: "すべて", waiting: "待機中", running: "進行中", completed: "完了", failed: "失敗", skipped: "スキップ", empty: "タスクはありません", start: "ダウンロード開始", schedule: "予約", clear: "キューを消去", unavailable: "ダウンロードエンジン未接続", invalidLink: "有効な HTTP / HTTPS リンクを入力してください", duplicateLink: "このリンクはキューにあります", copyLink: "リンクをコピー", copied: "コピーしました" , qualityOptions: { best: "最高画質", "4320p": "8K 超高解像度", "2160p": "4K 超高解像度", "1440p": "2K QHD", "1080p": "フルHD 1080p", "720p": "HD 720p", "480p": "SD 480p", "360p": "低画質 360p" }},
  ko: { navigation: "탐색", download: "다운로드", plugins: "플러그인", dependencies: "종속성", noPlugins: "플러그인이 없습니다", noDependencies: "종속성이 없습니다", link: "미디어 링크", pasteLink: "동영상 링크 붙여넣기…", add: "대기열에 추가", mediaType: "미디어 유형", video: "동영상", audio: "오디오", quality: "해상도", format: "형식", captions: "자막", more: "더보기", queue: "대기열", filter: "대기열 필터", all: "전체", waiting: "대기 중", running: "진행 중", completed: "완료", failed: "실패", skipped: "건너뜀", empty: "작업이 없습니다", start: "다운로드 시작", schedule: "예약", clear: "대기열 지우기", unavailable: "다운로드 엔진을 사용할 수 없습니다", invalidLink: "유효한 HTTP 또는 HTTPS 링크를 입력하세요", duplicateLink: "이미 대기열에 있는 링크입니다", copyLink: "링크 복사", copied: "복사됨" , qualityOptions: { best: "최고 화질", "4320p": "8K UHD", "2160p": "4K UHD", "1440p": "2K QHD", "1080p": "FHD 1080p", "720p": "HD 720p", "480p": "SD 480p", "360p": "저화질 360p" }},
  fr: { navigation: "Navigation", download: "Téléchargements", plugins: "Extensions", dependencies: "Dépendances", noPlugins: "Aucune extension", noDependencies: "Aucune dépendance", link: "Lien média", pasteLink: "Coller un lien vidéo…", add: "Ajouter à la file", mediaType: "Type de média", video: "Vidéo", audio: "Audio", quality: "Résolution", format: "Format", captions: "Sous-titres", more: "Plus", queue: "File d’attente", filter: "Filtrer la file", all: "Tout", waiting: "En attente", running: "En cours", completed: "Terminés", failed: "Échecs", skipped: "Ignorés", empty: "Aucune tâche", start: "Démarrer le téléchargement", schedule: "Planifier", clear: "Vider la file", unavailable: "Moteur de téléchargement indisponible", invalidLink: "Saisissez un lien HTTP ou HTTPS valide", duplicateLink: "Ce lien est déjà dans la file", copyLink: "Copier le lien", copied: "Copié" , qualityOptions: { best: "Meilleure qualité", "4320p": "8K Ultra HD", "2160p": "4K Ultra HD", "1440p": "2K QHD", "1080p": "Full HD 1080p", "720p": "HD 720p", "480p": "SD 480p", "360p": "Basse qualité 360p" }},
  de: { navigation: "Navigation", download: "Downloads", plugins: "Plugins", dependencies: "Abhängigkeiten", noPlugins: "Keine Plugins", noDependencies: "Keine Abhängigkeiten", link: "Medienlink", pasteLink: "Videolink einfügen…", add: "Zur Warteschlange", mediaType: "Medientyp", video: "Video", audio: "Audio", quality: "Auflösung", format: "Format", captions: "Untertitel", more: "Mehr", queue: "Warteschlange", filter: "Warteschlange filtern", all: "Alle", waiting: "Wartend", running: "Läuft", completed: "Abgeschlossen", failed: "Fehlgeschlagen", skipped: "Übersprungen", empty: "Keine Aufgaben", start: "Download starten", schedule: "Planen", clear: "Warteschlange leeren", unavailable: "Download-Engine nicht verfügbar", invalidLink: "Gültigen HTTP- oder HTTPS-Link eingeben", duplicateLink: "Dieser Link ist bereits in der Warteschlange", copyLink: "Link kopieren", copied: "Kopiert" , qualityOptions: { best: "Beste Qualität", "4320p": "8K Ultra HD", "2160p": "4K Ultra HD", "1440p": "2K QHD", "1080p": "Full HD 1080p", "720p": "HD 720p", "480p": "SD 480p", "360p": "Niedrig 360p" }},
  es: { navigation: "Navegación", download: "Descargas", plugins: "Complementos", dependencies: "Dependencias", noPlugins: "No hay complementos", noDependencies: "No hay dependencias", link: "Enlace multimedia", pasteLink: "Pegar enlace de vídeo…", add: "Añadir a la cola", mediaType: "Tipo de medio", video: "Vídeo", audio: "Audio", quality: "Resolución", format: "Formato", captions: "Subtítulos", more: "Más", queue: "Cola", filter: "Filtrar cola", all: "Todo", waiting: "En espera", running: "En curso", completed: "Completado", failed: "Fallido", skipped: "Omitido", empty: "No hay tareas", start: "Iniciar descarga", schedule: "Programar", clear: "Vaciar cola", unavailable: "Motor de descarga no disponible", invalidLink: "Introduce un enlace HTTP o HTTPS válido", duplicateLink: "Este enlace ya está en la cola", copyLink: "Copiar enlace", copied: "Copiado" , qualityOptions: { best: "Mejor calidad", "4320p": "8K Ultra HD", "2160p": "4K Ultra HD", "1440p": "2K QHD", "1080p": "Full HD 1080p", "720p": "HD 720p", "480p": "SD 480p", "360p": "Baja 360p" }},
  pt: { navigation: "Navegação", download: "Downloads", plugins: "Plugins", dependencies: "Dependências", noPlugins: "Sem plugins", noDependencies: "Sem dependências", link: "Link de mídia", pasteLink: "Cole um link de vídeo…", add: "Adicionar à fila", mediaType: "Tipo de mídia", video: "Vídeo", audio: "Áudio", quality: "Resolução", format: "Formato", captions: "Legendas", more: "Mais", queue: "Fila", filter: "Filtrar fila", all: "Tudo", waiting: "Aguardando", running: "Em andamento", completed: "Concluído", failed: "Falhou", skipped: "Ignorado", empty: "Nenhuma tarefa", start: "Iniciar download", schedule: "Agendar", clear: "Limpar fila", unavailable: "Mecanismo de download indisponível", invalidLink: "Insira um link HTTP ou HTTPS válido", duplicateLink: "Este link já está na fila", copyLink: "Copiar link", copied: "Copiado" , qualityOptions: { best: "Melhor qualidade", "4320p": "8K Ultra HD", "2160p": "4K Ultra HD", "1440p": "2K QHD", "1080p": "Full HD 1080p", "720p": "HD 720p", "480p": "SD 480p", "360p": "Baixa 360p" }},
  ru: { navigation: "Навигация", download: "Загрузки", plugins: "Плагины", dependencies: "Зависимости", noPlugins: "Плагинов нет", noDependencies: "Зависимостей нет", link: "Ссылка на медиа", pasteLink: "Вставьте ссылку на видео…", add: "Добавить в очередь", mediaType: "Тип медиа", video: "Видео", audio: "Аудио", quality: "Разрешение", format: "Формат", captions: "Субтитры", more: "Ещё", queue: "Очередь", filter: "Фильтр очереди", all: "Все", waiting: "Ожидают", running: "Выполняются", completed: "Завершены", failed: "Ошибка", skipped: "Пропущены", empty: "Нет задач", start: "Начать загрузку", schedule: "Расписание", clear: "Очистить очередь", unavailable: "Модуль загрузки недоступен", invalidLink: "Введите действительную ссылку HTTP или HTTPS", duplicateLink: "Эта ссылка уже в очереди", copyLink: "Копировать ссылку", copied: "Скопировано" , qualityOptions: { best: "Лучшее качество", "4320p": "8K Ultra HD", "2160p": "4K Ultra HD", "1440p": "2K QHD", "1080p": "Full HD 1080p", "720p": "HD 720p", "480p": "SD 480p", "360p": "Низкое 360p" }},
  ar: { navigation: "التنقل", download: "التنزيلات", plugins: "الإضافات", dependencies: "التبعيات", noPlugins: "لا توجد إضافات", noDependencies: "لا توجد تبعيات", link: "رابط الوسائط", pasteLink: "الصق رابط فيديو…", add: "أضف إلى قائمة الانتظار", mediaType: "نوع الوسائط", video: "فيديو", audio: "صوت", quality: "الدقة", format: "التنسيق", captions: "الترجمة", more: "المزيد", queue: "قائمة الانتظار", filter: "تصفية القائمة", all: "الكل", waiting: "قيد الانتظار", running: "جارٍ", completed: "مكتمل", failed: "فشل", skipped: "تم التخطي", empty: "لا توجد مهام", start: "بدء التنزيل", schedule: "جدولة", clear: "مسح القائمة", unavailable: "محرك التنزيل غير متاح", invalidLink: "أدخل رابط HTTP أو HTTPS صالحًا", duplicateLink: "الرابط موجود بالفعل في القائمة", copyLink: "نسخ الرابط", copied: "تم النسخ" , qualityOptions: { best: "أفضل جودة", "4320p": "8K فائق الدقة", "2160p": "4K فائق الدقة", "1440p": "2K QHD", "1080p": "Full HD 1080p", "720p": "HD 720p", "480p": "SD 480p", "360p": "جودة منخفضة 360p" }},
  hi: { navigation: "नेविगेशन", download: "डाउनलोड", plugins: "प्लगइन", dependencies: "निर्भरताएँ", noPlugins: "कोई प्लगइन नहीं", noDependencies: "कोई निर्भरता नहीं", link: "मीडिया लिंक", pasteLink: "वीडियो लिंक पेस्ट करें…", add: "कतार में जोड़ें", mediaType: "मीडिया प्रकार", video: "वीडियो", audio: "ऑडियो", quality: "रिज़ॉल्यूशन", format: "फ़ॉर्मैट", captions: "उपशीर्षक", more: "अधिक", queue: "कतार", filter: "कतार फ़िल्टर", all: "सभी", waiting: "प्रतीक्षारत", running: "प्रगति में", completed: "पूर्ण", failed: "विफल", skipped: "छोड़े गए", empty: "कोई कार्य नहीं", start: "डाउनलोड शुरू करें", schedule: "समय तय करें", clear: "कतार साफ़ करें", unavailable: "डाउनलोड इंजन उपलब्ध नहीं", invalidLink: "मान्य HTTP या HTTPS लिंक दर्ज करें", duplicateLink: "यह लिंक पहले से कतार में है", copyLink: "लिंक कॉपी करें", copied: "कॉपी किया गया" , qualityOptions: { best: "सर्वोत्तम गुणवत्ता", "4320p": "8K अल्ट्रा HD", "2160p": "4K अल्ट्रा HD", "1440p": "2K QHD", "1080p": "Full HD 1080p", "720p": "HD 720p", "480p": "SD 480p", "360p": "कम 360p" }},
};

export function getDownloadMessages(language: LanguageCode) {
  const localized = localizedDownloadMessages[language];
  return {
    ...englishDownloadMessages,
    ...localized,
    qualityOptions: { ...englishDownloadMessages.qualityOptions, ...localized?.qualityOptions },
    toggleSidebar: translations[language].toggleSidebar,
    minimize: translations[language].minimize,
    maximize: translations[language].maximize,
    restore: translations[language].restore,
    close: translations[language].close,
  };
}
