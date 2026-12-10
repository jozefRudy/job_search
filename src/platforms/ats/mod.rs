use crate::models::{NewJob, Platform};
use anyhow::Result;

pub mod greenhouse;
pub mod judge;
pub mod source;

#[async_trait::async_trait]
pub trait AtsClient: Send + Sync {
    fn platform(&self) -> Platform;

    async fn fetch_board(
        &self,
        client: &reqwest::Client,
        token: &str,
        company: &str,
    ) -> Result<Vec<NewJob>>;
}

/// Boards keep postings published long after they are filled; ignore stale ones.
const MAX_AGE_DAYS: i64 = 60;

/// Fetch every board, judge remote locations for the user's region, store unseen jobs.
pub async fn update(
    client: &reqwest::Client,
    db: &crate::db::Db,
    judge: &judge::Judge,
    region: crate::region::Region,
) -> Result<()> {
    let sha = source::head_sha(client).await?;
    let dir = source::source_dir(&sha);
    source::download_all(client, &sha, &dir).await?;
    let boards = source::boards(&dir)?;
    println!("ats: source {sha}, {} boards", boards.len());

    let scraper = greenhouse::Greenhouse;
    let (mut fetched, mut dead, mut new, mut existing) = (0, 0, 0, 0);

    let cutoff = chrono::Utc::now() - chrono::Duration::days(MAX_AGE_DAYS);
    for board in boards.iter().filter(|b| b.ats == scraper.platform()) {
        let Ok(jobs) = scraper
            .fetch_board(client, &board.token, &board.company)
            .await
        else {
            dead += 1;
            continue;
        };
        let jobs: Vec<_> = jobs
            .into_iter()
            .filter(|job| job.created_at > cutoff)
            .collect();
        fetched += jobs.len();
        let jobs = with_region(jobs, judge, region).await?;

        let ids: Vec<String> = jobs.iter().map(|job| job.external_id.clone()).collect();
        let unseen: std::collections::HashSet<String> = db
            .filter_new(&scraper.platform(), &ids)
            .await?
            .into_iter()
            .collect();
        existing += ids.len() - unseen.len();
        for job in jobs.iter().filter(|job| unseen.contains(&job.external_id)) {
            let _ = db.upsert_job(job).await?;
            new += 1;
        }
    }

    println!(
        "fetch: {} live, {dead} dead, {fetched} jobs | new: {new}, existing: {existing}",
        boards.len() - dead
    );
    Ok(())
}

/// Remote postings get a region verdict; on-site or location-less ones stay false.
pub async fn with_region(
    jobs: Vec<crate::models::NewJob>,
    judge: &judge::Judge,
    region: crate::region::Region,
) -> Result<Vec<crate::models::NewJob>> {
    let unique: std::collections::BTreeSet<Vec<String>> = jobs
        .iter()
        .filter(|job| job.remote)
        .map(location_names)
        .filter(|names| !names.is_empty())
        .collect();
    if unique.is_empty() {
        return Ok(jobs);
    }

    let locations: Vec<Vec<String>> = unique.into_iter().collect();
    let keys: Vec<&[String]> = locations.iter().map(Vec::as_slice).collect();
    let verdicts: std::collections::HashMap<&[String], bool> = keys
        .iter()
        .copied()
        .zip(judge.allowed(&keys, region).await?)
        .collect();

    Ok(jobs
        .into_iter()
        .map(|mut job| {
            if job.remote {
                job.remote = verdicts
                    .get(location_names(&job).as_slice())
                    .copied()
                    .unwrap_or(false);
            }
            job
        })
        .collect())
}

fn location_names(job: &crate::models::NewJob) -> Vec<String> {
    match &job.raw {
        crate::models::Data::Greenhouse { detail }
        | crate::models::Data::Ashby { detail }
        | crate::models::Data::Lever { detail } => detail.location_names.clone(),
        _ => Vec::new(),
    }
}
