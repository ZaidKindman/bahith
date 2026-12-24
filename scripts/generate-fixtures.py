#!/usr/bin/env python3
"""Generate deterministic real Arabic test fixtures in tests/fixtures/ and tests/ocr_eval/.

Uses LibreOffice, pdftoppm, ImageMagick (magick), and qpdf on the DEVELOPMENT machine only.
The generated fixtures are committed to the repository so tests run fully offline.
"""
import json
import os
import shutil
import subprocess
import tempfile
import zipfile
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
FIXTURES_DIR = REPO_ROOT / "tests" / "fixtures"
OCR_EVAL_DIR = REPO_ROOT / "tests" / "ocr_eval"


def make_docx(path: Path, paragraphs: list[str], embedded_png: Path | None = None) -> None:
    content_types = [
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>',
        '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">',
        '  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>',
        '  <Default Extension="xml" ContentType="application/xml"/>',
    ]
    if embedded_png is not None:
        content_types.append('  <Default Extension="png" ContentType="image/png"/>')
    content_types.append(
        '  <Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>'
    )
    content_types.append("</Types>")

    doc_paragraphs = []
    for p in paragraphs:
        escaped = (
            p.replace("&", "&amp;")
            .replace("<", "&lt;")
            .replace(">", "&gt;")
        )
        doc_paragraphs.append(
            f'<w:p><w:pPr><w:bidi/></w:pPr><w:r><w:rPr>'
            f'<w:rFonts w:ascii="Noto Naskh Arabic" w:hAnsi="Noto Naskh Arabic" w:cs="Noto Naskh Arabic"/>'
            f'<w:sz w:val="36"/><w:szCs w:val="36"/><w:rtl/></w:rPr>'
            f'<w:t>{escaped}</w:t></w:r></w:p>'
        )

    doc_xml = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">'
        "<w:body>"
        + "".join(doc_paragraphs)
        + "</w:body></w:document>"
    )

    with zipfile.ZipFile(path, "w", compression=zipfile.ZIP_DEFLATED) as z:
        z.writestr("[Content_Types].xml", "\n".join(content_types))
        z.writestr(
            "_rels/.rels",
            '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
            '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
            '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>'
            "</Relationships>",
        )
        z.writestr("word/document.xml", doc_xml)
        if embedded_png is not None:
            z.write(embedded_png, "word/media/embedded_scan.png")


def lo_convert(src: Path, fmt: str, outdir: Path) -> Path:
    subprocess.run(
        [
            "libreoffice",
            "--headless",
            "--convert-to",
            fmt,
            "--outdir",
            str(outdir),
            str(src),
        ],
        check=True,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    return outdir / f"{src.stem}.{fmt}"


def render_arabic_pdf_to_png(paragraphs: list[str], out_png: Path, dpi: int = 300) -> None:
    with tempfile.TemporaryDirectory() as tmp:
        tmp_path = Path(tmp)
        docx = tmp_path / "render.docx"
        make_docx(docx, paragraphs)
        pdf = lo_convert(docx, "pdf", tmp_path)
        prefix = tmp_path / "page"
        subprocess.run(
            ["pdftoppm", "-png", "-r", str(dpi), "-singlefile", str(pdf), str(prefix)],
            check=True,
        )
        shutil.copyfile(tmp_path / "page.png", out_png)


def main() -> None:
    if FIXTURES_DIR.exists():
        shutil.rmtree(FIXTURES_DIR)
    if OCR_EVAL_DIR.exists():
        shutil.rmtree(OCR_EVAL_DIR)
    FIXTURES_DIR.mkdir(parents=True)
    OCR_EVAL_DIR.mkdir(parents=True)

    manifest: dict[str, str] = {}

    # 1. Plain text UTF-8
    s_utf8 = "مذكرة إدارية بشأن تنظيم أرشيف المستودع المركزي لعام ٢٠٢٦."
    (FIXTURES_DIR / "memo_utf8.txt").write_text(s_utf8 + "\n", encoding="utf-8")
    manifest["memo_utf8.txt"] = "أرشيف المستودع"

    # 2. Plain text Windows-1256
    s_1256 = "كشف الحساب الشهري لمبيعات الفرع الشرقي رقم 4092."
    (FIXTURES_DIR / "ledger_win1256.txt").write_bytes((s_1256 + "\r\n").encode("cp1256"))
    manifest["ledger_win1256.txt"] = "الفرع الشرقي"

    # 3. Markdown & CSV
    s_md = "# محضر اجتماع اللجنة\n\nتمت الموافقة على توريد أجهزة الحاسوب للمكتبة."
    (FIXTURES_DIR / "minutes.md").write_text(s_md, encoding="utf-8")
    manifest["minutes.md"] = "أجهزة الحاسوب"

    s_csv = "الصنف,الكمية,الموقع\nأوراق طباعة,500,مخزن القرطاسية\n"
    (FIXTURES_DIR / "stock.csv").write_text(s_csv, encoding="utf-8-sig")
    manifest["stock.csv"] = "مخزن القرطاسية"

    # 4. DOCX, ODT, legacy DOC, RTF, text PDF
    with tempfile.TemporaryDirectory() as tmp:
        tmp_path = Path(tmp)

        docx_src = tmp_path / "contract.docx"
        make_docx(
            docx_src,
            [
                "عقد توريد وصيانة معدات الشبكة الكهربائية للمبنى الإداري.",
                "Contract reference: NET-2026-881.",
            ],
        )
        shutil.copyfile(docx_src, FIXTURES_DIR / "contract.docx")
        manifest["contract.docx"] = "معدات الشبكة"

        odt_src = tmp_path / "policy.docx"
        make_docx(odt_src, ["لائحة الإجازات السنوية والدوام الرسمي للموظفين."])
        shutil.copyfile(lo_convert(odt_src, "odt", tmp_path), FIXTURES_DIR / "policy.odt")
        manifest["policy.odt"] = "الإجازات السنوية"

        doc_src = tmp_path / "legacy_letter.docx"
        make_docx(doc_src, ["خطاب رسمي قديم بخصوص تجديد رخصة التشغيل الصناعي."])
        shutil.copyfile(lo_convert(doc_src, "doc", tmp_path), FIXTURES_DIR / "legacy_letter.doc")
        manifest["legacy_letter.doc"] = "رخصة التشغيل"

        rtf_src = tmp_path / "notice.docx"
        make_docx(rtf_src, ["إعلان داخلي حول موعد الجرد السنوي للخزينة."])
        shutil.copyfile(lo_convert(rtf_src, "rtf", tmp_path), FIXTURES_DIR / "notice.rtf")
        manifest["notice.rtf"] = "الجرد السنوي"

        pdf_src = tmp_path / "circular.docx"
        make_docx(pdf_src, ["تعميم إداري رقم ١٥ بشأن إجراءات السلامة المهنية في المختبر."])
        shutil.copyfile(lo_convert(pdf_src, "pdf", tmp_path), FIXTURES_DIR / "circular.pdf")
        manifest["circular.pdf"] = "السلامة المهنية"

        # Encrypted PDF
        subprocess.run(
            [
                "qpdf",
                "--encrypt",
                "secret123",
                "owner123",
                "256",
                "--",
                str(FIXTURES_DIR / "circular.pdf"),
                str(FIXTURES_DIR / "encrypted.pdf"),
            ],
            check=True,
        )

        # Spreadsheets: xlsx, ods, xls
        csv_xls = tmp_path / "budget.csv"
        csv_xls.write_text("البند,المبلغ,القسم\nصيانة المولدات,15000,قسم الكهرباء\n", encoding="utf-8-sig")
        shutil.copyfile(lo_convert(csv_xls, "xlsx", tmp_path), FIXTURES_DIR / "budget.xlsx")
        shutil.copyfile(lo_convert(csv_xls, "ods", tmp_path), FIXTURES_DIR / "budget.ods")
        shutil.copyfile(lo_convert(csv_xls, "xls", tmp_path), FIXTURES_DIR / "budget.xls")
        manifest["budget.xlsx"] = "صيانة المولدات"
        manifest["budget.ods"] = "قسم الكهرباء"
        manifest["budget.xls"] = "صيانة المولدات"

        # 5. Images: PNG, JPG, rotated PNG, scanned PDF
        png_path = FIXTURES_DIR / "invoice_scan.png"
        render_arabic_pdf_to_png(
            ["فاتورة مشتريات رسمية للمستودع الجنوبي بمبلغ تسعة آلاف ريال."],
            png_path,
            dpi=300,
        )
        manifest["invoice_scan.png"] = "المستودع الجنوبي"

        jpg_tmp = tmp_path / "receipt_src.png"
        render_arabic_pdf_to_png(
            ["إيصال استلام بضاعة من شركة النقل البري السريع."],
            jpg_tmp,
            dpi=300,
        )
        subprocess.run(["magick", str(jpg_tmp), "-quality", "92", str(FIXTURES_DIR / "receipt.jpg")], check=True)
        manifest["receipt.jpg"] = "النقل البري"

        rot_tmp = tmp_path / "rot_src.png"
        render_arabic_pdf_to_png(
            [
                "إدارة الجودة والاعتماد الفني",
                "شهادة مطابقة المواصفات الفنية للأجهزة الطبية.",
                "تم الفحص والاعتماد وفق المعايير الرسمية المعتمدة لعام ٢٠٢٦.",
            ],
            rot_tmp,
            dpi=300,
        )
        subprocess.run(["magick", str(rot_tmp), "-rotate", "90", str(FIXTURES_DIR / "rotated_90.png")], check=True)
        manifest["rotated_90.png"] = "الاعتماد الفني"

        scan_pdf_png = tmp_path / "scanned_src.png"
        render_arabic_pdf_to_png(
            ["وثيقة مصورة عن اتفاقية التعاون المشترك بين الإدارتين."],
            scan_pdf_png,
            dpi=300,
        )
        subprocess.run(["magick", str(scan_pdf_png), str(FIXTURES_DIR / "scanned_doc.pdf")], check=True)
        manifest["scanned_doc.pdf"] = "التعاون المشترك"

        # 6. DOCX with embedded raster scan
        emb_png = tmp_path / "emb.png"
        render_arabic_pdf_to_png(
            ["ملحق مصور يحتوي على موافقة المدير العام للمشروع."],
            emb_png,
            dpi=300,
        )
        make_docx(
            FIXTURES_DIR / "with_embedded_scan.docx",
            ["مستند مرفق به صورة ممسوحة ضوئياً:"],
            embedded_png=emb_png,
        )
        manifest["with_embedded_scan.docx"] = "موافقة المدير العام"

    # 7. Corrupt files
    (FIXTURES_DIR / "corrupt.pdf").write_bytes(b"%PDF-1.7\nnot a valid pdf body at all\x00\xff")
    (FIXTURES_DIR / "corrupt.docx").write_bytes(b"PK\x03\x04corrupted zip archive")

    # 8. Nested subfolder with Arabic folder & file name
    nested = FIXTURES_DIR / "تقارير_٢٠٢٦" / "فرعي"
    nested.mkdir(parents=True)
    (nested / "ملف_المخزن.txt").write_text(
        "بيان تفصيلي بمحتويات المستودع الشمالي وإحصاء التجهيزات.\n",
        encoding="utf-8",
    )
    manifest["تقارير_٢٠٢٦/فرعي/ملف_المخزن.txt"] = "المستودع الشمالي"

    (FIXTURES_DIR / "manifest.json").write_text(
        json.dumps(manifest, ensure_ascii=False, indent=2),
        encoding="utf-8",
    )

    # 9. OCR Evaluation set (tests/ocr_eval/)
    eval_paragraphs = [
        "بسم الله الرحمن الرحيم",
        "تقرير المراجعة المالية السنوية لإدارة المشتريات والمستودعات.",
        "تم فحص جميع الفواتير والسجلات المخزنية للعام المالي السابق.",
        "بلغت نسبة المطابقة بين الجرد الفعلي والدفاتر المحاسبية مستوى ممتاز.",
        "يوصي الفريق بتحديث نظام الأرشفة الإلكترونية وتدريب الموظفين.",
    ]
    ground_truth = "\n".join(eval_paragraphs)
    (OCR_EVAL_DIR / "ground_truth.txt").write_text(ground_truth + "\n", encoding="utf-8")

    render_arabic_pdf_to_png(eval_paragraphs, OCR_EVAL_DIR / "clean_300dpi.png", dpi=300)
    render_arabic_pdf_to_png(eval_paragraphs, OCR_EVAL_DIR / "clean_150dpi.png", dpi=150)
    subprocess.run(
        [
            "magick",
            str(OCR_EVAL_DIR / "clean_300dpi.png"),
            "-background",
            "white",
            "-rotate",
            "2.5",
            str(OCR_EVAL_DIR / "rotated_300dpi.png"),
        ],
        check=True,
    )

    print("Fixtures generated successfully:")
    for p in sorted(FIXTURES_DIR.rglob("*")):
        if p.is_file():
            print(f"  fixtures/{p.relative_to(FIXTURES_DIR)} ({p.stat().st_size} bytes)")
    for p in sorted(OCR_EVAL_DIR.rglob("*")):
        if p.is_file():
            print(f"  ocr_eval/{p.relative_to(OCR_EVAL_DIR)} ({p.stat().st_size} bytes)")


if __name__ == "__main__":
    main()
