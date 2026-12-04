"""Makes the .docx samples the tests read (python-docx, which starts from Word's own template).

    python3 -m venv /tmp/v && /tmp/v/bin/pip install python-docx && /tmp/v/bin/python make_samples.py
"""
import struct, zlib, io, os
from docx import Document
from docx.shared import Pt, RGBColor, Cm, Inches
from docx.enum.text import WD_ALIGN_PARAGRAPH, WD_COLOR_INDEX, WD_BREAK, WD_TAB_ALIGNMENT, WD_TAB_LEADER
from docx.enum.section import WD_ORIENT
from docx.oxml.ns import qn
from docx.oxml import OxmlElement

HERE = os.path.dirname(os.path.abspath(__file__))

def png(w, h):
    rows = b"".join(b"\0" + b"".join(bytes([x * 255 // w, y * 255 // h, 180]) for x in range(w)) for y in range(h))
    def chunk(t, d):
        return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")

def field(run, code):
    for t, txt in (("begin", None), (None, code), ("separate", None), (None, "1"), ("end", None)):
        if t:
            e = OxmlElement("w:fldChar"); e.set(qn("w:fldCharType"), t); run._r.append(e)
        elif txt == code:
            e = OxmlElement("w:instrText"); e.set(qn("xml:space"), "preserve"); e.text = code; run._r.append(e)
        else:
            e = OxmlElement("w:t"); e.text = txt; run._r.append(e)

d = Document()
d.core_properties.title = "Próbka Iskra Writer"
d.core_properties.author = "Iskra"
s = d.sections[0]
s.page_width, s.page_height = Cm(21), Cm(29.7)
s.left_margin = s.right_margin = Cm(2.5)
hp = s.header.paragraphs[0]; hp.text = "Iskra Writer — nagłówek"; hp.alignment = WD_ALIGN_PARAGRAPH.RIGHT
fp = s.footer.paragraphs[0]; fp.alignment = WD_ALIGN_PARAGRAPH.CENTER
fp.add_run("Strona "); field(fp.add_run(), " PAGE "); fp.add_run(" z "); field(fp.add_run(), " NUMPAGES ")

d.add_heading("Raport kwartalny", 0)
d.add_heading("1. Wstęp", 1)
p = d.add_paragraph("Zwykły tekst, ")
p.add_run("pogrubiony").bold = True
p.add_run(", ")
p.add_run("kursywa").italic = True
p.add_run(", ")
p.add_run("podkreślony").underline = True
p.add_run(", ")
r = p.add_run("czerwony"); r.font.color.rgb = RGBColor(0xC0, 0x20, 0x20)
p.add_run(", ")
r = p.add_run("wyróżniony"); r.font.highlight_color = WD_COLOR_INDEX.YELLOW
p.add_run(" i ")
r = p.add_run("większy Georgia"); r.font.size = Pt(16); r.font.name = "Georgia"
p.add_run(". Zażółć gęślą jaźń. " * 6)
p = d.add_paragraph("Akapit wyjustowany, z wcięciem pierwszego wiersza. " * 8)
p.alignment = WD_ALIGN_PARAGRAPH.JUSTIFY
p.paragraph_format.first_line_indent = Cm(1.25)
d.add_heading("2. Listy", 1)
for t in ["Pierwszy punkt", "Drugi punkt", "Trzeci punkt"]:
    d.add_paragraph(t, style="List Bullet")
for t in ["Krok pierwszy", "Krok drugi", "Krok trzeci"]:
    d.add_paragraph(t, style="List Number")
d.add_heading("3. Tabela", 1)
t = d.add_table(rows=4, cols=3)
t.style = "Table Grid"
for i, h in enumerate(["Pozycja", "Ilość", "Cena"]):
    t.cell(0, i).text = h
    t.cell(0, i).paragraphs[0].runs[0].bold = True
    sh = OxmlElement("w:shd"); sh.set(qn("w:val"), "clear"); sh.set(qn("w:fill"), "D9D2E9")
    t.cell(0, i)._tc.get_or_add_tcPr().append(sh)
rows = [("Cegła", "1200", "2 400,00 zł"), ("Cement", "40", "1 160,00 zł")]
for r_, row in enumerate(rows, 1):
    for c, v in enumerate(row):
        t.cell(r_, c).text = v
a = t.cell(3, 0).merge(t.cell(3, 1)); a.text = "Razem (scalone)"
t.cell(3, 2).text = "3 560,00 zł"
d.add_paragraph()
d.add_heading("4. Obraz i tabulatory", 1)
d.add_picture(io.BytesIO(png(120, 60)), width=Cm(6))
p = d.add_paragraph()
p.paragraph_format.tab_stops.add_tab_stop(Cm(15.9), WD_TAB_ALIGNMENT.RIGHT, WD_TAB_LEADER.DOTS)
p.add_run("Rozdział z kropkami\t12")
p = d.add_paragraph("Ten tekst jest po podziale strony.")
p.runs[0].add_break(WD_BREAK.PAGE)
s2 = d.add_section()
s2.orientation = WD_ORIENT.LANDSCAPE
s2.page_width, s2.page_height = Cm(29.7), Cm(21)
d.add_heading("5. Sekcja pozioma", 1)
d.add_paragraph("Ta sekcja ma orientację poziomą. " * 10)
d.save(os.path.join(HERE, "report.docx"))
print("report.docx")
