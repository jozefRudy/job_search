use crate::models::Platform;
use anyhow::{Context, Result};
use directories::ProjectDirs;
use std::collections::{HashMap, HashSet};
use std::path::Path;

pub const REPO: &str = "colophon-group/jobseek";

/// Files the ATS ingest needs from the data repo, as repo-relative paths.
pub const FILES: [&str; 3] = [
    "apps/crawler/data/boards.csv",
    "apps/crawler/data/companies.csv",
    "apps/crawler/go/job-enrichment/location_rules.json",
];

/// One dir per repo commit under the app data dir; files are never rewritten.
#[must_use]
pub fn source_dir(sha: &str) -> std::path::PathBuf {
    ProjectDirs::from("", "", "jobsearch")
        .expect("project dirs")
        .data_dir()
        .join("ats")
        .join(sha)
}

/// Download every `FILES` entry into `dir` unless already present.
pub async fn download_all(
    client: &reqwest::Client,
    sha: &str,
    dir: &std::path::Path,
) -> Result<()> {
    tokio::fs::create_dir_all(dir).await?;

    for path in FILES {
        let dest = dir.join(path.rsplit('/').next().expect("file name"));
        if tokio::fs::try_exists(&dest).await? {
            continue;
        }
        let url = format!("https://raw.githubusercontent.com/{REPO}/{sha}/{path}");
        let bytes = client
            .get(&url)
            .header("User-Agent", "jobsearch")
            .send()
            .await
            .with_context(|| format!("downloading {url}"))?
            .error_for_status()?
            .bytes()
            .await?;
        tokio::fs::write(&dest, bytes).await?;
    }

    Ok(())
}

/// Resolve the repo HEAD to a commit sha, one request per run.
pub async fn head_sha(client: &reqwest::Client) -> Result<String> {
    #[derive(serde::Deserialize)]
    struct Commit {
        sha: String,
    }

    let body = client
        .get(format!("https://api.github.com/repos/{REPO}/commits/HEAD"))
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", "jobsearch")
        .send()
        .await
        .with_context(|| format!("resolving HEAD for {REPO}"))?
        .error_for_status()?
        .json::<Commit>()
        .await?;

    Ok(body.sha)
}

/// One company board we can fetch: the ATS, its token, and the company name.
#[derive(Debug, Clone)]
pub struct Board {
    pub company: String,
    pub ats: Platform,
    pub token: String,
}

/// `monitor_type` in boards.csv names the board technology; only these three
/// expose public job JSON, so only these are fetchable.
fn ats_kind(s: &str) -> Option<Platform> {
    match s {
        "greenhouse" => Some(Platform::Greenhouse),
        "ashby" => Some(Platform::Ashby),
        "lever" => Some(Platform::Lever),
        _ => None,
    }
}

#[derive(serde::Deserialize)]
struct CompanyRow {
    slug: String,
    name: String,
}

#[derive(serde::Deserialize)]
struct BoardRow {
    company_slug: String,
    monitor_type: String,
    monitor_config: String,
}

fn token(config: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(config).ok()?;
    Some(value.get("token")?.as_str()?.to_string())
}

/// Fetchable boards from the cached boards.csv, named from companies.csv.
/// Unsupported ATS rows are ignored and duplicate (ats, token) rows collapsed.
pub fn boards(dir: &Path) -> Result<Vec<Board>> {
    let names: HashMap<String, String> = csv::Reader::from_path(dir.join("companies.csv"))?
        .deserialize()
        .flatten()
        .map(|row: CompanyRow| (row.slug, row.name))
        .collect();

    let mut seen = HashSet::new();
    let boards = csv::Reader::from_path(dir.join("boards.csv"))?
        .deserialize()
        .flatten()
        .filter_map(|row: BoardRow| {
            Some(Board {
                company: names
                    .get(&row.company_slug)
                    .cloned()
                    .unwrap_or_else(|| row.company_slug.clone()),
                ats: ats_kind(&row.monitor_type)?,
                token: token(&row.monitor_config)?,
            })
        })
        .filter(|board| seen.insert(format!("{}:{}", board.ats, board.token)))
        .collect();

    Ok(boards)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_boards_and_skips_rest() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        std::fs::write(
            tmp.path().join("companies.csv"),
            "slug,name\nacme,Acme Ltd\n",
        )?;
        std::fs::write(
            tmp.path().join("boards.csv"),
            "company_slug,board_slug,board_url,monitor_type,monitor_config\n\
             acme,a,\"https://x.example/a?q=1,2\",greenhouse,\"{\"\"token\"\": \"\"acmegh\"\"}\"\n\
             acme,b,https://x.example/b,dom,\"{\"\"token\"\": \"\"x\"\"}\"\n\
             acme,c,https://x.example/c,ashby,\n",
        )?;

        let list = boards(tmp.path())?;
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].company, "Acme Ltd");
        assert_eq!(list[0].ats, Platform::Greenhouse);
        assert_eq!(list[0].token, "acmegh");

        Ok(())
    }
}
