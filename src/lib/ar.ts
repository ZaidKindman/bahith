export const AR = {
  appName: "باحث",
  appSubtitle: "البحث في محتوى المستندات والصور بدون إنترنت",
  chooseFolder: "اختر مجلداً",
  dropHint: "أو اسحب المجلد إلى هنا",
  recentFolders: "المجلدات الأخيرة",
  noRecentFolders: "لم تختر أي مجلد بعد.",
  filesCount: "{n} ملف",
  lastScan: "آخر فحص: {date}",
  neverScanned: "لم يُفحص بعد",
  removeFolder: "إزالة",
  relocateFolder: "تحديد موقع جديد",
  exportIndex: "تصدير الفهرس",
  importIndex: "استيراد فهرس",
  indexTransferTitle: "نقل الفهرس إلى جهاز أو قرص آخر",
  indexTransferHint: "صدّر الفهرس كملف مستقل واستورده على جهاز آخر لتجنّب إعادة التعرف الضوئي (OCR) عند نقل المجلدات.",
  exportIndexDone: "تم تصدير الفهرس بنجاح: {n} مستند ({pages} صفحة).",
  importIndexDone: "تم استيراد {n} مستند جديد ({skipped} موجود مسبقاً). يمكنك الآن اختيار المجلد دون إعادة القراءة الضوئية.",

  changeFolder: "تغيير المجلد",
  settings: "الإعدادات",
  refresh: "تحديث",
  searchPlaceholder: "اكتب الكلمة أو الجملة التي تبحث عنها",
  searchButton: "بحث",

  modePhrase: "العبارة كما هي",
  modeAll: "كل الكلمات",
  modeAny: "أي كلمة",

  filterAllTypes: "كل الأنواع",
  filterPdf: "ملفات PDF",
  filterOffice: "مستندات أوفيس",
  filterImages: "صور",
  filterText: "ملفات نصية",

  filterAllDates: "كل التواريخ",
  filterWeek: "آخر 7 أيام",
  filterMonth: "آخر 30 يوماً",
  filterYear: "آخر سنة",

  sortRelevance: "الأكثر مطابقة",
  sortName: "الاسم",
  sortDate: "التاريخ",

  searchFilenames: "البحث في أسماء الملفات",
  searchAllFolders: "البحث في كل المجلدات",
  onlyLowConfidence: "قراءة ضوئية ضعيفة فقط",
  searchExcludeHint: "تلميح: لاستثناء كلمة ضع علامة - قبلها (مثال: فاتورة -مسودة)",
  recentSearches: "أحدث عمليات البحث:",
  clearHistory: "مسح السجل",
  subfolderPlaceholder: "تصفية بمجلد فرعي...",

  indexing: "جارٍ قراءة الملفات: {done} من {total}",
  readingNow: "يُقرأ الآن:",
  skipCurrent: "تخطي الملف الحالي",
  partialResults: "القراءة مستمرة، وقد تظهر نتائج أخرى",
  paused: "متوقف مؤقتاً",
  pause: "إيقاف مؤقت",
  resume: "استئناف",
  cancel: "إلغاء",

  noResults: 'لم نعثر على "{q}". جرّب كلمة أقصر أو غيّر طريقة البحث',
  startSearchingHint: "اكتب كلمة أو عبارة في مربع البحث أعلاه للبدء.",
  resultsCount: "عدد الملفات: {n}",
  pageLabel: "صفحة {n}",
  matchesCount: "{n} تطابق",
  lowConfidence: "قد تكون القراءة غير دقيقة",

  open: "فتح",
  reveal: "إظهار في المجلد",
  reocrFile: "إعادة قراءة بالتعرف الضوئي",
  handwritingReadFile: "قراءة بخط اليد",
  handwritingReadingProgress: "جارٍ القراءة بخط اليد: صفحة {page} من {total}...",
  handwritingReadingSingle: "جارٍ القراءة بخط اليد...",
  handwritingReadDone: "تمت قراءة الملف بخط اليد وحفظ {n} صفحة في الفهرس بنجاح.",
  handwritingNeedPack: "لتفعيل القراءة بخط اليد، استورد حزمة خط اليد الاختيارية من الإعدادات أولاً.",
  showPreview: "عرض المعاينة",
  hidePreview: "إخفاء المعاينة",
  previewText: "النص",
  previewImage: "الصورة الأصلية",
  previewBoth: "نص + صورة",
  loadingImage: "جارٍ تحميل صورة الصفحة...",
  previewImageError: "تعذر عرض صورة الصفحة.",
  previewEmpty: "اختر ملفاً من النتائج لمعاينة النص المستخرج.",
  nextMatch: "التطابق التالي",
  prevMatch: "التطابق السابق",
  selectAll: "تحديد الكل",
  clearSelection: "إلغاء التحديد",

  copySelected: "نسخ المحدد إلى مجلد",
  copyAll: "نسخ كل النتائج إلى مجلد",
  exportCsv: "تصدير جدول (CSV)",
  exportCsvDone: "تم تصدير {n} نتيجة إلى ملف الجدول بنجاح.",

  duplicates: "الملفات المكررة",
  duplicatesEmpty: "لا توجد ملفات متطابقة المحتوى.",
  duplicatesSummary: "عدد المجموعات المكررة: {groups} · المساحة المكررة: {size}",
  duplicatesReadOnlyNote: "للقراءة فقط — لا يقوم باحث بحذف ملفاتك الأصلية؛ يمكنك إظهار أي ملف في مجلده لإدارته يدوياً.",
  copiesCount: "{n} نسخ",

  unreadable: "ملفات تعذرت قراءتها",
  unreadableEmpty: "تمت قراءة جميع الملفات بنجاح.",
  retryFailed: "إعادة المحاولة",
  close: "إغلاق",

  encrypted: "الملف محمي بكلمة مرور",
  corrupt: "الملف تالف أو غير مدعوم",
  tooLarge: "حجم الملف أكبر من الحد المسموح به",
  zipBomb: "الملف المضغوط غير آمن أو يتجاوز الحد المسموح به",
  imageTooLarge: "أبعاد الصورة أكبر من الحد المسموح به",
  timeout: "استغرقت قراءة الملف وقتاً أطول من اللازم",
  workerCrash: "تعذرت معالجة الملف بسبب خطأ في القارئ",
  skipped: "تم تخطي الملف بناءً على طلب المستخدم",
  ioError: "تعذر فتح الملف؛ تأكد من الصلاحيات ووجود الملف",
  folderMissing: "المجلد غير متاح. تأكد من توصيل القرص ثم أعد المحاولة",
  genericError: "حدث خطأ غير متوقع. يرجى المحاولة مرة أخرى.",

  // Settings
  settingsTitle: "الإعدادات",
  ocrQuality: "جودة التعرف الضوئي على النص",
  ocrAccurate: "دقيق (مستحسن)",
  ocrFast: "سريع",
  ocrQualityChangedHint: "تغيير جودة التعرف الضوئي يتطلب إعادة فهرسة الملفات لتطبيقه.",
  reindexNow: "إعادة الفهرسة الآن",
  alwaysOcrPdf: "استخدام التعرف الضوئي دائماً لملفات PDF",
  exactLetters: "مطابقة دقيقة للحروف (الهمزات والتاء المربوطة)",
  autoWatch: "تحديث الفهرس تلقائياً عند إضافة أو تعديل الملفات",
  compactIndex: "تنظيف وضغط الفهرس",
  compactDone: "تم تنظيف {files} ملف محذوف و{docs} مستند قديم (الحجم: {before} ← {after}).",
  lowEndMode: "وضع الأجهزة الضعيفة (استهلاك أقل للذاكرة والمعالج)",
  lowEndModeHint: "يعمل بمعالج واحد وبأولوية منخفضة مع نموذج OCR أسرع ودقة مسح 150 DPI لتقليل استهلاك الذاكرة والحفاظ على سلاسة الجهاز. قد تنخفض دقة التعرف الضوئي قليلاً مع الصفحات الضعيفة أو المائلة.",
  lowEndModeActiveWorkerNote: "مضبوط تلقائياً على 1 أثناء تفعيل وضع الأجهزة الضعيفة.",
  handwritingPackTitle: "حزمة خط اليد الاختيارية (بدون إنترنت)",
  handwritingPackHint: "نموذج محلي منفصل (~750 م.ب) لقراءة النصوص العربية المكتوبة بخط اليد دون زيادة حجم البرنامج الأساسي. حمّل حزمة نظامك مرة واحدة من صفحة الإصدارات (Releases) ثم استوردها هنا.",
  handwritingPackNotInstalled: "غير مثبّتة — يعمل البرنامج بخفته المعتادة دون أي حجم إضافي.",
  handwritingPackReady: "جاهزة للعمل بدون إنترنت",
  handwritingPackImportZip: "استيراد حزمة (.zip)",
  handwritingPackSelectFolder: "تحديد مجلد الحزمة",
  handwritingPackRemove: "إزالة الحزمة",
  handwritingPackDisconnect: "إلغاء الربط بالمجلد",
  handwritingPackImporting: "جارٍ فكّ الحزمة والتحقق من ملفاتها...",
  handwritingPackImportDone: "تم تثبيت حزمة خط اليد بنجاح — يمكنك الآن استخدام زر «قراءة بخط اليد» على أي صورة أو ملف PDF.",
  handwritingPackRemoved: "تمت إزالة حزمة خط اليد.",
  handwritingNotInstalledErr: "حزمة خط اليد غير مثبّتة. يمكنك استيرادها من الإعدادات.",
  handwritingWrongPlatformErr: "هذه الحزمة مخصّصة لنظام تشغيل آخر؛ يرجى تحميل الحزمة المطابقة لنظامك.",
  handwritingMissingRuntimeErr: "الحزمة تفتقد ملف محرّك التشغيل (llama-mtmd-cli).",
  handwritingMissingModelErr: "الحزمة تفتقد ملف النموذج (.gguf).",
  handwritingMissingMmprojErr: "الحزمة تفتقد ملف الرؤية (mmproj.gguf).",
  handwritingInvalidPackErr: "ملف الحزمة غير صالح أو غير مكتمل.",
  excludedSubfolders: "المجلدات الفرعية المستبعدة (سطر لكل مجلد)",
  workerCount: "عدد المعالجات المتوازية",
  themeLabel: "المظهر",
  themeSystem: "حسب النظام",
  themeLight: "فاتح",
  themeDark: "داكن",
  dataLocation: "مكان حفظ الفهرس والبيانات",
  openDataLocation: "فتح المجلد",
  portableFallback: "المجلد المحمول للقراءة فقط، لذا تم حفظ البيانات في مجلد النظام.",
  clearIndex: "حذف الفهرس المحفوظ",
  clearIndexConfirm: "هل أنت متأكد من حذف الفهرس المحفوظ بالكامل؟ لن تتأثر ملفاتك الأصلية.",
  confirmDelete: "نعم، احذف الفهرس",
  save: "حفظ",

  // Export
  exportTitle: "نسخ الملفات إلى مجلد",
  exportCountInfo: "سيتم نسخ {n} ملف بدون تعديل الملفات الأصلية أو الكتابة فوق أي ملف موجود.",
  exportKeepStructure: "الاحتفاظ بهيكل المجلدات الفرعية",
  exportFlat: "نسخ جميع الملفات في مجلد واحد مباشرة",
  exportDestination: "مجلد الوجهة",
  chooseDestination: "اختر مجلد الوجهة",
  exportStart: "بدء النسخ",
  exportProgress: "جارٍ النسخ: {done} من {total}",
  exportDone: "تم نسخ الملفات: {n}",
  exportFailedCount: "تعذر نسخ: {n}",
  exportInsideWarn: "مجلد الوجهة يقع داخل المجلد المفهرس؛ تمت إضافته تلقائياً إلى المجلدات المستبعدة.",
  openDestination: "فتح مجلد الوجهة",
} as const;

export function fmt(template: string, vars: Record<string, string | number>): string {
  return template.replace(/\{(\w+)\}/g, (_, k) => String(vars[k] ?? ""));
}

export function errorReason(code: string): string {
  switch (code) {
    case "encrypted":
      return AR.encrypted;
    case "too_large":
      return AR.tooLarge;
    case "zip_bomb":
      return AR.zipBomb;
    case "image_too_large":
      return AR.imageTooLarge;
    case "timeout":
      return AR.timeout;
    case "worker_crash":
      return AR.workerCrash;
    case "skipped":
      return AR.skipped;
    case "io_error":
      return AR.ioError;
    case "folder_missing":
      return AR.folderMissing;
    case "handwriting_not_installed":
      return AR.handwritingNotInstalledErr;
    case "wrong_platform":
      return AR.handwritingWrongPlatformErr;
    case "missing_runtime":
      return AR.handwritingMissingRuntimeErr;
    case "missing_model":
      return AR.handwritingMissingModelErr;
    case "missing_mmproj":
      return AR.handwritingMissingMmprojErr;
    case "invalid_manifest":
    case "invalid_pack":
      return AR.handwritingInvalidPackErr;
    default:
      return AR.corrupt;
  }
}

export function formatDateAr(unixSecs: number | null | undefined): string {
  if (!unixSecs) return AR.neverScanned;
  try {
    return new Intl.DateTimeFormat("ar", {
      year: "numeric",
      month: "short",
      day: "numeric",
      hour: "2-digit",
      minute: "2-digit",
    }).format(new Date(unixSecs * 1000));
  } catch {
    return new Date(unixSecs * 1000).toLocaleDateString();
  }
}

export function formatBytesAr(bytes: number): string {
  if (bytes < 1024) return `${bytes} بايت`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} ك.ب`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} م.ب`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} ج.ب`;
}
