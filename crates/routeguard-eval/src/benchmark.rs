use anyhow::ensure;
use routeguard_core::{ScanOptions, Workspace, scan};
use serde_json::json;
use std::{collections::BTreeMap, fs, path::Path};

fn fixture(root: &Path, count: u32) -> anyhow::Result<()> {
    let pages = root.join("src/pages");
    fs::create_dir_all(&pages)?;
    fs::create_dir(root.join("src/components"))?;
    fs::write(
        root.join("package.json"),
        r#"{"dependencies":{"astro":"*"} }"#,
    )?;
    fs::write(
        root.join("src/components/Nav.astro"),
        "<nav><a href='/'>Home</a></nav>",
    )?;
    for route in 0..count {
        let next = (route + 1) % count;
        let name = if route == 0 {
            "index".into()
        } else {
            format!("page-{route}")
        };
        let destination = if next == 0 {
            "/".into()
        } else {
            format!("/page-{next}")
        };
        fs::write(
            pages.join(format!("{name}.astro")),
            format!(
                "---\nimport Nav from '../components/Nav.astro';\nconst title = 'Page {route}';\n---\n\
             <Nav /><main><h1>{{title}}</h1><a href='{destination}'>Next</a></main>\n"
            ),
        )?;
    }
    Ok(())
}

pub(crate) fn run(routes: Option<u32>, iterations: u32) -> anyhow::Result<()> {
    let route_counts = routes.map_or_else(|| vec![50, 500, 1_500], |count| vec![count]);
    let mut rows = Vec::new();
    for count in route_counts {
        let dir = tempfile::tempdir()?;
        fixture(dir.path(), count)?;
        let workspace = Workspace::new(dir.path())?;
        let options = ScanOptions::default();
        let warmup = scan(&workspace, ".", &options)?;
        ensure!(
            warmup.summary.routes == count as usize && warmup.diagnostics.is_empty(),
            "benchmark fixture is invalid"
        );
        drop(warmup);
        let mut stages: BTreeMap<String, Vec<u64>> = BTreeMap::new();
        let mut totals = Vec::new();
        for _ in 0..iterations {
            let started = std::time::Instant::now();
            let result = scan(&workspace, ".", &options)?;
            totals.push(started.elapsed().as_micros());
            for (stage, time) in result.metadata.stage_us {
                stages.entry(stage).or_default().push(time);
            }
        }
        totals.sort_unstable();
        let medians: BTreeMap<_, _> = stages
            .into_iter()
            .map(|(stage, mut sample)| {
                sample.sort_unstable();
                (stage, sample[sample.len() / 2])
            })
            .collect();
        rows.push(json!({"routes": count, "iterations": iterations,
            "median_total_us": totals[totals.len() / 2], "median_stage_us": medians}));
    }
    println!(
        "{}",
        serde_json::to_string_pretty(
            &json!({"os": std::env::consts::OS, "arch": std::env::consts::ARCH, "results": rows})
        )?
    );
    Ok(())
}
