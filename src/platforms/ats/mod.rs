use crate::models::{NewJob, Platform};
use anyhow::Result;

pub mod greenhouse;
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
