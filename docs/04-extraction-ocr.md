# Extraction and OCR

## Per format
- txt/md/csv: detect BOM and encoding (UTF-8, UTF-16, Windows-1256). Test 1256 explicitly.
- docx/odt: text including tables, headers, footers, footnotes, text boxes. ALSO extract embedded
  raster images (word/media, Pictures) and OCR them: Arabic office files are often pasted scans.
  Verify that xberg covers these; where it does not, read the zip XML yourself (`zip`, `quick-xml`).
- doc (legacy OLE): try xberg. Verify with Arabic Windows-1256 and Unicode files. Fallback: read
  the WordDocument stream and piece table with the `cfb` crate per the MS-DOC specification.
  A converter requiring installed Office or LibreOffice is not acceptable.
- xls/xlsx/ods: all sheets, cell display values (`calamine` is the fallback).
- pptx/odp: slides and notes.
- pdf: see below.
- images: OCR; multi-page TIFF is one page per frame.

## PDF, decided page by page
1. Read the text layer with PDFium.
2. OCR the page instead if any of these is true:
   - fewer than 20 meaningful characters and the page has visible content;
   - many U+FFFD, private-use or control characters (broken font encoding);
   - Arabic appears reversed: compare words STARTING with "ال" against words ENDING with "لا";
   - large images cover most of the page and the text layer is very short.
3. If a page has good text AND large images, OCR the images too and append the result.
4. Arabic PDF text layers are frequently wrong (order, ligatures, spacing). Test with PDFs from
   Word, LibreOffice and a scanner. Settings include "إعادة قراءة بالتعرف الضوئي" per file and
   "always OCR PDFs".

## OCR
- Models from tessdata_best: ara, eng, plus osd for rotation. Ship them inside the app and pass
  the path explicitly; never rely on TESSDATA_PREFIX on the user's machine.
- Language "ara+eng". Render PDF pages at 300 DPI (cap the longest side near 4000 px).
- Preprocess: apply EXIF rotation, grayscale, upscale small images, fix orientation and skew.
  Do not force binarization: compare accuracy on fixtures and keep what measures better.
- Quality setting: سريع (tessdata_fast, 200 DPI) or دقيق (default). Changing it offers a re-index.
- Store mean confidence; mark low-confidence files in the UI ("قد تكون القراءة غير دقيقة").

## Limits
Skip with a clear reason: files over 500 MB, zip bombs, images over 100 megapixels.
All three limits are constants in one place.

## Accuracy check
tests/ocr_eval: clean printed Arabic pages with ground truth, rendered at 300 and 150 DPI, plus
a slightly rotated one. Report character and word accuracy in PROGRESS.md. Target on clean 300 DPI
print: at least 90% word accuracy after normalization. Report the real number either way.
