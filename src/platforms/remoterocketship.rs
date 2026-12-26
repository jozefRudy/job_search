use crate::db::Db;
use crate::platforms::{FetchState, PlatformClient};
use anyhow::{Result, bail};
use async_trait::async_trait;
use chromiumoxide::browser::Browser;

pub struct RemoterocketshipScraper;

#[async_trait]
impl PlatformClient for RemoterocketshipScraper {
    fn name(&self) -> &'static str {
        "remoterocketship"
    }

    async fn fetch_with_browser(
        &self,
        _browser: &Browser,
        _db: &Db,
        _url: &str,
        _pause_ms: u64,
    ) -> Result<FetchState> {
        bail!("remoterocketship scraper not implemented yet")
    }
}
