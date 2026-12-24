# UI and UX

`<html lang="ar" dir="rtl">`, CSS logical properties only. File paths, extensions and English text
are wrapped in `<bdi>` so they do not scramble inside Arabic lines.

## Design direction
An archive clerk's desk: calm paper and ink, with a highlighter marking what was found.
The highlighter is the one bold element; everything else stays quiet.
- Light: ground #EEF2F4, surface #FFFFFF, ink #16293B, action #0F6B66, highlight #FFE066, danger #B23A30
- Dark: ground #121A21, surface #1A252F, ink #E6EDF2, action #4FB8AE, highlight #8C7413
- Fonts, bundled as woff2: IBM Plex Sans Arabic (interface), Noto Naskh Arabic (document snippets).
- Body 16px or larger, visible focus ring, keyboard accessible, respects reduced motion,
  follows the system theme with a manual switch.

## Screens
1. Start: large "اختر مجلداً" button, drop zone, recent folders with file counts and last scan.
2. Main:
```
+---------------------------------------------------------------+
| folder name and path            [تغيير المجلد]      [الإعدادات] |
| [ search box ................................. ] [بحث]        |
| mode | type filter | date | sort                              |
+-------------------------------------+-------------------------+
| results (right side, RTL)           | preview (left side)     |
| [ ] file name            صفحة 3     | extracted text with     |
|     ...snippet with highlight...    | highlights, next/prev   |
|     path           [فتح] [موقعه]     |                         |
+-------------------------------------+-------------------------+
| progress: 120 / 800  [إيقاف مؤقت]      [نسخ المحدد] [نسخ الكل]  |
+---------------------------------------------------------------+
```
3. Unreadable files dialog. 4. Settings. 5. Export dialog.

Enter searches, Ctrl/Cmd+F focuses the box, double click opens a file. Virtualize long lists.
Narrow windows hide the preview behind a button.

## Strings (keep all in src/lib/ar.ts)
| Purpose | Text |
|---|---|
| app name | باحث |
| choose folder | اختر مجلداً |
| drop hint | أو اسحب المجلد إلى هنا |
| search placeholder | اكتب الكلمة أو الجملة التي تبحث عنها |
| indexing | جارٍ قراءة الملفات: {done} من {total} |
| partial results | القراءة مستمرة، وقد تظهر نتائج أخرى |
| no results | لم نعثر على "{q}". جرّب كلمة أقصر أو غيّر طريقة البحث |
| results count | عدد الملفات: {n} |
| open / reveal | فتح / إظهار في المجلد |
| copy selected / all | نسخ المحدد إلى مجلد / نسخ كل النتائج إلى مجلد |
| export done | تم نسخ الملفات: {n} |
| unreadable | ملفات تعذرت قراءتها |
| encrypted | الملف محمي بكلمة مرور |
| corrupt | الملف تالف أو غير مدعوم |
| folder missing | المجلد غير متاح. تأكد من توصيل القرص ثم أعد المحاولة |
| refresh | تحديث |
| clear index | حذف الفهرس المحفوظ |

Errors state what happened and what to do. No raw Rust errors in the UI (write them to a local log
that never contains document text).

## Settings
OCR quality, always OCR PDFs, exact letter matching, excluded subfolders, worker count, theme,
data location (shown, with "open"), clear index (with confirmation).
