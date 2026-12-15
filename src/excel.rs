use std::io::Cursor;

use calamine::{open_workbook_auto_from_rs, Data, Reader};
use rust_xlsxwriter::{Format, Workbook};

use crate::error::{AppError, AppResult};

pub fn build_xlsx(sheet_name: &str, headers: &[&str], rows: &[Vec<String>]) -> AppResult<Vec<u8>> {
    let mut workbook = Workbook::new();
    let sheet = workbook.add_worksheet();
    let safe_name: String = sheet_name.chars().take(31).collect();
    let _ = sheet.set_name(&safe_name);

    let header_fmt = Format::new().set_bold();

    for (col, h) in headers.iter().enumerate() {
        sheet
            .write_string_with_format(0, col as u16, *h, &header_fmt)
            .map_err(|e| AppError::internal(format!("Excel write error: {e}")))?;
    }

    for (r_idx, row) in rows.iter().enumerate() {
        let excel_row = (r_idx + 1) as u32;
        for (c_idx, val) in row.iter().enumerate() {
            sheet
                .write_string(excel_row, c_idx as u16, val)
                .map_err(|e| AppError::internal(format!("Excel write error: {e}")))?;
        }
    }

    workbook
        .save_to_buffer()
        .map_err(|e| AppError::internal(format!("Excel save error: {e}")))
}

fn cell_to_string(cell: &Data) -> String {
    match cell {
        Data::Empty => String::new(),
        Data::String(s) => s.trim().to_string(),
        Data::Float(f) => {
            if f.fract() == 0.0 {
                format!("{}", *f as i64)
            } else {
                format!("{f}")
            }
        }
        Data::Int(i) => i.to_string(),
        Data::Bool(b) => b.to_string(),
        Data::DateTime(dt) => format!("{dt}"),
        Data::DateTimeIso(s) | Data::DurationIso(s) => s.clone(),
        Data::Error(_) => String::new(),
    }
}

/// Parses an uploaded Excel (.xlsx/.xls) or CSV file into rows of string cells.
pub fn parse_spreadsheet(filename: &str, bytes: &[u8]) -> AppResult<Vec<Vec<String>>> {
    let lower = filename.to_lowercase();
    if lower.ends_with(".csv") || lower.ends_with(".txt") {
        let mut rdr = csv::ReaderBuilder::new()
            .has_headers(false)
            .flexible(true)
            .from_reader(bytes);
        let mut out = Vec::new();
        for rec in rdr.records() {
            let rec = rec.map_err(|e| AppError::bad_request(format!("CSV parse error: {e}")))?;
            let row: Vec<String> = rec.iter().map(|s| s.trim().to_string()).collect();
            if row.iter().any(|s| !s.is_empty()) {
                out.push(row);
            }
        }
        return Ok(out);
    }

    let cursor = Cursor::new(bytes.to_vec());
    let mut wb = open_workbook_auto_from_rs(cursor)
        .map_err(|e| AppError::bad_request(format!("Failed to read Excel file: {e}")))?;
    let sheet_names = wb.sheet_names().to_vec();
    let first = sheet_names
        .first()
        .ok_or_else(|| AppError::bad_request("Excel workbook has no sheets"))?;
    let range = wb
        .worksheet_range(first)
        .map_err(|e| AppError::bad_request(format!("Failed to read worksheet: {e}")))?;

    let mut out = Vec::new();
    for row in range.rows() {
        let vals: Vec<String> = row.iter().map(cell_to_string).collect();
        if vals.iter().any(|s| !s.is_empty()) {
            out.push(vals);
        }
    }
    Ok(out)
}
