use rmcp::model::{CallToolResult, ErrorData};
use routeguard_core::ScanResult;
use serde_json::{Value, json};

pub(crate) const PAGE_BYTES: usize = 24_000;
const MAX_ROWS: usize = 1_000;

pub(crate) fn envelope(scan: &ScanResult) -> Value {
    json!({
        "schema_version": scan.metadata.schema_version,
        "project": scan.project,
        "summary": scan.summary,
        "duration_ms": scan.metadata.duration_ms,
        "completeness_notes": scan.metadata.completeness_notes
    })
}

pub(crate) fn page<I, T>(
    input: I,
    total: usize,
    offset: usize,
    limit: usize,
    byte_limit: usize,
    convert: impl Fn(T) -> Value,
) -> Value
where
    I: IntoIterator<Item = T>,
{
    let limit = limit.min(MAX_ROWS);
    let offset = offset.min(total);
    let mut rows = vec![];
    let mut bytes = 0;
    let mut omitted = 0;
    for item in input.into_iter().skip(offset).take(limit) {
        let value = convert(item);
        let size = value.to_string().len() + 1;
        if bytes + size > byte_limit {
            if rows.is_empty() {
                omitted = 1;
            }
            break;
        }
        bytes += size;
        rows.push(value);
    }
    let next = offset + rows.len() + omitted;
    json!({
        "items": rows, "total": total, "offset": offset, "returned": rows.len(),
        "omitted_oversized_items": omitted,
        "truncated": offset > 0 || next < total || omitted > 0,
        "next_offset": (next < total).then_some(next)
    })
}

pub(crate) fn result(value: Value) -> Result<CallToolResult, ErrorData> {
    let _span = tracing::info_span!("scan_stage", stage = "serialization").entered();
    let started = std::time::Instant::now();
    // rmcp includes both structured content and a legacy text representation.
    if value.to_string().len() > 32_000 {
        return Err(ErrorData::internal_error(
            "Response exceeded the byte limit; request a smaller page",
            None,
        ));
    }
    let result = CallToolResult::structured(value);
    tracing::debug!(
        stage = "serialization",
        duration_us = started.elapsed().as_micros(),
        "stage completed"
    );
    Ok(result)
}

// A row that cannot fit is skipped with an explicit counter and a usable cursor.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_pages_can_skip_oversized_entries() {
        let rows = ["a very large entry", "b", "c"];
        let first = page(rows, rows.len(), 0, 3, 4, |item| json!(item));
        assert_eq!(first["omitted_oversized_items"], 1);
        assert_eq!(first["next_offset"], 1);
        let second = page(rows, rows.len(), 1, 3, 4, |item| json!(item));
        assert_eq!(second["items"], json!(["b"]));
        assert_eq!(second["next_offset"], 2);
    }
}
