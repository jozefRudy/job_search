mod common;

use jobsearch::language::LanguageService;
use jobsearch::platforms::justjoin::JustjoinScraper;

#[tokio::test]
#[ignore = "hits live JustJoin API"]
async fn fetches_live_justjoin_jobs() -> anyhow::Result<()> {
    let (_tmp, db) = common::temp_db().await?;
    let scraper = JustjoinScraper::new(LanguageService::new());
    let url = "https://justjoin.it/api/candidate-api/offers?remoteWorkOptions=remote&categories=net&experienceLevels=mid&experienceLevels=senior&withSalary=true&languages=en&sortBy=publishedAt&orderBy=descending";

    let state = scraper.fetch(&db, url, 0).await?;
    assert!(state.checked() > 0, "expected at least one JustJoin job");
    assert!(
        state.new_count() > 0,
        "expected at least one stored JustJoin job"
    );
    Ok(())
}
