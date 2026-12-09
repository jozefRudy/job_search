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

/// Resolve the catalog commit, download its files, count fetchable boards.
pub async fn board_count(client: &reqwest::Client) -> Result<usize> {
    let sha = source::head_sha(client).await?;
    let dir = source::source_dir(&sha);
    source::download_all(client, &sha, &dir).await?;
    let boards = source::boards(&dir)?;
    println!("ats: source {sha}");
    Ok(boards.len())
}
