Excel
Best way: a script through Excel itself. $app is there already. Clicking cells is slow and goes wrong.
Without a window:
    use expert {"program":"Excel","script":"$b = $app.Workbooks.Open('C:\\work\\sales.xlsx'); $s = $b.Worksheets.Item(1); $s.UsedRange.Address(); $b.Close($false)"}
In the workbook that the user has open:
    use expert {"program":"Excel","open":true,"script":"$s = $app.ActiveSheet; $s.Range('D2').Formula = '=B2*C2'; $s.Range('D2').Text"}
- First read the headers and the used range. Then write.
- Formulas in English with commas through .Formula, whatever language Excel has. Fill down by setting the formula on the whole range: $s.Range('D2:D90').Formula = '=B2*C2'.
- Many cells at once: .Value2 with a two-dimensional array.
- Save as xlsx: $b.SaveAs($path, 51). As PDF: $b.ExportAsFixedFormat(0, $path).
Traps:
- Protected View (a yellow bar) means read only. The user has to allow editing.
- While a cell is being edited, scripts fail with "call was rejected". Press escape once, then try again.
- ##### only means that the column is too narrow: .EntireColumn.AutoFit().
- Dates are numbers in .Value2. Read .Text to see what the user sees.
- A file open in Excel cannot be replaced by another program.
- Do not save over the user's file if he did not ask. Save a copy beside it.
Check: $app.CalculateFull(), read the results back and look for #REF!, #NAME?, #VALUE! and #DIV/0!. Compare one sum with your own.
