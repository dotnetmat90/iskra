# Golden spreadsheet sources

Each file carries cached formula values written by Excel or LibreOffice; `src/formula/golden.rs` recalculates it and compares. Nothing here was written by us. Fetch the full corpora with `tools/corpus-fetch.sh grid`.

- **poi**: Apache POI `test-data/spreadsheet`, Apache-2.0 (`legal/LICENSE` in the repo), commit 9af0ab6b9eadf71f7a3f1ea1a8877d286f112e1c, https://github.com/apache/poi
- **lo**: LibreOffice core `sc/qa/unit/data`, MPL-2.0 (`COPYING.MPL`), commit 6c78dc0187a590accf1b70e3a8e30b1bfc12be74, https://github.com/LibreOffice/core

| File | Source | Path in source repo | Formula cells | Size |
|---|---|---|---|---|
| lo-tdf131536.xlsx | lo | sc/qa/unit/data/xlsx/tdf131536.xlsx | 9 | 25 KB |
| poi-49966.xlsx | poi | test-data/spreadsheet/49966.xlsx | 3 | 9 KB |
| poi-48968.xls | poi | test-data/spreadsheet/48968.xls | 21 | 22 KB |
| poi-ValueFunctionOfBlank.xlsx | poi | test-data/spreadsheet/ValueFunctionOfBlank.xlsx | 5 | 9 KB |
| poi-59132.xlsx | poi | test-data/spreadsheet/59132.xlsx | 5 | 9 KB |
| poi-53588.xls | poi | test-data/spreadsheet/53588.xls | 1 | 16 KB |
| poi-55927.xlsx | poi | test-data/spreadsheet/55927.xlsx | 1 | 10 KB |
| poi-56420.xlsx | poi | test-data/spreadsheet/56420.xlsx | 1 | 9 KB |
| poi-56688_1.xlsx | poi | test-data/spreadsheet/56688_1.xlsx | 1 | 9 KB |
| poi-56822-Countifs.xlsx | poi | test-data/spreadsheet/56822-Countifs.xlsx | 1 | 7 KB |
| poi-58648.xlsx | poi | test-data/spreadsheet/58648.xlsx | 1 | 9 KB |
| poi-SUBSTITUTE.xls | poi | test-data/spreadsheet/SUBSTITUTE.xls | 1 | 24 KB |
| poi-SimpleWithChoose.xls | poi | test-data/spreadsheet/SimpleWithChoose.xls | 1 | 14 KB |
| poi-StringFormulas.xls | poi | test-data/spreadsheet/StringFormulas.xls | 1 | 14 KB |
| poi-bug60848_sumproduct_unary_minus.xlsx | poi | test-data/spreadsheet/bug60848_sumproduct_unary_minus.xlsx | 1 | 30 KB |
| lo-literal-in-formula.xls | lo | sc/qa/unit/data/xls/shared-string/literal-in-formula.xls | 1 | 14 KB |
| lo-seconds-without-truncate-and-decimals.xlsx | lo | sc/qa/unit/data/xlsx/seconds-without-truncate-and-decimals.xlsx | 1 | 5 KB |
| poi-46368.xls | poi | test-data/spreadsheet/46368.xls | 2 | 72 KB |
| poi-56315.xlsx | poi | test-data/spreadsheet/56315.xlsx | 2 | 8 KB |
| poi-59106.xlsx | poi | test-data/spreadsheet/59106.xlsx | 2 | 11 KB |
| lo-trunc.xls | lo | sc/qa/unit/data/xls/opencl/math/trunc.xls | 15 | 25 KB |
| lo-product.xls | lo | sc/qa/unit/data/xls/opencl/math/product.xls | 4 | 24 KB |
| poi-ForShifting.xls | poi | test-data/spreadsheet/ForShifting.xls | 31 | 20 KB |
| poi-ExcelTables.xlsx | poi | test-data/spreadsheet/ExcelTables.xlsx | 6 | 10 KB |
| poi-rank.xls | poi | test-data/spreadsheet/rank.xls | 42 | 28 KB |
| lo-formula-reference.xls | lo | sc/qa/unit/data/xls/formula-reference.xls | 8 | 14 KB |
| lo-XlStartupExternal.xlsx | lo | sc/qa/unit/data/xlsx/XlStartupExternal.xlsx | 54 | 11 KB |
| lo-Median.xls | lo | sc/qa/unit/data/xls/opencl/statistical/Median.xls | 11 | 7 KB |
| lo-LN.xls | lo | sc/qa/unit/data/xls/opencl/math/LN.xls | 13 | 7 KB |
| lo-tdf70455.xlsx | lo | sc/qa/unit/data/xlsx/tdf70455.xlsx | 15 | 8 KB |
| lo-cos.xls | lo | sc/qa/unit/data/xls/opencl/math/cos.xls | 16 | 7 KB |
| lo-cosh.xls | lo | sc/qa/unit/data/xls/opencl/math/cosh.xls | 16 | 20 KB |
| lo-mod.xls | lo | sc/qa/unit/data/xls/opencl/math/mod.xls | 16 | 8 KB |
| lo-sinh.xls | lo | sc/qa/unit/data/xls/opencl/math/sinh.xls | 16 | 20 KB |
| lo-sqrt.xls | lo | sc/qa/unit/data/xls/opencl/math/sqrt.xls | 16 | 24 KB |
| lo-tan.xls | lo | sc/qa/unit/data/xls/opencl/math/tan.xls | 16 | 21 KB |
| lo-tanh.xls | lo | sc/qa/unit/data/xls/opencl/math/tanh.xls | 16 | 24 KB |
| lo-roundup.xls | lo | sc/qa/unit/data/xls/opencl/math/roundup.xls | 17 | 20 KB |
| lo-fact.xls | lo | sc/qa/unit/data/xls/opencl/math/fact.xls | 19 | 7 KB |
| lo-radians.xls | lo | sc/qa/unit/data/xls/opencl/math/radians.xls | 19 | 23 KB |
| lo-rounddown.xls | lo | sc/qa/unit/data/xls/opencl/math/rounddown.xls | 19 | 20 KB |
| lo-StDev.xls | lo | sc/qa/unit/data/xls/opencl/statistical/StDev.xls | 20 | 9 KB |
| lo-StDevP.xls | lo | sc/qa/unit/data/xls/opencl/statistical/StDevP.xls | 20 | 9 KB |
| lo-Var.xls | lo | sc/qa/unit/data/xls/opencl/statistical/Var.xls | 20 | 8 KB |
| lo-VarP.xls | lo | sc/qa/unit/data/xls/opencl/statistical/VarP.xls | 20 | 8 KB |
| lo-or.xls | lo | sc/qa/unit/data/xls/opencl/logical/or.xls | 20 | 21 KB |
| poi-44010-SingleChart.xls | poi | test-data/spreadsheet/44010-SingleChart.xls | 24 | 29 KB |
| lo-tdf153767.xlsx | lo | sc/qa/unit/data/xlsx/tdf153767.xlsx | 36 | 21 KB |
| lo-tdf167019.xlsx | lo | sc/qa/unit/data/xlsx/tdf167019.xlsx | 47 | 11 KB |
| lo-log.xls | lo | sc/qa/unit/data/xls/opencl/math/log.xls | 48 | 10 KB |
| lo-degrees.xls | lo | sc/qa/unit/data/xls/opencl/math/degrees.xls | 200 | 37 KB |
| poi-60460.xls | poi | test-data/spreadsheet/60460.xls | 370 | 67 KB |
