mod common;

use jobsearch::browser::BrowserManager;
use jobsearch::language::LanguageService;
use jobsearch::platforms::PlatformClient;
use jobsearch::platforms::himalayas::HimalayasScraper;

#[tokio::test]
#[ignore = "hits live Himalayas via browser"]
async fn fetches_live_himalayas_jobs() -> anyhow::Result<()> {
    let (_tmp, db) = common::temp_db().await?;
    let bin = std::env::var("JOBSEARCH_BROWSER_BIN")
        .expect("JOBSEARCH_BROWSER_BIN must point to a Chromium browser binary");
    let manager = BrowserManager::new(bin);
    let scraper = HimalayasScraper::new(LanguageService::new());
    let url = "https://himalayas.app/jobs/rust?salary=100000&currency=USD&salary-required=true&type=contractor";

    let state = scraper.fetch_with_manager(&manager, &db, url, 0).await?;
    assert!(state.checked() > 0, "expected at least one Himalayas job");
    assert!(
        state.new_count() > 0,
        "expected at least one stored Himalayas job"
    );
    Ok(())
}
