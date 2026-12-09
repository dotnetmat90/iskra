#!/bin/bash
# tools/corpus-fetch.sh: fetch the .docx test corpus for `iskra-writer check`, outside the repo.
#   Apache POI test-data/document (Apache-2.0) -> $DEST/poi
#   LibreOffice sw/qa/extras/ooxmlexport/data (MPL-2.0), files under 300 KB -> $DEST/lo
# Never commit these files. Run in the OrbStack VM: tools/corpus-fetch.sh
set -eu
# Grid mode: tools/corpus-fetch.sh grid [DEST]: the spreadsheet corpus for iskra-grid's golden tests,
#   Apache POI test-data/spreadsheet (Apache-2.0) and LibreOffice sc/qa/unit/data (MPL-2.0),
#   .xlsx/.xls/.ods files under 300 KB -> $DEST/grid/{poi,lo}. Never commit them: the few that
#   apps/iskra-grid/tests/golden/ holds are listed with their sources in its SOURCES.md.
MODE=docx; [ "${1:-}" = grid ] && { MODE=grid; shift; }
DEST=${1:-/home/mattryznar/scratch/corpus}
mkdir -p "$DEST"; cd "$DEST"
if [ $MODE = grid ]; then
    mkdir -p grid; cd grid
    gfetch() { # NAME URL SUBDIR
        [ -d "$1.git" ] || git clone -q --filter=blob:none --sparse --depth 1 "$2" "$1.git"
        git -C "$1.git" sparse-checkout set "$3"
        rm -rf "$1"; mkdir "$1"
        find "$1.git/$3" -type f \( -iname '*.xlsx' -o -iname '*.xls' -o -iname '*.ods' \) -size -300k -exec cp {} "$1/" \;
        echo "grid/$1: $(ls "$1" | wc -l) files"
    }
    gfetch poi https://github.com/apache/poi.git test-data/spreadsheet
    gfetch lo https://github.com/LibreOffice/core.git sc/qa/unit/data
    exit 0
fi
LO_SET="090716_Studentische_Arbeit_VWS.docx 2129393649.docx Chart_Plot_BorderLine_Style.docx Encrypted_MSO2010_abc.docx FDO74215.docx FigureAsLabelPicture.docx NumberedList.docx TC-table-Separate-Move.docx Tdf147485.docx TextEffects_InStyle.docx WPGbodyPr.docx afterlines.docx autofit.docx calendar1.docx cell-sdt-redline.docx cjklist30.docx combobox-control.docx custom-styles-TOC-comma.docx date_field_in_shape.docx dml-customgeometry-cubicbezier.docx dml-picture-in-textframe.docx dml-textshape.docx effect-extent-line-width.docx fdo38244.docx fdo52208.docx fdo60957-2.docx fdo65295.docx fdo66773.docx fdo69548.docx fdo70942.docx fdo72560d.docx fdo73556.docx fdo74605.docx fdo76249.docx fdo76934.docx fdo77759.docx fdo78469.docx fdo78882.docx fdo78957.docx fdo79738.docx fdo80410.docx fdo80897.docx fdo81492.docx fdo83428.docx floatingtbl_with_formula.docx frame-wrap-auto.docx groupshape-picture.docx header-border.docx image-noborder.docx inline-sdt-header.docx lost-footer-style.docx math-color.docx math-literal.docx math-rad.docx missing-path.docx n592908-picture.docx n751117.docx n779630.docx n782345.docx n820509.docx num-override-lvltext.docx page-border-shadow.docx para-shadow.docx picture-artistic-effects-preservation.docx preset-shape.docx rhbz988516.docx sdt-alias.docx sdt-picture-databinding.docx shape-theme-preservation.docx style-inheritance.docx table-borders.docx table-position-15.docx table-style-jc.docx tableborder-finedash.docx tdf103001.docx tdf103975_notPageBreakE.docx tdf104354-2.docx tdf104823.docx tdf105688.docx tdf106724.docx tdf107889.docx tdf108973_foregroundTextbox.docx tdf112103_tablebgnofill.docx tdf113258_noBeforeAutospacing.docx tdf115094v3.docx tdf116394.docx tdf117504_numberingIndent.docx tdf118947_tableStyle.docx tdf119800.docx tdf120412_400PercentSubscript.docx tdf121456.docx tdf121670_columnsInSectionsOnly.docx tdf123243.docx tdf123382.docx tdf123622.docx tdf123757.docx tdf124594.docx tdf125324.docx tdf126245.docx tdf126723.docx"
fetch() { # NAME URL SUBDIR
    [ -d "$1.git" ] || git clone -q --filter=blob:none --sparse --depth 1 "$2" "$1.git"
    git -C "$1.git" sparse-checkout set "$3"
    rm -rf "$1"; mkdir "$1"
    if [ "$1" = lo ]; then # the 100 files of the 2026-12 baseline, so the numbers stay comparable
        for f in $LO_SET; do cp "$1.git/$3/$f" "$1/" 2>/dev/null || echo "missing: $f"; done
    else
        find "$1.git/$3" -type f -iname '*.docx' -size -300k -exec cp {} "$1/" \;
    fi
    echo "$1: $(ls "$1" | wc -l) files"
}
fetch poi https://github.com/apache/poi.git test-data/document
fetch lo https://github.com/LibreOffice/core.git sw/qa/extras/ooxmlexport/data
