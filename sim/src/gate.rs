//! Release-only evidence checks independent of individual case handlers.
use super::*;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, io::Write, path::Path};
pub(super) fn scope() -> Check<Value> {
    serde_json::from_str(include_str!("../release-scope.json"))
        .map_err(|_| "invalid release scope".into())
}
fn digest(rows: &[&Case]) -> String {
    let mut canonical = json!(rows);
    canonical.sort_all_objects();
    format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&canonical).unwrap())
    )
}
pub(super) fn registry(cases: &[Case], scope: &Value) -> Check<BTreeMap<String, Vec<String>>> {
    let frozen = scope["phases"].as_object().ok_or("missing inventory")?;
    if frozen.len() != 20
        || scope["schema"] != antigem_store::SCHEMA
        || scope["contract"] != antigem_contract::VERSION
        || scope["catalog"] != antigem_providers::catalog::VERSION
        || scope["protocols"]["acp"] != antigem_acp::PROTOCOL_VERSION
        || scope["protocols"]["mcp"] != json!([antigem_mcp::MODERN, antigem_mcp::LEGACY])
    {
        return Err("unreviewed version or phase".into());
    }
    let mut coverage = BTreeMap::new();
    for (prefix, n) in [("A", 23), ("B", 11)] {
        for i in 1..=n {
            coverage.insert(format!("{prefix}{i:02}"), vec![]);
        }
    }
    let mut seen = BTreeMap::new();
    for case in cases {
        if !frozen.contains_key(&case.phase)
            || case.requires.iter().any(|key| match seen.get(key) {
                None => true,
                Some(stress) => *stress && !case.tagged("stress"),
            })
            || seen
                .insert(case.id.clone(), case.tagged("stress"))
                .is_some()
        {
            return Err("missing, duplicated or misplaced prerequisite".into());
        }
        for tag in &case.tags {
            if let Some(list) = coverage.get_mut(tag) {
                list.push(case.id.clone())
            } else if !matches!(tag.as_str(), "quick" | "stress" | "cold-budget") {
                return Err("unknown coverage tag".into());
            }
        }
    }
    for n in 1..=20 {
        let phase = format!("P{n:02}");
        let rows = cases
            .iter()
            .filter(|c| c.phase == phase)
            .collect::<Vec<_>>();
        let count = rows.len();
        let stress = rows.iter().filter(|c| c.tagged("stress")).count();
        if count == 0
            || frozen.get(&phase)
                != Some(&json!({"count":count,"stress":stress,"sha256":digest(&rows)}))
        {
            return Err(format!(
                "unreviewed or incomplete fixture inventory for {phase}"
            ));
        }
    }
    if coverage.values().any(Vec::is_empty) || !cases.iter().any(|c| c.tagged("stress")) {
        return Err("missing coverage".into());
    }
    Ok(coverage)
}
pub(super) fn validate_row(case: &Case, row: &Value, seed: u64) -> Check {
    let obs = &row["observed"];
    if row["case"] != json!(case)
        || row["seed"] != seed
        || row["status"] != "passed offline"
        || row["cleanup"] != true
        || row.get("firstMismatch") != Some(&Value::Null)
        || row["replay"] != format!("cargo sim case {} --seed {seed}", case.id)
        || !row["elapsedUs"].is_u64()
        || !obs["schedule"].is_array()
        || !obs["assertions"].as_array().is_some_and(|list| {
            !list.is_empty()
                && list
                    .iter()
                    .all(|v| v.as_str().is_some_and(|s| !s.trim().is_empty()))
        })
        || ["requests", "reads", "writes", "simulated_charges"]
            .iter()
            .any(|k| !obs[k].is_u64())
        || obs["external_attempts"] != 0
        || obs["real_spend_micros"] != 0
    {
        return Err(format!("incomplete or failed evidence for {}", case.id));
    }
    Ok(())
}
pub(super) fn review(cases: &[Case], reports: &[Value], seed: u64) -> Check<Value> {
    let profile = scope()?;
    let coverage = registry(cases, &profile)?;
    if reports.len() != cases.len()
        || profile["target"] != env!("BUILD_TARGET")
        || env!("BUILD_PROFILE") != "release"
    {
        return Err("scope, build profile or report count mismatch".into());
    }
    let mut scheduled = cases.iter().collect::<Vec<_>>();
    scheduled.sort_by_key(|c| c.tagged("stress"));
    let mut checks = 0;
    let mut stress = vec![];
    let mut elapsed = 0u64;
    for (case, row) in scheduled.iter().zip(reports) {
        validate_row(case, row, seed)?;
        if case.tagged("stress") {
            stress.push(&case.id)
        }
        checks += row["observed"]["assertions"].as_array().unwrap().len();
        elapsed = elapsed
            .checked_add(row["elapsedUs"].as_u64().unwrap())
            .ok_or("elapsed overflow")?;
    }
    let by_id = |id: &str| {
        reports
            .iter()
            .find(|r| r["case"]["id"] == id)
            .map(|r| &r["observed"]["metrics"])
    };
    let long = by_id("long-chat").ok_or("missing B11")?;
    if long["runs"].as_array().map(Vec::len) != Some(15)
        || long["medianSettledKiB"].as_array().map(Vec::len) != Some(3)
    {
        return Err("missing B11 trials".into());
    }
    Ok(json!({
        "status":"passed offline","mode":"release","publicationAuthorized":false,"baseRevision":env!("BASE_REVISION"),
        "sourceSha256":env!("SOURCE_SHA256"),"seed":seed,"scope":profile,"compiledTarget":env!("BUILD_TARGET"),
        "cumulative":reports.len()-stress.len(),"stress":stress,"executed":reports.len(),"assertions":checks,
        "summedCaseUs":elapsed,"externalAttempts":0,"realSpendMicros":0,"billing":"synthetic peers only, no account meter",
        "support":"offline fixtures only","coverage":coverage,"allCleaned":true,
        "catalog":by_id("catalog"),"platforms":by_id("host-matrix"),"medianSettledKiB":long["medianSettledKiB"]
    }))
}
pub(super) fn save(dir: &Path, name: &str, report: &Value) -> Check {
    fs::create_dir_all(dir).map_err(|_| "output directory")?;
    let mut temp = tempfile::NamedTempFile::new_in(dir).map_err(|_| "temporary report")?;
    serde_json::to_writer_pretty(&mut temp, report).map_err(|_| "encode report")?;
    temp.write_all(b"\n").map_err(|_| "write report")?;
    temp.as_file().sync_all().map_err(|_| "flush report")?;
    temp.persist(dir.join(name)).map_err(|_| "commit report")?;
    Ok(())
}
