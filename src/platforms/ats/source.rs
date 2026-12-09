use anyhow::{Context, Result};
use directories::ProjectDirs;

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
