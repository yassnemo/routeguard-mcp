use clap::ValueEnum;
use routeguard_core::models::{ScanResult, Status};
use std::{
    io::{self, Write},
    time::Instant,
};

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum Format {
    Text,
    Json,
}

pub(crate) fn write(
    report: &ScanResult,
    format: Format,
    mut writer: impl Write,
) -> anyhow::Result<()> {
    let span = tracing::info_span!("scan_stage", stage = "serialization");
    let started = Instant::now();
    span.in_scope(|| -> anyhow::Result<()> {
        match format {
            Format::Json => {
                serde_json::to_writer_pretty(&mut writer, report)?;
                writeln!(writer)?;
            }
            Format::Text => text(report, &mut writer)?,
        }
        Ok(())
    })?;
    tracing::debug!(
        stage = "serialization",
        duration_us = started.elapsed().as_micros(),
        "stage completed"
    );
    Ok(())
}

fn text(report: &ScanResult, mut writer: impl Write) -> io::Result<()> {
    let count = |status| report.summary.by_status.get(&status).copied().unwrap_or(0);
    writeln!(writer, "Project        {}", safe(&report.project.name))?;
    writeln!(writer, "Framework      Astro")?;
    writeln!(
        writer,
        "Files scanned  {} read / {} discovered",
        report.discovery.files_read, report.summary.files
    )?;
    writeln!(writer, "Routes         {}", report.summary.routes)?;
    writeln!(writer, "Links          {}", report.summary.links)?;
    writeln!(writer, "Confirmed      {}", count(Status::Confirmed))?;
    writeln!(writer, "Potential      {}", count(Status::Potential))?;
    writeln!(writer, "Unresolved     {}", count(Status::Unresolved))?;
    writeln!(writer, "Scan duration  {} ms", report.metadata.duration_ms)?;
    for note in &report.metadata.completeness_notes {
        writeln!(writer, "  {note}")?;
    }
    for item in &report.diagnostics {
        let source = &item.source_location;
        let position = source
            .line
            .zip(source.column)
            .map_or(String::new(), |(line, column)| format!(":{line}:{column}"));
        let target = item
            .evidence
            .first()
            .and_then(|evidence| evidence.target.as_ref())
            .map_or(String::new(), |target| format!(" ({})", safe(target)));
        writeln!(
            writer,
            "\n{}{}  {} {:?}/{:?}  {}{}",
            safe(&source.file),
            position,
            item.rule_code,
            item.severity,
            item.status,
            item.message,
            target
        )?;
        if let Some(evidence) = item.evidence.get(1) {
            writeln!(writer, "  {}", evidence.detail)?;
        }
    }
    Ok(())
}

fn safe(text: &str) -> String {
    text.chars()
        .flat_map(|c| {
            if c.is_control() {
                c.escape_default().collect::<Vec<_>>()
            } else {
                vec![c]
            }
        })
        .collect()
}
