use crate::models::Platform;
use anyhow::{Context, Result};
use directories::ProjectDirs;
use std::collections::HashMap;
use std::path::Path;

const REPO: &str = "colophon-group/jobseek";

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

fn csv_rows(path: &Path) -> Result<impl Iterator<Item = csv::StringRecord>> {
    Ok(csv::Reader::from_path(path)?.into_records().flatten())
}

fn parse_board(row: &csv::StringRecord, names: &HashMap<String, String>) -> Option<Board> {
    let ats = row.get(3).and_then(ats_kind)?;
    let token = row
        .get(4)
        .and_then(|cfg| serde_json::from_str::<serde_json::Value>(cfg).ok())
        .and_then(|v| v.get("token")?.as_str().map(String::from))?;
    let company = row
        .get(0)
        .map(|slug| names.get(slug).cloned().unwrap_or_else(|| slug.to_string()))?;

    Some(Board {
        company,
        ats,
        token,
    })
}

/// Fetchable boards from the cached boards.csv, named from companies.csv.
/// Second value counts rows we cannot fetch (other ATS, or no token).
pub fn boards(dir: &Path) -> Result<(Vec<Board>, usize)> {
    let names: HashMap<String, String> = csv_rows(&dir.join("companies.csv"))?
        .filter_map(|row| Some((row.get(0)?.to_string(), row.get(1)?.to_string())))
        .collect();

    let mut skipped = 0;
    let boards = csv_rows(&dir.join("boards.csv"))?
        .filter_map(|row| {
            let board = parse_board(&row, &names);
            if board.is_none() {
                skipped += 1;
            }
            board
        })
        .collect();

    Ok((boards, skipped))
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

        let (list, skipped) = boards(tmp.path())?;
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].company, "Acme Ltd");
        assert_eq!(list[0].ats, Platform::Greenhouse);
        assert_eq!(list[0].token, "acmegh");
        assert_eq!(skipped, 2);
        Ok(())
    }
}
