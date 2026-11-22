use std::fmt::Write;

use crate::types::QueryResult;

/// Maximum number of rows included in the AI/LLM export before truncating.
pub const LLM_MAX_ROWS: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyFormat {
    /// GitHub-Flavored Markdown pipe table (like Python `tabulate(tablefmt="github")`).
    Markdown,
    /// PostgreSQL `psql` ASCII grid table (like Python `tabulate(tablefmt="psql")`).
    PlainText,
    /// Compact, token-efficient context block tailored for pasting to an AI agent.
    Llm,
}

pub struct ExportContext<'a> {
    pub database: &'a str,
    pub query: Option<&'a str>,
}

pub fn format_table(
    result: &QueryResult,
    format: CopyFormat,
    ctx: &ExportContext<'_>,
) -> String {
    if result.columns.is_empty() {
        return String::new();
    }

    match format {
        CopyFormat::Markdown => format_markdown(result),
        CopyFormat::PlainText => format_psql(result),
        CopyFormat::Llm => format_llm(result, ctx, LLM_MAX_ROWS),
    }
}

fn is_numeric_column(result: &QueryResult, col_idx: usize) -> bool {
    let mut saw_value = false;
    for row in &result.rows {
        let Some(cell) = row.cells.get(col_idx) else {
            continue;
        };
        let trimmed = cell.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("NULL") {
            continue;
        }
        saw_value = true;
        match trimmed.parse::<f64>() {
            Ok(v) if v.is_finite() => {}
            _ => return false,
        }
    }
    saw_value
}

fn sanitize_markdown_cell(cell: &str) -> String {
    cell.replace("\r\n", "<br>")
        .replace(['\n', '\r'], "<br>")
        .replace('|', "\\|")
}

fn sanitize_plain_cell(cell: &str) -> String {
    cell.replace("\r\n", " ").replace(['\n', '\r'], " ")
}

fn pad_cell(text: &str, width: usize, right_align: bool) -> String {
    let len = text.chars().count();
    let pad = width.saturating_sub(len);
    if right_align {
        format!("{}{}", " ".repeat(pad), text)
    } else {
        format!("{}{}", text, " ".repeat(pad))
    }
}

fn format_markdown(result: &QueryResult) -> String {
    let col_count = result.columns.len();
    let numeric: Vec<bool> = (0..col_count)
        .map(|i| is_numeric_column(result, i))
        .collect();

    let headers: Vec<String> = result
        .columns
        .iter()
        .map(|c| sanitize_markdown_cell(&c.name))
        .collect();

    let rows: Vec<Vec<String>> = result
        .rows
        .iter()
        .map(|row| {
            (0..col_count)
                .map(|i| {
                    row.cells
                        .get(i)
                        .map(|s| sanitize_markdown_cell(s))
                        .unwrap_or_default()
                })
                .collect()
        })
        .collect();

    let mut widths: Vec<usize> = headers
        .iter()
        .map(|h| h.chars().count().max(1))
        .collect();
    for row in &rows {
        for (i, cell) in row.iter().enumerate() {
            widths[i] = widths[i].max(cell.chars().count());
        }
    }

    let mut out = String::new();

    // Header row
    out.push('|');
    for (i, header) in headers.iter().enumerate() {
        let _ = write!(out, " {} |", pad_cell(header, widths[i], numeric[i]));
    }
    out.push('\n');

    // Separator row (total segment width = widths[i] + 2 to match " <cell> ")
    out.push('|');
    for (i, &w) in widths.iter().enumerate() {
        if numeric[i] {
            let _ = write!(out, "{}:|", "-".repeat(w + 1));
        } else {
            let _ = write!(out, ":{}|", "-".repeat(w + 1));
        }
    }

    // Body rows
    for row in &rows {
        out.push('\n');
        out.push('|');
        for (i, cell) in row.iter().enumerate() {
            let _ = write!(out, " {} |", pad_cell(cell, widths[i], numeric[i]));
        }
    }

    out
}

fn format_psql(result: &QueryResult) -> String {
    let col_count = result.columns.len();
    let numeric: Vec<bool> = (0..col_count)
        .map(|i| is_numeric_column(result, i))
        .collect();

    let headers: Vec<String> = result
        .columns
        .iter()
        .map(|c| sanitize_plain_cell(&c.name))
        .collect();

    let rows: Vec<Vec<String>> = result
        .rows
        .iter()
        .map(|row| {
            (0..col_count)
                .map(|i| {
                    row.cells
                        .get(i)
                        .map(|s| sanitize_plain_cell(s))
                        .unwrap_or_default()
                })
                .collect()
        })
        .collect();

    let mut widths: Vec<usize> = headers
        .iter()
        .map(|h| h.chars().count().max(1))
        .collect();
    for row in &rows {
        for (i, cell) in row.iter().enumerate() {
            widths[i] = widths[i].max(cell.chars().count());
        }
    }

    let build_border = |edge: char| -> String {
        let mut line = String::new();
        line.push(edge);
        for (i, &w) in widths.iter().enumerate() {
            line.push_str(&"-".repeat(w + 2));
            if i + 1 < widths.len() {
                line.push('+');
            } else {
                line.push(edge);
            }
        }
        line
    };

    let outer_border = build_border('+');
    let header_sep = build_border('|');

    let mut out = String::new();
    out.push_str(&outer_border);
    out.push('\n');

    // Header row
    out.push('|');
    for (i, header) in headers.iter().enumerate() {
        let _ = write!(out, " {} |", pad_cell(header, widths[i], numeric[i]));
    }
    out.push('\n');

    // Header separator
    out.push_str(&header_sep);

    // Body rows
    for row in &rows {
        out.push('\n');
        out.push('|');
        for (i, cell) in row.iter().enumerate() {
            let _ = write!(out, " {} |", pad_cell(cell, widths[i], numeric[i]));
        }
    }

    out.push('\n');
    out.push_str(&outer_border);

    out
}

fn format_llm(result: &QueryResult, ctx: &ExportContext<'_>, max_rows: usize) -> String {
    let total_rows = result.rows.len();
    let truncated = total_rows > max_rows;
    let shown_rows = total_rows.min(max_rows);
    let col_count = result.columns.len();

    let mut out = String::new();

    if truncated {
        let _ = writeln!(
            out,
            "### SQL Query Result (`{}`, showing first {} of {} rows)",
            ctx.database, shown_rows, total_rows
        );
    } else {
        let row_word = if total_rows == 1 { "row" } else { "rows" };
        let _ = writeln!(
            out,
            "### SQL Query Result (`{}`, {} {})",
            ctx.database, total_rows, row_word
        );
    }

    if let Some(query) = ctx.query.map(str::trim).filter(|q| !q.is_empty()) {
        let _ = writeln!(out, "```sql\n{}\n```", query);
    }

    // Compact unpadded Markdown table for token efficiency
    out.push('|');
    for col in &result.columns {
        let _ = write!(out, " {} |", sanitize_markdown_cell(&col.name));
    }
    out.push('\n');

    out.push('|');
    for _ in 0..col_count {
        out.push_str("---|");
    }

    for row in result.rows.iter().take(shown_rows) {
        out.push('\n');
        out.push('|');
        for i in 0..col_count {
            let cell = row
                .cells
                .get(i)
                .map(|s| sanitize_markdown_cell(s))
                .unwrap_or_default();
            let _ = write!(out, " {} |", cell);
        }
    }

    if truncated {
        let omitted = total_rows - shown_rows;
        let _ = write!(
            out,
            "\n\n... ({} more row(s) omitted; showing first {} of {} rows)",
            omitted, shown_rows, total_rows
        );
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ResultColumn, ResultRow};

    fn sample_result() -> QueryResult {
        QueryResult {
            columns: vec![
                ResultColumn {
                    name: "id".to_string(),
                },
                ResultColumn {
                    name: "name".to_string(),
                },
                ResultColumn {
                    name: "balance".to_string(),
                },
            ],
            rows: vec![
                ResultRow {
                    cells: vec!["1".into(), "Alice".into(), "120.50".into()],
                },
                ResultRow {
                    cells: vec!["2".into(), "Bob".into(), "5.00".into()],
                },
            ],
            rows_affected: 2,
            message: "2 row(s) returned.".to_string(),
        }
    }

    #[test]
    fn markdown_formats_with_numeric_alignment() {
        let result = sample_result();
        let ctx = ExportContext {
            database: "mydb",
            query: None,
        };
        let actual = format_table(&result, CopyFormat::Markdown, &ctx);
        let expected = "\
| id | name  | balance |
|---:|:------|--------:|
|  1 | Alice |  120.50 |
|  2 | Bob   |    5.00 |";
        assert_eq!(actual, expected);
    }

    #[test]
    fn psql_formats_with_ascii_grid() {
        let result = sample_result();
        let ctx = ExportContext {
            database: "mydb",
            query: None,
        };
        let actual = format_table(&result, CopyFormat::PlainText, &ctx);
        let expected = "\
+----+-------+---------+
| id | name  | balance |
|----+-------+---------|
|  1 | Alice |  120.50 |
|  2 | Bob   |    5.00 |
+----+-------+---------+";
        assert_eq!(actual, expected);
    }

    #[test]
    fn llm_includes_metadata_query_and_compact_table() {
        let result = sample_result();
        let ctx = ExportContext {
            database: "mydb",
            query: Some("SELECT id, name, balance FROM accounts LIMIT 2;"),
        };
        let actual = format_table(&result, CopyFormat::Llm, &ctx);
        let expected = "\
### SQL Query Result (`mydb`, 2 rows)
```sql
SELECT id, name, balance FROM accounts LIMIT 2;
```
| id | name | balance |
|---|---|---|
| 1 | Alice | 120.50 |
| 2 | Bob | 5.00 |";
        assert_eq!(actual, expected);
    }

    #[test]
    fn llm_truncates_with_note() {
        let rows = (1..=5)
            .map(|i| ResultRow {
                cells: vec![i.to_string()],
            })
            .collect();
        let result = QueryResult {
            columns: vec![ResultColumn {
                name: "n".to_string(),
            }],
            rows,
            rows_affected: 5,
            message: "5 row(s) returned.".to_string(),
        };
        let ctx = ExportContext {
            database: "mydb",
            query: None,
        };
        let actual = format_llm(&result, &ctx, 2);
        let expected = "\
### SQL Query Result (`mydb`, showing first 2 of 5 rows)
| n |
|---|
| 1 |
| 2 |

... (3 more row(s) omitted; showing first 2 of 5 rows)";
        assert_eq!(actual, expected);
    }

    #[test]
    fn escapes_pipes_newlines_nulls_and_unicode() {
        let result = QueryResult {
            columns: vec![
                ResultColumn {
                    name: "num".to_string(),
                },
                ResultColumn {
                    name: "note".to_string(),
                },
            ],
            rows: vec![
                ResultRow {
                    cells: vec!["NULL".into(), "a|b\nc".into()],
                },
                ResultRow {
                    cells: vec!["42".into(), "café".into()],
                },
            ],
            rows_affected: 2,
            message: "2 row(s) returned.".to_string(),
        };
        let ctx = ExportContext {
            database: "mydb",
            query: None,
        };

        let md = format_table(&result, CopyFormat::Markdown, &ctx);
        assert_eq!(
            md,
            "\
|  num | note      |
|-----:|:----------|
| NULL | a\\|b<br>c |
|   42 | café      |"
        );

        let plain = format_table(&result, CopyFormat::PlainText, &ctx);
        assert_eq!(
            plain,
            "\
+------+-------+
|  num | note  |
|------+-------|
| NULL | a|b c |
|   42 | café  |
+------+-------+"
        );
    }
}
